//! Runs the engine inside the app, on threads of its own, and carries its news
//! to the main thread.

use crate::{
    options::{Options, Which},
    popup::Backend,
    quitting::{self, GOODBYE},
    system::{self, System},
    words::Way,
};
use clipsync_clipboard::{
    ByHand, Clipboard,
    fake::FakeClipboard,
    macos::{self, MacClipboard, Pasteboard},
};
use clipsync_core::{
    api::{Command, Event, Stage, View},
    clock::SystemClock,
    control::{self, App, PairingWindow, ProfileLock},
    engine::{Config, Engine, Timings},
    identity::DeviceId,
    net::TcpNet,
};
use std::{
    any::Any,
    io,
    path::{Path, PathBuf},
    pin::pin,
    rc::Rc,
    sync::Arc,
    time::Duration,
};
use tokio::{
    runtime::{Handle, Runtime},
    signal::unix::{SignalKind, signal},
    sync::{Notify, broadcast, mpsc, oneshot, watch},
    time::{sleep, timeout},
};

/// How long the Mac is kept awake for our goodbye.
const SLEEP_LIMIT: Duration = Duration::from_secs(1);
/// How long the main thread may take to go once the engine has stopped.
const GOING: Duration = Duration::from_millis(100);

/// What the threads of the engine want from the app.
pub enum News {
    /// Someone started the app again.
    Show,
    /// A clip has arrived there or here for certain. The view may never show it, as
    /// it gives only how things stand.
    Arrived(DeviceId, Way),
    /// This one's clip is complete, and is being put on the clipboard here.
    Landing(DeviceId),
    /// The other devices have been told. Nothing is left to do.
    Stopped,
}

#[derive(Clone)]
pub struct Running {
    engine: Engine,
    pairing: PairingWindow,
    /// For copying and pasting in the popup.
    pub by_hand: Arc<dyn ByHand>,
    fake: Option<FakeClipboard>,
    system: (Which, Option<Arc<MacClipboard>>),
    runtime: Handle,
}

impl Running {
    /// For the main thread.
    pub fn system(&self) -> Rc<dyn System> {
        let (which, mac) = &self.system;
        system::of(which, mac.clone(), self.fake.clone())
    }
    /// Blocks until the other devices know, for a second at most.
    pub fn go_to_sleep(&self) {
        let (engine, runtime) = (self.engine.clone(), self.runtime.clone());
        within(SLEEP_LIMIT, move || runtime.block_on(engine.go_to_sleep()));
    }
    pub fn view(&self) -> watch::Receiver<Arc<View>> {
        self.engine.view()
    }
}

impl Backend for Running {
    fn send(&self, command: Command) {
        self.engine.send(command);
    }
    fn hold_pairing(&self) -> Box<dyn Any> {
        Box::new(self.pairing.hold())
    }
}

/// Waits for this to be done, and only for so long. The limit is the caller's own
/// clock, as everything else may be stuck.
fn within(limit: Duration, work: impl FnOnce() + Send + 'static) {
    let (done, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        work();
        let _ = done.send(());
    });
    let _ = wait.recv_timeout(limit);
}

/// One clipboard, for everyone who uses it.
struct Clipboards {
    engine: Arc<dyn Clipboard>,
    by_hand: Arc<dyn ByHand>,
    fake: Option<FakeClipboard>,
    mac: Option<Arc<MacClipboard>>,
}

fn clipboard(o: &Options) -> io::Result<Clipboards> {
    let pasteboard = match &o.clipboard {
        Which::Fake => {
            let fake = FakeClipboard::new();
            return Ok(Clipboards {
                engine: Arc::new(fake.clone()),
                by_hand: Arc::new(fake.clone()),
                fake: Some(fake),
                mac: None,
            });
        }
        Which::Private(name) => Pasteboard::Named(name.clone()),
        Which::Real => Pasteboard::General,
    };
    let options = macos::Options {
        every: o.clipboard_every,
        ..macos::Options::new(pasteboard)?
    };
    let real = Arc::new(MacClipboard::start(options)?);
    Ok(Clipboards {
        engine: real.clone(),
        by_hand: real.clone(),
        fake: None,
        mac: Some(real),
    })
}

fn config(dir: PathBuf, o: &Options) -> impl FnOnce(Arc<dyn Clipboard>) -> Config + use<> {
    let (name, listen) = (o.name.clone(), (o.bind, o.port).into());
    let advertise = Some(o.advertise.clone()).filter(|a| !a.is_empty());
    let (extra_peers, mdns, skew_ms) = (o.peers.clone(), o.mdns, o.clock_skew_ms);
    move |clipboard| Config {
        dir,
        name,
        platform: "macOS".into(),
        listen,
        advertise,
        extra_peers,
        mdns,
        timings: Timings::default(),
        clipboard,
        net: Arc::new(TcpNet::default()),
        clock: Arc::new(SystemClock { skew_ms }),
        inline_clipboard: None,
    }
}

/// Asks the engine to stop, and tells when it has.
pub struct Stopper {
    stop: Arc<Notify>,
    stopped: std::sync::mpsc::Receiver<()>,
}

impl Stopper {
    /// Blocks until the other devices know and everything is saved.
    pub fn stop(&self) {
        self.stop.notify_one();
        let _ = self.stopped.recv_timeout(GOODBYE);
    }
}

/// Starts the engine in the background. The first result says how that went.
/// Without a profile there is only the reason why, for the popup to show.
pub fn start(
    runtime: &Runtime,
    profile: Result<(PathBuf, ProfileLock), String>,
    o: &Options,
    news: mpsc::UnboundedSender<News>,
) -> (oneshot::Receiver<Result<Running, String>>, Stopper) {
    let (told, started) = oneshot::channel();
    let (gone, stopped) = std::sync::mpsc::channel();
    let stop = Arc::new(Notify::new());
    let stopper = Stopper {
        stop: stop.clone(),
        stopped,
    };
    let folder = profile.as_ref().map_or(PathBuf::new(), |p| p.0.clone());
    let starting = profile.map(|(dir, lock)| (lock, clipboard(o), config(dir, o)));
    let show = (o.window && o.measure.is_none()).then(|| {
        let news = news.clone();
        Box::new(move || drop(news.send(News::Show))) as Box<dyn Fn() + Send + Sync>
    });
    let (which, handle) = (o.clipboard.clone(), runtime.handle().clone());
    runtime.spawn(async move {
        let runtime = handle;
        // Before anything else, so that a signal during the start is not lost.
        let mut signals = [
            SignalKind::terminate(),
            SignalKind::interrupt(),
            SignalKind::hangup(),
        ]
        .map(|kind| {
            if ignored(kind) {
                None
            } else {
                signal(kind).ok()
            }
        });
        let asked_to_quit = async {
            let [a, b, c] = &mut signals;
            tokio::select! {
                // Whoever notifies has begun already.
                () = stop.notified() => {}
                () = heard(a) => quitting::begin("a signal"),
                () = heard(b) => quitting::begin("a signal"),
                () = heard(c) => quitting::begin("a signal"),
            }
        };
        let mut asked_to_quit = pin!(asked_to_quit);
        let run = async {
            let (lock, clipboard, config) = starting?;
            let clipboards =
                clipboard.map_err(|e| format!("Its clipboard helper doesn't start: {e}."))?;
            let engine = Engine::start(config(clipboards.engine))
                .await
                .map_err(|e| why_not(&e, &folder))?;
            let pairing = PairingWindow::new(engine.clone());
            let running = Running {
                engine,
                pairing,
                by_hand: clipboards.by_hand,
                fake: clipboards.fake,
                system: (which, clipboards.mac),
                runtime,
            };
            Ok((lock, running))
        };
        let started = tokio::select! {
            r = run => r,
            () = &mut asked_to_quit => return leave(&news, &gone).await,
        };
        let (lock, running) = match started {
            Ok(r) => r,
            Err(why) => {
                let _ = told.send(Err(why));
                asked_to_quit.await;
                return leave(&news, &gone).await;
            }
        };
        let app = App {
            engine: running.engine.clone(),
            pairing: running.pairing.clone(),
            show,
            fake: running.fake.clone(),
        };
        // Syncing works without it. Only the command line would miss it.
        let server = control::serve(&lock, app);
        let engine = running.engine.clone();
        tokio::spawn(tell_arrivals(engine.events(), news.clone()));
        let _ = told.send(Ok(running));
        tokio::select! {
            () = engine.stopping() => quitting::begin("the control socket"),
            () = asked_to_quit => engine.send(Command::Shutdown),
        }
        let _ = timeout(GOODBYE, engine.stopped()).await;
        quitting::step("saying goodbye and saving");
        // Removes the socket, which ending the process wouldn't.
        drop(server);
        leave(&news, &gone).await;
    });
    (started, stopper)
}

/// Only the key is reported as invalid. Every other damaged file is replaced.
fn why_not(e: &io::Error, folder: &Path) -> String {
    match e.kind() {
        io::ErrorKind::InvalidData => format!(
            "The key of this Mac is damaged. It is the file device.key in {}. Put it back from \
             a backup, or delete it and pair your devices again.",
            folder.display()
        ),
        _ => format!("Its folder can't be used: {e}."),
    }
}

/// Having the content is not enough, there or here. The clipboard may refuse it.
fn arrival(event: &Event) -> Option<News> {
    let Event::Trace {
        stage,
        peer: Some(peer),
        ..
    } = event
    else {
        return None;
    };
    match stage {
        Stage::Confirmed => Some(News::Arrived(*peer, Way::There)),
        Stage::Written => Some(News::Arrived(*peer, Way::Here)),
        Stage::Received => Some(News::Landing(*peer)),
        _ => None,
    }
}

async fn tell_arrivals(mut events: broadcast::Receiver<Event>, news: mpsc::UnboundedSender<News>) {
    loop {
        match events.recv().await {
            Ok(event) => {
                if let Some(n) = arrival(&event) {
                    let _ = news.send(n);
                }
            }
            // Missing some of them does no harm. There will be more.
            Err(broadcast::error::RecvError::Lagged(_)) => {}
            Err(broadcast::error::RecvError::Closed) => return,
        }
    }
}

/// The main thread ends the process. If it is stuck, this does.
async fn leave(news: &mpsc::UnboundedSender<News>, gone: &std::sync::mpsc::Sender<()>) {
    let _ = gone.send(());
    let _ = news.send(News::Stopped);
    sleep(GOING).await;
    quitting::step("waiting for the main thread");
    quitting::finish()
}

/// Whoever started us may have chosen so, as `nohup` does.
fn ignored(kind: SignalKind) -> bool {
    // SAFETY: with no new action given this only fills in the old one, and
    // zeroes are a valid value for it.
    unsafe {
        let mut old: libc::sigaction = std::mem::zeroed();
        libc::sigaction(kind.as_raw_value(), std::ptr::null(), &mut old) == 0
            && old.sa_sigaction == libc::SIG_IGN
    }
}

async fn heard(s: &mut Option<tokio::signal::unix::Signal>) {
    match s {
        Some(s) => {
            s.recv().await;
        }
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn only_what_is_on_a_clipboard_has_arrived() {
        let peer = DeviceId([2; 32]);
        let news = |stage, peer| {
            arrival(&Event::Trace {
                clip: clipsync_clipboard::ClipId([0; 16]),
                stage,
                peer,
                at_ns: 0,
            })
        };
        for stage in [Stage::Noticed, Stage::Read, Stage::Sent] {
            assert!(news(stage, Some(peer)).is_none(), "{stage:?}");
        }
        let received = news(Stage::Received, Some(peer));
        assert!(matches!(received, Some(News::Landing(p)) if p == peer));
        let written = news(Stage::Written, Some(peer));
        assert!(matches!(written, Some(News::Arrived(p, Way::Here)) if p == peer));
        let confirmed = news(Stage::Confirmed, Some(peer));
        assert!(matches!(confirmed, Some(News::Arrived(p, Way::There)) if p == peer));
        assert!(news(Stage::Written, None).is_none());
    }

    #[test]
    fn sleep_is_never_held_up_for_longer() {
        let start = Instant::now();
        within(SLEEP_LIMIT, || ());
        assert!(start.elapsed() < Duration::from_millis(500));
        // The threads that should say goodbye are stuck.
        let start = Instant::now();
        within(SLEEP_LIMIT, || std::thread::sleep(Duration::from_secs(20)));
        let took = start.elapsed();
        assert!(
            took >= SLEEP_LIMIT && took < Duration::from_millis(1300),
            "{took:?}"
        );
    }
}
