use super::*;

fn said(packet: &[u8]) -> Vec<Announcement> {
    match parse(packet, &advert("me"), &HERE) {
        Some(Message::Answer(s)) => s,
        _ => Vec::new(),
    }
}

fn is_answered(packet: &[u8]) -> bool {
    matches!(
        parse(packet, &advert("me"), &HERE),
        Some(Message::Question(true))
    )
}

#[test]
fn an_advert_arrives_as_it_was_sent() {
    let a = advert("abc234");
    let s = said(&a.packet(TTL).unwrap()).remove(0);
    assert_eq!((&s.id, &s.shown), (&a.id, &a.shown));
    assert_eq!(s.addrs, ["10.0.0.2:4321".parse().unwrap()]);

    let bye = said(&a.packet(0).unwrap()).remove(0);
    assert_eq!(
        (bye.id, bye.addrs.len(), bye.shown),
        (a.id.clone(), 0, None)
    );
    // Our own come back to us, and somebody may copy them.
    assert!(said(&advert("ME").packet(TTL).unwrap()).is_empty());
    // The longest name there can be.
    let shown = Some(("👍".repeat(60), "👍".repeat(60)));
    assert!(Advert { shown, ..a }.packet(TTL).unwrap().len() <= MAX_PACKET);
}

/// Or a stranger could have us dial anybody on the internet.
#[test]
fn only_addresses_of_the_network_it_was_heard_on_are_believed() {
    let a = Advert {
        ips: vec![[8, 8, 8, 8].into(), [10, 0, 1, 2].into()],
        ..advert("abc")
    };
    assert!(said(&a.packet(TTL).unwrap()).is_empty());
    let mut ips = a.ips;
    ips.extend([[10, 0, 0, 7], [10, 0, 0, 8], [10, 0, 0, 9]].map(Ipv4Addr::from));
    let s = said(
        &Advert {
            ips,
            ..advert("abc")
        }
        .packet(TTL)
        .unwrap(),
    )
    .remove(0);
    let addrs: Vec<_> = s.addrs.iter().map(ToString::to_string).collect();
    assert_eq!(addrs, ["10.0.0.7:4321", "10.0.0.8:4321"]);
}

#[test]
fn while_the_window_is_closed_the_records_say_nothing() {
    let packet = Advert {
        shown: None,
        ..advert("abc234")
    }
    .packet(TTL)
    .unwrap();
    let p = Packet::parse(&packet).unwrap();
    let mut all = Vec::new();
    for r in &p.answers {
        all.push(match &r.rdata {
            RData::PTR(to) => format!("{} PTR {}", r.name, to.0),
            RData::SRV(s) => format!("{} SRV {} {}", r.name, s.port, s.target),
            RData::TXT(t) => {
                let text: Vec<_> = t.iter_raw().collect();
                assert_eq!(text, [(&b"v"[..], Some(&b"1"[..]))]);
                format!("{} TXT", r.name)
            }
            RData::A(_) => format!("{} address", r.name),
            other => panic!("{other:?}"),
        });
    }
    let service = "_clippond._tcp.local";
    assert_eq!(
        all,
        [
            format!("{service} PTR abc234.{service}"),
            format!("abc234.{service} SRV 4321 abc234.local"),
            format!("abc234.{service} TXT"),
            "abc234.local address".into(),
        ]
    );
    assert!(p.additional_records.is_empty() && p.name_servers.is_empty());
}

#[test]
fn a_question_is_answered_if_it_asks_for_something_new() {
    let ask = |about: &[(Name<'static>, QTYPE)], class: QCLASS, known: &[(usize, u32)]| {
        let mut p = Packet::new_query(0);
        for (n, kind) in about {
            p.questions
                .push(Question::new(n.clone(), *kind, class, true));
        }
        // By their place in our own advert.
        for (i, ttl) in known {
            let mut r = advert("me").records(TTL).unwrap().remove(*i);
            r.ttl = *ttl;
            p.answers.push(r);
        }
        is_answered(&p.build_bytes_vec().unwrap())
    };
    let is = |t| QTYPE::TYPE(t);
    let internet = CLASS::IN.into();
    let one = |n, t| ask(&[(n, t)], internet, &[]);
    assert!(is_answered(&question().unwrap()));
    for t in [is(TYPE::PTR), QTYPE::ANY] {
        assert!(one(name(&SERVICE), t), "{t:?}");
    }
    for t in [is(TYPE::SRV), is(TYPE::TXT), QTYPE::ANY] {
        assert!(one(instance("me"), t), "{t:?}");
    }
    assert!(one(host("me"), is(TYPE::A)));
    // Another type, another class, somebody else.
    assert!(!one(name(&SERVICE), is(TYPE::TXT)) && !one(instance("me"), is(TYPE::A)));
    assert!(!one(host("me"), is(TYPE::AAAA)));
    assert!(!ask(&[(name(&SERVICE), QTYPE::ANY)], CLASS::CH.into(), &[]));
    assert!(!one(instance("you"), QTYPE::ANY) && !one(host("you"), QTYPE::ANY));

    // What it knows well enough need not be said, one by one.
    let ptr = (name(&SERVICE), is(TYPE::PTR));
    let srv = (instance("me"), is(TYPE::SRV));
    assert!(!ask(std::slice::from_ref(&ptr), internet, &[(0, TTL)]));
    assert!(ask(std::slice::from_ref(&ptr), internet, &[(0, TTL / 4)]));
    assert!(ask(std::slice::from_ref(&ptr), internet, &[(1, TTL)]));
    assert!(ask(&[ptr.clone(), srv.clone()], internet, &[(0, TTL)]));
    assert!(!ask(&[ptr, srv.clone()], internet, &[(0, TTL), (1, TTL)]));
    // It knows an old port.
    let mut p = Packet::new_query(0);
    p.questions
        .push(Question::new(srv.0, srv.1, internet, false));
    let old = Advert {
        port: 1,
        ..advert("me")
    };
    p.answers.push(old.records(TTL).unwrap().remove(1));
    assert!(is_answered(&p.build_bytes_vec().unwrap()));
}

/// Numbers that look random and are the same every time.
fn numbers() -> impl FnMut(usize) -> usize {
    let mut x = 0x9e37_79b9_7f4a_7c15_u64;
    move |below| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x >> 8) as usize % below
    }
}

#[test]
fn no_packet_does_harm() {
    let mut n = numbers();
    let good = [advert("abc234").packet(TTL).unwrap(), question().unwrap()];
    let mut understood = 0;
    for i in 0..100_000 {
        let mut p = good[i % 2].clone();
        for _ in 0..1 + n(6) {
            let at = n(p.len());
            match n(4) {
                0 => p.truncate(at.max(1)),
                1 => p.insert(at, n(256) as u8),
                // Where names point to other names.
                2 => p[at] = 0xc0,
                _ => p[at] = n(256) as u8,
            }
        }
        for s in said(&p) {
            understood += 1;
            assert!(s.id.len() <= 63 && !s.id.contains([':', '.', '/']));
            assert!(s.addrs.len() <= MAX_ADDRS);
            assert!(
                s.shown
                    .is_none_or(|(n, p)| n.chars().count().max(p.len()) <= 240)
            );
        }
    }
    assert!(understood > 1000, "{understood}");

    // Names that point at each other, or at themselves.
    let mut p = good[0].clone();
    p[12] = 0xc0;
    p[13] = 12;
    said(&p);
    // Records without end, of the wrong kinds and for the wrong names.
    let (a, b) = (instance("a"), host("b"));
    let target = || {
        RData::SRV(SRV {
            priority: 0,
            weight: 0,
            port: 1,
            target: b.clone(),
        })
    };
    let many = |count: usize, make: &dyn Fn(usize) -> ResourceRecord<'static>| {
        let mut p = Packet::new_reply(0);
        p.answers.extend((0..count).map(make));
        let p = p.build_bytes_vec_compressed().unwrap();
        assert!(p.len() > 16 * count, "{}", p.len());
        p
    };
    let record = |name: Name<'_>, data: RData<'_>| {
        ResourceRecord::new(name.into_owned(), CLASS::IN, TTL, data.into_owned())
    };
    let ip = |i: usize| RData::A(Ipv4Addr::new(10, 0, 0, i as u8).into());
    let mixed = |i| match i {
        0 => record(a.clone(), target()),
        _ => record(b.clone(), ip(i)),
    };
    assert_eq!(said(&many(80, &mixed))[0].addrs.len(), MAX_ADDRS);
    let small = |_| {
        record(
            name(&["_clippond"]),
            RData::NULL(0, simple_dns::rdata::NULL::new(&[]).unwrap()),
        )
    };
    let crowded = |n: usize| {
        let mut p = Packet::new_reply(0);
        p.answers.push(record(a.clone(), target()));
        p.answers.push(record(b.clone(), ip(3)));
        p.answers.extend((2..n).map(small));
        // Small enough, but for the number of records.
        p.build_bytes_vec_compressed().unwrap()
    };
    assert!(crowded(MAX_RECORDS).len() > MAX_PACKET || said(&crowded(MAX_RECORDS)).len() == 1);
    assert!(said(&crowded(MAX_RECORDS + 1)).is_empty());
    let ids: Vec<_> = (0..20).map(|i| format!("x{i}")).collect();
    let crowd = |i: usize| match i {
        0 => record(b.clone(), ip(3)),
        i => record(instance(&ids[i - 1]), target()),
    };
    assert_eq!(said(&many(20, &crowd)).len(), MAX_FROM_ONE);
    for odd in ["a:1", "10.0.0.1", "é", "a b", "a/b", ""] {
        let one = |i| match i {
            0 => record(b.clone(), ip(3)),
            _ => record(instance(odd), target()),
        };
        assert!(said(&many(2, &one)).is_empty(), "{odd}");
    }
}

/// Names that point to names that point to names, as many as fit.
fn pointers(size: usize) -> Vec<u8> {
    let records = 60;
    let row = (size - 12 - 23 - records * 14) / 2;
    let mut p = vec![0, 0, 0x84, 0, 0, 0, 0, 1 + records as u8, 0, 0, 0, 0];
    // One of an unknown kind, which may hold anything.
    p.extend([0, 0, 10, 0, 1, 0, 0, 0, 9]);
    p.extend((12 + row as u16 * 2).to_be_bytes());
    let mut last = p.len() as u16;
    p.extend(b"\x09_clippond\x00\x00");
    for _ in 0..row {
        let at = p.len() as u16;
        p.extend((0xc000 | last).to_be_bytes());
        last = at;
    }
    for _ in 0..records {
        p.extend((0xc000 | last).to_be_bytes());
        p.extend([0, 12, 0, 1, 0, 0, 0, 9, 0, 2]);
        p.extend((0xc000 | last).to_be_bytes());
    }
    assert!(p.len() <= size && is_about_us(&p, "me"));
    p
}

#[test]
fn a_long_packet_is_not_even_read() {
    let mut p = advert("abc").packet(TTL).unwrap();
    p.resize(MAX_PACKET, 0);
    assert_eq!(said(&p).len(), 1);
    p.push(0);
    assert!(said(&p).is_empty());
    for size in [MAX_PACKET, 3999, 8999] {
        let p = pointers(size);
        let start = std::time::Instant::now();
        for _ in 0..20 {
            assert!(Packet::parse(&p).is_ok(), "it should be a valid one");
        }
        println!(
            "{size} bytes of pointers take {:?} to read",
            start.elapsed() / 20
        );
    }
    assert!(parse(&pointers(8999), &advert("me"), &HERE).is_none());
}
