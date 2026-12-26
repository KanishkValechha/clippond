mod epochs;
mod introductions;
mod limits;

use super::*;
use super::{
    merge::{Change, MAX_INTRODUCED},
    roster::Roster,
};
use crate::{identity::DeviceId, tls::Trust, wire};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

fn info(name: &str) -> wire::PairInfo {
    wire::PairInfo {
        name: name.into(),
        your_epoch: 1,
        ..Default::default()
    }
}

fn dev(n: u8) -> DeviceId {
    DeviceId([n; 32])
}

fn entry(id: DeviceId, epoch: u64, removed: bool) -> wire::Member {
    wire::Member {
        id: id.0.to_vec(),
        name: "x".into(),
        epoch,
        removed,
        ..Default::default()
    }
}

fn list(list: Vec<wire::Member>) -> wire::Members {
    wire::Members { list }
}

/// A device with an id outside the range `dev` gives.
fn stranger(n: usize) -> DeviceId {
    let mut id = [0xff; 32];
    id[..8].copy_from_slice(&(n as u64).to_be_bytes());
    DeviceId(id)
}

/// Both users press the buttons.
fn pair_up(a: DeviceId, ma: &mut Members, b: DeviceId, mb: &mut Members) {
    let says = |m: &Members, to| wire::PairInfo {
        your_epoch: m.next_epoch(&to),
        ..info("paired")
    };
    let (from_a, from_b) = (says(ma, b), says(mb, a));
    assert!(ma.pair(b, &from_b) && mb.pair(a, &from_a));
}

/// Different on every run.
fn noise() -> (u64, impl FnMut(usize) -> usize) {
    let seed = u64::from(getrandom::u32().unwrap()) | 1;
    let mut x = seed;
    let next = move |n: usize| {
        x = x
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (x >> 33) as usize % n
    };
    (seed, next)
}
