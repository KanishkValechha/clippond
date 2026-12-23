//! Whole engines talking to each other in one process. Everything is judged
//! from outside: what the view says, which events come out, and what ends up
//! on the fake clipboards.

mod bad_clipboards;
mod bench;
mod content;
mod discovery;
mod false_claims;
mod faults;
mod fuzz;
mod guards;
mod hostile;
mod images;
mod late;
mod limits;
mod ordering;
mod pairs;
mod raw;
mod restarts;
mod rules;
mod sim;
mod tcp;

use bytes::Bytes;
use clipsync_clipboard::{ClipData, Clipboard, fake::FakeClipboard};
use clipsync_core::{
    api::{Command, Delivery, Device, DeviceState, Event, NoticeKind, Stage, View},
    clock::Clock,
    engine::{Config, Engine, Mdns, Timings},
    identity::DeviceId,
    net::{Net, PathAddr},
    testing::{MemHost, MemNet, TestClock, introduce},
};
use std::{path::Path, sync::Arc, time::Duration};
use tokio::{
    sync::broadcast,
    time::{Instant, sleep, timeout},
};

const PORT: u16 = 48653;
const ALPHA: [&str; 2] = ["10.0.0.1", "100.64.0.1"];
const BETA: [&str; 2] = ["10.0.0.2", "100.64.0.2"];
const GAMMA: &str = "10.0.0.3";

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}
fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// One running device.
struct Dev {
    engine: Engine,
    clip: FakeClipboard,
    host: Arc<MemHost>,
    clock: Arc<TestClock>,
    id: DeviceId,
}

/// Some devices that already trust each other, and the network between them.
struct Lab {
    net: MemNet,
    names: Vec<String>,
    ids: Vec<DeviceId>,
    /// Each device's addresses, the LAN one first.
    ips: Vec<Vec<String>>,
    dir: tempfile::TempDir,
}

fn config(
    dir: &Path,
    clipboard: Arc<dyn Clipboard>,
    net: Arc<dyn Net>,
    clock: Arc<TestClock>,
) -> Config {
    Config {
        dir: dir.to_path_buf(),
        name: Some(dir.file_name().unwrap().to_string_lossy().into_owned()),
        platform: "test".into(),
        listen: ([0, 0, 0, 0], PORT).into(),
        advertise: None,
        extra_peers: Vec::new(),
        mdns: Mdns::Off,
        timings: Timings::default(),
        clipboard,
        net,
        clock,
        inline_clipboard: Some(Duration::ZERO),
    }
}

impl Lab {
    fn new(names: &[&str], vpn: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let ips: Vec<Vec<String>> = (1..=names.len())
            .map(|i| {
                let mut a = vec![format!("10.0.0.{i}")];
                if vpn {
                    a.push(format!("100.64.0.{i}"));
                }
                a
            })
            .collect();
        let dirs: Vec<_> = names.iter().map(|n| dir.path().join(n)).collect();
        let net = MemNet::default();
        let profiles: Vec<_> = names
            .iter()
            .enumerate()
            .map(|(i, n)| (dirs[i].as_path(), *n, addrs(&ips[i], PORT)))
            .collect();
        let ids = introduce(&profiles).unwrap();
        Self {
            net,
            names: names.iter().map(|n| n.to_string()).collect(),
            ids,
            ips,
            dir,
        }
    }

    fn host(&self, i: usize) -> Arc<MemHost> {
        self.net
            .host(&self.ips[i].iter().map(String::as_str).collect::<Vec<_>>())
    }

    fn path(&self, i: usize) -> std::path::PathBuf {
        self.dir.path().join(&self.names[i])
    }

    fn config(&self, i: usize, skew_ms: i64) -> (Config, Dev0) {
        let (clip, host, clock) = (FakeClipboard::new(), self.host(i), TestClock::new(skew_ms));
        let c = config(
            &self.path(i),
            Arc::new(clip.clone()),
            host.clone(),
            clock.clone(),
        );
        (
            c,
            Dev0 {
                clip,
                host,
                clock,
                id: self.ids[i],
            },
        )
    }

    async fn start(&self, i: usize) -> Dev {
        self.start_with(i, 0, |_| {}).await
    }

    async fn start_with(&self, i: usize, skew_ms: i64, f: impl FnOnce(&mut Config)) -> Dev {
        let (mut c, d) = self.config(i, skew_ms);
        f(&mut c);
        d.with(Engine::start(c).await.unwrap())
    }

    /// Everybody, all connected to each other.
    async fn all(&self) -> Vec<Dev> {
        let mut out = Vec::new();
        for i in 0..self.names.len() {
            out.push(self.start(i).await);
        }
        meet(&out.iter().collect::<Vec<_>>()).await;
        out
    }
}

/// A device before its engine runs.
struct Dev0 {
    clip: FakeClipboard,
    host: Arc<MemHost>,
    clock: Arc<TestClock>,
    id: DeviceId,
}

impl Dev0 {
    fn with(self, engine: Engine) -> Dev {
        let Self {
            clip,
            host,
            clock,
            id,
        } = self;
        Dev {
            engine,
            clip,
            host,
            clock,
            id,
        }
    }
}

fn addrs(ips: &[String], port: u16) -> Vec<PathAddr> {
    ips.iter()
        .map(|ip| {
            let a = (ip.parse::<std::net::IpAddr>().unwrap(), port).into();
            if ip.starts_with("100.") {
                PathAddr::vpn(a)
            } else {
                PathAddr::lan(a)
            }
        })
        .collect()
}

/// Two devices on a LAN, connected, and quiet.
async fn pair_up() -> (Lab, Dev, Dev) {
    let lab = Lab::new(&["alpha", "beta"], false);
    let mut d = lab.all().await;
    let b = d.pop().unwrap();
    let a = d.pop().unwrap();
    (lab, a, b)
}

/// Waits until all of them are connected to each other, and then until extra
/// connections have been sorted out.
async fn meet(devs: &[&Dev]) {
    for a in devs {
        for b in devs.iter().filter(|b| b.id != a.id) {
            a.until_state(b, DeviceState::Connected, secs(10)).await;
        }
    }
    sleep(ms(200)).await;
}

impl Dev {
    fn send(&self, c: Command) {
        self.engine.send(c);
    }
    fn view(&self) -> Arc<View> {
        self.engine.view().borrow().clone()
    }

    /// Waits for the view to satisfy `f` and returns how long that took.
    async fn until(&self, what: &str, limit: Duration, f: impl Fn(&View) -> bool) -> Duration {
        let start = Instant::now();
        let mut v = self.engine.view();
        let ok = timeout(limit, v.wait_for(|v| f(v))).await.is_ok();
        assert!(
            ok,
            "{what} did not happen within {limit:?}: {:#?}",
            self.view()
        );
        start.elapsed()
    }

    fn sees(&self, other: &Dev) -> Device {
        find(&self.view(), other.id)
            .expect("a known device")
            .clone()
    }
    async fn until_state(&self, other: &Dev, s: DeviceState, limit: Duration) -> Duration {
        self.until_state_of(other.id, s, limit).await
    }
    async fn until_state_of(&self, id: DeviceId, s: DeviceState, limit: Duration) -> Duration {
        self.until(&format!("{s:?}"), limit, |v| {
            find(v, id).is_some_and(|d| d.state == s)
        })
        .await
    }
    async fn until_lost(&self, other: &Dev, limit: Duration) -> Duration {
        self.until("losing contact", limit, |v| {
            find(v, other.id).is_some_and(|d| d.state != DeviceState::Connected)
        })
        .await
    }

    fn copy(&self, text: &str) {
        self.clip.user_copy(ClipData::text(text));
    }
    fn text(&self) -> String {
        self.clip
            .contents()
            .as_text()
            .unwrap_or_default()
            .to_string()
    }
    /// Clips that arrived here and went on the clipboard.
    fn arrivals(&self) -> usize {
        self.clip.writes().len()
    }

    /// Waits for text on the clipboard, looking every millisecond.
    async fn until_text(&self, want: &str, limit: Duration) -> Duration {
        self.until_clip(&format!("{want:?}"), limit, |c| c.as_text() == Some(want))
            .await
    }
    async fn until_clip(
        &self,
        what: &str,
        limit: Duration,
        f: impl Fn(&ClipData) -> bool,
    ) -> Duration {
        let start = Instant::now();
        while !f(&self.clip.contents()) {
            assert!(
                start.elapsed() < limit,
                "{what} did not arrive within {limit:?}: {:#?}",
                self.view()
            );
            sleep(ms(1)).await;
        }
        start.elapsed()
    }

    fn delivery(&self, to: &Dev) -> Option<Delivery> {
        let v = self.view();
        let last = v.last.as_ref()?;
        last.deliveries
            .iter()
            .find(|(d, _)| *d == to.id)
            .map(|(_, s)| *s)
    }
    async fn until_delivery(&self, to: &Dev, want: Delivery, limit: Duration) -> Duration {
        self.until(&format!("{want:?}"), limit, |v| {
            v.last
                .as_ref()
                .is_some_and(|l| l.deliveries.contains(&(to.id, want)))
        })
        .await
    }
    fn has_notice(&self, f: impl Fn(&NoticeKind) -> bool) -> bool {
        self.view().notices.iter().any(|n| f(&n.kind))
    }
}

fn find(v: &View, id: DeviceId) -> Option<&Device> {
    v.devices.iter().find(|d| d.id == id)
}

/// The next event that is a clip reaching `stage`.
async fn until_stage(events: &mut broadcast::Receiver<Event>, stage: Stage) {
    loop {
        match events.recv().await.unwrap() {
            Event::Trace { stage: s, .. } if s == stage => return,
            _ => {}
        }
    }
}

/// Bytes that look random and are the same every time.
fn noise(seed: u64) -> impl FnMut() -> u64 {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    }
}

/// Passes for a PNG of this many bytes.
fn png(len: usize, seed: u64) -> Bytes {
    let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x04\0\0\0\x03\0".to_vec();
    let mut next = noise(seed);
    while b.len() < len {
        b.extend(next().to_le_bytes());
    }
    b.truncate(len);
    b.into()
}

/// Different on every run, and printed when a test fails.
fn seed() -> u64 {
    let s = std::env::var("CLIPSYNC_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| {
            let t = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap();
            t.as_nanos() as u64
        });
    println!("CLIPSYNC_SEED={s}");
    s
}
