//! The clipboard here: what was copied on it, and what others want written to it.

use super::Core;
use crate::{
    api::{Event, NotSent, NoticeKind, Stage},
    clip::{ClipMeta, Verdict},
    clock::trace_ns,
    lock,
    peer::{Peer, Receipt},
    wire::{self, Refusal},
};
use clippond_clipboard::{
    self as clipboard, Activity, ClipData, ClipId, Format, Generation, Limits, ReadError, Snapshot,
    WriteOutcome,
};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Condvar, Mutex},
    time::Duration,
};

/// RTF often carries whole images that the HTML beside it only links to.
const MAX_RTF: usize = 1 << 20;

/// What the clipboard thread still has to do. Only the newest of each kind
/// matters, so there is no queue.
#[derive(Default)]
pub(super) struct Jobs {
    pub(super) todo: Mutex<Todo>,
    pub(super) ready: Condvar,
}

#[derive(Default)]
pub(super) struct Todo {
    changed: Option<NoticedCopy>,
    write: Option<WriteJob>,
    activity: Option<Activity>,
    /// The thread is at one of these.
    working: bool,
    pub(super) stop: bool,
}

/// A copy that already has its place in the order, but was not read yet.
struct NoticedCopy {
    snapshot: Snapshot,
    id: ClipId,
    at_ns: u64,
    at_ms: u64,
}

pub(super) struct WriteJob {
    pub(super) meta: ClipMeta,
    pub(super) peer: Arc<Peer>,
    pub(super) receipt: Receipt,
}

impl Todo {
    pub(super) fn is_empty(&self) -> bool {
        self.changed.is_none() && self.write.is_none() && !self.working
    }
}

impl Core {
    pub(super) fn clipboard_event(self: &Arc<Self>, e: clipboard::Event) {
        match e {
            clipboard::Event::Changed(s) => self.on_copy(s),
            clipboard::Event::Current(s) => self.on_current(&s),
            clipboard::Event::AccessChanged(a) => {
                lock(&self.ui).access = a;
                self.dirty.notify_one();
            }
        }
    }

    /// What is on the clipboard after a start or a pause.
    fn on_current(&self, s: &Snapshot) {
        let (now, wall) = (self.clock.boot_ms(), self.clock.wall_ms());
        let waited = lock(&self.sync).found(s.generation, s.own_clip, s.empty, wall, now);
        self.saver.save_clip_soon();
        self.clip_changed();
        if waited {
            for p in self.all_peers() {
                p.greet_again(self);
            }
        }
    }

    /// Something was copied. From now on it counts, however long the app takes to
    /// hand it over.
    fn on_copy(self: &Arc<Self>, snapshot: Snapshot) {
        let (g, flags) = (snapshot.generation, snapshot.flags);
        lock(&self.sync).noticed(g, snapshot.empty);
        let ours = snapshot
            .own_clip
            .is_some_and(|id| lock(&self.sync).is_ours(&id, g));
        if ours {
            // It may be one that we had given up.
            return self.saver.save_clip_soon();
        }
        if flags.transient || flags.auto_generated {
            return lock(&self.sync).changed(g);
        }
        let at_ms = self.clock.boot_ms();
        let copied_at = at_ms.saturating_sub(millis(snapshot.age_at_most));
        let id = {
            let mut sync = lock(&self.sync);
            let id = sync.notice(Some(g), self.clock.wall_ms(), at_ms, copied_at);
            if let Some(marker) = snapshot.own_clip {
                sync.fetched(marker);
                // After a restart nothing else says when that was.
                self.saver.save_clip_soon();
            }
            id
        };
        let n = NoticedCopy {
            snapshot,
            id,
            at_ns: trace_ns(),
            at_ms,
        };
        if self.inline_clipboard.is_some() {
            return self.catching_panics(|| self.read_copy(n));
        }
        lock(&self.jobs.todo).changed = Some(n);
        self.jobs.ready.notify_one();
    }

    /// The clipboard belongs to other people's code, down to the app that owns
    /// the data. If that panics, the next copy should still work.
    fn catching_panics(&self, job: impl FnOnce()) {
        if catch_unwind(AssertUnwindSafe(job)).is_err() {
            self.notice(NoticeKind::ClipboardFailed, None);
        }
    }

    pub(super) fn write_soon(self: &Arc<Self>, job: WriteJob) {
        if let Some(after) = self.inline_clipboard {
            if after.is_zero() {
                return self.catching_panics(|| self.write(job));
            }
            let me = self.clone();
            self.spawn(async move {
                tokio::time::sleep(after).await;
                me.catching_panics(|| me.write(job));
            });
            return;
        }
        let skipped = lock(&self.jobs.todo).write.replace(job);
        self.jobs.ready.notify_one();
        if let Some(j) = skipped {
            self.not_written(&j, Refusal::Older);
        }
    }

    /// The clipboard's own thread. Its calls can block for seconds.
    pub(super) fn clipboard_thread(self: Arc<Self>) {
        loop {
            let mut todo = lock(&self.jobs.todo);
            todo.working = false;
            let (changed, write, activity) = loop {
                if todo.stop {
                    return;
                }
                if let Some(c) = todo.changed.take() {
                    break (Some(c), None, None);
                }
                // After a pause, this is what finds the user's own copies. A
                // write before it would only find out that it came too late.
                if let Some(a) = todo.activity.take() {
                    break (None, None, Some(a));
                }
                if let Some(w) = todo.write.take() {
                    break (None, Some(w), None);
                }
                todo = self
                    .jobs
                    .ready
                    .wait(todo)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            };
            todo.working = true;
            drop(todo);
            self.catching_panics(|| {
                if let Some(c) = changed {
                    self.read_copy(c);
                }
                if let Some(w) = write {
                    self.write(w);
                }
                if let Some(a) = activity {
                    self.clipboard.set_activity(a);
                }
            });
        }
    }

    /// A copy often holds the same thing in several forms, and some of them only
    /// describe it. What the app lists first says nothing about that.
    ///
    /// - Real plain text counts for most. A spreadsheet cell comes with an image
    ///   of itself. Blank text next to an image is only where the image stood.
    /// - But an image copied from a web page can come with its address, once as
    ///   an address and once as text. Then the image counts.
    /// - HTML and RTF never decide. "Copy image" in a browser brings HTML that
    ///   points to it.
    fn read_what_counts(&self, s: &Snapshot) -> Result<ClipData, ReadError> {
        use Format::*;
        let has = |f| s.formats.contains(&f);
        let read = |want: &[Format]| self.clipboard.read(s.generation, want, Limits::default());
        let image_counts = has(Png)
            && match has(Text).then(|| read(&[Text])) {
                None | Some(Err(ReadError::Gone)) => true,
                Some(Err(e)) => return Err(e),
                Some(Ok(d)) => {
                    let text = d.get(Text).map_or(&b""[..], |b| b.trim_ascii());
                    is_blank(text) || has(Url) && clipboard::is_web_address(text)
                }
            };
        // In the order of what matters, in case not everything fits.
        if image_counts {
            read(&[Png, Html, Text, Url])
        } else {
            read(&[Text, Url, Html, Rtf])
        }
    }

    /// Has a copy sent to the other devices, if they may have it.
    fn read_copy(self: &Arc<Self>, n: NoticedCopy) {
        match self.content_to_send(&n.snapshot) {
            Ok(data) => self.take_copy(&n, data),
            // It already counts as a copy that stays here. Say why, if we know.
            Err(Some(why)) => self.notice(NoticeKind::NotSent { why }, None),
            Err(None) => {}
        }
        self.clip_changed();
    }

    /// Or why it is not sent, if that is worth telling.
    fn content_to_send(&self, s: &Snapshot) -> Result<ClipData, Option<NotSent>> {
        if self.is_paused() || s.flags.concealed || s.flags.apple_remote {
            return Err(None);
        }
        if s.formats.contains(&Format::Files) {
            return Err(Some(NotSent::Files));
        }
        if s.formats.is_empty() {
            // Cleared. Nobody may be given what was there before.
            return Err(None);
        }
        let data = self.read_what_counts(s).map_err(|e| match e {
            ReadError::TooLarge => Some(NotSent::TooLarge),
            ReadError::TimedOut => Some(NotSent::AppDidNotAnswer),
            // If it changed, another event is on its way.
            ReadError::Changed | ReadError::Denied | ReadError::Gone => None,
        })?;
        let data = only_what_can_be_sent(data, &s.formats);
        if data.is_empty() {
            return Err(None);
        }
        if data.len() as u64 > wire::CLIP_MAX {
            return Err(Some(NotSent::TooLarge));
        }
        Ok(data)
    }

    fn take_copy(&self, n: &NoticedCopy, data: ClipData) {
        let (clip, looping) = {
            let mut sync = lock(&self.sync);
            let was = sync.breaker_tripped();
            let since_input = n.snapshot.since_input;
            let input_at = since_input.map(|d| n.at_ms.saturating_sub(millis(d)));
            let clip = sync.read(n.id, data, self.clock.boot_ms(), input_at);
            (clip, !was && sync.breaker_tripped())
        };
        if looping {
            let why = NotSent::RewriteLoop;
            self.notice(NoticeKind::NotSent { why }, None);
        }
        if let Some(clip) = clip {
            let id = clip.meta.id;
            self.emit(Event::Trace {
                clip: id,
                stage: Stage::Noticed,
                peer: None,
                at_ns: n.at_ns,
            });
            self.trace(id, Stage::Read, None);
        }
    }

    fn write(&self, job: WriteJob) {
        let id = job.meta.id;
        if job.peer.gone.is_set() {
            return lock(&self.sync).not_written(&id);
        }
        if self.is_paused() {
            return self.not_written(&job, Refusal::Paused);
        }
        let (data, expected) = {
            let mut s = lock(&self.sync);
            let expected = s.begin_write(&id);
            let clip = s.current.as_ref().and_then(|c| c.clip.clone());
            match (clip, expected) {
                (Some(c), Some(e)) => (c.data.clone(), e),
                _ => {
                    // An earlier attempt that we had given up may have worked.
                    let there = s.shown().is_some_and(|c| c.id == id);
                    drop(s);
                    if there {
                        return job.peer.send_verdict(self, &job.receipt, Verdict::Have);
                    }
                    return self.not_written(&job, Refusal::Older);
                }
            }
        };
        match self.write_catching_panics(&data, id, expected) {
            Ok(WriteOutcome::Written(g)) => {
                let still = lock(&self.sync).written(id, g, self.clock.boot_ms());
                self.trace(id, Stage::Written, Some(job.peer.id));
                self.saver.save_clip_soon();
                let verdict = if still {
                    Verdict::Have
                } else {
                    Verdict::No(Refusal::Older)
                };
                job.peer.send_verdict(self, &job.receipt, verdict);
            }
            // The user copied something meanwhile, and theirs wins.
            Ok(WriteOutcome::Superseded) => self.not_written(&job, Refusal::Older),
            Err(_) => {
                lock(&self.sync).gave_up(&id);
                self.not_written(&job, Refusal::Clipboard);
            }
        }
        self.dirty.notify_one();
    }

    fn write_catching_panics(
        &self,
        data: &ClipData,
        id: ClipId,
        expected: Generation,
    ) -> Result<WriteOutcome, clipboard::WriteError> {
        let write = || self.clipboard.write(data, id, expected);
        catch_unwind(AssertUnwindSafe(write)).unwrap_or_else(|_| {
            self.notice(NoticeKind::ClipboardFailed, None);
            Err(clipboard::WriteError("it panicked".into()))
        })
    }

    fn not_written(&self, job: &WriteJob, why: Refusal) {
        lock(&self.sync).not_written(&job.meta.id);
        job.peer.send_verdict(self, &job.receipt, Verdict::No(why));
    }

    /// How closely to watch the clipboard depends on who could receive a copy.
    pub(super) fn update_activity(&self) {
        // Held to the end, so that the clipboard hears of every pause and of its
        // end in the right order. `found` comes only after both.
        let mut last = lock(&self.activity);
        let a = if self.is_paused() {
            Activity::Paused
        } else if self.all_peers().iter().any(|p| p.is_connected()) {
            Activity::Active
        } else {
            Activity::Background
        };
        if last.replace(a) == Some(a) {
            return;
        }
        if self.inline_clipboard.is_some() {
            return self.clipboard.set_activity(a);
        }
        let mut todo = lock(&self.jobs.todo);
        if a == Activity::Paused {
            // At once, because this ends a read that is under way. Then once more
            // in its turn, in case that thread is just passing on an older one.
            self.clipboard.set_activity(a);
        }
        todo.activity = Some(a);
        drop(todo);
        self.jobs.ready.notify_one();
    }
}

/// Leaves either the text or the address, and what the other side would accept.
fn only_what_can_be_sent(mut data: ClipData, formats: &[Format]) -> ClipData {
    // Somebody may want to copy a few spaces, but only if nothing better was
    // on offer. An address is only worth something if there is no text.
    let better = formats.contains(&Format::Png) || data.get(Format::Url).is_some();
    let has_text = data
        .get(Format::Text)
        .is_some_and(|t| !is_blank(t) || !t.is_empty() && !better && !holds_a_place(t));
    data.parts
        .retain(|(f, _)| *f != if has_text { Format::Url } else { Format::Text });
    for (f, _) in data.parts.iter_mut().filter(|(f, _)| *f == Format::Url) {
        *f = Format::Text;
    }
    clipboard::normalise(&mut data);
    data.parts.retain(|(f, b)| match f {
        Format::Text | Format::Html => std::str::from_utf8(b).is_ok(),
        Format::Rtf => b.len() <= MAX_RTF,
        Format::Png => clipboard::png_is_reasonable(b),
        Format::Files | Format::Url => false,
    });
    data
}

/// Stands in text for something that is no text, such as a picture.
const PLACEHOLDER: char = '\u{fffc}';

fn holds_a_place(text: &[u8]) -> bool {
    std::str::from_utf8(text).is_ok_and(|t| t.contains(PLACEHOLDER))
}

/// Whether there is nothing to read in it.
fn is_blank(text: &[u8]) -> bool {
    let empty = |c: char| c.is_whitespace() || c == PLACEHOLDER;
    std::str::from_utf8(text).is_ok_and(|t| t.chars().all(empty))
}

fn millis(d: Duration) -> u64 {
    d.as_millis().try_into().unwrap_or(u64::MAX)
}
