//! Asking the helper for something, and giving up when it takes too long.

use super::{
    Shared, lock,
    pipes::DeadlineWriter,
    state::{LONGEST_GAP, State},
};
use crate::macos::wire::{self, Order};
use crate::macos::{awake, now};
use crate::*;
use bytes::Bytes;
use std::{
    io::{Read, Write},
    process::{ChildStdin, Command, Stdio},
    sync::{
        Arc, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
};

pub(super) enum Answer {
    Read {
        result: Result<ClipData, ReadError>,
        tiff: bool,
    },
    Written(Result<WriteOutcome, WriteError>),
    Copied(Result<(), WriteError>),
}

pub(super) enum AskError {
    /// It did not answer in time and was killed.
    Late,
    /// None was ready in time, or it died twice in a row over this.
    NoHelper,
}

impl Shared {
    /// Asks the helper, and once more if it dies over it. One that takes too
    /// long is killed.
    pub(super) fn ask(
        &self,
        order: impl Fn(u64) -> Order,
        content: &[&[u8]],
        limit: Duration,
    ) -> Result<Answer, AskError> {
        let _turn = lock(&self.asking);
        let started = now();
        let by = awake() + limit;
        for _ in 0..2 {
            let (helper, input, call) = self.begin_call(by)?;
            // If this fails, so does the helper.
            let _ = wire::send(
                &mut DeadlineWriter { to: &input, by },
                &order(call),
                content,
            );
            if let Some(answer) = self.wait_for_answer(helper, started, by)? {
                return Ok(answer);
            }
        }
        Err(AskError::NoHelper)
    }

    /// Waits for a helper that is ready. Returns its number, its input and the
    /// number of this call.
    ///
    /// One that is slow to start is not to blame, and would never get there if it
    /// were killed for that.
    fn begin_call(&self, by: Duration) -> Result<(u64, Arc<ChildStdin>, u64), AskError> {
        let mut s = lock(&self.state);
        loop {
            if let Some(h) = s.helper.as_mut().filter(|h| h.ready) {
                h.sending = true;
                let (helper, input) = (h.number, h.input.clone());
                s.calls += 1;
                s.waiting = Some(s.calls);
                return Ok((helper, input, s.calls));
            }
            if awake() >= by {
                return Err(AskError::NoHelper);
            }
            s = self.wait_for_change(s, by);
        }
    }

    /// None if the helper died over it.
    fn wait_for_answer(
        &self,
        helper: u64,
        started: Duration,
        by: Duration,
    ) -> Result<Option<Answer>, AskError> {
        let mut s = lock(&self.state);
        s.finish_sending(helper);
        loop {
            if let Some(a) = s.answer.take() {
                s.waiting = None;
                return Ok(Some(a));
            }
            if s.helper.as_ref().is_none_or(|h| h.number != helper) {
                s.waiting = None;
                return Ok(None);
            }
            if awake() >= by {
                s.waiting = None;
                s.last_look = s.last_look.or(Some(started.saturating_sub(LONGEST_GAP)));
                s.killed = true;
                if let Some(h) = &mut s.helper {
                    let _ = h.child.kill();
                }
                return Err(AskError::Late);
            }
            s = self.wait_for_change(s, by);
        }
    }

    fn wait_for_change<'a>(&self, s: MutexGuard<'a, State>, by: Duration) -> MutexGuard<'a, State> {
        let left = by.saturating_sub(awake());
        let woken = self.changed.wait_timeout(s, left);
        woken.unwrap_or_else(PoisonError::into_inner).0
    }

    pub(super) fn answer(&self, call: u64, answer: Answer) {
        let mut s = lock(&self.state);
        if s.waiting == Some(call) {
            s.answer = Some(answer);
        }
        self.changed.notify_all();
    }

    /// Empty if it is no image. In a process of its own, which gives back all the
    /// memory it took and takes nothing down with it if the image is broken. Ends
    /// early if something newer turns up, which would have to wait for it, or if
    /// the user pauses.
    pub(super) fn convert(
        &self,
        tiff: Bytes,
        at: Generation,
        limit: Duration,
    ) -> Result<Bytes, ReadError> {
        let mut command = Command::new(&self.options.helper);
        command
            .arg("--tiff-to-png")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let Ok(mut child) = command.spawn() else {
            return Ok(Bytes::new());
        };
        let (input, output) = (child.stdin.take(), child.stdout.take());
        let (mut input, mut output) = input.zip(output).expect("both are piped");
        let (mut png, done) = (Vec::new(), AtomicBool::new(false));
        let outdated =
            |s: &State| s.activity == Activity::Paused || s.seen.is_some_and(|g| g != at);
        let (read, gave_up) = std::thread::scope(|scope| {
            scope.spawn(move || input.write_all(&tiff));
            let watchdog = scope.spawn(|| {
                let on = |s: &mut State| !done.load(Relaxed) && !outdated(s);
                let s = self
                    .changed
                    .wait_timeout_while(lock(&self.state), limit, on);
                let s = s.unwrap_or_else(PoisonError::into_inner).0;
                if done.load(Relaxed) {
                    return None;
                }
                let _ = child.kill();
                Some(if outdated(&s) {
                    ReadError::Changed
                } else {
                    ReadError::TimedOut
                })
            });
            // Its output ends when it does.
            let read = output.read_to_end(&mut png).is_ok();
            let s = lock(&self.state);
            done.store(true, Relaxed);
            drop(s);
            self.changed.notify_all();
            (read, watchdog.join().unwrap_or(None))
        });
        let succeeded = child.wait().is_ok_and(|s| s.success());
        match gave_up {
            Some(e) => Err(e),
            None if read && succeeded => Ok(png.into()),
            None => Ok(Bytes::new()),
        }
    }
}
