//! The thread that does everything with the clipboard. It waits for the desktop,
//! for orders and for every pipe at once, and never for one of them alone.
//!
//! Many things need an answer from the desktop first. It answers in the order in
//! which it was asked, so `steps` holds what to do with each answer.

mod pasting;
mod protocol;
mod reading;
mod selection;
mod writing;

pub(super) use writing::{Content, no_desktop};

use super::pipes::Incoming;
use crate::*;
use pasting::Pastes;
use protocol::{Device, Global, Manager, Source, first_seat};
use reading::{Read, ReadAnswer};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use selection::{Arriving, Owed, Selection};
use std::{
    collections::VecDeque,
    io,
    os::{fd::OwnedFd, unix::net::UnixStream},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{Receiver, Sender},
    },
    time::Instant,
};
use wayland_client::{
    Connection, EventQueue, QueueHandle, backend::WaylandError, protocol::wl_registry::WlRegistry,
};
use writing::{CopyAnswer, Own, Write, WriteAnswer};

/// What people are told if there is no clipboard for us.
const NO_WAYLAND: &str = "This needs a Wayland desktop. X11 isn't supported yet.";
const NO_PROTOCOL: &str = "This desktop doesn't let apps use the clipboard in the background. \
                           GNOME isn't supported yet.";
const GONE: &str = "The connection to the desktop was lost.";

pub enum Order {
    Subscribe(EventSink),
    Activity(Activity),
    Read {
        at: Generation,
        want: Vec<Format>,
        limits: Limits,
        answer: ReadAnswer,
    },
    /// The text that is there now, private or not.
    Paste {
        limits: Limits,
        answer: ReadAnswer,
    },
    Write {
        content: Content,
        expected: Generation,
        until: Instant,
        answer: WriteAnswer,
    },
    Copy {
        content: Content,
        answer: CopyAnswer,
    },
    Stop,
}

pub struct Setup {
    pub desktop: io::Result<UnixStream>,
    /// Use `wlr-data-control` even if there is something newer.
    pub older_protocol: bool,
    pub orders: Receiver<Order>,
    /// Readable when there are orders.
    pub wake: Arc<OwnedFd>,
    pub access: Arc<Mutex<Access>>,
    /// Closed once it is known whether the clipboard can be used.
    pub starting: Sender<()>,
}

/// What to do when the desktop has answered, which it does once it has dealt
/// with everything before.
enum Step {
    /// We know what the desktop has.
    Bind(WlRegistry),
    /// We know what is on the clipboard.
    Begin,
    /// We know what was copied before we were to watch.
    Watch,
    Read(Read),
    Paste {
        limits: Limits,
        answer: ReadAnswer,
    },
    Write(Write),
    /// A write that was taken back. Its answer still comes.
    NoWrite,
    Written {
        source: Source,
        expected: Generation,
        answer: WriteAnswer,
    },
    Copied(CopyAnswer),
}

struct Desktop {
    connection: Connection,
    queue: QueueHandle<State>,
    /// None until we know what the desktop has.
    clipboard: Option<(Manager, Device)>,
}

struct State {
    /// None if there is none that we can use.
    desktop: Option<Desktop>,
    older_protocol: bool,
    access: Arc<Mutex<Access>>,
    /// Closed only when `access` says how things stand, as somebody waits for that.
    starting: Option<Sender<()>>,
    /// Only until we have picked from them.
    globals: Option<Vec<Global>>,
    steps: VecDeque<Step>,
    sink: Option<EventSink>,
    activity: Activity,
    owed: Option<Owed>,
    arriving: Vec<Arriving>,
    there: Selection,
    own: Option<Own>,
    late_writes: Vec<WriteAnswer>,
    reads: Vec<Read>,
    pastes: Pastes,
    stopped: bool,
}

pub fn run(setup: Setup) {
    let mut state = State {
        desktop: None,
        older_protocol: setup.older_protocol,
        access: setup.access,
        starting: Some(setup.starting),
        globals: Some(Vec::new()),
        steps: VecDeque::new(),
        sink: None,
        activity: Activity::Active,
        owed: None,
        arriving: Vec::new(),
        there: Selection::empty(Generation(1)),
        own: None,
        late_writes: Vec::new(),
        reads: Vec::new(),
        pastes: Pastes::default(),
        stopped: false,
    };
    let connection = setup.desktop.ok().map(Connection::from_socket);
    let mut events = None;
    match connection {
        Some(Ok(connection)) => events = Some(state.meet(connection)),
        _ => state.lose_desktop(NO_WAYLAND),
    }
    while !state.stopped {
        events.take_if(|_| state.desktop.is_none());
        let has_orders = state.wait(events.as_ref(), &setup.wake);
        // Before the orders, as one may be to stop. A paste that is left in the
        // queue would keep its pipe open for ever.
        if let Some(queue) = events.as_mut().filter(|_| state.desktop.is_some())
            && queue.dispatch_pending(&mut state).is_err()
        {
            state.lose_desktop(GONE);
        }
        if has_orders {
            // One number for however many there are.
            let _ = rustix::io::read(&setup.wake, &mut [0; 8]);
            for order in setup.orders.try_iter() {
                state.follow(order);
            }
        }
    }
}

impl State {
    fn meet(&mut self, connection: Connection) -> EventQueue<Self> {
        let events = connection.new_event_queue();
        let queue = events.handle();
        let registry = connection.display().get_registry(&queue, ());
        self.desktop = Some(Desktop {
            connection,
            queue,
            clipboard: None,
        });
        self.after_what_happened(Step::Bind(registry));
        events
    }

    /// Waits until something can go on, and lets it. True if there are orders.
    fn wait(&mut self, events: Option<&EventQueue<Self>>, wake: &OwnedFd) -> bool {
        let mut wanted = PollFlags::IN;
        let mut guard = None;
        if let Some(events) = events {
            match events.flush() {
                Ok(()) => {}
                Err(WaylandError::Io(e)) if e.kind() == io::ErrorKind::WouldBlock => {
                    wanted |= PollFlags::OUT;
                }
                Err(_) => {
                    self.lose_desktop(GONE);
                    return false;
                }
            }
            guard = events.prepare_read();
            if guard.is_none() {
                // There are more events already.
                return false;
            }
        }
        let markers = self.there.pipe().map(Incoming::end);
        let reads = self.reading_pipes().map(Incoming::end);
        let coming = markers.into_iter().chain(reads);
        let mut all = vec![PollFd::new(wake, PollFlags::IN)];
        all.extend(coming.map(|p| PollFd::new(p, PollFlags::IN)));
        all.extend(self.pastes.ends().map(|p| PollFd::new(p, PollFlags::OUT)));
        if let Some(g) = &guard {
            all.push(PollFd::from_borrowed_fd(g.connection_fd(), wanted));
        }
        let left = self.deadline().map(|d| {
            let left = d.saturating_duration_since(Instant::now());
            Timespec {
                tv_sec: left.as_secs() as i64,
                tv_nsec: left.subsec_nanos().into(),
            }
        });
        let found = poll(&mut all, left.as_ref());
        // What was asked for says nothing if it failed.
        let is_ready = |p: &PollFd| found.is_ok() && !p.revents().is_empty();
        let ready: Vec<_> = all.iter().map(is_ready).collect();
        drop(all);

        let mut rest = &ready[1..];
        let mut next = |n: usize| {
            let (these, others) = rest.split_at(n);
            rest = others;
            these
        };
        let markers = next(usize::from(self.there.pipe().is_some()));
        let reads = next(self.reads.len());
        let pastes = next(self.pastes.ends().count());
        let desktop = next(usize::from(guard.is_some()));
        // The desktop first. If it has gone, so has the rest.
        if desktop == [true] && guard.is_some_and(|g| has_ended(&g.read())) {
            self.lose_desktop(GONE);
            return ready[0];
        }
        self.pastes.advance(pastes);
        self.advance_reads(reads);
        self.advance_markers(markers == [true]);
        ready[0]
    }

    fn deadline(&self) -> Option<Instant> {
        let all = [
            self.there.deadline(),
            self.reading_deadline(),
            self.pastes.deadline(),
        ];
        all.into_iter().flatten().min()
    }

    fn follow(&mut self, order: Order) {
        match order {
            Order::Subscribe(sink) => {
                self.sink = Some(sink);
                self.begin_watching();
                // The app may have asked for the access before it was lost, and
                // nobody was listening then.
                if self.desktop.is_none() {
                    self.emit(Event::AccessChanged(self.access()));
                }
            }
            Order::Activity(a) => {
                let before = std::mem::replace(&mut self.activity, a);
                if a == Activity::Paused {
                    self.owed = None;
                    self.answer_late_writes();
                    self.take_back_writes(|_| true);
                    self.give_up_reads(ReadError::Changed);
                } else if before == Activity::Paused {
                    self.begin_watching();
                }
            }
            Order::Read {
                at,
                want,
                limits,
                answer,
            } => self.read(at, &want, limits, answer),
            Order::Paste { limits, answer } => {
                self.after_what_happened(Step::Paste { limits, answer });
            }
            Order::Write {
                content,
                expected,
                until,
                answer,
            } => {
                // Or a desktop that hangs would have us keep every clip that comes.
                self.take_back_writes(|w| w.until <= Instant::now());
                self.after_what_happened(Step::Write(Write {
                    content,
                    expected,
                    until,
                    answer,
                }));
            }
            Order::Copy { content, answer } => self.copy(content, answer),
            Order::Stop => self.stopped = true,
        }
    }

    /// News of an older copy may still be on its way, and would pass for a new one.
    fn begin_watching(&mut self) {
        if self.desktop.is_some() {
            self.after_what_happened(Step::Watch);
        } else {
            self.tell_what_is_there();
        }
    }

    fn tell_what_is_there(&mut self) {
        self.owed = Some(Owed::Current);
        self.tell();
    }

    /// Does this once we know everything that the desktop knows by now.
    fn after_what_happened(&mut self, step: Step) {
        let Some(d) = &self.desktop else {
            return give_up(step);
        };
        d.connection.display().sync(&d.queue, ());
        self.steps.push_back(step);
    }

    fn on_answer(&mut self) {
        match self.steps.pop_front() {
            Some(Step::Bind(registry)) => self.bind(&registry),
            Some(Step::Begin) => {
                self.set_access(Access::Allowed);
                self.starting = None;
                self.tell();
            }
            Some(Step::Watch) => self.tell_what_is_there(),
            Some(Step::Read(read)) => self.finish_read(read),
            Some(Step::Paste { limits, answer }) => {
                self.start_read(&[Format::Text], limits, answer);
            }
            Some(Step::Write(w)) => self.write_now(w),
            Some(Step::Written {
                source,
                expected,
                answer,
            }) => self.finish_write(&source, expected, answer),
            Some(Step::Copied(answer)) => _ = answer.send(Ok(())),
            Some(Step::NoWrite) | None => {}
        }
    }

    fn bind(&mut self, registry: &WlRegistry) {
        let all = self.globals.take().unwrap_or_default();
        let Some(d) = &mut self.desktop else { return };
        let manager = Manager::bind(registry, &all, self.older_protocol, &d.queue);
        let seat = first_seat(registry, &all, &d.queue);
        let (Some(manager), Some(seat)) = (manager, seat) else {
            return self.lose_desktop(NO_PROTOCOL);
        };
        let device = manager.device(&seat, &d.queue);
        d.clipboard = Some((manager, device));
        self.after_what_happened(Step::Begin);
    }

    fn is_starting(&self) -> bool {
        self.starting.is_some()
    }

    /// For good. A desktop that comes back is another session, and starts its
    /// programs anew.
    fn lose_desktop(&mut self, why: &str) {
        if self.desktop.take().is_none() && !self.is_starting() {
            return;
        }
        self.replace(Selection::empty(Generation(self.there.generation.0 + 1)));
        self.arriving.clear();
        self.own = None;
        for step in std::mem::take(&mut self.steps) {
            if let Step::Watch = step {
                self.owed = Some(Owed::Current);
            }
            give_up(step);
        }
        for answer in self.late_writes.drain(..) {
            let _ = answer.send(Err(no_desktop()));
        }
        self.set_access(Access::Unsupported(why.into()));
        self.starting = None;
        self.owed.take_if(|o| *o == Owed::Changed);
        // Somebody may be waiting to hear what is there.
        self.tell();
    }

    fn access(&self) -> Access {
        let access = self.access.lock();
        access.unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn set_access(&mut self, access: Access) {
        let mut known = self.access.lock().unwrap_or_else(PoisonError::into_inner);
        if *known == access {
            return;
        }
        *known = access.clone();
        drop(known);
        self.emit(Event::AccessChanged(access));
    }

    fn emit(&self, e: Event) {
        if let Some(sink) = &self.sink {
            // If the app's code fails at this, it should still hear of the next.
            let _ = catch_unwind(AssertUnwindSafe(|| sink(e)));
        }
    }
}

/// Whether the desktop will never say anything again.
fn has_ended(read: &Result<usize, WaylandError>) -> bool {
    match read {
        Ok(_) => false,
        Err(WaylandError::Io(e)) => e.kind() != io::ErrorKind::WouldBlock,
        Err(WaylandError::Protocol(_)) => true,
    }
}

/// There is no desktop any more that could answer.
fn give_up(step: Step) {
    match step {
        Step::Bind(_) | Step::Begin | Step::Watch | Step::NoWrite => {}
        Step::Read(read) => read.fail(ReadError::Gone),
        Step::Paste { answer, .. } => _ = answer.send(Err(ReadError::Gone)),
        Step::Write(Write { answer, .. }) | Step::Written { answer, .. } => {
            let _ = answer.send(Err(no_desktop()));
        }
        Step::Copied(answer) => _ = answer.send(Err(no_desktop())),
    }
}
