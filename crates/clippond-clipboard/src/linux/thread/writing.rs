//! Puts clips on the clipboard, unless somebody has copied something since.

use super::{Desktop, State, Step, protocol::Source, selection::Holder};
use crate::linux::names;
use crate::*;
use std::{
    sync::{Arc, mpsc::Sender},
    time::Instant,
};

pub type WriteAnswer = Sender<Result<WriteOutcome, WriteError>>;
pub type CopyAnswer = Sender<Result<(), WriteError>>;

/// A clip of ours, finished under every name that apps ask for, so that pasting
/// never waits for us. All names of a format share its memory.
pub struct Content {
    parts: Vec<(&'static str, Bytes)>,
    pub id: Option<ClipId>,
    pub secret: bool,
}

impl Content {
    /// None if nothing in it can be written.
    pub fn of_clip(clip: &ClipData, id: ClipId) -> Option<Self> {
        let filled = clip.parts.iter().filter(|(_, b)| !b.is_empty());
        let mut parts: Vec<_> = filled.flat_map(|(f, b)| names::to_offer(*f, b)).collect();
        if parts.is_empty() {
            return None;
        }
        parts.push((names::CLIP_ID, id.to_hex().into()));
        Some(Self {
            parts,
            id: Some(id),
            secret: false,
        })
    }

    /// Text that the user copies in one of our own windows.
    pub fn of_copy(text: String, secret: bool) -> Self {
        let mut parts = names::to_offer(Format::Text, &text.into());
        if secret {
            parts.push((names::PASSWORD_HINT, Bytes::from_static(names::SECRET)));
        }
        Self {
            parts,
            id: None,
            secret,
        }
    }

    pub fn names(&self) -> impl Iterator<Item = &'static str> {
        self.parts.iter().map(|(n, _)| *n)
    }
    /// Whether an offer with these names is ours.
    pub fn is<'a>(&self, all: impl Iterator<Item = &'a str>) -> bool {
        self.names().eq(all)
    }
    pub fn under(&self, name: &str) -> Option<Bytes> {
        let (_, content) = self.parts.iter().find(|(n, _)| *n == name)?;
        Some(content.clone())
    }
}

/// The last thing that we put on the clipboard, until something replaces it.
pub struct Own {
    pub source: Source,
    pub content: Arc<Content>,
    /// The desktop has told everyone about it, and so us.
    pub arrived: bool,
}

pub struct Write {
    pub content: Content,
    pub expected: Generation,
    /// Nobody waits for it after that, and whoever asked was told that it failed.
    pub until: Instant,
    pub answer: WriteAnswer,
}

impl State {
    /// Everything that happened before the write is known by now. Only what is
    /// copied within the few microseconds until the desktop hears of ours can
    /// still go under.
    pub fn write_now(&mut self, w: Write) {
        if w.until <= Instant::now() {
            let _ = w
                .answer
                .send(Err(WriteError("the desktop took too long".into())));
            return;
        }
        // The user may have copied something in our own window just now.
        let ours_is_coming = self.own.as_ref().is_some_and(|own| !own.arrived);
        if ours_is_coming || w.expected != self.there.generation {
            return self.too_late(w.answer);
        }
        match self.put(w.content) {
            Some(source) => self.after_what_happened(Step::Written {
                source,
                expected: w.expected,
                answer: w.answer,
            }),
            None => _ = w.answer.send(Err(no_desktop())),
        }
    }

    /// Drops writes that have not happened yet, with their content.
    pub fn take_back_writes(&mut self, which: impl Fn(&Write) -> bool) {
        for step in &mut self.steps {
            match std::mem::replace(step, Step::NoWrite) {
                Step::Write(w) if which(&w) => _ = w.answer.send(Ok(WriteOutcome::Superseded)),
                other => *step = other,
            }
        }
    }

    /// Replaces whatever is on the clipboard.
    fn put(&mut self, content: Content) -> Option<Source> {
        let Desktop {
            queue, clipboard, ..
        } = self.desktop.as_ref()?;
        let (manager, device) = clipboard.as_ref()?;
        let content = Arc::new(content);
        let source = manager.source(content.clone(), queue);
        device.set(&source);
        // One before this still serves its last pastes. It goes when the desktop
        // says that it has been replaced.
        self.own = Some(Own {
            source: source.clone(),
            content,
            arrived: false,
        });
        Some(source)
    }

    /// The desktop has seen our clip. Whether it is there depends on what else
    /// it has seen.
    pub fn finish_write(&mut self, source: &Source, expected: Generation, answer: WriteAnswer) {
        let Some(own) = self.own.as_ref().filter(|own| own.source == *source) else {
            // Somebody took over right after, and theirs is intact.
            return self.too_late(answer);
        };
        let result = if own.arrived && matches!(self.there.holder, Holder::Us(_)) {
            let now = self.there.generation;
            if now.0 > expected.0 + 1 {
                eprintln!("A copy was made in the instant in which a clip arrived, and is gone.");
            }
            Ok(WriteOutcome::Written(now))
        } else {
            Err(WriteError("the desktop did not take the clip".into()))
        };
        let _ = answer.send(result);
    }

    /// The user's own copy wins. The app hears about that copy first.
    fn too_late(&mut self, answer: WriteAnswer) {
        self.late_writes.push(answer);
        if self.owed.is_none() || !self.is_watching() {
            self.answer_late_writes();
        }
    }

    pub fn answer_late_writes(&mut self) {
        for answer in self.late_writes.drain(..) {
            let _ = answer.send(Ok(WriteOutcome::Superseded));
        }
    }

    pub fn copy(&mut self, content: Content, answer: CopyAnswer) {
        match self.put(content) {
            Some(_) => self.after_what_happened(Step::Copied(answer)),
            None => _ = answer.send(Err(no_desktop())),
        }
    }

    pub fn on_cancelled(&mut self, source: &Source) {
        source.destroy();
        self.own.take_if(|own| own.source == *source);
    }
}

pub fn no_desktop() -> WriteError {
    WriteError("the clipboard can't be used here".into())
}
