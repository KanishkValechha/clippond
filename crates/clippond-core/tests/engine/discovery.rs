//! Engines that find each other by mDNS alone, over real sockets on the
//! loopback interface.

use crate::{
    tcp::{Proc, free_port},
    *,
};
use clippond_core::{
    api::{Nearby, PairingAttempt, PairingError},
    store::{Settings, Store},
};
use socket2::{Domain, Socket, Type};
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use tokio::sync::{Mutex, MutexGuard};

const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);

/// All of these share one port on one interface, and one of them floods it.
async fn alone() -> MutexGuard<'static, ()> {
    static ALONE: Mutex<()> = Mutex::const_new(());
    ALONE.lock().await
}

fn id_of(name: &str) -> String {
    format!("id-of-{name}")
}

/// Profiles that trust each other, and know nobody's address.
fn friends(names: &[&str]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let paths: Vec<_> = names.iter().map(|n| dir.path().join(n)).collect();
    let all: Vec<_> = paths
        .iter()
        .zip(names)
        .map(|(p, n)| (&**p, *n, Vec::new()))
        .collect();
    introduce(&all).unwrap();
    for (path, name) in paths.iter().zip(names) {
        let s = Settings {
            discovery_id: id_of(name),
            ..Settings::default()
        };
        Store::open(path)
            .unwrap()
            .save("settings.json", &s)
            .unwrap();
    }
    dir
}

fn start(dir: &tempfile::TempDir, name: &str, port: u16) -> Proc {
    Proc::start_with(&dir.path().join(name), port, |c| {
        c.mdns = Mdns::LoopbackOnly;
        c.platform = "Plan 9".into();
    })
}

fn is_connected_to(n: usize) -> impl Fn(&View) -> bool {
    move |v| {
        v.devices
            .iter()
            .filter(|d| d.state == DeviceState::Connected)
            .count()
            == n
    }
}

/// Another program on this computer that speaks mDNS.
struct Listener(UdpSocket);

impl Listener {
    fn new() -> Self {
        let s = Socket::new(Domain::IPV4, Type::DGRAM, None).unwrap();
        s.set_reuse_address(true).unwrap();
        s.set_reuse_port(true).unwrap();
        s.set_multicast_if_v4(&Ipv4Addr::LOCALHOST).unwrap();
        s.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 5353).into())
            .unwrap();
        s.join_multicast_v4(&GROUP, &Ipv4Addr::LOCALHOST).unwrap();
        s.set_nonblocking(true).unwrap();
        Self(s.into())
    }
    fn say(&self, packet: &[u8]) {
        // A full buffer is as good as a lost packet.
        let _ = self.0.send_to(packet, (GROUP, 5353));
    }
    /// The packets so far with this in them.
    fn heard(&self, what: &str) -> Vec<Vec<u8>> {
        let mut buf = [0; 9000];
        let mut out = Vec::new();
        while let Ok(n) = self.0.recv(&mut buf) {
            if contains(&buf[..n], what) {
                out.push(buf[..n].to_vec());
            }
        }
        out
    }
}

fn contains(packet: &[u8], what: &str) -> bool {
    let what = what.to_lowercase().into_bytes();
    packet
        .to_ascii_lowercase()
        .windows(what.len())
        .any(|w| w == what)
}

/// The records of one device, as some other program might write them.
fn forged(id: &str, port: u16, name: &str) -> Vec<u8> {
    fn labels(all: &[&str]) -> Vec<u8> {
        let mut out = Vec::new();
        for l in all {
            out.push(l.len() as u8);
            out.extend(l.as_bytes());
        }
        out.push(0);
        out
    }
    let mut out = vec![0, 0, 0x84, 0, 0, 0, 0, 3, 0, 0, 0, 0];
    let mut record = |name: Vec<u8>, kind: u16, data: Vec<u8>| {
        out.extend(name);
        out.extend(kind.to_be_bytes());
        out.extend([0x80, 1, 0, 0, 0, 120]);
        out.extend((data.len() as u16).to_be_bytes());
        out.extend(data);
    };
    let instance = [id, "_clippond", "_tcp", "local"];
    let srv = [
        vec![0; 4],
        port.to_be_bytes().to_vec(),
        labels(&[id, "local"]),
    ]
    .concat();
    let text = format!("n={name}");
    let mut txt = labels(&["v=1", &text]);
    txt.pop();
    record(labels(&instance), 33, srv);
    record(labels(&instance), 16, txt);
    record(labels(&[id, "local"]), 1, vec![127, 0, 0, 1]);
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn two_devices_find_each_other() {
    let _alone = alone().await;
    let dir = friends(&["alpha", "beta"]);
    let a = start(&dir, "alpha", 0);
    let b = start(&dir, "beta", 0);
    let took = a.until(secs(5), is_connected_to(1)).await;
    println!("found after {took:?}");
    b.until(secs(1), is_connected_to(1)).await;
    a.clip.user_copy(ClipData::text("found you"));
    b.until_clip(&ClipData::text("found you"), secs(2)).await;
    for v in [&a, &b].map(|p| p.engine.view().borrow().clone()) {
        assert!(
            v.nearby.iter().all(|n| !n.key.contains("id-of")),
            "{:?}",
            v.nearby
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn three_devices_find_each_other_and_do_so_again_on_new_ports() {
    let _alone = alone().await;
    let names = ["alpha", "beta", "gamma"];
    let dir = friends(&names);
    let mut before = Vec::new();
    for round in 0..2 {
        // Everybody's saved address is wrong the second time.
        let ports = names.map(|_| {
            loop {
                let p = free_port();
                if !before.contains(&p) {
                    before.push(p);
                    break p;
                }
            }
        });
        let all: Vec<_> = names
            .iter()
            .zip(ports)
            .map(|(n, p)| start(&dir, n, p))
            .collect();
        for p in &all {
            let took = p.until(secs(10), is_connected_to(2)).await;
            println!("round {round}: all found after {took:?}");
        }
        // One moves while the others stay.
        let mut all = all;
        all.pop().unwrap().kill();
        all[0].until(secs(5), is_connected_to(1)).await;
        let moved = start(&dir, "gamma", free_port());
        moved.until(secs(5), is_connected_to(2)).await;
        for p in all {
            p.kill();
        }
        moved.kill();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pairing_window_is_seen_nearby_and_can_be_joined_from_there() {
    let _alone = alone().await;
    let other = Listener::new();
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (start(&dir, "Alpha One", 0), start(&dir, "Beta Two", 0));
    let sees =
        |v: &View| -> Option<Nearby> { v.nearby.iter().find(|n| n.name == "Beta Two").cloned() };

    // Nothing about anybody until a window opens.
    sleep(secs(2)).await;
    let id = std::fs::read_to_string(dir.path().join("Beta Two/settings.json")).unwrap();
    let id = id
        .split('"')
        .skip_while(|s| *s != "discovery_id")
        .nth(2)
        .unwrap()
        .to_string();
    let device_key = b.engine.view().borrow().me.0;
    let says_nothing = |packets: Vec<Vec<u8>>| {
        assert!(!packets.is_empty(), "no adverts were heard");
        let host = std::process::Command::new("hostname")
            .output()
            .unwrap()
            .stdout;
        let host = String::from_utf8(host).unwrap();
        let host = host.trim().split('.').next().unwrap().to_string();
        let user = std::env::var("USER").unwrap();
        for secret in ["Beta Two", "Plan 9", &host, &user] {
            assert!(
                !packets.iter().any(|p| contains(p, secret)),
                "the adverts give away {secret}"
            );
        }
        let has_key = |p: &Vec<u8>| p.windows(8).any(|w| *w == device_key[..8]);
        assert!(
            !packets.iter().any(has_key),
            "the adverts give away the key"
        );
    };
    says_nothing(other.heard(&id));
    assert_eq!(sees(&a.engine.view().borrow()), None);
    let key = format!("nearby/{id}");

    for _ in 0..2 {
        b.engine.send(Command::StartPairing);
        let took = a.until(secs(3), |v| sees(v).is_some()).await;
        println!("nearby after {took:?}");
        let n = sees(&a.engine.view().borrow()).unwrap();
        assert_eq!(
            (n.key.as_str(), n.platform.as_str()),
            (key.as_str(), "Plan 9")
        );
        assert!(
            b.engine.view().borrow().nearby.iter().all(|n| n.key != key),
            "it sees itself"
        );
        b.engine.send(Command::StopPairing);
        a.until(secs(3), |v| sees(v).is_none()).await;
    }
    // What was on its way when the window closed has passed.
    other.heard(&id);
    a.engine.send(Command::NetworkChanged);
    sleep(secs(2)).await;
    says_nothing(other.heard(&id));

    b.engine.send(Command::StartPairing);
    a.until(secs(3), |v| sees(v).is_some()).await;
    b.until(secs(1), |v| v.pairing.is_some()).await;
    let code = b
        .engine
        .view()
        .borrow()
        .pairing
        .as_ref()
        .unwrap()
        .code
        .clone()
        .unwrap();
    // Without the rest of the key it would be a host name.
    a.engine.send(Command::PairWithCode {
        target: id,
        code: code.clone(),
    });
    a.until(secs(5), |v| {
        v.attempt
            == Some(PairingAttempt::Failed {
                why: PairingError::Unreachable,
            })
    })
    .await;
    a.engine.send(Command::PairWithCode { target: key, code });
    a.until(secs(5), is_connected_to(1)).await;
    b.until(secs(5), is_connected_to(1)).await;
    a.until(secs(1), |v| sees(v).is_none()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_that_quits_leaves_the_list_at_once() {
    let _alone = alone().await;
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (start(&dir, "a", 0), start(&dir, "leaver", 0));
    let sees = |v: &View| v.nearby.iter().any(|n| n.name == "leaver");
    b.engine.send(Command::StartPairing);
    a.until(secs(3), sees).await;
    b.engine.send(Command::Shutdown);
    timeout(secs(1), b.engine.stopped()).await.unwrap();
    // The list changes twice a second at most.
    a.until(ms(1000), |v| !sees(v)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn lies_and_noise_do_not_keep_devices_apart() {
    let _alone = alone().await;
    let dir = friends(&["alpha", "beta"]);
    let a = start(&dir, "alpha", 0);
    let liar = Listener::new();
    let nobody = free_port();
    let begin = Instant::now();
    let b = loop {
        // In the names of both, with an address that leads nowhere.
        for name in ["alpha", "beta"] {
            liar.say(&forged(&id_of(name), nobody, "A liar"));
        }
        for i in 0..40 {
            liar.say(&forged(
                &format!("crowd{i}"),
                nobody,
                "\u{202e}\u{7}A liar\n",
            ));
            liar.say(&[0xc0; 1200]);
        }
        sleep(ms(20)).await;
        if begin.elapsed() > secs(2) {
            break start(&dir, "beta", 0);
        }
    };
    let v = a.engine.view().borrow().clone();
    let liars: Vec<_> = v
        .nearby
        .iter()
        .filter(|n| n.name.contains("liar"))
        .collect();
    assert!((1..=16).contains(&liars.len()), "{}", liars.len());
    assert!(
        liars
            .iter()
            .all(|n| n.name.starts_with("A liar") && n.key.starts_with("nearby/crowd")),
        "{liars:?}"
    );
    let took = a.until(secs(10), is_connected_to(1)).await;
    println!("found after {took:?}");
    b.until(secs(1), is_connected_to(1)).await;
}
