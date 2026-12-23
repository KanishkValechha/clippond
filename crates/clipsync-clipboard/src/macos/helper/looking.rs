//! Noticing that something was copied, once the app that did it is done.

use super::pace;
use super::writing::answer_write;
use super::{Helper, ms, presence::RESTING_INTERVAL, send};
use crate::macos::helper::LAST_SENT;
use crate::macos::{
    names::{self, Filled, Names},
    now,
    wire::News,
};
use crate::*;
use objc2_app_kit::NSWorkspace;

/// The change number moves when an app clears the pasteboard, before it writes
/// anything. What it writes then moves nothing, so whoever stops looking too
/// soon never sees it.
const EMPTY_WAITS: [Duration; 6] = [ms(10), ms(25), ms(50), ms(100), ms(200), ms(400)];

/// If another app copies while we read, the data is gone up to 0.3 ms before the
/// change number moves. Later on, the number tells the two apart.
const RETRIES: [Duration; 4] = [ms(5), ms(10), ms(25), ms(50)];

/// An app may add its formats one by one.
const SETTLE: Duration = ms(20);

/// Report something even if the pasteboard never comes to rest.
const LONG_ENOUGH: Duration = ms(150);

/// A longer gap between two looks than polling explains.
const LONG_GAP: Duration = ms(1500);

/// The app replaces a helper that it hears nothing from. Said only when we are
/// awake anyway.
const KEEPALIVE: Duration = ms(2000);

/// While the user is in System Settings, changing what we may read.
const ACCESS_INTERVAL: Duration = ms(1000);

/// A change that has not been reported yet.
pub(super) struct PendingChange {
    count: u64,
    /// The last look before it.
    since: Duration,
    noticed: Duration,
    /// What was there at the last look, if that was anything.
    names: Option<Names>,
    empty_looks: usize,
}

impl Helper {
    pub(super) fn look(&mut self) {
        let t = now();
        if self.start.watch_access {
            self.check_access();
        }
        if self.start.activity == Activity::Paused {
            self.send_keepalive(t);
            self.next_look = Some(t + ACCESS_INTERVAL);
            return;
        }
        // What is there when watching begins is always wanted, and so is the
        // end of what was begun.
        let must =
            self.start.seen.is_none() || self.pending.is_some() || !self.late_writes.is_empty();
        if !must && self.setup.every.is_none() && self.check_presence(t) {
            self.next_look = Some(t + RESTING_INTERVAL);
            return;
        }
        self.send_keepalive(t);
        let count = self.count();
        let since = std::mem::replace(&mut self.start.last_look, t);
        let known = self.start.seen == Some(Generation(count));
        // Some apps take a second or more between clearing and writing.
        let more =
            known && self.start.filled < Filled::Known && self.names().filled > self.start.filled;
        match &mut self.pending {
            Some(p) if p.count != count => {
                (p.count, p.names, p.empty_looks) = (count, None, 0);
            }
            Some(_) => {}
            None if known && !more => return self.schedule_next_look(t),
            None => {
                self.pending = Some(PendingChange {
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
        let Some(p) = &mut self.pending else { return };
        if names.filled < Filled::Known {
            // What was there when we began to look is rarely half written.
            let looks = if first { 3 } else { EMPTY_WAITS.len() };
            if p.empty_looks < looks {
                self.next_look = Some(t + EMPTY_WAITS[p.empty_looks]);
                p.empty_looks += 1;
                return;
            }
        } else if p.names.as_ref() != Some(&names) && t < p.noticed + LONG_ENOUGH {
            p.names = Some(names);
            self.next_look = Some(t + SETTLE);
            return;
        }
        self.report(names);
    }

    fn report(&mut self, names: Names) {
        self.check_access();
        let Some(p) = &self.pending else { return };
        let (g, since, noticed) = (Generation(p.count), p.since, p.noticed);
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
        self.pending = None;
        let first = self.start.seen.replace(g).is_none();
        send(if first {
            News::Current(snapshot)
        } else {
            News::Changed(snapshot)
        });
        self.answer_late_writes();
        self.schedule_next_look(t);
    }

    /// The clip's ID, if it is ours, and the app it came from, if that says so.
    ///
    /// These have to be read. That could bring up the system's question, fetch
    /// something private from another device, or never return. So not without
    /// need, and only while the app watches how long it takes.
    pub(super) fn markers(&self, g: Generation, names: &Names) -> (Option<ClipId>, Option<String>) {
        let any = names.has_clip_id || names.has_source;
        let may_ask = self.access == Access::Allowed && self.start.stuck != Some(g);
        if !any || !may_ask || names.flags != Flags::default() {
            return (None, None);
        }
        send(News::Asking(Some(g)));
        let read = |there: bool, name| {
            let text = there
                .then(|| self.read_with_retries(g, || self.text(name)))
                .flatten();
            text.filter(|s| !s.is_empty())
        };
        let id = read(names.has_clip_id, names::CLIP_ID).and_then(|s| ClipId::from_hex(&s));
        let source = read(names.has_source, names::SOURCE);
        send(News::Asking(None));
        (id, source)
    }

    /// Tries more than once, unless something newer is there.
    pub(super) fn read_with_retries<T>(
        &self,
        g: Generation,
        mut read: impl FnMut() -> Option<T>,
    ) -> Option<T> {
        for wait in RETRIES {
            let got = read();
            if got.is_some() || self.count() != g.0 {
                return got;
            }
            std::thread::sleep(wait);
        }
        read()
    }

    /// Chooses when to look next.
    fn schedule_next_look(&mut self, looked: Duration) {
        let by_hands = pace::interval(self.start.activity, (self.setup.user.input)());
        let mut wait = self.setup.every.filter(|_| by_hands.is_some()).or(by_hands);
        if self.start.watch_access {
            wait = Some(wait.map_or(ACCESS_INTERVAL, |w| w.min(ACCESS_INTERVAL)));
        }
        self.next_look = wait.map(|w| looked + w);
    }

    /// At the next turn, unless a change is being given time to settle.
    pub(super) fn look_soon(&mut self) {
        if self.start.activity != Activity::Paused && self.pending.is_some() {
            return;
        }
        self.next_look = self.start.wants_looks().then(now);
    }

    pub(super) fn answer_late_writes(&mut self) {
        for call in std::mem::take(&mut self.late_writes) {
            answer_write(call, Ok(WriteOutcome::Superseded));
        }
    }

    fn send_keepalive(&self, t: Duration) {
        if t >= LAST_SENT.get() + KEEPALIVE {
            send(News::Alive);
        }
    }
}

/// Whoever is in front has most likely made the copy.
fn front_app() -> Option<String> {
    Some(
        NSWorkspace::sharedWorkspace()
            .frontmostApplication()?
            .bundleIdentifier()?
            .to_string(),
    )
}
