use super::*;

fn interface(name: &str, index: u32, ip: &str) -> Interface {
    let addr = match ip.parse().unwrap() {
        IpAddr::V4(ip) => {
            let netmask = Ipv4Addr::new(255, 255, 255, 0);
            IfAddr::V4(Ifv4Addr {
                ip,
                netmask,
                prefixlen: 24,
                broadcast: None,
            })
        }
        IpAddr::V6(ip) => {
            let netmask = "ffff:ffff:ffff:ffff::".parse().unwrap();
            IfAddr::V6(Ifv6Addr {
                ip,
                netmask,
                prefixlen: 64,
                broadcast: None,
            })
        }
    };
    Interface {
        name: name.into(),
        addr,
        index: Some(index),
    }
}

#[test]
fn only_the_right_interfaces_are_used() {
    let all = [
        interface("lo0", 1, "127.0.0.1"),
        interface("lo0", 1, "::1"),
        interface("en0", 4, "2001:db8::5"),
        interface("en0", 4, "192.168.1.5"),
        interface("en0", 4, "fe80::5"),
        interface("en5", 7, "169.254.8.8"),
        interface("en6", 8, "2001:db8::6"),
        interface("utun3", 9, "10.8.0.2"),
        interface("tailscale0", 10, "100.90.1.1"),
    ];
    let of = |mode| -> Vec<(u32, String)> {
        choose(mode, &all)
            .into_iter()
            .map(|s| (s.index, s.ip.to_string()))
            .collect()
    };
    assert_eq!(of(Mdns::Off), []);
    assert_eq!(of(Mdns::LoopbackOnly), [(1, "127.0.0.1".into())]);
    assert_eq!(of(Mdns::On), [(4, "192.168.1.5".into())]);
}

/// Asks the system rather than trusting what we meant to do.
#[tokio::test]
async fn loopback_only_touches_no_other_interface() {
    let (_dir, _engine, mut d) = lab().await;
    d.rescan(Instant::now());
    assert_eq!(d.sockets.len(), 1);
    let s = SockRef::from(d.sockets[0].io.as_ref().unwrap());
    let all = if_addrs::get_if_addrs().unwrap();
    let lo = all.iter().find(|i| i.ip() == Ipv4Addr::LOCALHOST).unwrap();
    // What it sends goes there.
    assert_eq!(s.multicast_if_v4().unwrap(), Ipv4Addr::LOCALHOST);
    #[cfg(target_vendor = "apple")]
    assert_eq!(s.device_index_v4().unwrap().map(u32::from), lo.index);
    // One can only leave what was joined.
    let mut others = 0;
    for i in all.iter().filter(|i| i.index != lo.index) {
        if let IpAddr::V4(ip) = i.ip() {
            assert!(
                s.leave_multicast_v4(&GROUP, &ip).is_err(),
                "{} was joined",
                i.name
            );
            others += 1;
        }
    }
    s.leave_multicast_v4(&GROUP, &Ipv4Addr::LOCALHOST).unwrap();
    println!("not joined on {others} other addresses");
}

/// The engine there listens on every IPv4 address.
#[tokio::test]
async fn only_an_address_of_that_network_is_advertised() {
    let (_dir, engine, _) = lab().await;
    let a = lab::core(&engine).advert(&HERE);
    assert_eq!(
        (a.ips.as_slice(), a.port, a.shown),
        (&[HERE.ip][..], 1, None)
    );
    let addrs = [
        "8.8.8.8:5",
        "10.0.1.9:5",
        "10.0.0.9:6",
        "[2001:db8::1]:6",
        "10.0.0.8:7",
    ];
    let addrs = addrs.map(|a| a.parse().unwrap()).to_vec();
    let (_dir, engine, _) =
        lab::alpha_with(&MemNet::default(), |c| c.advertise = Some(addrs)).await;
    let a = lab::core(&engine).advert(&HERE);
    assert_eq!(
        (a.ips.as_slice(), a.port),
        (&[Ipv4Addr::new(10, 0, 0, 9)][..], 6)
    );
    assert!(lab::core(&engine).advert(&iface(1, 77)).ips.is_empty());
}

#[tokio::test]
async fn a_port_that_is_taken_is_tried_again() {
    let (_dir, engine, mut d) = lab().await;
    let taken = std::net::UdpSocket::bind(("0.0.0.0", d.port)).unwrap();
    let now = Instant::now();
    d.rescan(now);
    assert!(d.sockets[0].io.is_none());
    assert_eq!(d.sockets[0].backoff.retry_at, Some(now + RETRY));
    assert!(engine.view().borrow().port.is_some());
    // Nothing is tried before that, and it waits longer if it fails again.
    let mut at = now;
    while at < now + RETRY {
        at = d.next();
        d.on_time(at);
    }
    assert!(d.sockets[0].io.is_none());
    assert_eq!(d.sockets[0].backoff.retry_at, Some(at + 2 * RETRY));
    drop(taken);
    d.on_time(at + 2 * RETRY);
    assert!(d.sockets[0].io.is_some() && d.sockets[0].backoff.retry_at.is_none());
}

/// What macOS does until the user allows the local network, as far as Apple
/// and others describe it. It is never asked for here.
#[tokio::test]
async fn a_refusal_is_told_apart_from_other_trouble() {
    let (_dir, _engine, mut d) = lab().await;
    let now = Instant::now();
    d.rescan(now);
    let p = &mut d.sockets[0];
    for kind in [io::ErrorKind::WouldBlock, io::ErrorKind::NetworkDown] {
        p.not_sent(&kind.into(), now);
        assert!(!p.refused, "{kind:?}");
    }
    p.backoff = Backoff::default();
    p.not_sent(&io::Error::from_raw_os_error(libc::EHOSTUNREACH), now);
    assert!(p.refused);
    // Soon, however often it has failed.
    assert_eq!(p.backoff.retry_at, Some(now + REFUSED_RETRY));
    p.send(question(), now);
    assert!(!p.refused && p.backoff.retry_at.is_none());

    // Whatever goes wrong next, it is no longer that.
    let refusal = || io::Error::from_raw_os_error(libc::EHOSTUNREACH);
    p.not_sent(&refusal(), now);
    p.not_sent(&io::ErrorKind::NetworkDown.into(), now);
    assert!(!p.refused);
    p.not_sent(&refusal(), now);
    p.io = None;
    let _taken = std::net::UdpSocket::bind(("0.0.0.0", p.port)).unwrap();
    p.open(now);
    assert!(p.io.is_none() && !p.refused);
}

#[tokio::test]
async fn a_list_of_interfaces_that_fails_is_asked_for_again() {
    let (_dir, _engine, mut d) = lab().await;
    let now = Instant::now();
    d.open_sockets(Err(io::Error::other("no list")), now);
    assert!(d.sockets.is_empty());
    d.on_time(now + RETRY);
    assert!(d.sockets[0].io.is_some() && d.backoff.retry_at.is_none());
    // What works is kept if it fails later.
    d.open_sockets(Err(io::Error::other("no list")), now + RETRY);
    assert!(d.sockets[0].io.is_some() && d.backoff.retry_at.is_some());
}

#[tokio::test]
async fn one_interface_that_fails_leaves_the_others_alone() {
    let (_dir, _engine, mut d) = lab().await;
    let start = Instant::now();
    d.rescan(start);
    // There is no such interface.
    d.second_socket(iface(9999, 9), start);
    d.sockets[1].open(start);
    let socket = d.sockets[0].io.as_ref().unwrap().as_raw_fd();
    let (mut said, mut tries, mut last) = (0, 1, d.sockets[1].backoff.retry_at);
    let mut at = start;
    while at < start + Duration::from_secs(3600) {
        at = d.next();
        let before = d.sockets[0].announced_at;
        d.on_time(at);
        said += usize::from(d.sockets[0].announced_at != before);
        tries += usize::from(d.sockets[1].backoff.retry_at != last);
        last = d.sockets[1].backoff.retry_at;
    }
    println!("{tries} tries in an hour, and the other one spoke {said} times");
    assert!((10..=20).contains(&tries), "{tries}");
    assert_eq!(
        (said, d.sockets[0].io.as_ref().unwrap().as_raw_fd()),
        (2, socket)
    );
}

#[tokio::test]
async fn an_idle_network_costs_next_to_nothing() {
    let (_dir, _engine, mut d) = lab().await;
    let start = Instant::now();
    d.rescan(start);
    let (mut at, mut woke) = (start, 0);
    while at < start + Duration::from_secs(3600) {
        let next = d.next();
        assert!(next > at || woke == 0, "it runs in circles");
        at = next;
        d.on_time(at);
        woke += 1;
    }
    println!("{woke} times in the first hour");
    assert!(woke <= 30, "{woke}");
}

#[tokio::test]
async fn a_flood_from_one_sender_silences_nobody_else() {
    let (_dir, _engine, mut d) = lab().await;
    let start = Instant::now();
    d.pretend(start);
    for i in 0..190 {
        d.gets(&advert(&format!("lie{i}")), TTL, LIAR, start);
    }
    assert_eq!(d.sockets[0].traffic.parsed, MAX_PARSED_FROM_ONE);
    d.gets(&advert("a-stranger"), TTL, [10, 0, 0, 3], start);
    assert_eq!(d.addrs("a-stranger").len(), 1);
    // What is not about us uses up no share.
    let other = SocketAddr::from(([10, 0, 0, 4], d.port));
    for _ in 0..100 {
        d.on_packet(0, b"noise", other, start);
    }
    d.gets(&advert("another"), TTL, [10, 0, 0, 4], start);
    assert_eq!(d.addrs("another").len(), 1);

    // From everywhere at once there is still an end to it.
    for i in 0..2 * MAX_PARSED {
        d.gets(&advert("z"), TTL, [10, 0, 0, i as u8], start);
    }
    let t = &d.sockets[0].traffic;
    assert!(
        t.parsed == MAX_PARSED && t.by.len() <= 256,
        "{}",
        t.by.len()
    );
    while d.sockets[0].paused_until().is_none() {
        d.on_packet(0, b"noise", other, start);
    }
    assert_eq!(d.sockets[0].traffic.read, MAX_READ);
    assert_eq!(d.sockets[0].paused_until(), Some(start + SECOND));
    d.on_time(start + SECOND);
    assert_eq!(d.sockets[0].paused_until(), None);
    d.gets(&advert("later"), TTL, LIAR, start + SECOND);
    assert_eq!(d.addrs("later").len(), 1);

    // However many ask, there is one answer.
    let before = d.sockets[0].announce_at;
    for i in 1..20 {
        let from = SocketAddr::from(([10, 0, 0, 100 + i], d.port));
        d.on_packet(0, &question().unwrap(), from, start + SECOND);
    }
    assert_eq!(
        before.map_or(1, |s| s.1),
        d.sockets[0].announce_at.unwrap().1
    );
}
