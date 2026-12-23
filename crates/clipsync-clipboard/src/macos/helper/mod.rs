//! The helper process. Everything about the pasteboard happens on its main
//! thread, because AppKit crashes when two threads read one. A read can hang for
//! two minutes if another app doesn't answer, and then the app kills this whole
//! process and starts another.

pub mod alarm;
pub mod image;
mod looking;
pub mod pace;
mod presence;
mod reading;
#[cfg(test)]
mod tests;
mod writing;

pub use presence::nobody_there;

use self::{alarm::Alarm, pace::Input};
use crate::macos::{
    names::{self, Filled, Names},
    now,
    wire::{self, News, Order, Start},
};
use crate::*;
use looking::PendingChange;
use objc2::rc::{Retained, autoreleasepool};
use objc2_app_kit::{NSPasteboard, NSPasteboardAccessBehavior, NSWorkspace};
use objc2_core_foundation::CFRunLoop;
use objc2_foundation::{NSDistributedNotificationCenter, NSNotificationCenter, NSString};
use presence::{PRESENCE_INTERVAL, watch_the_user};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    fs::File,
    io,
    os::fd::FromRawFd,
    sync::{Arc, Mutex},
};

/// AppKit never gives back the memory of a large clip. So this process ends
/// once it has grown by that much and has had nothing to do for a moment.
const GROWTH_LIMIT: u64 = 5 << 20;

const SPARE_MOMENT: Duration = ms(1000);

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
    static LAST_SENT: Cell<Duration> = const { Cell::new(Duration::ZERO) };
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
    let alarm = Alarm::new(|| with_helper(Helper::turn));
    let t = now();
    let access = (setup.access)(&setup.pasteboard);
    send(News::Ready(access.clone()));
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
        pending: None,
        late_writes: Vec::new(),
        resting: false,
        // The one before may have been replaced while the screen was locked.
        presence_checked: t.saturating_sub(PRESENCE_INTERVAL),
        first_footprint: footprint(),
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
    exit_now()
}

fn with_helper(f: impl FnOnce(&mut Helper)) {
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
    exit_now();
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
    exit_now();
}

/// At once, whatever the main thread is waiting for.
fn exit_now() -> ! {
    // SAFETY: it only ends the process. Nothing here needs cleaning up.
    unsafe { libc::_exit(0) }
}

fn send(news: News) {
    send_with(&news, &[]);
}

fn send_with(news: &News, content: &[&[u8]]) {
    // Without the buffer that Rust puts in front, which looks for line ends.
    // SAFETY: standard output is open for as long as this process runs, and
    // never closed here.
    let mut out = std::mem::ManuallyDrop::new(unsafe { File::from_raw_fd(libc::STDOUT_FILENO) });
    if wire::send(&mut *out, news, content).is_err() {
        exit_now();
    }
    LAST_SENT.set(now());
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

struct Helper {
    setup: Setup,
    queue: Queue,
    alarm: Alarm,
    access: Access,
    /// As the app last left it, and kept up to date.
    start: Start,
    /// None while paused.
    next_look: Option<Duration>,
    pending: Option<PendingChange>,
    /// Writes that came too late. They are answered after the change that beat
    /// them has been reported.
    late_writes: Vec<u64>,
    resting: bool,
    presence_checked: Duration,
    /// The footprint at the start.
    first_footprint: u64,
    grown: bool,
    last_order: Duration,
}

impl Helper {
    fn turn(&mut self) {
        loop {
            // Not in the condition, which would hold the lock.
            let next = self.queue.lock().unwrap().pop_front();
            let Some((order, content)) = next else { break };
            self.run_order(order, content);
            self.last_order = now();
            self.grown = footprint() > self.first_footprint + GROWTH_LIMIT;
        }
        if self.next_look.is_some_and(|at| now() >= at) {
            self.look();
        }
        self.set_alarm();
    }

    fn set_alarm(&self) {
        let at = if self.grown && self.pending.is_none() && self.late_writes.is_empty() {
            let spare = self.last_order + SPARE_MOMENT;
            if now() >= spare {
                send(News::Leaving {
                    last_look: self.start.last_look,
                });
                exit_now();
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

    fn run_order(&mut self, order: Order, content: Vec<(Format, Vec<u8>)>) {
        match order {
            Order::Start(s) => {
                self.start = s;
                self.next_look = self.start.wants_looks().then(now);
            }
            Order::Activity(a) => {
                let was = std::mem::replace(&mut self.start.activity, a);
                if a == Activity::Paused {
                    self.start.seen = None;
                    self.pending = None;
                    self.answer_late_writes();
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

    fn check_access(&mut self) {
        let access = (self.setup.access)(&self.setup.pasteboard);
        if access != self.access {
            self.access = access.clone();
            send(News::Access(access));
        }
    }
}

impl Start {
    pub(super) fn wants_looks(&self) -> bool {
        self.activity != Activity::Paused || self.watch_access
    }
}

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}
