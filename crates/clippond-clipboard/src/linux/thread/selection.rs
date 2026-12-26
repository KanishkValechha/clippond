//! What is on the clipboard, and when to tell of it.
//!
//! The names come with every copy. A few small markers have to be read before
//! anybody hears of it: whether it is a password, whether it is an old clip of
//! ours, and whether a list holds files or links.

use super::{State, Step, protocol::Offer, writing::Content};
use crate::linux::{
    content,
    names::{self, Names},
    pipes::{Incoming, Progress},
};
use crate::*;
use std::{
    os::fd::AsFd,
    sync::Arc,
    time::{Duration, Instant},
};

/// For all markers of one copy together. Everyone who should hear of the copy
/// waits for this.
const LIMIT: Duration = Duration::from_secs(1);

/// Enough to tell files from links.
const LONGEST: u64 = 64 << 10;

/// How much memory the names of one copy may take. Office programs offer about
/// fifty names.
const NAMES: usize = 64 << 10;

pub struct Selection {
    pub generation: Generation,
    pub holder: Holder,
    pub names: Names,
    markers: Markers,
}

/// Who has the content.
#[derive(Clone)]
pub enum Holder {
    Nobody,
    App(Offer),
    Us(Arc<Content>),
}

/// An offer that still tells its names.
pub struct Arriving {
    offer: Offer,
    names: Vec<String>,
    /// What they take up.
    bytes: usize,
}

impl Arriving {
    pub fn new(offer: Offer) -> Self {
        Self {
            offer,
            names: Vec::new(),
            bytes: 0,
        }
    }

    pub fn is(&self, offer: &Offer) -> bool {
        self.offer == *offer
    }

    /// With more than any real app has, it is taken for something unknown as a
    /// whole. One that we leave out could say that it is a password.
    pub fn add(&mut self, name: String) {
        self.bytes += name.len() + size_of::<String>();
        if self.bytes <= NAMES {
            self.names.push(name);
        } else {
            self.names = vec![String::new()];
        }
    }
}

enum Markers {
    Unread,
    Reading {
        now: Marker,
        pipe: Incoming,
        next: Vec<Marker>,
        deadline: Instant,
        found: Found,
    },
    Known(Found),
}

#[derive(Clone, Copy, PartialEq)]
enum Marker {
    PasswordHint,
    ClipId,
    UriList,
}

#[derive(Clone, Copy, Default)]
struct Found {
    secret: bool,
    clip: Option<ClipId>,
}

/// What the app has yet to hear.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Owed {
    Current,
    Changed,
}

impl Selection {
    pub fn empty(generation: Generation) -> Self {
        Self {
            generation,
            holder: Holder::Nobody,
            names: Names::new([]),
            markers: Markers::Known(Found::default()),
        }
    }

    /// Whether nothing of it may be read for other devices. True as well as long
    /// as nobody knows.
    pub fn stays_here(&self) -> bool {
        !matches!(self.markers, Markers::Known(Found { secret: false, .. }))
    }

    fn snapshot(&self, found: Found) -> Snapshot {
        Snapshot {
            generation: self.generation,
            formats: self.names.formats.iter().map(|(f, _)| *f).collect(),
            empty: self.names.empty,
            flags: Flags {
                concealed: found.secret,
                ..Flags::default()
            },
            own_clip: found.clip,
            source_app: None,
            age_at_most: Duration::ZERO,
            since_input: None,
        }
    }

    fn name_of(&self, marker: Marker) -> Option<&String> {
        match marker {
            Marker::PasswordHint => self.names.password_hint.as_ref(),
            Marker::ClipId => self.names.clip_id.as_ref(),
            Marker::UriList => self.names.uri_list.as_ref(),
        }
    }

    /// Goes on to the first of these markers that can be asked for.
    fn read_markers(&mut self, mut next: Vec<Marker>, deadline: Instant, mut found: Found) {
        while !next.is_empty() && !found.secret {
            let now = next.remove(0);
            let Some(name) = self.name_of(now).cloned() else {
                continue;
            };
            if let Holder::App(offer) = &self.holder
                && let Ok((pipe, to)) = Incoming::new(LONGEST)
            {
                offer.receive(name, to.as_fd());
                self.markers = Markers::Reading {
                    now,
                    pipe,
                    next,
                    deadline,
                    found,
                };
                return;
            }
            if self.learn(now, None, &mut found) {
                break;
            }
        }
        self.markers = Markers::Known(found);
    }

    /// Takes in what a marker says, if the app said anything. True if there is no
    /// need to ask for more.
    fn learn(&mut self, marker: Marker, said: Option<&[u8]>, found: &mut Found) -> bool {
        match marker {
            Marker::PasswordHint => {
                // Whoever offers it and says nothing clear may well hold a password.
                found.secret = said.is_none_or(|s| s.trim_ascii() != names::NO_SECRET);
                return found.secret;
            }
            Marker::ClipId => {
                let id = said.and_then(|s| str::from_utf8(s).ok());
                found.clip = id.and_then(ClipId::from_hex);
            }
            Marker::UriList => {
                let meaning = said.map_or(Some(Format::Files), content::meaning_of);
                let known = meaning.is_some_and(|f| self.names.name_of(f).is_some());
                if let (Some(f), Some(name), false) = (meaning, self.names.uri_list.take(), known) {
                    self.names.formats.push((f, name));
                }
            }
        }
        false
    }

    pub fn pipe(&self) -> Option<&Incoming> {
        match &self.markers {
            Markers::Reading { pipe, .. } => Some(pipe),
            _ => None,
        }
    }
    pub fn deadline(&self) -> Option<Instant> {
        match &self.markers {
            Markers::Reading { deadline, .. } => Some(*deadline),
            _ => None,
        }
    }

    /// Goes on reading markers, if there is something to read or time is up.
    fn advance(&mut self, ready: bool) {
        let Markers::Reading { pipe, deadline, .. } = &mut self.markers else {
            return;
        };
        let late = *deadline <= Instant::now();
        let progress = if ready {
            pipe.advance()
        } else {
            Progress::Goes
        };
        if progress == Progress::Goes && !late {
            return;
        }
        let Markers::Reading {
            now,
            pipe,
            next,
            deadline,
            mut found,
        } = std::mem::replace(&mut self.markers, Markers::Unread)
        else {
            return;
        };
        // A part of it could say the opposite of the whole.
        let said = (progress == Progress::Done).then(|| pipe.so_far());
        if self.learn(now, said, &mut found) {
            self.markers = Markers::Known(found);
        } else {
            self.read_markers(next, deadline, found);
        }
    }
}

impl State {
    /// Something else is on the clipboard now.
    pub fn on_selection(&mut self, offer: Option<Offer>) {
        let names = offer.as_ref().map(|o| self.take_names(o));
        let names = names.unwrap_or_default();
        let all = || names.iter().map(String::as_str);
        let (holder, markers) = match offer {
            None => (Holder::Nobody, Markers::Known(Found::default())),
            Some(o) => match self.own.as_mut().filter(|own| own.content.is(all())) {
                Some(own) => {
                    o.destroy();
                    own.arrived = true;
                    let found = Found {
                        secret: own.content.secret,
                        clip: own.content.id,
                    };
                    (Holder::Us(own.content.clone()), Markers::Known(found))
                }
                None => (Holder::App(o), Markers::Unread),
            },
        };
        self.tell_of_what_was_there();
        self.replace(Selection {
            generation: Generation(self.there.generation.0 + 1),
            holder,
            names: Names::new(all()),
            markers,
        });
        if self.is_watching() {
            self.owed.get_or_insert(Owed::Changed);
        }
        self.tell();
    }

    /// Whoever begins to listen hears first of what is old. A copy made while its
    /// markers are still being read would pass for old as well, and never be sent.
    fn tell_of_what_was_there(&mut self) {
        if self.owed == Some(Owed::Current) && self.is_watching() && !self.is_starting() {
            self.owed = None;
            let unknown = Found {
                secret: true,
                clip: None,
            };
            self.emit(Event::Current(self.there.snapshot(unknown)));
        }
    }

    pub fn replace(&mut self, new: Selection) {
        if let Holder::App(old) = &self.there.holder {
            old.destroy();
        }
        self.there = new;
        self.give_up_reads(ReadError::Changed);
    }

    /// Text that is merely selected, which nobody meant to copy.
    pub fn ignore(&mut self, offer: &Offer) {
        self.take_names(offer);
        offer.destroy();
    }

    fn take_names(&mut self, offer: &Offer) -> Vec<String> {
        let place = self.arriving.iter().position(|a| a.offer == *offer);
        place.map_or_else(Vec::new, |i| self.arriving.swap_remove(i).names)
    }

    pub fn is_watching(&self) -> bool {
        // After a second pause only the last of these counts.
        let begins_later = self.steps.iter().any(|s| matches!(s, Step::Watch));
        self.sink.is_some() && self.activity != Activity::Paused && !begins_later
    }

    /// Says what is owed as soon as the markers are known.
    pub fn tell(&mut self) {
        if !self.is_watching() || self.is_starting() {
            return;
        }
        let Some(owed) = self.owed else { return };
        if let Markers::Unread = self.there.markers {
            let found = Found {
                secret: self.there.names.hints_differ,
                clip: None,
            };
            let all = vec![Marker::PasswordHint, Marker::ClipId, Marker::UriList];
            let deadline = Instant::now() + LIMIT;
            self.there.read_markers(all, deadline, found);
        }
        let Markers::Known(found) = self.there.markers else {
            return;
        };
        self.owed = None;
        let snapshot = self.there.snapshot(found);
        self.emit(match owed {
            Owed::Current => Event::Current(snapshot),
            Owed::Changed => Event::Changed(snapshot),
        });
        self.answer_late_writes();
    }

    pub fn advance_markers(&mut self, ready: bool) {
        self.there.advance(ready);
        self.tell();
    }
}
