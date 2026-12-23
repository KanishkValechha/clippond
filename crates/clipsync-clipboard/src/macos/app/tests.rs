use super::*;
use super::{asking::Answer, state::State};
use crate::macos::{Options, Pasteboard};
use crate::*;
use std::{
    io,
    sync::{Condvar, Mutex},
};

/// It can be 50 MB, and would stay until the next one.
#[test]
fn an_answer_nobody_waits_for_is_thrown_away() {
    for (waiting, kept) in [(None, false), (Some(8), false), (Some(7), true)] {
        let shared = Shared {
            options: Options::new(Pasteboard::Named("x".into())).unwrap(),
            asking: Mutex::default(),
            state: Mutex::new(State {
                calls: 7,
                waiting,
                ..State::new()
            }),
            changed: Condvar::new(),
            nudge: io::pipe().unwrap(),
        };
        shared.answer(
            7,
            Answer::Read {
                result: Err(ReadError::Gone),
                tiff: false,
            },
        );
        assert_eq!(lock(&shared.state).answer.is_some(), kept);
    }
}
