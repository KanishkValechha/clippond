//! Hands our clips to the apps that paste them. Each gets its own turn, so one
//! that takes nothing never delays another.

use super::writing::Content;
use crate::linux::pipes::{Outgoing, Progress};
use rustix::pipe::PIPE_BUF;
use std::{
    os::fd::OwnedFd,
    time::{Duration, Instant},
};

/// An app that takes nothing for this long has given up without saying so. It
/// would keep the clip in memory. Generous, as whoever is cut off takes what
/// they have for all there is.
const STUCK: Duration = Duration::from_secs(60);

/// More pastes than this at once are a mistake, and use up what a program may
/// have open. One more gets nothing. Ending another in its place would leave that
/// app with a part that looks like the whole.
const MOST: usize = 64;

#[derive(Default)]
pub struct Pastes(Vec<Paste>);

struct Paste {
    pipe: Outgoing,
    /// When the app last took something.
    moved_at: Instant,
}

impl Pastes {
    /// Most text is small enough to be through at once.
    pub fn begin(&mut self, content: &Content, name: &str, to: OwnedFd) {
        let Some(bytes) = content.under(name) else {
            return;
        };
        // So little goes through whole or not at all.
        let is_full = self.0.len() >= MOST;
        if is_full && bytes.len() > PIPE_BUF {
            return;
        }
        let Ok(mut pipe) = Outgoing::new(to, bytes) else {
            return;
        };
        if pipe.advance() == Progress::Done || is_full {
            return;
        }
        self.0.push(Paste {
            pipe,
            moved_at: Instant::now(),
        });
    }

    pub fn ends(&self) -> impl Iterator<Item = &OwnedFd> {
        self.0.iter().map(|p| p.pipe.end())
    }

    /// Goes on with those that are ready, in the order of [`Self::ends`].
    pub fn advance(&mut self, ready: &[bool]) {
        let now = Instant::now();
        let mut ready = ready.iter();
        self.0.retain_mut(|p| {
            if ready.next() != Some(&true) {
                return p.moved_at + STUCK > now;
            }
            let before = p.pipe.left();
            let goes = p.pipe.advance() == Progress::Goes;
            if p.pipe.left() < before {
                p.moved_at = now;
            }
            goes
        });
    }

    /// When there is something to do even if no app moves.
    pub fn deadline(&self) -> Option<Instant> {
        self.0.iter().map(|p| p.moved_at + STUCK).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClipData, ClipId, Format, linux::names};
    use std::{fs::File, io::Read};

    #[test]
    fn one_paste_too_many_gets_nothing_and_cuts_nobody_short() {
        let picture = ClipData::png(vec![7; 3 << 20]).with(Format::Rtf, vec![7; 5000]);
        let content = Content::of_clip(&picture, ClipId([1; 16])).unwrap();
        let mut pastes = Pastes::default();
        let mut paste = |name| {
            let (from, to) = rustix::pipe::pipe().unwrap();
            pastes.begin(&content, name, to);
            File::from(from)
        };
        let mut all: Vec<_> = (0..MOST).map(|_| paste(names::PNG)).collect();
        let mut got = Vec::new();
        paste(names::PNG).read_to_end(&mut got).unwrap();
        assert!(got.is_empty());
        // What is small still gets through, and the rest not even in part.
        paste("text/rtf").read_to_end(&mut got).unwrap();
        assert!(got.is_empty());
        paste(names::CLIP_ID).read_to_end(&mut got).unwrap();
        assert_eq!(got.len(), 32);

        got.clear();
        let mut first = all.remove(0);
        let reader = std::thread::spawn(move || first.read_to_end(&mut got).map(|_| got));
        while !reader.is_finished() {
            let mut ready = [false; MOST];
            ready[0] = true;
            pastes.advance(&ready[..pastes.0.len()]);
            if pastes.0.len() < MOST {
                break;
            }
        }
        assert!(reader.join().unwrap().unwrap() == picture.parts[0].1);
    }
}
