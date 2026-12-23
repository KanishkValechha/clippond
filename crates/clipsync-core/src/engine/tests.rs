use super::*;
use super::{
    addresses::{ADDRS_RETRY, FOUND_FOR_MS, MAX_FOUND, MAX_FOUND_ADDRS},
    pairing::EngineSide,
    timings::Timings,
    view::{PREVIEW_CHARS, describe},
};
use crate::testing::{MemNet, TestClock, introduce};
use crate::{
    api::{ClipKind, Command},
    clip::{self, ClipMeta, OutClip, Stamp},
    identity::{DeviceId, Identity},
    lock,
    net::{Net, PathAddr},
    pairing::{PairLink, PairSide},
    tls::{self, Tls, Trust},
    wire,
};
use clipsync_clipboard::fake::FakeClipboard;
use clipsync_clipboard::{ClipData, Format};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::time::sleep;
use tokio_rustls::TlsConnector;

pub fn core(e: &Engine) -> Arc<Core> {
    e.core.clone()
}

/// Alpha, which knows beta, and the folders of both.
pub async fn alpha(net: &MemNet) -> (tempfile::TempDir, Engine, PathBuf) {
    alpha_with(net, |_| {}).await
}

pub async fn alpha_with(
    net: &MemNet,
    change: impl FnOnce(&mut Config),
) -> (tempfile::TempDir, Engine, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("alpha"), dir.path().join("beta"));
    introduce(&[(&a, "alpha", Vec::new()), (&b, "beta", Vec::new())]).unwrap();
    let mut config = Config {
        dir: a,
        name: None,
        platform: "test".into(),
        listen: ([0, 0, 0, 0], 1).into(),
        advertise: None,
        extra_peers: Vec::new(),
        mdns: Mdns::Off,
        timings: Timings::default(),
        clipboard: Arc::new(FakeClipboard::new()),
        net: net.host(&["10.0.0.1"]),
        clock: TestClock::new(0),
        inline_clipboard: Some(Duration::ZERO),
    };
    change(&mut config);
    (dir, Engine::start(config).await.unwrap(), b)
}

/// Which protocol to speak is settled by ALPN alone. A caller that names none
/// is not one of ours, whatever key it holds.
#[tokio::test(start_paused = true)]
async fn a_caller_that_names_no_protocol_is_not_let_in() {
    let net = MemNet::default();
    let (_dir, engine, b) = alpha(&net).await;
    let beta = Identity::load_or_create(&b.join("device.key")).unwrap();
    let host = net.host(&["10.0.0.2"]);
    let tls = Tls::new(&beta, Arc::new(Trust::default()));
    for (named, let_in) in [(true, true), (false, false)] {
        let mut config = (*tls.client_sync(engine.core.me)).clone();
        if !named {
            config.alpn_protocols.clear();
        }
        let io = host.dial(([10, 0, 0, 1], 1).into()).await.unwrap();
        let done = async {
            let c = TlsConnector::from(Arc::new(config));
            let mut s = c.connect(tls::server_name(), io).await?;
            wire::read_frame(&mut s, wire::MAX_FRAME).await
        };
        assert_eq!(done.await.is_ok(), let_in);
    }
}

/// Saving waits for the disk, which can take seconds. That must hold up
/// nothing but the pairing itself.
#[tokio::test]
async fn a_slow_disk_during_a_pairing_holds_up_nobody() {
    let (_dir, engine, _) = alpha(&MemNet::default()).await;
    let core = engine.core.clone();
    // As if another save were waiting for the disk.
    let (held, ready) = std::sync::mpsc::channel();
    let slow = std::thread::spawn({
        let core = core.clone();
        move || {
            let _saving = lock(&core.saver.writing);
            held.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(500));
        }
    });
    ready.recv().unwrap();
    let beats = Arc::new(AtomicU64::new(0));
    let heart = tokio::spawn({
        let beats = beats.clone();
        async move {
            loop {
                sleep(Duration::from_millis(5)).await;
                beats.fetch_add(1, Relaxed);
            }
        }
    });
    let gamma = Identity::generate().id;
    let info = wire::PairInfo {
        name: "gamma".into(),
        your_epoch: 1,
        ..Default::default()
    };
    assert!(EngineSide(core.clone()).commit(gamma, &info).await);
    assert!(slow.is_finished(), "it did not wait for the disk");
    assert!(beats.load(Relaxed) > 20, "{} beats", beats.load(Relaxed));
    heart.abort();
    assert!(core.members.read().get(&gamma).is_some());
}

#[test]
fn a_preview_is_one_line_with_nothing_hidden_in_it() {
    let me = DeviceId([1; 32]);
    let of = |text: &str| {
        let data = ClipData::text(text);
        let meta = ClipMeta {
            id: clip::new_id(),
            origin: me,
            stamp: Stamp::default(),
            hash: clip::content_hash(&data),
            parts: vec![(Format::Text, text.len() as u64)],
        };
        let last = describe(
            &OutClip {
                meta,
                data: data.clone(),
            },
            me,
            0,
        );
        // Only what is shown is cleaned.
        assert_eq!((last.size, data.as_text()), (text.len() as u64, Some(text)));
        (last.kind, last.preview.unwrap())
    };
    for (text, shown) in [
        ("plain text", "plain text"),
        ("  two\r\n\n\tlines  ", "two lines"),
        ("a\u{0}b\u{1b}[31mc\u{7f}\u{9b}d", "ab[31mcd"),
        ("evil\u{202e}gpj.exe\u{2066}\u{200f}", "evilgpj.exe"),
        ("one\u{2028}two\u{85}three\u{a0}four", "one two three four"),
        ("zero\u{200b}width\u{feff}", "zerowidth"),
        ("\u{202e}\n", ""),
        // Emoji and scripts that need the joiners keep them.
        (
            "👩\u{200d}💻 می\u{200c}خواهم ❤\u{fe0f}",
            "👩\u{200d}💻 می\u{200c}خواهم ❤\u{fe0f}",
        ),
    ] {
        assert_eq!(of(text).1, shown, "{text:?}");
    }
    let lines = "ab\n".repeat(1000);
    assert_eq!(of(&lines).1.chars().count(), PREVIEW_CHARS);
    assert_eq!(of(&"👍".repeat(1000)).1.chars().count(), PREVIEW_CHARS);
    // Many blank lines first, and still something to see.
    assert_eq!(of(&format!("{}text", "\n".repeat(700))).1, "text");
    // What it is depends on the clip and not on how it looks.
    assert_eq!(of("https://example.org/a\n").0, ClipKind::Link);
    assert_eq!(of("https://example.org/\u{202e}a b").0, ClipKind::Text);
}

/// Or we would tell the others that we can't be reached.
#[tokio::test(start_paused = true)]
async fn our_addresses_stay_when_the_system_cannot_list_them() {
    let net = MemNet::default();
    let host = net.host(&["10.0.0.1"]);
    host.set_lost(true);
    let (_dir, engine, _) = alpha_with(&net, |c| c.net = host.clone()).await;
    let addrs = || {
        lock(&engine.core.addrs)
            .iter()
            .map(PathAddr::to_string)
            .collect::<Vec<_>>()
    };
    // It goes on asking.
    sleep(3 * ADDRS_RETRY).await;
    assert!(addrs().is_empty());
    host.set_lost(false);
    sleep(ADDRS_RETRY).await;
    assert_eq!(addrs(), ["10.0.0.1:1"]);

    host.set_lost(true);
    engine.core.network_changed();
    assert_eq!(addrs(), ["10.0.0.1:1"]);
    // The port is one we know, whatever the system says.
    engine.core.now_listening(Some(2));
    assert_eq!(addrs(), ["10.0.0.1:2"]);
}

/// Nothing is paired here, so nothing else has the view made again.
#[tokio::test(start_paused = true)]
async fn the_link_on_the_screen_has_the_addresses_of_now() {
    for told in [true, false] {
        let net = MemNet::default();
        let host = net.host(&["10.0.0.1"]);
        host.set_lost(true);
        let (_dir, engine, _) = alpha_with(&net, |c| {
            c.net = host.clone();
            std::fs::remove_file(c.dir.join("devices.json")).unwrap();
        })
        .await;
        engine.send(Command::StartPairing);
        sleep(Duration::from_millis(100)).await;
        let shown = || {
            let link = engine
                .view()
                .borrow()
                .pairing
                .as_ref()
                .unwrap()
                .link
                .clone();
            link.parse::<PairLink>().unwrap().addrs
        };
        assert!(shown().is_empty());
        host.set_lost(false);
        if told {
            engine.core.network_changed();
        } else {
            sleep(ADDRS_RETRY).await;
        }
        sleep(Duration::from_millis(100)).await;
        assert_eq!(
            shown(),
            ["10.0.0.1:1".parse().unwrap()],
            "told of a change: {told}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn discovery_fills_no_memory() {
    let (_dir, engine, _) = alpha(&MemNet::default()).await;
    let addrs = |n: usize| -> Vec<PathAddr> {
        (0..n)
            .map(|i| format!("10.1.{}.{}:1", i / 200, 1 + i % 200))
            .map(|s| s.parse().unwrap())
            .collect()
    };
    let found = || {
        lock(&engine.core.found)
            .iter()
            .map(|(d, f)| (d.clone(), f.addrs.len()))
            .collect::<HashMap<_, _>>()
    };
    engine.discovered("id-of-beta", addrs(3));
    for i in 0..1000 {
        engine.discovered(&format!("stranger {i}"), addrs(i));
        sleep(Duration::from_millis(1)).await;
    }
    engine.discovered(&"x".repeat(65), addrs(1));
    engine.discovered("", addrs(1));
    engine.discovered("nobody", vec!["127.0.0.1:1".parse().unwrap()]);
    let now = found();
    // The paired one is not among the strangers that make room.
    assert_eq!((now.len(), now["id-of-beta"]), (MAX_FOUND + 1, 3));
    assert!(now.contains_key("stranger 999") && !now.contains_key("stranger 1"));
    assert!(now.values().all(|n| (1..=MAX_FOUND_ADDRS).contains(n)));
    // Gone when it says so, and gone if it says nothing for long.
    engine.discovered("stranger 999", Vec::new());
    assert!(!found().contains_key("stranger 999"));
    sleep(Duration::from_millis(FOUND_FOR_MS)).await;
    engine.discovered("the only one", addrs(1));
    assert_eq!(found().len(), 1);
}
