//! The same engines over real TCP. Loopback only, on the real clock, with the
//! clipboard on its own thread, as in the app.

use crate::*;
use clipsync_core::{clock::SystemClock, net::TcpNet};
use std::net::SocketAddr;
use tokio::runtime::Runtime;

/// An engine on a runtime of its own, so that it can be killed.
pub struct Proc {
    pub engine: Engine,
    pub clip: FakeClipboard,
    runtime: Option<Runtime>,
}

impl Proc {
    pub fn start(dir: &Path, port: u16) -> Self {
        Self::start_with(dir, port, |_| {})
    }

    pub fn start_with(dir: &Path, port: u16, f: impl FnOnce(&mut Config)) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let clip = FakeClipboard::new();
        let mut c = config(
            dir,
            Arc::new(clip.clone()),
            Arc::new(TcpNet::default()),
            TestClock::new(0),
        );
        c.clock = Arc::new(SystemClock { skew_ms: 0 });
        c.listen = SocketAddr::from(([127, 0, 0, 1], port));
        c.inline_clipboard = None;
        f(&mut c);
        // Starting blocks on a different thread, as this one runs a runtime.
        let handle = runtime.handle().clone();
        let engine = std::thread::spawn(move || handle.block_on(Engine::start(c)).unwrap())
            .join()
            .unwrap();
        Self {
            engine,
            clip,
            runtime: Some(runtime),
        }
    }

    /// Everything stops at once and the sockets close, as with `kill -9`.
    pub fn kill(mut self) {
        self.runtime.take().unwrap().shutdown_background();
    }

    pub async fn until(&self, limit: Duration, f: impl Fn(&View) -> bool) -> Duration {
        let start = Instant::now();
        let mut v = self.engine.view();
        let ok = timeout(limit, v.wait_for(|v| f(v))).await.is_ok();
        assert!(
            ok,
            "not within {limit:?}: {:#?}",
            self.engine.view().borrow()
        );
        start.elapsed()
    }
    pub async fn until_connected(&self, limit: Duration) -> Duration {
        self.until(limit, |v| {
            v.devices.iter().any(|d| d.state == DeviceState::Connected)
        })
        .await
    }
    pub async fn until_clip(&self, want: &ClipData, limit: Duration) {
        let start = Instant::now();
        while self.clip.contents() != *want {
            assert!(
                start.elapsed() < limit,
                "{:#?}",
                self.engine.view().borrow()
            );
            sleep(ms(1)).await;
        }
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        if let Some(r) = self.runtime.take() {
            r.shutdown_background();
        }
    }
}

/// Two profiles that trust each other. Beta's address is unknown to alpha.
pub fn profiles(port: u16) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("alpha"), dir.path().join("beta"));
    let at = PathAddr::lan(([127, 0, 0, 1], port).into());
    introduce(&[(&a, "alpha", vec![at]), (&b, "beta", Vec::new())]).unwrap();
    dir
}

/// A port that was free a moment ago.
pub fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

#[tokio::test(flavor = "multi_thread")]
async fn text_and_images_over_real_sockets() {
    let port = free_port();
    let dir = profiles(port);
    let a = Proc::start(&dir.path().join("alpha"), port);
    let b = Proc::start(&dir.path().join("beta"), 0);
    a.until_connected(secs(5)).await;
    b.until_connected(secs(5)).await;
    for i in 0..20 {
        let (from, to) = if i % 2 == 0 { (&a, &b) } else { (&b, &a) };
        let data = match i % 5 {
            4 => ClipData::png(png(3 << 20, i)),
            _ => ClipData::text(format!("text {i}")),
        };
        from.clip.user_copy(data.clone());
        to.until_clip(&data, secs(5)).await;
    }
    assert_eq!((a.clip.writes().len(), b.clip.writes().len()), (10, 10));
}

#[tokio::test(flavor = "multi_thread")]
async fn killed_and_back_on_a_new_port() {
    let port = free_port();
    let dir = profiles(port);
    let a = Proc::start(&dir.path().join("alpha"), port);
    let b = Proc::start(&dir.path().join("beta"), 0);
    a.until_connected(secs(5)).await;
    let old = b.engine.view().borrow().port.unwrap();
    b.kill();
    a.until(secs(2), |v| v.devices[0].state != DeviceState::Connected)
        .await;
    let new = loop {
        let p = free_port();
        if p != old {
            break p;
        }
    };
    let b = Proc::start(&dir.path().join("beta"), new);
    let took = a.until_connected(secs(1)).await;
    println!("back after {took:?}");
    assert_eq!(b.engine.view().borrow().port, Some(new));
    a.clip.user_copy(ClipData::text("again"));
    b.until_clip(&ClipData::text("again"), secs(1)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_device_is_told_over_real_sockets() {
    let port = free_port();
    let dir = profiles(port);
    let a = Proc::start(&dir.path().join("alpha"), port);
    let b = Proc::start(&dir.path().join("beta"), 0);
    a.until_connected(secs(5)).await;
    b.until_connected(secs(5)).await;
    let id = b.engine.view().borrow().me;
    // Killed, so it can't hear that it is being removed.
    b.kill();
    a.engine.send(Command::RemoveDevice {
        device: id,
        and_introduced: false,
    });
    a.until(secs(2), |v| v.devices.is_empty()).await;
    let b = Proc::start(&dir.path().join("beta"), 0);
    b.until(secs(5), |v| {
        let why = v.devices[0].reason.clone().unwrap_or_default();
        why.contains("no longer trusts this device")
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_clean_exit_over_real_sockets() {
    let port = free_port();
    let dir = profiles(port);
    let a = Proc::start(&dir.path().join("alpha"), port);
    let b = Proc::start(&dir.path().join("beta"), 0);
    a.until_connected(secs(5)).await;
    b.until_connected(secs(5)).await;
    b.engine.send(Command::Shutdown);
    timeout(secs(1), b.engine.stopped()).await.unwrap();
    a.until(ms(500), |v| {
        v.devices[0].reason.as_deref() == Some("Clip Sync was closed on beta.")
    })
    .await;
}

/// Started by the next test, in a process of its own that can be stopped. Every
/// text that appears on its clipboard goes into a file.
#[cfg(unix)]
#[test]
#[ignore = "one half of another test"]
fn a_process_to_stop() {
    let Some(dir) = std::env::var_os("CLIPSYNC_TO_STOP") else {
        return;
    };
    let p = Proc::start(Path::new(&dir), 0);
    let parent = std::os::unix::process::parent_id();
    let mut seen = Vec::new();
    while std::os::unix::process::parent_id() == parent {
        let text = p.clip.contents().as_text().unwrap_or_default().to_string();
        if seen.last() != Some(&text) {
            seen.push(text);
            std::fs::write(Path::new(&dir).join("seen"), seen.join("\n")).unwrap();
        }
        std::thread::sleep(ms(1));
    }
}

/// `kill -STOP`, a copy elsewhere, a while, `kill -CONT`. Many threads wake at
/// once then, and what they find in the sockets looks as if it had just come.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn what_arrived_while_the_process_was_stopped_is_not_applied() {
    struct Child(std::process::Child, std::path::PathBuf);
    impl Child {
        fn kill(&self, signal: libc::c_int) {
            // SAFETY: it is our own child, which has not been waited for.
            assert_eq!(unsafe { libc::kill(self.0.id() as i32, signal) }, 0);
        }
        fn has_seen(&self, text: &str) -> bool {
            let seen = std::fs::read_to_string(self.1.join("seen")).unwrap_or_default();
            seen.lines().any(|l| l == text)
        }
        async fn until_seen(&self, text: &str) {
            let start = Instant::now();
            while !self.has_seen(text) {
                assert!(start.elapsed() < secs(15), "{text:?} did not arrive");
                sleep(ms(5)).await;
            }
        }
    }
    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let one = || async {
        let port = free_port();
        let dir = profiles(port);
        let (ours, theirs) = (dir.path().join("alpha"), dir.path().join("beta"));
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["tcp::a_process_to_stop", "--exact", "--ignored"])
            .env("CLIPSYNC_TO_STOP", &theirs)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let child = Child(child, theirs);
        let a = Proc::start(&ours, port);
        a.until_connected(secs(15)).await;
        a.clip.user_copy(ClipData::text("before"));
        child.until_seen("before").await;
        child.kill(libc::SIGSTOP);
        a.clip.user_copy(ClipData::text("meanwhile"));
        sleep(ms(200)).await;
        // Gone, or it would offer the clip again with its true age.
        drop(a);
        sleep(ms(5500)).await;
        child.kill(libc::SIGCONT);
        sleep(ms(500)).await;
        assert!(!child.has_seen("meanwhile"));
        let a = Proc::start(&ours, port);
        a.clip.user_copy(ClipData::text("after"));
        child.until_seen("after").await;
    };
    tokio::join!(one(), one(), one(), one(), one(), one());
}
