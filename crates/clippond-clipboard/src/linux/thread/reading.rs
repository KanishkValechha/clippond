//! Reads clips from the apps that hold them. Any number at once, and nothing
//! else waits for them.

use super::{State, Step, selection::Holder};
use crate::linux::{
    content::decode,
    pipes::{Incoming, Progress},
};
use crate::*;
use std::{collections::VecDeque, os::fd::AsFd, sync::mpsc::Sender, time::Instant};

pub type ReadAnswer = Sender<Result<ClipData, ReadError>>;

/// One call of `read`, which gets its formats one after the other.
pub struct Read {
    at: Generation,
    /// What to ask for next, and what the app calls it.
    want: VecDeque<(Format, String)>,
    got: ClipData,
    max: u64,
    deadline: Instant,
    /// What the app is handing over right now.
    coming: Option<(Format, String, Incoming)>,
    answer: ReadAnswer,
}

impl Read {
    fn left(&self) -> u64 {
        self.max.saturating_sub(self.got.len() as u64)
    }

    /// Fails if this is what matters most and it doesn't fit.
    fn take(&mut self, format: Format, content: Bytes) -> Result<(), ReadError> {
        self.got.parts.push((format, content));
        fit(&mut self.got.parts, self.max, |(_, b)| b.len())
    }

    pub fn fail(self, why: ReadError) {
        self.end(Err(why));
    }

    fn end(self, result: Result<(), ReadError>) {
        let result = match result {
            Ok(()) if self.got.is_empty() => Err(ReadError::Gone),
            Ok(()) => Ok(self.got),
            Err(e) => Err(e),
        };
        // If nobody waits any more, that is their choice.
        let _ = self.answer.send(result);
    }
}

impl State {
    pub fn read(&mut self, at: Generation, want: &[Format], limits: Limits, answer: ReadAnswer) {
        let refused = if self.desktop.is_none() {
            Some(ReadError::Gone)
        } else if self.there.generation != at {
            Some(ReadError::Changed)
        } else if self.there.stays_here() {
            Some(ReadError::Gone)
        } else {
            None
        };
        match refused {
            Some(why) => _ = answer.send(Err(why)),
            None => self.start_read(want, limits, answer),
        }
    }

    /// Whatever is there, private or not.
    pub fn start_read(&mut self, want: &[Format], limits: Limits, answer: ReadAnswer) {
        let named = |f: &Format| Some((*f, self.there.names.name_of(*f)?.to_string()));
        self.go_on_reading(Read {
            at: self.there.generation,
            want: want.iter().filter_map(named).collect(),
            got: ClipData::default(),
            max: limits.max_bytes,
            deadline: Instant::now() + limits.timeout,
            coming: None,
            answer,
        });
    }

    fn go_on_reading(&mut self, mut read: Read) {
        while let Some((format, name)) = read.want.pop_front() {
            match &self.there.holder {
                Holder::Nobody => {}
                Holder::Us(content) => {
                    let content = content.under(&name).unwrap_or_default();
                    if let Err(e) = read.take(format, content) {
                        return read.end(Err(e));
                    }
                }
                Holder::App(offer) => {
                    let Ok((pipe, to)) = Incoming::new(read.left()) else {
                        return read.end(Err(ReadError::Gone));
                    };
                    offer.receive(name.clone(), to.as_fd());
                    read.coming = Some((format, name, pipe));
                    return self.reads.push(read);
                }
            }
        }
        // An app that dies half way leaves a part that looks like the whole. The
        // desktop knows by now, and so do we once it has answered.
        self.after_what_happened(Step::Read(read));
    }

    /// Everything has been read, and this is still what is on the clipboard,
    /// unless we have heard otherwise.
    pub fn finish_read(&self, read: Read) {
        let still_there = read.at == self.there.generation;
        read.end(if still_there {
            Ok(())
        } else {
            Err(ReadError::Changed)
        });
    }

    /// Goes on with those that are ready, in the order they are in.
    pub fn advance_reads(&mut self, ready: &[bool]) {
        let now = Instant::now();
        let mut ready = ready.iter();
        for mut read in std::mem::take(&mut self.reads) {
            let is_ready = ready.next() == Some(&true);
            let progress = match &mut read.coming {
                Some((.., pipe)) if is_ready => pipe.advance(),
                _ => Progress::Goes,
            };
            if progress == Progress::Goes {
                if read.deadline <= now {
                    read.end(Err(ReadError::TimedOut));
                } else {
                    self.reads.push(read);
                }
                continue;
            }
            let Some((format, name, pipe)) = read.coming.take() else {
                continue;
            };
            let taken = match progress {
                Progress::TooMuch if read.got.parts.is_empty() => Err(ReadError::TooLarge),
                // Worth having without this.
                Progress::TooMuch => Ok(()),
                Progress::Broken => Err(ReadError::Gone),
                _ => read.take(format, decode(format, &name, pipe.into_bytes())),
            };
            match taken {
                Ok(()) => self.go_on_reading(read),
                Err(e) => read.end(Err(e)),
            }
        }
    }

    pub fn give_up_reads(&mut self, why: ReadError) {
        for read in self.reads.drain(..) {
            read.end(Err(why));
        }
    }

    pub fn reading_pipes(&self) -> impl Iterator<Item = &Incoming> {
        self.reads
            .iter()
            .filter_map(|r| r.coming.as_ref().map(|(.., pipe)| pipe))
    }
    pub fn reading_deadline(&self) -> Option<Instant> {
        self.reads.iter().map(|r| r.deadline).min()
    }
}
