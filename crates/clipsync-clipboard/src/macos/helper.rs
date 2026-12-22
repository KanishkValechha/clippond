//! The helper process. Everything about the pasteboard happens on its main
//! thread, because AppKit crashes when two threads read one. A read can hang for
//! two minutes if another app doesn't answer, and then the app kills this whole
//! process and starts another.

use super::{
    alarm::Alarm,
    names::{self, Filled, Names},
    now,
    pace::{self, Input},
    wire::{self, News, Order, Start},
};
use crate::*;
use block2::RcBlock;
use objc2::{
    rc::{Retained, autoreleasepool},
    runtime::ProtocolObject,
};
use objc2_app_kit::{
    NSPasteboard, NSPasteboardAccessBehavior, NSPasteboardContentsOptions, NSPasteboardItem,
    NSWorkspace, NSWorkspaceDidActivateApplicationNotification, NSWorkspaceDidWakeNotification,
    NSWorkspaceScreensDidSleepNotification, NSWorkspaceScreensDidWakeNotification,
    NSWorkspaceSessionDidBecomeActiveNotification, NSWorkspaceSessionDidResignActiveNotification,
    NSWorkspaceWillSleepNotification,
};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFRunLoop, CFString, CFType};
use objc2_core_graphics::{CGDisplayIsAsleep, CGMainDisplayID, CGSessionCopyCurrentDictionary};
use objc2_foundation::{
    NSArray, NSData, NSDistributedNotificationCenter, NSNotificationCenter, NSString, ns_string,
};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    fs::File,
    io,
    os::fd::FromRawFd,
    ptr::NonNull,
    sync::{Arc, Mutex},
};

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// The change number moves when an app clears the pasteboard, before it writes
/// anything. What it writes then moves nothing, so whoever stops looking too
/// soon never sees it.
const EMPTY_WAITS: [Duration; 6] = [ms(10), ms(25), ms(50), ms(100), ms(200), ms(400)];
/// If another app copies while we read, the data is gone up to 0.3 ms before the
/// change number moves. Later on, the number tells the two apart.
const AGAIN: [Duration; 4] = [ms(5), ms(10), ms(25), ms(50)];
/// An app may add its formats one by one.
const SETTLE: Duration = ms(20);
/// Report something even if the pasteboard never comes to rest.
const LONG_ENOUGH: Duration = ms(150);
/// A longer gap between two looks than polling explains.
const LONG_GAP: Duration = ms(1500);
/// While nobody is there, in case the system forgets to say they are back.
const RESTING: Duration = ms(30_000);
/// How often to ask whether anybody is there, once no key is being pressed.
const PRESENCE: Duration = ms(10_000);
/// The app replaces a helper that it hears nothing from. Said only when we are
/// awake anyway.
const SAY_SO: Duration = ms(2000);
/// While the user is in System Settings, changing what we may read.
const ACCESS: Duration = ms(1000);
/// AppKit never gives back the memory of a large clip. So this process ends
/// once it has grown by that much and has had nothing to do for a moment.
const GROWN: u64 = 5 << 20;
const SPARE_MOMENT: Duration = ms(1000);
/// A screenshot is large as TIFF, and small as the PNG it is turned into.
const TIFF_MAX: u64 = 256 << 20;

pub struct Setup {
    pub pasteboard: Retained<NSPasteboard>,
    /// What the system lets us read.
    pub access: Box<dyn Fn(&NSPasteboard) -> Access>,
    pub user: User,
    /// Look this often, whoever is there and whatever they do. For tests, where
    /// other programs play the user, so what they copy counts as copied by hand.
    pub every: Option<Duration>,
}

/// Where the helper learns about whoever sits at the computer. Tests bring their
/// own, because they must not lock the screen or press keys.
pub struct User {
    pub input: Box<dyn Fn() -> Input>,
    /// Whether the screen is locked or dark, or belongs to somebody else.
    pub away: Box<dyn Fn() -> bool>,
    /// Tells of sleep, of the display, and of switches between apps and users.
    pub workspace: Retained<NSNotificationCenter>,
    /// Tells of the lock screen.
    pub system: Retained<NSNotificationCenter>,
}

impl User {
    pub fn real() -> Self {
        Self {
            input: Box::new(Input::now),
            away: Box::new(nobody_there),
            workspace: NSWorkspace::sharedWorkspace().notificationCenter(),
            system: NSDistributedNotificationCenter::defaultCenter().into_super(),
        }
    }
}

/// What the system's setting for an app means for us.
pub fn access_of(behaviour: NSPasteboardAccessBehavior) -> Access {
    match behaviour {
        NSPasteboardAccessBehavior::AlwaysAllow => Access::Allowed,
        NSPasteboardAccessBehavior::AlwaysDeny => Access::Denied,
        _ => Access::NeedsUser,
    }
}

thread_local! {
    /// When the app last heard from us.
    static TOLD: Cell<Duration> = const { Cell::new(Duration::ZERO) };
    static HELPER: RefCell<Option<Helper>> = const { RefCell::new(None) };
}

type Queue = Arc<Mutex<VecDeque<(Order, Vec<(Format, Vec<u8>)>)>>>;

/// Runs until the app closes the pipe or dies. Call it on the main thread.
pub fn run(setup: Setup) -> ! {
    // SAFETY: ignoring a signal has no preconditions. The app ends this process
    // itself, once it has said its goodbyes.
    unsafe {
        libc::signal(libc::SIGINT, libc::SIG_IGN);
        libc::signal(libc::SIGHUP, libc::SIG_IGN);
    }
    let queue = Queue::default();
    let alarm = Alarm::new(|| with(Helper::turn));
    let t = now();
    let access = (setup.access)(&setup.pasteboard);
    tell(&News::Ready(access.clone()), &[]);
    // The first call takes 20 ms, and the first copy shouldn't have to wait.
    (setup.user.input)();
    watch_the_user(&setup.user);
    HELPER.set(Some(Helper {
        setup,
        queue: queue.clone(),
        alarm: alarm.clone(),
        access,
        start: Start {
            activity: Activity::Paused,
            seen: None,
            filled: Filled::Known,
            last_look: t,
            stuck: None,
            watch_access: false,
        },
        next_look: None,
        fresh: None,
        owed: Vec::new(),
        resting: false,
        // The one before may have been replaced while the screen was locked.
        presence_checked: t.saturating_sub(PRESENCE),
        small: footprint(),
        grown: false,
        last_order: t,
    }));
    std::thread::spawn(exit_with_parent);
    std::thread::spawn(move || listen(&queue, &alarm));
    CFRunLoop::run();
    unreachable!("the main run loop never ends")
}

/// Reads something for no other reason than that the system then asks the user.
/// It returns once they have answered.
pub fn ask(pasteboard: &NSPasteboard) -> ! {
    std::thread::spawn(exit_with_parent);
    pasteboard.stringForType(&NSString::from_str(names::TEXT));
    leave()
}

fn with(f: impl FnOnce(&mut Helper)) {
    HELPER.with(|h| {
        // Taken if AppKit runs the run loop while it waits for another app. The
        // turn that is under way sets the alarm again.
        if let Ok(mut h) = h.try_borrow_mut()
            && let Some(h) = h.as_mut()
        {
            autoreleasepool(|_| f(h));
        }
    });
}

/// Works while the main thread is stuck.
fn listen(queue: &Queue, alarm: &Alarm) {
    let mut from = io::stdin().lock();
    let mut next = || {
        let order = wire::receive(&mut from)?;
        let content = match &order {
            Order::Write { parts, .. } => wire::parts(&mut from, parts)?,
            Order::Copy { bytes, .. } => wire::parts(&mut from, &[(Format::Text, *bytes)])?,
            _ => Vec::new(),
        };
        io::Result::Ok((order, content))
    };
    while let Ok(order) = next() {
        queue.lock().unwrap().push_back(order);
        alarm.ring_in(Some(Duration::ZERO));
    }
    leave();
}

/// The pipe closes when the app dies, unless another process inherited it by
/// accident. This doesn't depend on that.
fn exit_with_parent() {
    // SAFETY: plain system calls on a queue of our own, and `event` is valid for
    // all of them. Zeroes are a valid value for it.
    unsafe {
        let parent = libc::getppid();
        let kq = libc::kqueue();
        let mut event: libc::kevent = std::mem::zeroed();
        event.ident = parent as usize;
        event.filter = libc::EVFILT_PROC;
        event.flags = libc::EV_ADD;
        event.fflags = libc::NOTE_EXIT;
        let watching = libc::kevent(kq, &event, 1, std::ptr::null_mut(), 0, std::ptr::null());
        if watching == 0 && libc::getppid() == parent {
            while libc::kevent(kq, std::ptr::null(), 0, &mut event, 1, std::ptr::null()) != 1 {}
        }
    }
    leave();
}

/// At once, whatever the main thread is waiting for.
fn leave() -> ! {
    // SAFETY: it only ends the process. Nothing here needs cleaning up.
    unsafe { libc::_exit(0) }
}

fn tell(news: &News, content: &[&[u8]]) {
    // Without the buffer that Rust puts in front, which looks for line ends.
    // SAFETY: standard output is open for as long as this process runs, and
    // never closed here.
    let mut out = std::mem::ManuallyDrop::new(unsafe { File::from_raw_fd(libc::STDOUT_FILENO) });
    if wire::send(&mut *out, news, content).is_err() {
        leave();
    }
    TOLD.set(now());
}

fn watch_the_user(user: &User) {
    let on = |center: &NSNotificationCenter, name: &NSString, f: fn(&mut Helper)| {
        let block = RcBlock::new(move |_: NonNull<_>| with(f));
        // SAFETY: the block takes what the system passes, and runs on this
        // thread. The observer is meant to last as long as the process.
        unsafe {
            std::mem::forget(center.addObserverForName_object_queue_usingBlock(
                Some(name),
                None,
                None,
                &block,
            ));
        }
    };
    // SAFETY: these constants are always there.
    unsafe {
        // People often copy and then switch.
        on(
            &user.workspace,
            NSWorkspaceDidActivateApplicationNotification,
            Helper::app_switched,
        );
        for gone in [
            NSWorkspaceWillSleepNotification,
            NSWorkspaceScreensDidSleepNotification,
            NSWorkspaceSessionDidResignActiveNotification,
        ] {
            on(&user.workspace, gone, Helper::rest);
        }
        for back in [
            NSWorkspaceDidWakeNotification,
            NSWorkspaceScreensDidWakeNotification,
            NSWorkspaceSessionDidBecomeActiveNotification,
        ] {
            on(&user.workspace, back, Helper::wake);
        }
    }
    on(
        &user.system,
        ns_string!("com.apple.screenIsLocked"),
        Helper::rest,
    );
    on(
        &user.system,
        ns_string!("com.apple.screenIsUnlocked"),
        Helper::wake,
    );
}

/// Whether the screen is locked or dark, or belongs to another user.
pub fn nobody_there() -> bool {
    // None means there is no screen at all, as over SSH.
    CGDisplayIsAsleep(CGMainDisplayID())
        || CGSessionCopyCurrentDictionary().is_none_or(|s| is_locked_or_hidden(&s))
}

fn is_locked_or_hidden(session: &CFDictionary) -> bool {
    // SAFETY: the system documents text as keys, and any value is a CFType.
    let session = unsafe { session.cast_unchecked::<CFString, CFType>() };
    let is = |key| {
        let value = session.get(&CFString::from_static_str(key));
        value
            .and_then(|v| v.downcast::<CFBoolean>().ok())
            .map(|b| b.as_bool())
    };
    is("CGSSessionScreenIsLocked") == Some(true) || is("kCGSSessionOnConsoleKey") == Some(false)
}

/// The memory this process costs.
fn footprint() -> u64 {
    // SAFETY: the call fills in a struct of the type it expects, and zeroes are
    // a valid value for it.
    unsafe {
        let mut info: libc::rusage_info_v4 = std::mem::zeroed();
        let to = (&raw mut info).cast();
        libc::proc_pid_rusage(libc::getpid(), libc::RUSAGE_INFO_V4, to);
        info.ri_phys_footprint
    }
}

/// A change that has not been reported yet.
struct Fresh {
    count: u64,
    /// The last look before it.
    since: Duration,
    noticed: Duration,
    /// What was there at the last look, if that was anything.
    names: Option<Names>,
    empty_looks: usize,
}

struct Helper {
    setup: Setup,
    queue: Queue,
    alarm: Alarm,
    access: Access,
    /// As the app last left it, and kept up to date.
    start: Start,
    /// None while paused.
    next_look: Option<Duration>,
    fresh: Option<Fresh>,
    /// Writes that came too late. They are answered after the change that beat
    /// them has been reported.
    owed: Vec<u64>,
    resting: bool,
    presence_checked: Duration,
    /// The footprint at the start.
    small: u64,
    grown: bool,
    last_order: Duration,
}

impl Helper {
    fn turn(&mut self) {
        loop {
            // Not in the condition, which would hold the lock.
            let next = self.queue.lock().unwrap().pop_front();
            let Some((order, content)) = next else { break };
            self.obey(order, content);
            self.last_order = now();
            self.grown = footprint() > self.small + GROWN;
        }
        if self.next_look.is_some_and(|at| now() >= at) {
            self.look();
        }
        self.set_alarm();
    }

    fn set_alarm(&self) {
        let at = if self.grown && self.fresh.is_none() && self.owed.is_empty() {
            let spare = self.last_order + SPARE_MOMENT;
            if now() >= spare {
                tell(
                    &News::Leaving {
                        last_look: self.start.last_look,
                    },
                    &[],
                );
                leave();
            }
            Some(self.next_look.map_or(spare, |at| at.min(spare)))
        } else {
            self.next_look
        };
        self.alarm.ring_in(at.map(|at| at.saturating_sub(now())));
        // One that came in just now has set the alarm before we did.
        if !self.queue.lock().unwrap().is_empty() {
            self.alarm.ring_in(Some(Duration::ZERO));
        }
    }

    fn obey(&mut self, order: Order, content: Vec<(Format, Vec<u8>)>) {
        match order {
            Order::Start(s) => {
                self.start = s;
                self.next_look = self.start.wants_looks().then(now);
            }
            Order::Activity(a) => {
                let was = std::mem::replace(&mut self.start.activity, a);
                if a == Activity::Paused {
                    self.start.seen = None;
                    self.fresh = None;
                    self.settle_debts();
                }
                if !self.start.wants_looks() {
                    self.next_look = None;
                } else if was != a {
                    // The wait under way was chosen for how it was before.
                    self.look_soon();
                }
            }
            Order::WatchAccess(on) => {
                self.start.watch_access = on;
                if self.start.wants_looks() {
                    self.look_soon();
                } else {
                    self.next_look = None;
                }
            }
            Order::Read {
                call,
                at,
                want,
                max_bytes,
            } => self.read(call, at, &want, max_bytes),
            Order::Write {
                call, id, expected, ..
            } => self.write(call, id, expected, content),
            Order::Paste { call, max_bytes } => self.paste(call, max_bytes),
            Order::Copy { call, secret, .. } => self.copy(call, secret, content),
        }
    }

    // Looking

    fn count(&self) -> u64 {
        self.setup.pasteboard.changeCount() as u64
    }

    fn names(&self) -> Names {
        let all = self.setup.pasteboard.types().unwrap_or_default();
        Names::new(all.iter().map(|t| t.to_string()))
    }

    fn text(&self, name: &str) -> Option<String> {
        self.setup
            .pasteboard
            .stringForType(&NSString::from_str(name))
            .map(|s| s.to_string())
    }

    /// Tries more than once, unless something newer is there.
    fn patiently<T>(&self, g: Generation, mut read: impl FnMut() -> Option<T>) -> Option<T> {
        for wait in AGAIN {
            let got = read();
            if got.is_some() || self.count() != g.0 {
                return got;
            }
            std::thread::sleep(wait);
        }
        read()
    }

    /// The clip's ID, if it is ours, and the app it came from, if that says so.
    ///
    /// These have to be read. That could bring up the system's question, fetch
    /// something private from another device, or never return. So not without
    /// need, and only while the app watches how long it takes.
    fn markers(&self, g: Generation, names: &Names) -> (Option<ClipId>, Option<String>) {
        let any = names.has_clip_id || names.has_source;
        let may_ask = self.access == Access::Allowed && self.start.stuck != Some(g);
        if !any || !may_ask || names.flags != Flags::default() {
            return (None, None);
        }
        tell(&News::Asking(Some(g)), &[]);
        let read = |there: bool, name| {
            let text = there
                .then(|| self.patiently(g, || self.text(name)))
                .flatten();
            text.filter(|s| !s.is_empty())
        };
        let id = read(names.has_clip_id, names::CLIP_ID).and_then(|s| ClipId::from_hex(&s));
        let source = read(names.has_source, names::SOURCE);
        tell(&News::Asking(None), &[]);
        (id, source)
    }

    fn look(&mut self) {
        let t = now();
        if self.start.watch_access {
            self.check_access();
        }
        if self.start.activity == Activity::Paused {
            self.still_here(t);
            self.next_look = Some(t + ACCESS);
            return;
        }
        // What is there when watching begins is always wanted, and so is the
        // end of what was begun.
        let must = self.start.seen.is_none() || self.fresh.is_some() || !self.owed.is_empty();
        if !must && self.setup.every.is_none() && self.check_presence(t) {
            self.next_look = Some(t + RESTING);
            return;
        }
        self.still_here(t);
        let count = self.count();
        let since = std::mem::replace(&mut self.start.last_look, t);
        let known = self.start.seen == Some(Generation(count));
        // Some apps take a second or more between clearing and writing.
        let more =
            known && self.start.filled < Filled::Known && self.names().filled > self.start.filled;
        match &mut self.fresh {
            Some(f) if f.count != count => {
                (f.count, f.names, f.empty_looks) = (count, None, 0);
            }
            Some(_) => {}
            None if known && !more => return self.pace(t),
            None => {
                self.fresh = Some(Fresh {
                    count,
                    since,
                    noticed: t,
                    names: None,
                    empty_looks: 0,
                });
            }
        }
        self.settle(t);
    }

    /// Waits until the app that is copying seems to be done.
    fn settle(&mut self, t: Duration) {
        let names = self.names();
        let first = self.start.seen.is_none();
        let Some(f) = &mut self.fresh else { return };
        if names.filled < Filled::Known {
            // What was there when we began to look is rarely half written.
            let looks = if first { 3 } else { EMPTY_WAITS.len() };
            if f.empty_looks < looks {
                self.next_look = Some(t + EMPTY_WAITS[f.empty_looks]);
                f.empty_looks += 1;
                return;
            }
        } else if f.names.as_ref() != Some(&names) && t < f.noticed + LONG_ENOUGH {
            f.names = Some(names);
            self.next_look = Some(t + SETTLE);
            return;
        }
        self.report(names);
    }

    fn report(&mut self, names: Names) {
        self.check_access();
        let Some(f) = &self.fresh else { return };
        let (g, since, noticed) = (Generation(f.count), f.since, f.noticed);
        let (own_clip, source_app) = self.markers(g, &names);
        if self.count() != g.0 {
            self.next_look = Some(now());
            return;
        }
        let t = now();
        self.start.filled = names.filled;
        let snapshot = Snapshot {
            generation: g,
            empty: names.filled == Filled::Empty,
            formats: names.formats,
            flags: names.flags,
            own_clip,
            source_app: source_app.or_else(front_app),
            age_at_most: if noticed.saturating_sub(since) > LONG_GAP {
                t.saturating_sub(since)
            } else {
                Duration::ZERO
            },
            since_input: Some(match self.setup.every {
                Some(_) => Duration::ZERO,
                None => (self.setup.user.input)().since_press,
            }),
        };
        self.fresh = None;
        let first = self.start.seen.replace(g).is_none();
        tell(
            &if first {
                News::Current(snapshot)
            } else {
                News::Changed(snapshot)
            },
            &[],
        );
        self.settle_debts();
        self.pace(t);
    }

    /// Chooses when to look next.
    fn pace(&mut self, looked: Duration) {
        let by_hands = pace::interval(self.start.activity, (self.setup.user.input)());
        let mut wait = self.setup.every.filter(|_| by_hands.is_some()).or(by_hands);
        if self.start.watch_access {
            wait = Some(wait.map_or(ACCESS, |w| w.min(ACCESS)));
        }
        self.next_look = wait.map(|w| looked + w);
    }

    fn settle_debts(&mut self) {
        for call in std::mem::take(&mut self.owed) {
            let result = Ok(WriteOutcome::Superseded);
            tell(
                &News::Written {
                    call,
                    result,
                    covered: false,
                },
                &[],
            );
        }
    }

    fn still_here(&self, t: Duration) {
        if t >= TOLD.get() + SAY_SO {
            tell(&News::Alive, &[]);
        }
    }

    fn check_access(&mut self) {
        let access = (self.setup.access)(&self.setup.pasteboard);
        if access != self.access {
            self.access = access.clone();
            tell(&News::Access(access), &[]);
        }
    }

    // Who is there

    /// True if there is no point in looking.
    fn check_presence(&mut self, t: Duration) -> bool {
        let due =
            t >= self.presence_checked + PRESENCE && (self.setup.user.input)().since_any > PRESENCE;
        if self.resting || due {
            self.presence_checked = t;
            self.set_resting((self.setup.user.away)());
        }
        self.resting
    }

    fn set_resting(&mut self, resting: bool) {
        if std::mem::replace(&mut self.resting, resting) != resting {
            tell(&News::Resting(resting.then_some(self.start.last_look)), &[]);
        }
    }

    fn rest(&mut self) {
        if self.setup.every.is_some() {
            return;
        }
        self.set_resting(true);
        // Often this comes a moment before the system itself says that nobody is
        // there, so don't ask it right away.
        if self.next_look.is_some() && self.fresh.is_none() && self.owed.is_empty() {
            self.next_look = Some(now() + RESTING);
            self.set_alarm();
        }
    }

    fn wake(&mut self) {
        self.set_resting(false);
        self.presence_checked = now();
        self.look_soon();
        self.turn();
    }

    fn app_switched(&mut self) {
        if self.start.activity == Activity::Active && !self.resting {
            self.look_soon();
            self.turn();
        }
    }

    /// At the next turn, unless a change is being given time to settle.
    fn look_soon(&mut self) {
        if self.start.activity != Activity::Paused && self.fresh.is_some() {
            return;
        }
        self.next_look = self.start.wants_looks().then(now);
    }

    // Reading and writing

    fn read(&mut self, call: u64, at: Generation, want: &[Format], max_bytes: u64) {
        let mut tiff = false;
        let found = self.fetch(at, want, max_bytes, &mut tiff);
        if found == Err(ReadError::Changed) {
            self.look_soon();
        }
        let sizes = found
            .as_ref()
            .map(|all| all.iter().map(|(f, d)| (*f, d.len() as u64)).collect());
        // SAFETY: nobody changes the data while it is being sent.
        let content = found
            .iter()
            .flatten()
            .map(|(_, d)| unsafe { d.as_bytes_unchecked() });
        let content: Vec<_> = content.collect();
        tell(
            &News::Read {
                call,
                result: sizes.map_err(|e| *e),
                tiff,
            },
            &content,
        );
    }

    fn fetch(
        &mut self,
        at: Generation,
        want: &[Format],
        max_bytes: u64,
        tiff: &mut bool,
    ) -> Result<Vec<(Format, Retained<NSData>)>, ReadError> {
        self.check_access();
        if self.access != Access::Allowed {
            return Err(ReadError::Denied);
        }
        if self.count() != at.0 {
            return Err(ReadError::Changed);
        }
        let data = |name: &str| self.setup.pasteboard.dataForType(&NSString::from_str(name));
        // An app may add a marker after the text, and it means the same then.
        let private = |n: &Names| n.flags != Flags::default();
        let offered = self.names();
        if private(&offered) {
            return Err(ReadError::Gone);
        }
        let mut found = Vec::new();
        for &f in want.iter().filter(|f| offered.formats.contains(f)) {
            let Some(mut name) = names::of(f) else {
                continue;
            };
            // Asked for a TIFF that nobody offered, the system makes one up.
            if f == Format::Png && !offered.has_png {
                (name, *tiff) = (names::TIFF, true);
            }
            let d = self.patiently(at, || data(name));
            let Some(d) = d.filter(|d| !d.is_empty()) else {
                continue;
            };
            if f == Format::Png && *tiff && d.len() as u64 > TIFF_MAX {
                return Err(ReadError::TooLarge);
            }
            found.push((f, d));
        }
        if self.count() != at.0 {
            return Err(ReadError::Changed);
        }
        if found.is_empty() || private(&self.names()) {
            return Err(ReadError::Gone);
        }
        // How large a TIFF will be as PNG remains to be seen.
        fit(&mut found, max_bytes, |(f, d)| {
            if *f == Format::Png && *tiff {
                0
            } else {
                d.len()
            }
        })?;
        Ok(found)
    }

    fn write(
        &mut self,
        call: u64,
        id: ClipId,
        expected: Generation,
        content: Vec<(Format, Vec<u8>)>,
    ) {
        let answer = |result| {
            tell(
                &News::Written {
                    call,
                    result,
                    covered: false,
                },
                &[],
            )
        };
        if content
            .iter()
            .all(|(f, b)| names::of(*f).is_none() || b.is_empty())
        {
            return answer(Err(WriteError("there is nothing to write".into())));
        }
        let item = NSPasteboardItem::new();
        if !fill(&item, id, content) {
            return answer(Err(WriteError("the pasteboard refused a format".into())));
        }
        // With everything ready, there is as little time as possible between
        // this and the write.
        let before = self.count();
        if expected.0 != before {
            // The helper before this one may have done it and died before it
            // could say so.
            self.check_access();
            if self.markers(Generation(before), &self.names()).0 == Some(id) {
                return answer(Ok(self.wrote(before)));
            }
            return self.too_late(call, before);
        }
        let board = &self.setup.pasteboard;
        let count =
            board.prepareForNewContentsWithOptions(NSPasteboardContentsOptions::CurrentHostOnly);
        // Then somebody copied since the count above. That is gone now and can't
        // be brought back. Ours is better than nothing, so go on.
        let covered = count as u64 != before + 1;
        let done = board.writeObjects(&NSArray::from_retained_slice(&[
            ProtocolObject::from_retained(item),
        ]));
        let mut last = self.count();
        // If it failed because somebody copied, the number may take a moment to
        // show it.
        for _ in 0..20 {
            if done || last != count as u64 {
                break;
            }
            std::thread::sleep(ms(1));
            last = self.count();
        }
        if last != count as u64 {
            // Somebody took over while we were writing, and theirs is intact.
            self.too_late(call, last);
        } else if done {
            let result = Ok(self.wrote(count as u64));
            tell(
                &News::Written {
                    call,
                    result,
                    covered,
                },
                &[],
            );
        } else {
            answer(Err(WriteError("the pasteboard refused the clip".into())));
        }
    }

    fn paste(&mut self, call: u64, max_bytes: u64) {
        self.check_access();
        let text = if self.access == Access::Allowed {
            self.text(names::TEXT)
                .filter(|t| !t.is_empty())
                .ok_or(ReadError::Gone)
        } else {
            Err(ReadError::Denied)
        };
        let text = text.and_then(|t| {
            if t.len() as u64 > max_bytes {
                Err(ReadError::TooLarge)
            } else {
                Ok(t)
            }
        });
        let result = text
            .as_ref()
            .map(|t| vec![(Format::Text, t.len() as u64)])
            .map_err(|e| *e);
        let content: Vec<_> = text.iter().map(|t| t.as_bytes()).collect();
        tell(
            &News::Read {
                call,
                result,
                tiff: false,
            },
            &content,
        );
    }

    fn copy(&mut self, call: u64, secret: bool, content: Vec<(Format, Vec<u8>)>) {
        let item = NSPasteboardItem::new();
        let set = |name: &str, bytes: Vec<u8>| {
            item.setData_forType(&NSData::from_vec(bytes), &NSString::from_str(name))
        };
        let mut good = set(names::SOURCE, BUNDLE_ID.into());
        for (_, text) in content {
            good &= set(names::TEXT, text);
        }
        let board = &self.setup.pasteboard;
        if secret {
            good &= set(names::CONCEALED, b"1".into());
        }
        if good {
            // A secret should not go on to other devices through Apple either.
            let options = if secret {
                NSPasteboardContentsOptions::CurrentHostOnly
            } else {
                NSPasteboardContentsOptions::empty()
            };
            board.prepareForNewContentsWithOptions(options);
            let item = ProtocolObject::from_retained(item);
            good = board.writeObjects(&NSArray::from_retained_slice(&[item]));
        }
        let failed = || WriteError("the pasteboard refused the text".into());
        tell(
            &News::Copied {
                call,
                result: good.then_some(()).ok_or_else(failed),
            },
            &[],
        );
        // It is news like any other copy.
        self.look_soon();
    }

    /// The user's own copy wins. The app hears about that copy first.
    fn too_late(&mut self, call: u64, count: u64) {
        self.owed.push(call);
        let known = self.start.seen == Some(Generation(count));
        if known || self.start.activity == Activity::Paused {
            return self.settle_debts();
        }
        self.look_soon();
    }

    /// Our own writes are no news, unless nobody has been told anything yet.
    fn wrote(&mut self, count: u64) -> WriteOutcome {
        let g = Generation(count);
        self.fresh = None;
        self.start.filled = Filled::Known;
        self.start.last_look = now();
        self.start.seen = self.start.seen.map(|_| g);
        self.settle_debts();
        WriteOutcome::Written(g)
    }
}

impl Start {
    pub(super) fn wants_looks(&self) -> bool {
        self.activity != Activity::Paused || self.watch_access
    }
}

/// Everything that goes on the pasteboard for one clip, all of it finished, so
/// that pasting never has to wait for us.
fn fill(item: &NSPasteboardItem, id: ClipId, content: Vec<(Format, Vec<u8>)>) -> bool {
    let set = |name: &str, bytes: Vec<u8>| {
        item.setData_forType(&NSData::from_vec(bytes), &NSString::from_str(name))
    };
    let address = content
        .iter()
        .find(|(f, b)| *f == Format::Text && is_web_address(b));
    let address = address.map(|(_, b)| b.clone());
    let mut good = true;
    for (f, bytes) in content {
        let Some(name) = names::of(f) else { continue };
        good &= set(
            name,
            if f == Format::Html {
                names::with_charset(&bytes)
            } else {
                bytes
            },
        );
    }
    if let Some(a) = address {
        good &= set(names::URL, a);
    }
    good && set(names::CLIP_ID, id.to_hex().into_bytes()) && set(names::SOURCE, BUNDLE_ID.into())
}

/// How we introduce ourselves to other clipboard tools.
const BUNDLE_ID: &str = "app.clipsync";

/// Whoever is in front has most likely made the copy.
fn front_app() -> Option<String> {
    Some(
        NSWorkspace::sharedWorkspace()
            .frontmostApplication()?
            .bundleIdentifier()?
            .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reading in any other state would bring up the system's question.
    #[test]
    fn only_always_allow_allows() {
        use NSPasteboardAccessBehavior as Setting;
        assert_eq!(access_of(Setting::AlwaysAllow), Access::Allowed);
        assert_eq!(access_of(Setting::AlwaysDeny), Access::Denied);
        assert_eq!(access_of(Setting::Ask), Access::NeedsUser);
        assert_eq!(access_of(Setting::Default), Access::NeedsUser);
        assert_eq!(access_of(Setting(99)), Access::NeedsUser);
    }

    #[test]
    fn a_locked_or_hidden_session_has_nobody() {
        let hidden = |all: &[(&'static str, bool)]| {
            let keys: Vec<_> = all
                .iter()
                .map(|(k, _)| CFString::from_static_str(k))
                .collect();
            let keys: Vec<&CFString> = keys.iter().map(|k| &**k).collect();
            let values: Vec<_> = all.iter().map(|(_, v)| CFBoolean::new(*v)).collect();
            is_locked_or_hidden(CFDictionary::from_slices(&keys, &values).as_opaque())
        };
        let (locked, in_front) = ("CGSSessionScreenIsLocked", "kCGSSessionOnConsoleKey");
        assert!(!hidden(&[(in_front, true)]));
        assert!(!hidden(&[(in_front, true), (locked, false)]));
        assert!(hidden(&[(in_front, true), (locked, true)]));
        assert!(hidden(&[(in_front, false)]));
        assert!(!hidden(&[]));
    }
}
