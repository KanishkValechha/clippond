//! What must hold while a story runs, and once everything has healed.

use super::{
    May,
    people::{Copied, Person},
    story::Route,
};
use crate::*;
use std::collections::{BTreeMap, HashSet};

/// What the screens may not claim, whatever else is going on.
pub(super) fn honest(people: &[Person], routes: &[Route], wrong: &mut Vec<String>) {
    for (i, p) in people.iter().enumerate() {
        let v = p.dev.view();
        for (j, q) in people.iter().enumerate().filter(|(j, _)| *j != i) {
            let mut between = routes.iter().filter(|r| (r.a, r.b) == (i.min(j), i.max(j)));
            // An idle dead device may take 5 s to notice.
            let long_gone = between.all(|r| r.broken_since.is_some_and(|t| t.elapsed() > secs(6)))
                && p.started.elapsed() > secs(6);
            let state = find(&v, q.dev.id).map(|d| d.state);
            if long_gone && state == Some(DeviceState::Connected) {
                wrong.push(format!(
                    "honest: {i} says {j} is connected, and it can't be"
                ));
            }
            let Some(last) = &v.last else { continue };
            let said = last
                .deliveries
                .iter()
                .find(|(d, _)| *d == q.dev.id)
                .map(|(_, s)| *s);
            if said == Some(Delivery::OnClipboard)
                && !q.watch.log.lock().unwrap().iter().any(|w| w.id == last.id)
                && last.from != Some(q.dev.id)
            {
                wrong.push(format!(
                    "honest: {i} says {j} has a clip on its clipboard. It never did"
                ));
            }
        }
    }
}

pub(super) fn judge(
    may: May,
    people: &[Person],
    copies: &[Copied],
    restarts: &[(usize, Instant)],
    wrong: &mut Vec<String>,
) {
    let logs: Vec<_> = people.iter().map(|p| p.watch.log.lock().unwrap()).collect();
    let forgot = |who: usize, since: Instant| restarts.iter().any(|(i, t)| *i == who && *t > since);

    for (i, log) in logs.iter().enumerate() {
        let mut once = HashSet::new();
        for w in log.iter() {
            if !once.insert((w.id, w.life)) {
                wrong.push(format!("once: copy {} was written to {i} twice", w.copy));
            }
            // Nothing older may replace what this person copied here.
            let own = copies.iter().rfind(|c| c.by == i && c.at <= w.at);
            if let Some(own) = own
                && !own.in_doubt
                && own.at > copies[w.copy].at + may.close()
            {
                let why = if restarts
                    .iter()
                    .any(|(r, t)| *r == i && *t > own.at && *t <= w.at)
                {
                    "own-after-restart"
                } else {
                    "own"
                };
                wrong.push(format!(
                    "{why}: copy {} replaced {i}'s own, made {:?} later",
                    w.copy,
                    own.at - copies[w.copy].at
                ));
            }
        }
    }

    // The newest copy that anybody could still pass on. Whoever received it
    // can, until they restart or copy something private. After a restart the
    // engine knows its own clip by the marker and leaves it alone, but it does
    // not read it again, so it has nothing to give.
    let written_elsewhere = |k: usize| {
        logs.iter()
            .enumerate()
            .filter(|(i, _)| *i != copies[k].by)
            .any(|(i, l)| {
                let covered = |t| copies.iter().any(|o| o.by == i && o.held_from >= Some(t));
                l.iter()
                    .any(|w| w.copy == k && !forgot(i, w.at) && !covered(w.at))
            })
    };
    let only_shows = |i: usize, k: usize| {
        let c = &copies[k];
        let since = if c.by == i {
            c.fetched.then_some(c.at)
        } else {
            logs[i].iter().rfind(|w| w.copy == k).map(|w| w.at)
        };
        since.is_some_and(|t| forgot(i, t))
    };
    let reachable = |k: &usize| {
        let c = &copies[*k];
        // In the order they were made, as both can fall in one millisecond.
        let hidden = copies[*k..].iter().any(|o| o.by == c.by && o.stays);
        !c.stays && (written_elsewhere(*k) || !(hidden || forgot(c.by, c.at)))
    };
    let newest = (0..copies.len()).rev().find(reachable);
    let mut has = BTreeMap::new();
    for (i, p) in people.iter().enumerate() {
        let held = |k: usize| copies[k].held_from.filter(|_| copies[k].by == i);
        let since = |k: usize| held(k).unwrap_or(copies[k].at);
        let own = (0..copies.len())
            .filter(|k| held(*k).is_some())
            .max_by_key(|k| since(*k));
        let want = newest.into_iter().chain(own).max_by_key(|k| since(*k));
        let got = p.watch.there();
        has.insert(i, got);
        let (Some(w), Some(g)) = (want, got) else {
            if want.is_some() {
                wrong.push(format!("same: {i} has nothing, not copy {want:?}"));
            }
            continue;
        };
        let near = since(w).saturating_duration_since(since(g)) < may.close();
        if w != g && !near {
            wrong.push(format!(
                "same: {i} has copy {g} by {} and not {w} by {}, made {:?} later",
                copies[g].by,
                copies[w].by,
                since(w).saturating_duration_since(since(g))
            ));
        }
        // Everybody has answered by now, one way or the other.
        let v = p.dev.view();
        for (to, d) in v.last.iter().flat_map(|l| &l.deliveries) {
            if matches!(
                d,
                Delivery::Waiting
                    | Delivery::Sending { .. }
                    | Delivery::Retrying
                    | Delivery::Received
            ) {
                let to = people.iter().position(|q| q.dev.id == *to);
                wrong.push(format!("stuck: {i} still shows {d:?} for {to:?}"));
            }
        }
    }
    // Copies made almost together may go either way, but the same way for all.
    let sharing: HashSet<_> = has
        .iter()
        .filter(|(i, k)| {
            let private = |k: usize| copies[k].by == **i && copies[k].held_from.is_some();
            !k.is_some_and(|k| private(k) || only_shows(**i, k))
        })
        .map(|(_, k)| *k)
        .collect();
    if sharing.len() > 1 {
        let times = || sharing.iter().flatten().map(|k| copies[*k].at);
        let apart = times().max().zip(times().min()).map(|(a, b)| a - b);
        let kind = if apart.is_some_and(|d| d < may.close()) {
            "tie"
        } else {
            "same"
        };
        wrong.push(format!("{kind}: they ended up apart: {has:?}"));
    }
}
