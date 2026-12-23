//! What the people do, and what counts as copied when.

use super::{
    May,
    clipboard::{Watch, Watched, image},
    trace,
};
use crate::*;
use clipsync_clipboard::{Flags, Generation};
use std::{collections::HashSet, sync::atomic::Ordering::Relaxed};

/// One thing somebody copied.
pub(super) struct Copied {
    pub(super) at: Instant,
    pub(super) by: usize,
    /// A secret, or made while sharing was paused.
    pub(super) stays: bool,
    /// On its own device it is as good as copied at this moment, and nothing
    /// older may replace it.
    ///
    /// That is `at` for a secret. What the engine finds on the clipboard after a
    /// pause or a restart could be from any time since it last looked. Rather
    /// than guess, it protects the user's own copy, so that counts from then.
    pub(super) held_from: Option<Instant>,
    /// An old clip of ours, from a clipboard history.
    pub(super) fetched: bool,
    /// Such a one that the engine saw only at its first look. It can't tell it
    /// from what was there all along, so it protects nothing.
    pub(super) in_doubt: bool,
}

pub(super) struct Person {
    pub(super) dev: Dev,
    pub(super) watch: Watch,
    pub(super) paused: bool,
    pub(super) skew: i64,
    pub(super) life: u32,
    pub(super) started: Instant,
}

pub(super) async fn start(
    may: May,
    lab: &Lab,
    i: usize,
    watch: Watch,
    life: u32,
    skew: i64,
) -> Person {
    let (mut c, mut d) = lab.config(i, skew);
    c.clipboard = Arc::new(Watched {
        watch: watch.clone(),
        life,
        who: i,
        host: may.cuts.then(|| d.host.clone()),
    });
    if watch.fails.load(Relaxed) {
        c.inline_clipboard = Some(ms(watch.roll() % 300));
    }
    d.clip = watch.clip.clone();
    let dev = d.with(Engine::start(c).await.unwrap());
    let paused = dev.view().paused;
    Person {
        dev,
        watch,
        paused,
        skew,
        life,
        started: Instant::now(),
    }
}

impl Person {
    /// The engine has not heard what is on the clipboard.
    pub(super) fn is_starting(&self) -> bool {
        self.watch.clip.owes_current()
    }

    /// It is about to be paused. What it was not told of stays here too.
    pub(super) fn stops_looking(&self, who: usize, copies: &mut [Copied]) {
        if !self.watch.looked.load(Relaxed) {
            return;
        }
        let mut known = copies.len();
        if self.watch.clip.has_news()
            && let Some(k) = copies.iter().rposition(|c| c.by == who)
            && self.watch.there() == Some(k)
        {
            copies[k].stays = true;
            known = k;
        }
        self.watch.known.store(known, Relaxed);
    }
}

/// What `who` copied and still had when the engine looked counts from then.
///
/// But a fetched clip has our marker. At the first look after a start, that is one
/// the engine remembers with the time it had, or it is in doubt.
pub(super) fn found_again(who: usize, p: &Person, copies: &mut [Copied]) {
    let mut before = None;
    let mut lives = HashSet::new();
    for l in p.watch.looks.lock().unwrap().iter() {
        let first = lives.insert(l.life);
        let Some(k) = l.copy else { continue };
        if before.replace((l.life, k)) == Some((l.life, k)) {
            continue;
        }
        let c = &mut copies[k];
        let remembered = first && c.fetched;
        if c.by == who
            && !remembered
            && !c.in_doubt
            && k >= l.known
            && l.wrote.is_none_or(|w| w < c.at)
        {
            c.held_from = Some(l.at);
        }
    }
}

/// The engine stops. If the user has fetched an old clip that it has not seen, the
/// next one finds that at its first look. Whatever was there before is gone.
pub(super) fn doubt(who: usize, watch: &Watch, copies: &mut [Copied]) {
    let Some(k) = watch.there().filter(|k| copies[*k].by == who) else {
        return;
    };
    if copies[k].fetched && watch.clip.has_news() {
        copies[k].in_doubt = true;
        for c in copies.iter_mut().filter(|c| c.by == who) {
            c.held_from = None;
        }
    }
}

/// Somebody copies something. `unwatched` means that their engine doesn't see
/// it happen.
pub(super) fn copy(
    may: May,
    who: usize,
    watch: &Watch,
    unwatched: bool,
    copies: &mut Vec<Copied>,
    next: &mut impl FnMut() -> u64,
) {
    // It can't be said which came first, a copy or a write that nobody saw.
    if !watch.unheard.lock().unwrap().is_empty() && !watch.clip.owes_current() {
        watch.clip.report();
    }
    let k = copies.len();
    let unknown = may.unknown && next().is_multiple_of(10);
    let secret = !unknown && may.private && next().is_multiple_of(8);
    let old = (may.history && !unknown && !secret && next().is_multiple_of(5))
        .then(|| watch.fetchable(next()))
        .flatten();
    let stays = secret || unwatched || unknown;
    let at = Instant::now();
    copies.push(Copied {
        at,
        by: who,
        stays,
        held_from: stays.then_some(at),
        fetched: old.is_some(),
        in_doubt: false,
    });
    let note = if stays { ", which stays" } else { "" };
    let how = if old.is_some() { "fetches" } else { "copies" };
    trace(|| {
        format!(
            "{who} {how} {k}{note}{}",
            if unknown { ", unknown" } else { "" }
        )
    });
    *watch.copied.lock().unwrap() = at;
    if unknown {
        // Before anybody hears of it.
        let next = Generation(watch.clip.generation().0 + 1);
        *watch.unknown.lock().unwrap() = Some((next, k));
        watch.clip.user_copy_unknown();
        return;
    }
    let data = if may.large && next().is_multiple_of(4) {
        image(k, (300 << 10) + (next() % (3 << 20)) as usize)
    } else {
        ClipData::text(format!("{k} copied by {who}"))
    };
    if let Some(id) = old {
        // It has a number of its own, so that it can be told from the first time.
        watch.clip.user_fetches(id, data);
        return;
    }
    let flags = Flags {
        concealed: secret,
        ..Flags::default()
    };
    watch.clip.user_copy_with(data, flags);
}
