//! A clipboard held in memory, with the bad manners of real ones on request.

use crate::*;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Instant,
};

#[derive(Clone, Debug, Default)]
pub struct Behaviour {
    /// How long the owning app takes to hand over its data.
    pub read_delay: Duration,
    /// The owning app never answers. Reads end at the caller's time limit.
    pub never_answers: bool,
    /// Another app copies something between the names and the data.
    pub change_before_read: Option<ClipData>,
    /// A clipboard manager rewrites each clip we write.
    pub rewrite: Option<fn(&ClipData) -> ClipData>,
    pub write_fails: bool,
    /// The next write happens, but we are told that it failed, because whoever
    /// did it took too long to say so. Nothing is reported until
    /// [`FakeClipboard::report`].
    pub write_unheard: bool,
    /// How long writing takes.
    pub write_delay: Duration,
    /// The next read or write panics.
    pub panics: bool,
}

struct State {
    generation: u64,
    data: ClipData,
    /// Something is there that no format of ours describes.
    unknown: bool,
    flags: Flags,
    own: Option<ClipId>,
    paused: bool,
    /// Nobody is looking at the moment. See [`FakeClipboard::hold_reports`].
    held: bool,
    /// Every time that watching begins, it is held.
    slow: bool,
    /// The sink has yet to hear what is there.
    owes_current: bool,
    /// The last state that was reported, or that we made.
    seen: u64,
    /// How long ago the next changes happened, by what is said about them.
    age: Duration,
    behaviour: Behaviour,
    access: Access,
    writes: VecDeque<(ClipId, ClipData)>,
    last_write: Option<Instant>,
}

impl State {
    /// Large clips would add up over a long test, and hide what the app itself
    /// needs. Of those only the newest is kept, which shares its memory with the
    /// clipboard.
    fn forget_large(&mut self) {
        if let Some((_, data)) = self.writes.back_mut().filter(|(_, d)| d.len() > 1024) {
            *data = ClipData::default();
        }
    }

    fn snapshot(&self, since_input: Option<Duration>) -> Snapshot {
        Snapshot {
            generation: Generation(self.generation),
            formats: self.data.parts.iter().map(|(f, _)| *f).collect(),
            empty: self.data.parts.is_empty() && !self.unknown && self.flags == Flags::default(),
            flags: self.flags,
            own_clip: self.own,
            source_app: None,
            age_at_most: self.age,
            since_input,
        }
    }
}

#[derive(Clone)]
pub struct FakeClipboard {
    state: Arc<Mutex<State>>,
    sink: Arc<Mutex<Option<Arc<EventSink>>>>,
}

impl Default for FakeClipboard {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeClipboard {
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                generation: 1,
                data: ClipData::default(),
                unknown: false,
                flags: Flags::default(),
                own: None,
                paused: false,
                held: false,
                slow: false,
                owes_current: true,
                seen: 1,
                age: Duration::ZERO,
                behaviour: Behaviour::default(),
                access: Access::Allowed,
                writes: VecDeque::new(),
                last_write: None,
            })),
            sink: Arc::default(),
        }
    }

    fn emit(&self, e: Event) {
        let sink = self.sink.lock().unwrap().clone();
        if let Some(s) = sink {
            s(e)
        }
    }

    /// The user copies something in some other app.
    pub fn user_copy(&self, data: ClipData) -> Generation {
        self.user_copy_with(data, Flags::default())
    }

    pub fn user_copy_with(&self, data: ClipData, flags: Flags) -> Generation {
        self.change(|s| (s.data, s.flags) = (data, flags), Duration::ZERO)
    }

    /// The user copies something that only its own app can paste.
    pub fn user_copy_unknown(&self) -> Generation {
        self.change(|s| s.unknown = true, Duration::ZERO)
    }

    /// The user fetches an old clip of ours from a clipboard history. That kept
    /// our marker too.
    pub fn user_fetches(&self, id: ClipId, data: ClipData) -> Generation {
        self.change(|s| (s.own, s.data) = (Some(id), data), Duration::ZERO)
    }

    /// The app that cleared the clipboard gets round to writing. That is still
    /// the same generation.
    pub fn fill(&self, data: ClipData) {
        let mut s = self.state.lock().unwrap();
        s.data = data;
        let snapshot = s.snapshot(Some(Duration::ZERO));
        let quiet = s.paused || s.held;
        drop(s);
        if !quiet {
            self.emit(Event::Changed(snapshot));
        }
    }

    fn change(&self, f: impl FnOnce(&mut State), since_input: Duration) -> Generation {
        let (snapshot, quiet) = {
            let mut s = self.state.lock().unwrap();
            s.generation += 1;
            s.forget_large();
            (s.own, s.data) = (None, ClipData::default());
            (s.unknown, s.flags) = (false, Flags::default());
            f(&mut s);
            let quiet = s.paused || s.held;
            s.seen = if quiet { s.seen } else { s.generation };
            (s.snapshot(Some(since_input)), quiet)
        };
        let g = snapshot.generation;
        if !quiet {
            self.emit(Event::Changed(snapshot));
        }
        g
    }

    fn may_panic(&self) {
        let armed = std::mem::take(&mut self.state.lock().unwrap().behaviour.panics);
        assert!(!armed, "the fake clipboard was told to panic");
    }

    /// Watching begins, and there is something to say even if nothing changed.
    fn begin(&self) {
        let slow = {
            let mut s = self.state.lock().unwrap();
            (s.paused, s.owes_current, s.held) = (false, true, s.slow);
            s.slow
        };
        if !slow {
            self.report();
        }
    }

    /// Real clipboards take a while to look, at the start, after a pause and
    /// when the process that looks has to be replaced. From now on nothing is
    /// reported until [`Self::report`], as if it had just been replaced.
    pub fn hold_reports(&self) {
        self.state.lock().unwrap().held = true;
    }
    /// The same at every start and at the end of every pause from now on.
    pub fn be_slow(&self) {
        self.state.lock().unwrap().slow = true;
    }
    /// It looks, and says what it has not said yet.
    pub fn report(&self) {
        let news = {
            let mut s = self.state.lock().unwrap();
            if s.paused {
                return;
            }
            s.held = false;
            let first = std::mem::take(&mut s.owes_current);
            let changed = s.seen != s.generation;
            s.seen = s.generation;
            match (first, changed) {
                (true, _) => Event::Current(s.snapshot(None)),
                (false, true) => Event::Changed(s.snapshot(Some(Duration::ZERO))),
                (false, false) => return,
            }
        };
        self.emit(news);
    }
    /// From now on it says of every change that it may have been this long ago.
    pub fn says_age(&self, age: Duration) {
        self.state.lock().unwrap().age = age;
    }
    /// Whether it has yet to say what is there, as at the start.
    pub fn owes_current(&self) -> bool {
        self.state.lock().unwrap().owes_current
    }
    /// Whether it changed since the last report.
    pub fn has_news(&self) -> bool {
        let s = self.state.lock().unwrap();
        s.seen != s.generation
    }

    pub fn generation(&self) -> Generation {
        Generation(self.state.lock().unwrap().generation)
    }

    pub fn contents(&self) -> ClipData {
        self.state.lock().unwrap().data.clone()
    }
    /// Every clip the app wrote, oldest first. The content of large ones is
    /// gone once something else has been copied or written.
    pub fn writes(&self) -> Vec<(ClipId, ClipData)> {
        self.state.lock().unwrap().writes.iter().cloned().collect()
    }
    pub fn last_write(&self) -> Option<Instant> {
        self.state.lock().unwrap().last_write
    }
    pub fn is_paused(&self) -> bool {
        self.state.lock().unwrap().paused
    }
    pub fn set_behaviour(&self, b: Behaviour) {
        self.state.lock().unwrap().behaviour = b;
    }
    pub fn set_access(&self, a: Access) {
        self.state.lock().unwrap().access = a.clone();
        self.emit(Event::AccessChanged(a));
    }
}

impl Clipboard for FakeClipboard {
    fn subscribe(&self, sink: EventSink) {
        *self.sink.lock().unwrap() = Some(Arc::new(sink));
        self.begin();
    }

    fn access(&self) -> Access {
        self.state.lock().unwrap().access.clone()
    }

    fn read(&self, at: Generation, want: &[Format], limits: Limits) -> Result<ClipData, ReadError> {
        self.may_panic();
        let (b, before) = {
            let mut s = self.state.lock().unwrap();
            if s.access != Access::Allowed {
                return Err(ReadError::Denied);
            }
            (s.behaviour.clone(), s.behaviour.change_before_read.take())
        };
        if let Some(next) = before {
            self.user_copy(next);
        }
        if self.state.lock().unwrap().generation != at.0 {
            return Err(ReadError::Changed);
        }
        if b.never_answers || b.read_delay >= limits.timeout {
            std::thread::sleep(limits.timeout);
            return Err(ReadError::TimedOut);
        }
        if !b.read_delay.is_zero() {
            std::thread::sleep(b.read_delay);
        }
        let s = self.state.lock().unwrap();
        if s.generation != at.0 {
            return Err(ReadError::Changed);
        }
        let part = |f: &Format| s.data.parts.iter().find(|(k, _)| k == f).cloned();
        let mut data = ClipData {
            parts: want.iter().filter_map(part).collect(),
        };
        if data.is_empty() {
            return Err(ReadError::Gone);
        }
        fit(&mut data.parts, limits.max_bytes, |(_, b)| b.len())?;
        Ok(data)
    }

    fn write(
        &self,
        clip: &ClipData,
        id: ClipId,
        expected: Generation,
    ) -> Result<WriteOutcome, WriteError> {
        self.may_panic();
        let delay = self.state.lock().unwrap().behaviour.write_delay;
        if !delay.is_zero() {
            std::thread::sleep(delay);
        }
        let late = self.generation() != expected;
        if late {
            // Whoever is late hears first of what came before.
            self.report();
        }
        let (snapshot, quiet, rewrite) = {
            let mut s = self.state.lock().unwrap();
            if s.behaviour.write_fails {
                return Err(WriteError("the fake clipboard was told to fail".into()));
            }
            if expected.0 != s.generation {
                return Ok(if s.own == Some(id) {
                    // Done already, and we had not heard of it.
                    WriteOutcome::Written(Generation(s.generation))
                } else {
                    WriteOutcome::Superseded
                });
            }
            s.generation += 1;
            s.forget_large();
            (s.own, s.data, s.flags) = (Some(id), clip.clone(), Flags::default());
            s.unknown = false;
            s.writes.push_back((id, clip.clone()));
            if s.writes.len() > 10_000 {
                s.writes.pop_front();
            }
            s.last_write = Some(Instant::now());
            if std::mem::take(&mut s.behaviour.write_unheard) {
                s.held = true;
                return Err(WriteError("nobody heard that it worked".into()));
            }
            s.seen = s.generation;
            (s.snapshot(None), s.paused || s.held, s.behaviour.rewrite)
        };
        let generation = snapshot.generation;
        // Real ones report our own writes too, and may do so before we return.
        if !quiet {
            self.emit(Event::Changed(snapshot));
        }
        if let Some(f) = rewrite {
            let next = f(clip);
            let me = self.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(5));
                me.change(|s| s.data = next, Duration::from_secs(60));
            });
        }
        Ok(WriteOutcome::Written(generation))
    }

    fn set_activity(&self, a: Activity) {
        let paused = a == Activity::Paused;
        let was = std::mem::replace(&mut self.state.lock().unwrap().paused, paused);
        if was && !paused {
            self.begin();
        }
    }
}

impl ByHand for FakeClipboard {
    fn paste(&self, limits: Limits) -> Result<String, ReadError> {
        let at = Generation(self.state.lock().unwrap().generation);
        let data = self.read(at, &[Format::Text], limits)?;
        data.as_text().map(String::from).ok_or(ReadError::Gone)
    }

    fn copy(&self, text: &str, secret: bool) -> Result<(), WriteError> {
        if self.state.lock().unwrap().behaviour.write_fails {
            return Err(WriteError("the fake clipboard was told to fail".into()));
        }
        self.user_copy_with(
            ClipData::text(text),
            Flags {
                concealed: secret,
                ..Flags::default()
            },
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn by_hand() {
        let (clip, seen) = (FakeClipboard::new(), Arc::new(Mutex::new(Vec::new())));
        let sink = seen.clone();
        assert_eq!(clip.paste(Limits::default()), Err(ReadError::Gone));
        clip.subscribe(Box::new(move |e| sink.lock().unwrap().push(e)));
        for secret in [false, true] {
            clip.copy("a", secret).unwrap();
            let last = seen.lock().unwrap().pop();
            let as_copied = |s: &Snapshot| s.own_clip.is_none() && s.flags.concealed == secret;
            assert!(
                matches!(&last, Some(Event::Changed(s)) if as_copied(s)),
                "{last:?}"
            );
            assert_eq!(clip.paste(Limits::default()).as_deref(), Ok("a"));
        }
        clip.set_access(Access::Denied);
        assert_eq!(clip.paste(Limits::default()), Err(ReadError::Denied));
    }

    #[test]
    fn what_happens_during_a_pause_is_found_afterwards() {
        let (clip, seen) = (FakeClipboard::new(), Arc::new(Mutex::new(Vec::new())));
        let sink = seen.clone();
        clip.subscribe(Box::new(move |e| sink.lock().unwrap().push(e)));
        let took = || std::mem::take(&mut *seen.lock().unwrap());
        assert!(matches!(&took()[..], [Event::Current(s)] if s.formats.is_empty()));
        clip.user_copy(ClipData::text("a"));
        assert!(matches!(&took()[..], [Event::Changed(_)]));
        clip.set_activity(Activity::Paused);
        clip.user_copy(ClipData::text("b"));
        let last = clip.user_copy(ClipData::text("c"));
        assert!(took().is_empty());
        clip.set_activity(Activity::Active);
        clip.set_activity(Activity::Background);
        assert!(matches!(&took()[..], [Event::Current(s)] if s.generation == last));
    }

    #[test]
    fn a_slow_one_reports_only_when_it_looks() {
        let (clip, seen) = (FakeClipboard::new(), Arc::new(Mutex::new(Vec::new())));
        let sink = seen.clone();
        let took = || std::mem::take(&mut *seen.lock().unwrap());
        clip.be_slow();
        clip.subscribe(Box::new(move |e| sink.lock().unwrap().push(e)));
        let g = clip.user_copy(ClipData::text("a"));
        assert!(took().is_empty() && clip.has_news());
        clip.report();
        clip.report();
        assert!(matches!(&took()[..], [Event::Current(s)] if s.generation == g));
        // Replaced, which is no new beginning.
        clip.hold_reports();
        let (x, id) = (ClipData::text("x"), ClipId([1; 16]));
        clip.user_copy(ClipData::text("b"));
        assert!(took().is_empty() && clip.has_news());
        assert_eq!(clip.write(&x, id, g), Ok(WriteOutcome::Superseded));
        assert!(matches!(&took()[..], [Event::Changed(s)] if s.generation != g));
        clip.hold_reports();
        clip.report();
        assert!(took().is_empty() && !clip.has_news());
        // It looks at nothing during a pause.
        clip.set_activity(Activity::Paused);
        clip.user_copy(ClipData::text("c"));
        clip.report();
        clip.set_activity(Activity::Active);
        assert!(took().is_empty());
        clip.report();
        assert!(matches!(&took()[..], [Event::Current(_)]));
    }

    #[test]
    fn our_own_writes_are_reported_and_large_ones_forgotten() {
        let (clip, seen) = (FakeClipboard::new(), Arc::new(Mutex::new(Vec::new())));
        let sink = seen.clone();
        clip.subscribe(Box::new(move |e| sink.lock().unwrap().push(e)));
        let ids = [1, 2, 3].map(|n| ClipId([n; 16]));
        for (id, len) in ids.iter().zip([5000, 10, 5000]) {
            clip.write(&ClipData::text("x".repeat(len)), *id, clip.generation())
                .unwrap();
        }
        let own = |e: &Event| match e {
            Event::Changed(s) => s.own_clip,
            _ => None,
        };
        let told: Vec<_> = seen.lock().unwrap().iter().filter_map(own).collect();
        assert_eq!(told, ids);
        let kept: Vec<_> = clip.writes().iter().map(|(id, d)| (*id, d.len())).collect();
        assert_eq!(kept, [(ids[0], 0), (ids[1], 10), (ids[2], 5000)]);
        clip.user_copy(ClipData::text("y"));
        assert_eq!(clip.writes()[2].1.len(), 0);
    }
}
