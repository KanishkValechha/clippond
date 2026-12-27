//! Two engines on an in-memory network. One of them is the phone.

use crate::{
    clipboard::{ClipContent, ClipboardError, Copied, PhoneClipboard, SystemClipboard},
    engine::{SendOutcome, copied, send},
    link::{Reach, link_addresses},
    view::View,
};
use clippond_clipboard::{ClipData, ClipId, Format, fake::FakeClipboard};
use clippond_core::{
    api::{Command, DeviceState, NotSent, RefusedBecause},
    engine::{Config, Engine, Mdns, Timings},
    net::PathAddr,
    testing::{MemHost, MemNet, Shaper, TestClock, introduce},
};
use std::{
    fs,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::time::{sleep, timeout};

#[derive(Default)]
struct Pasteable {
    clips: Mutex<Vec<(ClipContent, ClipId)>>,
}

impl SystemClipboard for Pasteable {
    fn write(&self, clip: ClipContent, id: ClipId) -> Result<(), ClipboardError> {
        self.clips.lock().unwrap().push((clip, id));
        Ok(())
    }
}

impl Pasteable {
    fn last(&self) -> Option<ClipContent> {
        self.clips.lock().unwrap().last().map(|c| c.0.clone())
    }
}

struct Pair {
    dir: tempfile::TempDir,
    phone: Engine,
    clipboard: Arc<PhoneClipboard>,
    pasteable: Arc<Pasteable>,
    mac: Engine,
    mac_clip: FakeClipboard,
    mac_host: Arc<MemHost>,
    way: Arc<Shaper>,
}

fn text(s: &str) -> Copied {
    Copied {
        text: Some(s.into()),
        ..Copied::default()
    }
}

fn png() -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    b.extend(40u32.to_be_bytes());
    b.extend(30u32.to_be_bytes());
    b
}

async fn until(what: &str, f: impl Fn() -> bool) {
    let waiting = async {
        while !f() {
            sleep(Duration::from_millis(5)).await;
        }
    };
    let done = timeout(Duration::from_secs(5), waiting).await;
    assert!(done.is_ok(), "{what} did not happen");
}

async fn start(
    dir: &Path,
    clipboard: Arc<dyn clippond_clipboard::Clipboard>,
    host: Arc<MemHost>,
) -> Engine {
    let config = Config {
        dir: dir.into(),
        name: Some(dir.file_name().unwrap().to_string_lossy().into_owned()),
        platform: "test".into(),
        listen: ([0, 0, 0, 0], 48653).into(),
        advertise: None,
        extra_peers: Vec::new(),
        mdns: Mdns::Off,
        timings: Timings::default(),
        clipboard,
        net: host,
        clock: TestClock::new(0),
        inline_clipboard: None,
    };
    Engine::start(config).await.unwrap()
}

impl Pair {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (phone_dir, mac_dir) = (dir.path().join("phone"), dir.path().join("mac"));
        let at = |ip: &str| vec![PathAddr::lan(format!("{ip}:48653").parse().unwrap())];
        introduce(&[
            (&phone_dir, "phone", at("10.0.0.1")),
            (&mac_dir, "mac", at("10.0.0.2")),
        ])
        .unwrap();
        let net = MemNet::default();
        let pasteable = Arc::new(Pasteable::default());
        let clipboard = Arc::new(PhoneClipboard::new(
            pasteable.clone(),
            dir.path().join("images"),
            None,
        ));
        let mac_clip = FakeClipboard::new();
        let mac_host = net.host(&["10.0.0.2"]);
        let phone = start(&phone_dir, clipboard.clone(), net.host(&["10.0.0.1"])).await;
        let mac = start(&mac_dir, Arc::new(mac_clip.clone()), mac_host.clone()).await;
        let pair = Self {
            dir,
            phone,
            clipboard,
            pasteable,
            mac,
            mac_clip,
            mac_host,
            way: net.route("10.0.0.1", "10.0.0.2"),
        };
        until("connecting", || pair.is_connected()).await;
        pair
    }
    fn is_connected(&self) -> bool {
        let up = |e: &Engine| {
            let v = e.view();
            v.borrow()
                .devices
                .iter()
                .all(|d| d.state == DeviceState::Connected)
        };
        up(&self.phone) && up(&self.mac)
    }
    async fn send(&self, c: Copied) -> SendOutcome {
        send(&self.phone, &self.clipboard, c).await
    }
    fn copied(&self, c: Copied) {
        copied(&self.phone, &self.clipboard, c);
    }
    fn image(&self, name: &str) -> (std::path::PathBuf, Copied) {
        let path = self.dir.path().join(name);
        fs::write(&path, png()).unwrap();
        let image = Some(path.to_string_lossy().into());
        let copied = Copied {
            image,
            ..Copied::default()
        };
        (path, copied)
    }
    fn mac_text(&self) -> Option<String> {
        self.mac_clip.contents().as_text().map(String::from)
    }
}

fn sent() -> SendOutcome {
    SendOutcome::Sent { to: "mac".into() }
}

#[tokio::test]
async fn text_goes_both_ways() {
    let p = Pair::new().await;
    assert_eq!(p.send(text("from the phone")).await, sent());
    assert_eq!(p.mac_text().as_deref(), Some("from the phone"));
    p.mac_clip
        .user_copy(ClipData::text("from the mac").with(Format::Html, "<b>from the mac</b>"));
    until("arriving", || {
        p.pasteable.last().and_then(|c| c.text).as_deref() == Some("from the mac")
    })
    .await;
    let html = p.pasteable.last().unwrap().html;
    assert_eq!(html.as_deref(), Some("<b>from the mac</b>"));
    // The same text again is a new copy.
    assert_eq!(p.send(text("from the phone")).await, sent());
    assert_eq!(p.send(text("from the phone")).await, sent());
}

#[tokio::test]
async fn images_travel_as_files() {
    let p = Pair::new().await;
    let (copied, image) = p.image("copied.png");
    assert_eq!(p.send(image).await, sent());
    assert_eq!(p.mac_clip.contents().get(Format::Png).unwrap()[..], png());
    assert!(!copied.exists());

    for n in 0..4u8 {
        let mut b = png();
        b.push(n);
        p.mac_clip.user_copy(ClipData::png(b.clone()));
        until("the image arriving", || {
            let last = p.pasteable.last().and_then(|c| c.image);
            last.is_some_and(|path| fs::read(path).unwrap() == b)
        })
        .await;
    }
    let kept = fs::read_dir(p.dir.path().join("images")).unwrap().count();
    assert_eq!(kept, 2);
}

#[tokio::test]
async fn what_stays_here_says_so() {
    let p = Pair::new().await;
    let secret = Copied {
        sensitive: true,
        ..text("a password")
    };
    assert_eq!(p.send(secret).await, SendOutcome::Sensitive);
    let file = Copied {
        other: true,
        ..Copied::default()
    };
    let why = NotSent::Files;
    assert_eq!(p.send(file).await, SendOutcome::NotSent { why });
    sleep(Duration::from_millis(100)).await;
    assert_eq!(p.mac_text(), None);
}

#[tokio::test]
async fn what_came_from_there_is_not_sent_back() {
    let p = Pair::new().await;
    p.mac_clip.user_copy(ClipData::text("theirs"));
    until("arriving", || p.pasteable.last().is_some()).await;
    let marker = p.pasteable.clips.lock().unwrap()[0].1;
    // However often the user taps.
    for _ in 0..2 {
        let again = Copied {
            marker: Some(marker),
            ..text("theirs")
        };
        assert_eq!(p.send(again).await, SendOutcome::AlreadyThere);
    }
}

#[tokio::test]
async fn sending_is_never_more_hopeful_than_the_truth() {
    let p = Pair::new().await;
    p.mac_host.power_off();
    until("losing the mac", || !p.is_connected()).await;
    assert_eq!(p.send(text("later")).await, SendOutcome::Waiting);

    p.phone.send(Command::SetPaused { paused: true });
    until("pausing", || p.phone.view().borrow().paused).await;
    assert_eq!(p.send(text("not now")).await, SendOutcome::Paused);
}

#[tokio::test]
async fn a_paused_mac_refuses() {
    let p = Pair::new().await;
    p.mac.send(Command::SetPaused { paused: true });
    until("pausing", || p.phone.view().borrow().devices[0].paused).await;
    let outcome = p.send(text("x")).await;
    let (by, reason) = ("mac".into(), RefusedBecause::Paused);
    assert_eq!(outcome, SendOutcome::Refused { by, reason });
}

/// The clipboard still holds a clip from the mac, but something else was sent
/// since then. So this is a new copy of it.
#[tokio::test]
async fn a_clip_of_theirs_can_be_sent_again() {
    let p = Pair::new().await;
    p.mac_clip.user_copy(ClipData::text("theirs"));
    until("arriving", || p.pasteable.last().is_some()).await;
    let marker = Some(p.pasteable.clips.lock().unwrap()[0].1);
    assert_eq!(p.send(text("shared")).await, sent());
    let again = Copied {
        marker,
        ..text("theirs")
    };
    assert_eq!(p.send(again).await, sent());
    assert_eq!(p.mac_text().as_deref(), Some("theirs"));
}

#[tokio::test]
async fn a_slow_send_is_not_called_lost() {
    let p = Pair::new().await;
    p.way.set_rate(Some(2_000_000));
    let to = "mac".into();
    let large = text(&"slow".repeat(500_000));
    assert_eq!(p.send(large).await, SendOutcome::Sending { to });
}

#[tokio::test]
async fn a_broken_picture_is_not_called_sent() {
    let p = Pair::new().await;
    let copied = p.dir.path().join("copied.png");
    fs::write(&copied, b"no picture").unwrap();
    let image = Copied {
        image: Some(copied.to_string_lossy().into()),
        ..Copied::default()
    };
    assert_eq!(p.send(image).await, SendOutcome::Failed);
}

/// Somebody may have copied something on the phone since, which it can't see.
#[tokio::test]
async fn the_same_text_from_the_mac_is_written_again() {
    let p = Pair::new().await;
    assert_eq!(p.send(text("same")).await, sent());
    // Sooner, and the mac takes it for an echo of its own write.
    sleep(Duration::from_millis(1100)).await;
    p.mac_clip.user_copy(ClipData::text("same"));
    until("writing it", || {
        p.pasteable.last().and_then(|c| c.text).as_deref() == Some("same")
    })
    .await;
}

#[tokio::test]
async fn what_the_keyboard_notices_is_sent() {
    let p = Pair::new().await;
    p.copied(text("noticed"));
    until("the text arriving", || {
        p.mac_text().as_deref() == Some("noticed")
    })
    .await;

    let (path, image) = p.image("noticed.png");
    p.copied(image);
    assert!(!path.exists());
    until("the image arriving", || {
        p.mac_clip.contents().get(Format::Png).is_some()
    })
    .await;
}

#[tokio::test]
async fn what_the_keyboard_notices_may_have_to_stay() {
    let p = Pair::new().await;
    p.mac_clip.user_copy(ClipData::text("theirs"));
    until("arriving", || p.pasteable.last().is_some()).await;
    let marker = Some(p.pasteable.clips.lock().unwrap()[0].1);
    // Even if the phone has forgotten that it wrote this one.
    assert_eq!(p.send(text("mine")).await, sent());
    p.copied(Copied {
        marker,
        ..text("theirs")
    });
    p.copied(Copied {
        sensitive: true,
        ..text("a password")
    });
    sleep(Duration::from_millis(100)).await;
    assert_eq!(p.mac_text().as_deref(), Some("mine"));

    p.phone.send(Command::SetPaused { paused: true });
    until("pausing", || p.phone.view().borrow().paused).await;
    let (path, image) = p.image("paused.png");
    p.copied(image);
    p.copied(text("not now"));
    assert!(!path.exists());
    p.phone.send(Command::SetPaused { paused: false });
    until("resuming", || !p.phone.view().borrow().paused).await;
    sleep(Duration::from_millis(100)).await;
    assert_eq!(p.mac_text().as_deref(), Some("mine"));
}

#[tokio::test]
async fn nothing_is_kept_for_nobody() {
    let p = Pair::new().await;
    for d in p.phone.view().borrow().devices.clone() {
        p.phone.send(Command::RemoveDevice {
            device: d.id,
            and_introduced: false,
        });
    }
    until("removing", || p.phone.view().borrow().devices.is_empty()).await;
    let (path, image) = p.image("alone.png");
    p.copied(image);
    assert!(!path.exists());
}

#[tokio::test]
async fn the_view_names_a_clip_by_its_marker() {
    let p = Pair::new().await;
    p.mac_clip.user_copy(ClipData::text("theirs"));
    until("arriving", || p.pasteable.last().is_some()).await;
    let marker = p.pasteable.clips.lock().unwrap()[0].1;
    until("the view", || {
        let v = View::from(&**p.phone.view().borrow());
        let mac = v.devices[0].id;
        v.last
            .is_some_and(|l| l.id == marker && l.from == Some(mac))
    })
    .await;
}

#[test]
fn a_link_hides_no_address() {
    let key = clippond_core::identity::DeviceId::from_slice(&[7; 32])
        .unwrap()
        .to_text();
    let link = |a: &str| format!("clippond://pair?v=1&k={key}&s=AAAAAAAAAAAAAAAAAAAAAA&a={a}&e=9");
    let shown = link_addresses(link("192.168.1.4:1,vpn:100.64.0.9:2,vpn:8.8.4.4:3"));
    let shown: Vec<_> = shown.iter().map(|a| (&a.address[..], a.reach)).collect();
    let expected = [
        ("8.8.4.4:3", Reach::Internet),
        ("100.64.0.9:2", Reach::Vpn),
        ("192.168.1.4:1", Reach::Local),
    ];
    assert_eq!(shown, expected);
    assert!(link_addresses(link("")).is_empty());
    assert!(link_addresses(format!("clippond://pair?#{}", link("10.0.0.1:1"))).is_empty());
    // Android's own parser stops at the #, and ours doesn't.
    let odd = link("10.0.0.1:1").replace("?v", "?x=#&v");
    assert_eq!(link_addresses(odd)[0].address, "10.0.0.1:1");
}
