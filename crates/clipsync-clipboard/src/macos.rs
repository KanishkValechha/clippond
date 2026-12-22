//! The macOS backend. A helper process does all the pasteboard work, and this
//! side starts it, asks it for things and replaces it when it hangs or dies.

use crate::*;
use bytes::Bytes;
use names::Filled;
use std::{
    io::{self, BufReader, Read, Write},
    os::fd::{AsRawFd, RawFd},
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread::JoinHandle,
};
use wire::{News, Order, Start};

pub mod alarm;
pub mod helper;
pub mod image;
pub mod names;
pub mod pace;
mod wire;

/// The page in System Settings where the user decides which apps may read the
/// pasteboard. An app is listed there after [`MacClipboard::ask_for_access`].
pub const PRIVACY_SETTINGS: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Pasteboard";

const HELPER: &str = "clipsync-clipboard-helper";
/// Longer than a read may take, so that a write that has to wait for a helper to
/// be replaced still gets its turn.
const WRITE_LIMIT: Duration = Duration::from_secs(3);
/// For the small things that the helper reads by itself.
const ASKING_LIMIT: Duration = Duration::from_secs(2);
/// How many times longer than a read a conversion may take. It is our own work
/// and no sign of an app that hangs. The largest picture that may be sent needs
/// about 2.5 s, and a busy computer several times that.
const CONVERSION: u32 = 5;
/// The system may have to load the helper from a slow disk.
const START_LIMIT: Duration = Duration::from_secs(10);
/// The system gives up on an unanswered question after a minute.
const QUESTION_LIMIT: Duration = Duration::from_secs(120);
/// No two looks are further apart than this, unless the helper says so.
const LONGEST_GAP: Duration = Duration::from_millis(2500);
/// A helper that looks says something at least every other second.
const SILENCE_LIMIT: Duration = Duration::from_secs(5);
/// The app has to be able to quit, whatever the sink is waiting for.
const STOP_LIMIT: Duration = Duration::from_secs(2);
/// After so many in a row that crash before doing anything, the user should know.
const HOPELESS: u32 = 5;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Pasteboard {
    /// The one the user copies to.
    General,
    /// A private one, for tests.
    Named(String),
}

#[derive(Clone, Debug)]
pub struct Options {
    pub helper: PathBuf,
    pub pasteboard: Pasteboard,
    /// Look this often, whatever the user does, and take every copy for one made
    /// by hand. Only for private pasteboards, where other programs play the user.
    pub every: Option<Duration>,
}

impl Options {
    /// With the helper that lies beside this program.
    pub fn new(pasteboard: Pasteboard) -> io::Result<Self> {
        let helper = std::env::current_exe()?
            .canonicalize()?
            .with_file_name(HELPER);
        Ok(Self {
            helper,
            pasteboard,
            every: None,
        })
    }

    fn command(&self) -> Command {
        let mut c = Command::new(&self.helper);
        match &self.pasteboard {
            Pasteboard::General => c.arg("--general"),
            Pasteboard::Named(name) => c.arg("--pasteboard").arg(name),
        };
        c
    }
}

/// Time since the computer started, sleep included. For how old something is.
/// The helper has the same.
pub fn now() -> Duration {
    clock(libc::CLOCK_MONOTONIC_RAW)
}

/// The same without sleep. For how long something may take, because nobody can
/// answer while the computer sleeps.
fn awake() -> Duration {
    clock(libc::CLOCK_UPTIME_RAW)
}

fn clock(which: libc::clockid_t) -> Duration {
    let mut t = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `t` is a valid timespec for the call to fill in.
    unsafe { libc::clock_gettime(which, &mut t) };
    Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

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

struct State {
    sink: Option<Arc<EventSink>>,
    access: Access,
    activity: Activity,
    watch_access: bool,
    /// None between one and the next.
    helper: Option<Running>,
    helpers: u64,
    calls: u64,
    /// Whose answer somebody is waiting for. Any other is thrown away.
    waiting: Option<u64>,
    answer: Option<Answer>,
    /// The last state that was reported. None if the sink has yet to hear what
    /// is on the clipboard, or will have to after a pause.
    seen: Option<Generation>,
    /// What was in it.
    filled: Filled,
    /// Somebody else's app doesn't hand this one over. Never ask again.
    stuck: Option<Generation>,
    /// When the helper last looked, as far as that is known.
    last_look: Option<Duration>,
    /// When the helper last said something, or was last given a reason to, by
    /// [`awake`].
    heard: Duration,
    /// The helper doesn't look, because nobody is at the computer.
    resting: bool,
    /// How many copies of others we wrote over.
    covered: u64,
    /// We ended this helper because it was late, which says nothing against the
    /// next one.
    killed: bool,
    closing: bool,
    /// The supervisor is done.
    finished: bool,
}

struct Running {
    number: u64,
    child: Child,
    input: Arc<ChildStdin>,
    /// It has started, and was told how things stand.
    ready: bool,
    /// Somebody is in the middle of a long order. Small ones wait behind it.
    sending: bool,
    unsent: Vec<Order>,
}

#[derive(Clone, Copy, PartialEq)]
enum End {
    /// It asked to be replaced, or we stopped it because another app is stuck.
    Planned,
    /// It crashed after it had done some work.
    Useful,
    Useless,
}

enum Answer {
    Read {
        result: Result<ClipData, ReadError>,
        tiff: bool,
    },
    Written(Result<WriteOutcome, WriteError>),
    Copied(Result<(), WriteError>),
}

enum Lost {
    /// It did not answer in time and was killed.
    Late,
    /// None was ready in time, or it died twice in a row over this.
    NoHelper,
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
        let state = State {
            sink: None,
            access: Access::Allowed,
            activity: Activity::Active,
            watch_access: false,
            helper: None,
            helpers: 0,
            calls: 0,
            waiting: None,
            answer: None,
            seen: None,
            filled: Filled::Known,
            stuck: None,
            last_look: None,
            heard: awake(),
            resting: false,
            covered: 0,
            killed: false,
            closing: false,
            finished: false,
        };
        let nudge = io::pipe()?;
        unblock(&nudge.0);
        unblock(&nudge.1);
        let shared = Arc::new(Shared {
            options,
            asking: Mutex::default(),
            state: Mutex::new(state),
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
                end_by(child, awake() + QUESTION_LIMIT);
            }
        });
    }

    /// Look every second whether access has changed, for as long as the user is
    /// being helped with it. Otherwise it is noticed at the next copy.
    pub fn watch_access(&self, on: bool) {
        self.shared.set(|s| {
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
        self.shared.set(|s| {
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
            Ok(_) | Err(Lost::NoHelper) => return Err(ReadError::Gone),
            Err(Lost::Late) => {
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
            Ok(_) => Err(Lost::NoHelper.into()),
            Err(lost) => Err(lost.into()),
        }
    }

    fn set_activity(&self, activity: Activity) {
        self.shared.set(|s| {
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
            Ok(_) | Err(Lost::NoHelper) => Err(ReadError::Gone),
            Err(Lost::Late) => {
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
            Ok(_) => Err(Lost::NoHelper.into()),
            Err(lost) => Err(lost.into()),
        }
    }
}

impl From<Lost> for WriteError {
    fn from(lost: Lost) -> Self {
        Self(match lost {
            Lost::Late => "the pasteboard did not answer".into(),
            Lost::NoHelper => "the clipboard helper is not running".into(),
        })
    }
}

impl State {
    /// Something small, which always fits in the pipe unless the helper hangs. One
    /// that isn't ready starts out knowing.
    fn send(&mut self, order: Order) {
        let Some(h) = self.helper.as_mut().filter(|h| h.ready) else {
            return;
        };
        if h.sending {
            h.unsent.push(order);
        } else if wire::send(&mut &*h.input, &order, &[]).is_err() {
            let _ = h.child.kill();
        }
    }

    /// The long order is through, or never will be.
    fn sent(&mut self, number: u64) {
        let Some(h) = self.helper.as_mut().filter(|h| h.number == number) else {
            return;
        };
        h.sending = false;
        for order in std::mem::take(&mut h.unsent) {
            self.send(order);
        }
    }

    /// By when the helper must have said something, by [`awake`]. None if there is
    /// nothing to say, or if somebody else is watching how long it takes.
    fn due(&self, asking: bool, every: Option<Duration>) -> Option<Duration> {
        let limit = match &self.helper {
            Some(h) if !h.ready => START_LIMIT,
            _ if asking => ASKING_LIMIT,
            _ if self.waiting.is_some() || self.resting || !self.start().wants_looks() => {
                return None;
            }
            _ => SILENCE_LIMIT + every.unwrap_or_default() * 2,
        };
        Some(self.heard + limit)
    }

    fn saw(&mut self, s: &Snapshot) {
        self.seen = Some(s.generation);
        self.filled = Filled::of(s);
    }

    /// There is no point in looking before anybody listens.
    fn activity(&self) -> Activity {
        if self.sink.is_some() {
            self.activity
        } else {
            Activity::Paused
        }
    }

    fn start(&self) -> Start {
        Start {
            activity: self.activity(),
            seen: self.seen,
            filled: self.filled,
            last_look: self.last_look.unwrap_or_else(now),
            stuck: self.stuck,
            watch_access: self.watch_access,
        }
    }
}

impl Shared {
    /// Never waits for the helper, so the sink may do this as well.
    fn set(&self, change: impl FnOnce(&mut State) -> Order) {
        let mut s = lock(&self.state);
        let looked = s.start().wants_looks();
        let order = change(&mut s);
        if !looked && s.start().wants_looks() {
            s.heard = awake();
        }
        s.send(order);
        drop(s);
        self.changed.notify_all();
        // If the pipe is full, it has been nudged enough.
        let _ = (&self.nudge.1).write(&[0]);
    }

    fn spawn(&self) -> io::Result<BufReader<ChildStdout>> {
        let mut command = self.options.command();
        if let Some(every) = self.options.every {
            command.arg("--every-ms").arg(every.as_millis().to_string());
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let (input, output) = (child.stdin.take(), child.stdout.take());
        let (input, output) = input.zip(output).expect("both are piped");
        unblock(&input);
        let mut s = lock(&self.state);
        if s.closing {
            // Whoever is closing has not seen this one, and is waiting for us.
            drop(s);
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::ErrorKind::Interrupted.into());
        }
        s.helpers += 1;
        s.helper = Some(Running {
            number: s.helpers,
            child,
            input: Arc::new(input),
            ready: false,
            sending: false,
            unsent: Vec::new(),
        });
        (s.heard, s.resting, s.killed) = (awake(), false, false);
        Ok(BufReader::new(output))
    }

    /// Keeps a helper running until this is dropped.
    fn supervise(&self, first: BufReader<ChildStdout>) {
        let mut next = Ok(first);
        let mut useless = 0;
        loop {
            let end = match next {
                Ok(from) => {
                    let end = self.listen(from);
                    self.bury();
                    end
                }
                Err(_) => End::Useless,
            };
            useless = if end == End::Useless { useless + 1 } else { 0 };
            if useless == HOPELESS {
                self.set_access(Access::Unsupported(
                    "the clipboard helper keeps stopping".into(),
                ));
            }
            // 50 ms, and then twice as long each time up to 6 s.
            let wait = if end == End::Planned {
                0
            } else {
                50 << useless.min(7)
            };
            let s = lock(&self.state);
            let wait = Duration::from_millis(wait);
            let s = self.changed.wait_timeout_while(s, wait, |s| !s.closing);
            if s.unwrap_or_else(PoisonError::into_inner).0.closing {
                return;
            }
            next = self.spawn();
        }
    }

    /// Waits for the process, so that nothing of it is left.
    fn bury(&self) {
        let gone = {
            let mut s = lock(&self.state);
            s.last_look = s.last_look.or(Some(now().saturating_sub(LONGEST_GAP)));
            s.helper.take()
        };
        self.changed.notify_all();
        if let Some(mut h) = gone {
            // It has closed its output, so it is dead or as good as dead.
            let _ = h.child.kill();
            let _ = h.child.wait();
        }
    }

    /// Passes on what the helper says until it ends.
    fn listen(&self, mut from: BufReader<ChildStdout>) -> End {
        let mut crashed = End::Useless;
        let mut asking = None;
        // One that says that all is well and then dies has done nothing yet.
        let mut promised = None;
        loop {
            if from.buffer().is_empty()
                && !self.hears_something(from.get_ref().as_raw_fd(), asking.is_some())
            {
                let mut s = lock(&self.state);
                s.stuck = asking.or(s.stuck);
                let silent = awake().saturating_sub(s.heard);
                s.last_look = Some(now().saturating_sub(silent + LONGEST_GAP));
                return if asking.is_some() {
                    End::Planned
                } else {
                    crashed
                };
            }
            let Ok(news) = wire::receive(&mut from) else {
                let late = lock(&self.state).killed;
                return if late { End::Planned } else { crashed };
            };
            lock(&self.state).heard = awake();
            if !matches!(news, News::Ready(_) | News::Access(_) | News::Asking(_)) {
                crashed = End::Useful;
                if let Some(access) = promised.take() {
                    self.set_access(access);
                }
            }
            match news {
                News::Ready(access) => {
                    self.is_ready();
                    let gave_up = matches!(lock(&self.state).access, Access::Unsupported(_));
                    if gave_up && access == Access::Allowed {
                        promised = Some(access);
                    } else {
                        self.set_access(access);
                    }
                }
                News::Access(access) => {
                    promised = None;
                    self.set_access(access);
                }
                News::Asking(at) => asking = at,
                News::Alive => {}
                News::Resting(since) => {
                    let mut s = lock(&self.state);
                    // Nobody looks meanwhile, however long it takes.
                    (s.last_look, s.resting) = (since, since.is_some());
                }
                News::Changed(snapshot) => {
                    let mut s = lock(&self.state);
                    // Otherwise it is from before a pause.
                    if s.seen.is_some() {
                        s.saw(&snapshot);
                        self.emit(s, Event::Changed(snapshot));
                    }
                }
                News::Current(snapshot) => {
                    let mut s = lock(&self.state);
                    if s.activity != Activity::Paused {
                        s.saw(&snapshot);
                        self.emit(s, Event::Current(snapshot));
                    }
                }
                News::Read { call, result, tiff } => {
                    let result = match result {
                        Ok(sizes) => {
                            let Ok(parts) = wire::parts(&mut from, &sizes) else {
                                return crashed;
                            };
                            let parts = parts.into_iter().map(|(f, b)| (f, b.into())).collect();
                            Ok(ClipData { parts })
                        }
                        Err(e) => Err(e),
                    };
                    self.answer(call, Answer::Read { result, tiff });
                }
                News::Written {
                    call,
                    result,
                    covered,
                } => {
                    if let Ok(WriteOutcome::Written(g)) = result {
                        let mut s = lock(&self.state);
                        (s.seen, s.filled) = (s.seen.map(|_| g), Filled::Known);
                    }
                    if covered {
                        lock(&self.state).covered += 1;
                        eprintln!("Something was copied just as a clip arrived, and is lost.");
                    }
                    self.answer(call, Answer::Written(result));
                }
                News::Copied { call, result } => self.answer(call, Answer::Copied(result)),
                News::Leaving { last_look } => {
                    lock(&self.state).last_look = Some(last_look);
                    return End::Planned;
                }
            }
        }
    }

    fn is_ready(&self) {
        let mut s = lock(&self.state);
        if let Some(h) = &mut s.helper {
            h.ready = true;
        }
        let start = Order::Start(s.start());
        s.send(start);
        s.last_look = None;
        self.changed.notify_all();
    }

    /// Waits for the helper to say something, or to end. False if it is late.
    fn hears_something(&self, helper: RawFd, asking: bool) -> bool {
        let nudge = self.nudge.0.as_raw_fd();
        loop {
            let due = lock(&self.state).due(asking, self.options.every);
            match ready_by(&[(helper, libc::POLLIN), (nudge, libc::POLLIN)], due) {
                Some(0) => return true,
                Some(_) => _ = (&self.nudge.0).read(&mut [0; 64]),
                // It may have been given more time meanwhile.
                None => {
                    let due = lock(&self.state).due(asking, self.options.every);
                    if due.is_some_and(|d| awake() >= d) {
                        return false;
                    }
                }
            }
        }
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

    fn answer(&self, call: u64, answer: Answer) {
        let mut s = lock(&self.state);
        if s.waiting == Some(call) {
            s.answer = Some(answer);
        }
        self.changed.notify_all();
    }

    /// Asks the helper, and once more if it dies over it. One that takes too
    /// long is killed.
    fn ask(
        &self,
        order: impl Fn(u64) -> Order,
        content: &[&[u8]],
        limit: Duration,
    ) -> Result<Answer, Lost> {
        let _alone = lock(&self.asking);
        let started = now();
        let by = awake() + limit;
        let wait = |s| {
            let left = by.saturating_sub(awake());
            self.changed
                .wait_timeout(s, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0
        };
        for _ in 0..2 {
            let mut s = lock(&self.state);
            // One that is slow to start is not to blame, and would never get
            // there if it were killed for that.
            let (number, input) = loop {
                if let Some(h) = s.helper.as_mut().filter(|h| h.ready) {
                    h.sending = true;
                    break (h.number, h.input.clone());
                }
                if awake() >= by {
                    return Err(Lost::NoHelper);
                }
                s = wait(s);
            };
            s.calls += 1;
            let call = s.calls;
            s.waiting = Some(call);
            drop(s);
            // If this fails, so does the helper.
            let _ = wire::send(&mut Patient { to: &input, by }, &order(call), content);
            let mut s = lock(&self.state);
            s.sent(number);
            loop {
                if let Some(a) = s.answer.take() {
                    s.waiting = None;
                    return Ok(a);
                }
                let State {
                    helper,
                    last_look,
                    killed,
                    waiting,
                    ..
                } = &mut *s;
                let Some(h) = helper.as_mut().filter(|h| h.number == number) else {
                    *waiting = None;
                    break;
                };
                if awake() >= by {
                    *waiting = None;
                    *last_look = last_look.or(Some(started.saturating_sub(LONGEST_GAP)));
                    *killed = true;
                    let _ = h.child.kill();
                    return Err(Lost::Late);
                }
                s = wait(s);
            }
        }
        Err(Lost::NoHelper)
    }

    /// Empty if it is no image. In a process of its own, which gives back all the
    /// memory it took and takes nothing down with it if the image is broken. Ends
    /// early if something newer turns up, which would have to wait for it, or if
    /// the user pauses.
    fn convert(&self, tiff: Bytes, at: Generation, limit: Duration) -> Result<Bytes, ReadError> {
        let mut command = Command::new(&self.options.helper);
        command
            .arg("--tiff-to-png")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let Ok(mut child) = command.spawn() else {
            return Ok(Bytes::new());
        };
        let (input, output) = (child.stdin.take(), child.stdout.take());
        let (mut input, mut output) = input.zip(output).expect("both are piped");
        let (mut png, done) = (Vec::new(), AtomicBool::new(false));
        let useless = |s: &State| s.activity == Activity::Paused || s.seen.is_some_and(|g| g != at);
        let (read, gave_up) = std::thread::scope(|scope| {
            scope.spawn(move || input.write_all(&tiff));
            let guard = scope.spawn(|| {
                let on = |s: &mut State| !done.load(Relaxed) && !useless(s);
                let s = self
                    .changed
                    .wait_timeout_while(lock(&self.state), limit, on);
                let s = s.unwrap_or_else(PoisonError::into_inner).0;
                if done.load(Relaxed) {
                    return None;
                }
                let _ = child.kill();
                Some(if useless(&s) {
                    ReadError::Changed
                } else {
                    ReadError::TimedOut
                })
            });
            // Its output ends when it does.
            let read = output.read_to_end(&mut png).is_ok();
            let s = lock(&self.state);
            done.store(true, Relaxed);
            drop(s);
            self.changed.notify_all();
            (read, guard.join().unwrap_or(None))
        });
        let well = child.wait().is_ok_and(|s| s.success());
        match gave_up {
            Some(e) => Err(e),
            None if read && well => Ok(png.into()),
            None => Ok(Bytes::new()),
        }
    }
}

/// Waits for a process, and kills it if that takes until `by`, on [`awake`]'s
/// clock.
fn end_by(mut child: Child, by: Duration) {
    let pid = child.id() as libc::pid_t;
    let done = Arc::new((Mutex::new(false), Condvar::new()));
    let told = done.clone();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let left = by.saturating_sub(awake());
            let late = told.1.wait_timeout_while(lock(&told.0), left, |d| !*d);
            if late.is_ok_and(|(_, w)| w.timed_out()) {
                // SAFETY: no preconditions. The number is still its own, because
                // it is waited for only below, or it has just ended and the
                // system does not reuse numbers that fast.
                unsafe { libc::kill(pid, libc::SIGKILL) };
            }
        });
        let _ = child.wait();
        *lock(&done.0) = true;
        done.1.notify_all();
    })
}

fn unblock(fd: &impl AsRawFd) {
    let fd = fd.as_raw_fd();
    // SAFETY: the descriptor is open, and only our end of the pipe is changed.
    unsafe {
        libc::fcntl(
            fd,
            libc::F_SETFL,
            libc::fcntl(fd, libc::F_GETFL) | libc::O_NONBLOCK,
        )
    };
}

/// Waits until one of these is ready or closed, and says which. None if that
/// takes until `by`, on [`awake`]'s clock.
fn ready_by<const N: usize>(all: &[(RawFd, i16); N], by: Option<Duration>) -> Option<usize> {
    loop {
        let left = by.map_or(-1, |by| {
            // Rounded up, or the last millisecond would be spent in circles.
            by.saturating_sub(awake())
                .as_micros()
                .div_ceil(1000)
                .min(1 << 30) as i32
        });
        let mut p = all.map(|(fd, events)| libc::pollfd {
            fd,
            events,
            revents: 0,
        });
        // SAFETY: `p` holds N valid entries.
        match unsafe { libc::poll(p.as_mut_ptr(), N as libc::nfds_t, left) } {
            1.. => return p.iter().position(|p| p.revents != 0),
            0 => return None,
            // Interrupted by a signal.
            _ => {}
        }
    }
}

/// Writes to a pipe whose other end may be stuck, until `by`.
struct Patient<'a> {
    to: &'a ChildStdin,
    by: Duration,
}

impl Write for Patient<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        loop {
            match (&mut &*self.to).write(bytes) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    let to = [(self.to.as_raw_fd(), libc::POLLOUT)];
                    if ready_by(&to, Some(self.by)).is_none() {
                        return Err(io::ErrorKind::TimedOut.into());
                    }
                }
                done => return done,
            }
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// It can be 50 MB, and would stay until the next one.
    #[test]
    fn an_answer_nobody_waits_for_is_thrown_away() {
        let state = |waiting| State {
            sink: None,
            access: Access::Allowed,
            activity: Activity::Active,
            watch_access: false,
            helper: None,
            helpers: 0,
            calls: 7,
            waiting,
            answer: None,
            seen: None,
            filled: Filled::Known,
            stuck: None,
            last_look: None,
            heard: Duration::ZERO,
            resting: false,
            covered: 0,
            killed: false,
            closing: false,
            finished: false,
        };
        for (waiting, kept) in [(None, false), (Some(8), false), (Some(7), true)] {
            let shared = Shared {
                options: Options::new(Pasteboard::Named("x".into())).unwrap(),
                asking: Mutex::default(),
                state: Mutex::new(state(waiting)),
                changed: Condvar::new(),
                nudge: io::pipe().unwrap(),
            };
            shared.answer(
                7,
                Answer::Read {
                    result: Err(ReadError::Gone),
                    tiff: false,
                },
            );
            assert_eq!(lock(&shared.state).answer.is_some(), kept);
        }
    }
}
