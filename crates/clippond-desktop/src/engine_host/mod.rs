//! Runs the engine inside the app, on threads of its own, and carries its news
//! to the main thread.

mod setup;
mod signals;

use crate::{
    options::{ClipboardChoice, Options},
    popup::Backend,
    quitting::{self, GOODBYE},
    system::{self, System},
    words::Direction,
};
use clippond_clipboard::{ByHand, SystemClipboard, fake::FakeClipboard};
use clippond_core::{
    api::{Command, Event, Stage, View},
    control::{self, App, PairingWindow, ProfileLock},
    engine::Engine,
    identity::DeviceId,
};
use setup::Setup;
use signals::QuitSignals;
use std::{any::Any, path::PathBuf, pin::pin, rc::Rc, sync::Arc, time::Duration};
use tokio::{
    runtime::{Handle, Runtime},
    sync::{Notify, broadcast, mpsc, oneshot, watch},
    time::{sleep, timeout},
};

/// How long the computer is kept awake for our goodbye.
const SLEEP_LIMIT: Duration = Duration::from_secs(1);
/// How long the main thread may take to go once the engine has stopped.
const MAIN_THREAD_LIMIT: Duration = Duration::from_millis(100);

/// What the threads of the engine want from the app.
pub enum EngineEvent {
    /// Someone started the app again.
    Show,
    /// Someone opened a pairing link, and the system started the app again for it.
    OpenLink(String),
    /// A clip has arrived there or here for certain. The view may never show it, as
    /// it gives only how things stand.
    Delivered(DeviceId, Direction),
    /// This one's clip is complete, and is being put on the clipboard here.
    Received(DeviceId),
    /// The other devices have been told. Nothing is left to do.
    Stopped,
}

#[derive(Clone)]
pub struct RunningEngine {
    engine: Engine,
    pairing: PairingWindow,
    /// For copying and pasting in the popup.
    pub by_hand: Arc<dyn ByHand>,
    fake: Option<FakeClipboard>,
    system: (ClipboardChoice, Option<Arc<SystemClipboard>>),
    runtime: Handle,
}

impl RunningEngine {
    /// For the main thread.
    pub fn system(&self) -> Rc<dyn System> {
        let (choice, real) = &self.system;
        system::of(choice, real.clone(), self.fake.clone())
    }
    /// Blocks until the other devices know, for a second at most.
    pub fn go_to_sleep(&self) {
        let (engine, runtime) = (self.engine.clone(), self.runtime.clone());
        within(SLEEP_LIMIT, move || runtime.block_on(engine.go_to_sleep()));
    }
    pub fn view(&self) -> watch::Receiver<Arc<View>> {
        self.engine.view()
    }
    pub fn is_busy(&self) -> bool {
        self.engine.is_busy()
    }
}

impl Backend for RunningEngine {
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

/// Asks the engine to stop, and tells when it has.
pub struct EngineStopper {
    stop: Arc<Notify>,
    stopped: std::sync::mpsc::Receiver<()>,
}

impl EngineStopper {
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
    app: mpsc::UnboundedSender<EngineEvent>,
) -> (
    oneshot::Receiver<Result<RunningEngine, String>>,
    EngineStopper,
) {
    let (tell_started, started) = oneshot::channel();
    let (tell_stopped, stopped) = std::sync::mpsc::channel();
    let stop = Arc::new(Notify::new());
    let stopper = EngineStopper {
        stop: stop.clone(),
        stopped,
    };
    let setup = profile.and_then(|(dir, lock)| Setup::new(dir, lock, o));
    let can_show = o.window && o.measure.is_none();
    runtime.spawn(async move {
        // Nobody else gets the profile before the process has ended.
        let _lock = run(setup, can_show, &stop, tell_started, &app).await;
        let _ = tell_stopped.send(());
        let _ = app.send(EngineEvent::Stopped);
        // The main thread ends the process. If it is stuck, this does.
        sleep(MAIN_THREAD_LIMIT).await;
        quitting::step("waiting for the main thread");
        quitting::finish()
    });
    (started, stopper)
}

/// The engine's whole life. Returns once it has stopped, or was asked to stop before
/// it had started. Gives back the lock of a profile that was in use.
async fn run(
    setup: Result<Setup, String>,
    can_show: bool,
    stop: &Notify,
    tell_started: oneshot::Sender<Result<RunningEngine, String>>,
    app: &mpsc::UnboundedSender<EngineEvent>,
) -> Option<ProfileLock> {
    // Before anything else, so that a signal during the start is not lost.
    let mut signals = QuitSignals::listen();
    let mut asked_to_quit = pin!(async {
        tokio::select! {
            // Whoever notifies has begun already.
            () = stop.notified() => {}
            () = signals.next() => quitting::begin("a signal"),
        }
    });

    let started = tokio::select! {
        started = async { setup?.start().await } => started,
        () = &mut asked_to_quit => return None,
    };
    let (lock, running) = match started {
        Ok(started) => started,
        Err(why) => {
            let _ = tell_started.send(Err(why));
            asked_to_quit.await;
            return None;
        }
    };

    let show = can_show.then(|| {
        let app = app.clone();
        let show = move |link: Option<String>| {
            let event = link.map_or(EngineEvent::Show, EngineEvent::OpenLink);
            drop(app.send(event));
        };
        Box::new(show) as Box<dyn Fn(Option<String>) + Send + Sync>
    });
    let served = App {
        engine: running.engine.clone(),
        pairing: running.pairing.clone(),
        show,
        fake: running.fake.clone(),
    };
    // Syncing works without it. Only the command line would miss it.
    let server = control::serve(&lock, served);
    let engine = running.engine.clone();
    tokio::spawn(tell_arrivals(engine.events(), app.clone()));
    let _ = tell_started.send(Ok(running));

    tokio::select! {
        () = engine.stopping() => quitting::begin("the control socket"),
        () = asked_to_quit => engine.send(Command::Shutdown),
    }
    let _ = timeout(GOODBYE, engine.stopped()).await;
    quitting::step("saying goodbye and saving");
    // Removes the socket, which ending the process wouldn't.
    drop(server);
    Some(lock)
}

/// Having the content is not enough, there or here. The clipboard may refuse it.
fn arrival(event: &Event) -> Option<EngineEvent> {
    let Event::Trace {
        stage,
        peer: Some(peer),
        ..
    } = event
    else {
        return None;
    };
    match stage {
        Stage::Confirmed => Some(EngineEvent::Delivered(*peer, Direction::Outgoing)),
        Stage::Written => Some(EngineEvent::Delivered(*peer, Direction::Incoming)),
        Stage::Received => Some(EngineEvent::Received(*peer)),
        _ => None,
    }
}

async fn tell_arrivals(
    mut events: broadcast::Receiver<Event>,
    app: mpsc::UnboundedSender<EngineEvent>,
) {
    loop {
        match events.recv().await {
            Ok(event) => {
                if let Some(arrival) = arrival(&event) {
                    let _ = app.send(arrival);
                }
            }
            // Missing some of them does no harm. There will be more.
            Err(broadcast::error::RecvError::Lagged(_)) => {}
            Err(broadcast::error::RecvError::Closed) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn only_what_is_on_a_clipboard_has_arrived() {
        let peer = DeviceId([2; 32]);
        let arrival_of = |stage, peer| {
            arrival(&Event::Trace {
                clip: clippond_clipboard::ClipId([0; 16]),
                stage,
                peer,
                at_ns: 0,
            })
        };
        for stage in [Stage::Noticed, Stage::Read, Stage::Sent] {
            assert!(arrival_of(stage, Some(peer)).is_none(), "{stage:?}");
        }
        let received = arrival_of(Stage::Received, Some(peer));
        assert!(matches!(received, Some(EngineEvent::Received(p)) if p == peer));
        let written = arrival_of(Stage::Written, Some(peer));
        assert!(
            matches!(written, Some(EngineEvent::Delivered(p, Direction::Incoming)) if p == peer)
        );
        let confirmed = arrival_of(Stage::Confirmed, Some(peer));
        assert!(
            matches!(confirmed, Some(EngineEvent::Delivered(p, Direction::Outgoing)) if p == peer)
        );
        assert!(arrival_of(Stage::Written, None).is_none());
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
