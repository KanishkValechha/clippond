//! What the app knows about the helper and the clipboard.

use super::asking::Answer;
use crate::macos::names::Filled;
use crate::macos::wire::{self, Order, Start};
use crate::macos::{awake, now};
use crate::*;
use std::{
    process::{Child, ChildStdin},
    sync::Arc,
};

/// For the small things that the helper reads by itself.
const ASKING_LIMIT: Duration = Duration::from_secs(2);

/// The system may have to load the helper from a slow disk.
const START_LIMIT: Duration = Duration::from_secs(10);

/// A helper that looks says something at least every other second.
const SILENCE_LIMIT: Duration = Duration::from_secs(5);

/// No two looks are further apart than this, unless the helper says so.
pub(super) const LONGEST_GAP: Duration = Duration::from_millis(2500);

pub(super) struct State {
    pub(super) sink: Option<Arc<EventSink>>,
    pub(super) access: Access,
    pub(super) activity: Activity,
    pub(super) watch_access: bool,
    /// None between one and the next.
    pub(super) helper: Option<Running>,
    pub(super) helpers: u64,
    pub(super) calls: u64,
    /// Whose answer somebody is waiting for. Any other is thrown away.
    pub(super) waiting: Option<u64>,
    pub(super) answer: Option<Answer>,
    /// The last state that was reported. None if the sink has yet to hear what
    /// is on the clipboard, or will have to after a pause.
    pub(super) seen: Option<Generation>,
    /// What was in it.
    pub(super) filled: Filled,
    /// Somebody else's app doesn't hand this one over. Never ask again.
    pub(super) stuck: Option<Generation>,
    /// When the helper last looked, as far as that is known.
    pub(super) last_look: Option<Duration>,
    /// When the helper last said something, or was last given a reason to, by
    /// [`awake`].
    pub(super) last_heard: Duration,
    /// The helper doesn't look, because nobody is at the computer.
    pub(super) resting: bool,
    /// How many copies of others we wrote over.
    pub(super) covered: u64,
    /// We ended this helper because it was late, which says nothing against the
    /// next one.
    pub(super) killed: bool,
    pub(super) closing: bool,
    /// The supervisor is done.
    pub(super) finished: bool,
}

pub(super) struct Running {
    pub(super) number: u64,
    pub(super) child: Child,
    pub(super) input: Arc<ChildStdin>,
    /// It has started, and was told how things stand.
    pub(super) ready: bool,
    /// Somebody is in the middle of a long order. Small ones wait behind it.
    pub(super) sending: bool,
    pub(super) unsent: Vec<Order>,
}

impl State {
    pub(super) fn new() -> Self {
        Self {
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
            last_heard: awake(),
            resting: false,
            covered: 0,
            killed: false,
            closing: false,
            finished: false,
        }
    }

    /// Something small, which always fits in the pipe unless the helper hangs. One
    /// that isn't ready starts out knowing.
    pub(super) fn send(&mut self, order: Order) {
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
    pub(super) fn finish_sending(&mut self, number: u64) {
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
    pub(super) fn deadline(&self, asking: bool, every: Option<Duration>) -> Option<Duration> {
        let limit = match &self.helper {
            Some(h) if !h.ready => START_LIMIT,
            _ if asking => ASKING_LIMIT,
            _ if self.waiting.is_some() || self.resting || !self.start_info().wants_looks() => {
                return None;
            }
            _ => SILENCE_LIMIT + every.unwrap_or_default() * 2,
        };
        Some(self.last_heard + limit)
    }

    pub(super) fn set_seen(&mut self, s: &Snapshot) {
        self.seen = Some(s.generation);
        self.filled = Filled::of(s);
    }

    /// There is no point in looking before anybody listens.
    pub(super) fn activity(&self) -> Activity {
        if self.sink.is_some() {
            self.activity
        } else {
            Activity::Paused
        }
    }

    pub(super) fn start_info(&self) -> Start {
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
