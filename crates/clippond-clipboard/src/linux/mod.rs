//! The Linux backend, for Wayland desktops that let programs use the clipboard
//! in the background.
//!
//! `display` says which desktop. `thread` does all the work. `names` and
//! `content` know what apps call things and how they encode them, and `pipes`
//! carries content without waiting.

mod content;
pub(crate) mod display;
pub mod names;
mod pipes;
mod thread;

pub use display::Display;

use crate::*;
use rustix::event::{EventfdFlags, eventfd};
use std::{
    io,
    os::fd::OwnedFd,
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread::JoinHandle,
    time::Instant,
};
use thread::{Content, Order, Setup, no_desktop};

/// Longer than any desktop needs, so that only one that hangs is cut off.
const LIMIT: Duration = Duration::from_secs(3);

/// A clip that comes later than this could replace something newer. Shorter than
/// `LIMIT`, so that whoever asked still hears how it went.
const WRITE_LIMIT: Duration = Duration::from_secs(2);

/// The app has to be able to quit, whatever the sink is waiting for.
const STOP_LIMIT: Duration = Duration::from_secs(2);

/// True until the desktop has said something.
const SILENT: &str = "The desktop doesn't answer.";

#[derive(Clone, Debug)]
pub struct Options {
    pub display: Display,
}

/// The system clipboard. The sink runs on the thread that also serves pastes, so
/// it has to be quick, and must not call `read` or `write` itself.
///
/// What we wrote is gone when this is dropped, because on Wayland a clip lives
/// in the program that made it.
pub struct LinuxClipboard {
    orders: Sender<Order>,
    wake: Arc<OwnedFd>,
    access: Arc<Mutex<Access>>,
    thread: Option<JoinHandle<()>>,
    /// Closed when the thread ends.
    finished: Mutex<Receiver<()>>,
}

impl LinuxClipboard {
    /// Works even if there is no clipboard for us. Then `access` says why. Fails
    /// if a display that should be private is not.
    pub fn start(options: Options) -> io::Result<Self> {
        Self::start_with(options, false)
    }

    /// As on a desktop that knows only `wlr-data-control`.
    #[cfg(feature = "testing")]
    pub fn start_with_older_protocol(options: Options) -> io::Result<Self> {
        Self::start_with(options, true)
    }

    fn start_with(options: Options, older_protocol: bool) -> io::Result<Self> {
        let desktop = match options.display.connect() {
            Err(e) if e.kind() == io::ErrorKind::InvalidInput => return Err(e),
            other => other,
        };
        let wake = Arc::new(eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)?);
        let access = Arc::new(Mutex::new(Access::Unsupported(SILENT.into())));
        let (orders, todo) = channel();
        let (starting, started) = channel::<()>();
        let (running, finished) = channel::<()>();
        let setup = Setup {
            desktop,
            older_protocol,
            orders: todo,
            wake: wake.clone(),
            access: access.clone(),
            starting,
        };
        let thread = std::thread::Builder::new().name("clipboard".into());
        let thread = thread.spawn(move || {
            let _running = running;
            thread::run(setup);
        })?;
        // A millisecond, unless the desktop hangs. Then we go on without it.
        let _ = started.recv_timeout(LIMIT);
        Ok(Self {
            orders,
            wake,
            access,
            thread: Some(thread),
            finished: finished.into(),
        })
    }

    fn order(&self, order: Order) {
        // If the thread is gone, whoever asked finds out by the missing answer.
        let _ = self.orders.send(order);
        let _ = rustix::io::write(&*self.wake, &1u64.to_ne_bytes());
    }

    fn ask<T>(
        &self,
        limit: Duration,
        order: impl FnOnce(Sender<T>) -> Order,
    ) -> Result<T, RecvTimeoutError> {
        let (tell, answer) = channel();
        self.order(order(tell));
        answer.recv_timeout(limit)
    }

    fn ask_for_clip(
        &self,
        limits: Limits,
        order: impl FnOnce(Sender<Result<ClipData, ReadError>>) -> Order,
    ) -> Result<ClipData, ReadError> {
        // The thread keeps the time limit. This is for a desktop that hangs.
        match self.ask(limits.timeout + LIMIT, order) {
            Ok(result) => result,
            Err(RecvTimeoutError::Timeout) => Err(ReadError::TimedOut),
            Err(RecvTimeoutError::Disconnected) => Err(ReadError::Gone),
        }
    }
}

impl Drop for LinuxClipboard {
    fn drop(&mut self) {
        self.order(Order::Stop);
        // The sink may have held the last reference to us.
        let me = std::thread::current().id();
        let Some(thread) = self.thread.take().filter(|t| t.thread().id() != me) else {
            return;
        };
        let finished = self.finished.get_mut();
        let finished = finished.unwrap_or_else(PoisonError::into_inner);
        if finished.recv_timeout(STOP_LIMIT) == Err(RecvTimeoutError::Disconnected) {
            let _ = thread.join();
        }
    }
}

impl Clipboard for LinuxClipboard {
    fn subscribe(&self, sink: EventSink) {
        self.order(Order::Subscribe(sink));
    }

    fn access(&self) -> Access {
        let access = self.access.lock();
        access.unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn read(&self, at: Generation, want: &[Format], limits: Limits) -> Result<ClipData, ReadError> {
        self.ask_for_clip(limits, |answer| Order::Read {
            at,
            want: want.into(),
            limits,
            answer,
        })
    }

    fn write(
        &self,
        clip: &ClipData,
        id: ClipId,
        expected: Generation,
    ) -> Result<WriteOutcome, WriteError> {
        let Some(content) = Content::of_clip(clip, id) else {
            return Err(WriteError("there is nothing to write".into()));
        };
        self.ask(LIMIT, |answer| Order::Write {
            content,
            expected,
            until: Instant::now() + WRITE_LIMIT,
            answer,
        })
        .map_err(no_answer)?
    }

    fn set_activity(&self, activity: Activity) {
        self.order(Order::Activity(activity));
    }
}

impl ByHand for LinuxClipboard {
    fn paste(&self, limits: Limits) -> Result<String, ReadError> {
        let clip = self.ask_for_clip(limits, |answer| Order::Paste { limits, answer })?;
        clip.as_text().map(String::from).ok_or(ReadError::Gone)
    }

    fn copy(&self, text: &str, secret: bool) -> Result<(), WriteError> {
        let content = Content::of_copy(text.into(), secret);
        self.ask(LIMIT, |answer| Order::Copy { content, answer })
            .map_err(no_answer)?
    }
}

fn no_answer(e: RecvTimeoutError) -> WriteError {
    match e {
        RecvTimeoutError::Timeout => WriteError("the desktop did not answer".into()),
        RecvTimeoutError::Disconnected => no_desktop(),
    }
}
