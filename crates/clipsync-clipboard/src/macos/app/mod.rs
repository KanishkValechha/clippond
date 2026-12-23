//! The app's side: it starts the helper, asks it for things and replaces it when
//! it hangs or dies.

mod asking;
mod pipes;
mod state;
mod supervisor;
#[cfg(test)]
mod tests;

use crate::macos::names;
use crate::macos::wire::Order;
use crate::macos::{Options, Pasteboard, awake};
use crate::*;
use asking::{Answer, AskError};
use pipes::{set_nonblocking, wait_or_kill};
use state::State;
use std::{
    io::{self, Write},
    panic::{AssertUnwindSafe, catch_unwind},
    process::Stdio,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::JoinHandle,
};

/// Longer than a read may take, so that a write that has to wait for a helper to
/// be replaced still gets its turn.
const WRITE_LIMIT: Duration = Duration::from_secs(3);

/// How many times longer than a read a conversion may take. It is our own work
/// and no sign of an app that hangs. The largest picture that may be sent needs
/// about 2.5 s, and a busy computer several times that.
const CONVERSION: u32 = 5;

/// The system gives up on an unanswered question after a minute.
const QUESTION_LIMIT: Duration = Duration::from_secs(120);

/// The app has to be able to quit, whatever the sink is waiting for.
const STOP_LIMIT: Duration = Duration::from_secs(2);

/// The system clipboard. The sink runs on a thread of its own, which also hears
/// what the helper answers. So it must not call `read` or `write` itself.
pub struct MacClipboard {
    shared: Arc<Shared>,
    supervisor: Option<JoinHandle<()>>,
}

struct Shared {
    options: Options,
    /// Held while something is asked of the helper, which does one thing at a
    /// time anyway.
    asking: Mutex<()>,
    state: Mutex<State>,
    changed: Condvar,
    /// Interrupts the supervisor while it waits for the helper to say something.
    nudge: (io::PipeReader, io::PipeWriter),
}

impl MacClipboard {
    /// Fails if there is no helper to start.
    pub fn start(options: Options) -> io::Result<Self> {
        if let Pasteboard::Named(name) = &options.pasteboard
            && !names::is_private(name)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "that pasteboard is not private",
            ));
        }
        let nudge = io::pipe()?;
        set_nonblocking(&nudge.0);
        set_nonblocking(&nudge.1);
        let shared = Arc::new(Shared {
            options,
            asking: Mutex::default(),
            state: Mutex::new(State::new()),
            changed: Condvar::new(),
            nudge,
        });
        let first = shared.spawn()?;
        let s = shared.clone();
        let thread = std::thread::Builder::new().name("clipboard helper".into());
        let supervisor = Some(thread.spawn(move || {
            s.supervise(first);
            lock(&s.state).finished = true;
            s.changed.notify_all();
        })?);
        Ok(Self { shared, supervisor })
    }

    /// Has the system ask the user whether this app may read the clipboard. Only
    /// do this right after the user asked for it. Returns at once, and what
    /// comes of it is an [`Event::AccessChanged`] if [`Self::watch_access`] is on.
    pub fn ask_for_access(&self) {
        // A process of its own, because it hangs until the user has answered and
        // clips from other devices should keep coming in meanwhile.
        let mut command = self.shared.options.command();
        std::thread::spawn(move || {
            if let Ok(child) = command.arg("--ask").stdin(Stdio::null()).spawn() {
                wait_or_kill(child, awake() + QUESTION_LIMIT);
            }
        });
    }

    /// Look every second whether access has changed, for as long as the user is
    /// being helped with it. Otherwise it is noticed at the next copy.
    pub fn watch_access(&self, on: bool) {
        self.shared.update(|s| {
            s.watch_access = on;
            Order::WatchAccess(on)
        });
    }

    /// The helper's process, for tests and measurements.
    pub fn helper_pid(&self) -> Option<u32> {
        lock(&self.shared.state)
            .helper
            .as_ref()
            .map(|h| h.child.id())
    }

    /// How many copies went under because they were made in the instant in which
    /// we wrote. Nothing can bring those back.
    pub fn covered_copies(&self) -> u64 {
        lock(&self.shared.state).covered
    }
}

impl Drop for MacClipboard {
    fn drop(&mut self) {
        let mut s = lock(&self.shared.state);
        s.closing = true;
        self.shared.changed.notify_all();
        if let Some(h) = &mut s.helper {
            // It holds nothing that needs saving.
            let _ = h.child.kill();
        }
        // The sink may have held the last reference to us.
        let me = std::thread::current().id();
        let Some(t) = self.supervisor.take().filter(|t| t.thread().id() != me) else {
            return;
        };
        let s = self
            .shared
            .changed
            .wait_timeout_while(s, STOP_LIMIT, |s| !s.finished);
        if s.unwrap_or_else(PoisonError::into_inner).0.finished {
            let _ = t.join();
        }
    }
}

impl Clipboard for MacClipboard {
    fn subscribe(&self, sink: EventSink) {
        let sink = Arc::new(sink);
        self.shared.update(|s| {
            s.sink = Some(sink);
            Order::Activity(s.activity())
        });
    }

    fn access(&self) -> Access {
        lock(&self.shared.state).access.clone()
    }

    fn read(&self, at: Generation, want: &[Format], limits: Limits) -> Result<ClipData, ReadError> {
        if lock(&self.shared.state).stuck == Some(at) {
            return Err(ReadError::TimedOut);
        }
        let order = |call| Order::Read {
            call,
            at,
            want: want.into(),
            max_bytes: limits.max_bytes,
        };
        let (mut data, tiff) = match self.shared.ask(order, &[], limits.timeout) {
            Ok(Answer::Read { result, tiff }) => (result?, tiff),
            Ok(_) | Err(AskError::NoHelper) => return Err(ReadError::Gone),
            Err(AskError::Late) => {
                lock(&self.shared.state).stuck = Some(at);
                return Err(ReadError::TimedOut);
            }
        };
        if tiff {
            for (_, bytes) in data.parts.iter_mut().filter(|(f, _)| *f == Format::Png) {
                *bytes =
                    self.shared
                        .convert(std::mem::take(bytes), at, limits.timeout * CONVERSION)?;
            }
            data.parts.retain(|(_, b)| !b.is_empty());
        }
        fit(&mut data.parts, limits.max_bytes, |(_, b)| b.len())?;
        if data.is_empty() {
            Err(ReadError::Gone)
        } else {
            Ok(data)
        }
    }

    fn write(
        &self,
        clip: &ClipData,
        id: ClipId,
        expected: Generation,
    ) -> Result<WriteOutcome, WriteError> {
        let parts: Vec<_> = clip
            .parts
            .iter()
            .map(|(f, b)| (*f, b.len() as u64))
            .collect();
        let content: Vec<_> = clip.parts.iter().map(|(_, b)| &b[..]).collect();
        let order = |call| Order::Write {
            call,
            id,
            expected,
            parts: parts.clone(),
        };
        match self.shared.ask(order, &content, WRITE_LIMIT) {
            Ok(Answer::Written(result)) => result,
            Ok(_) => Err(AskError::NoHelper.into()),
            Err(e) => Err(e.into()),
        }
    }

    fn set_activity(&self, activity: Activity) {
        self.shared.update(|s| {
            s.activity = activity;
            if activity == Activity::Paused {
                s.seen = None;
            }
            Order::Activity(s.activity())
        });
    }
}

impl ByHand for MacClipboard {
    fn paste(&self, limits: Limits) -> Result<String, ReadError> {
        let order = |call| Order::Paste {
            call,
            max_bytes: limits.max_bytes,
        };
        match self.shared.ask(order, &[], limits.timeout) {
            Ok(Answer::Read { result, .. }) => {
                result?.as_text().map(String::from).ok_or(ReadError::Gone)
            }
            Ok(_) | Err(AskError::NoHelper) => Err(ReadError::Gone),
            Err(AskError::Late) => {
                // Most likely what was last reported. The next helper shouldn't
                // ask that app again.
                let mut s = lock(&self.shared.state);
                s.stuck = s.seen.or(s.stuck);
                Err(ReadError::TimedOut)
            }
        }
    }

    fn copy(&self, text: &str, secret: bool) -> Result<(), WriteError> {
        let order = |call| Order::Copy {
            call,
            secret,
            bytes: text.len() as u64,
        };
        match self.shared.ask(order, &[text.as_bytes()], WRITE_LIMIT) {
            Ok(Answer::Copied(result)) => result,
            Ok(_) => Err(AskError::NoHelper.into()),
            Err(e) => Err(e.into()),
        }
    }
}

impl From<AskError> for WriteError {
    fn from(e: AskError) -> Self {
        Self(match e {
            AskError::Late => "the pasteboard did not answer".into(),
            AskError::NoHelper => "the clipboard helper is not running".into(),
        })
    }
}

impl Shared {
    /// Never waits for the helper, so the sink may do this as well.
    fn update(&self, change: impl FnOnce(&mut State) -> Order) {
        let mut s = lock(&self.state);
        let looked = s.start_info().wants_looks();
        let order = change(&mut s);
        if !looked && s.start_info().wants_looks() {
            s.last_heard = awake();
        }
        s.send(order);
        drop(s);
        self.changed.notify_all();
        // If the pipe is full, it has been nudged enough.
        let _ = (&self.nudge.1).write(&[0]);
    }

    fn emit(&self, s: MutexGuard<'_, State>, e: Event) {
        let sink = s.sink.clone();
        drop(s);
        self.changed.notify_all();
        if let Some(sink) = sink {
            // If the app's code fails at this, it should still hear of the next.
            let _ = catch_unwind(AssertUnwindSafe(|| sink(e)));
        }
    }

    fn set_access(&self, access: Access) {
        let mut s = lock(&self.state);
        if s.access != access {
            s.access = access.clone();
            self.emit(s, Event::AccessChanged(access));
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}
