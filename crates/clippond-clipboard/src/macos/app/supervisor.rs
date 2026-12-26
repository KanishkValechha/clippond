//! Keeps a helper running, and passes on what it says.

use super::{
    Shared,
    asking::Answer,
    lock,
    pipes::{set_nonblocking, wait_until_ready},
    state::{LONGEST_GAP, Running},
};
use crate::macos::names::Filled;
use crate::macos::wire::{self, News, Order};
use crate::macos::{awake, now};
use crate::*;
use std::{
    io::{self, BufReader, Read},
    os::fd::{AsRawFd, RawFd},
    process::{ChildStdout, Stdio},
    sync::{Arc, PoisonError},
};

/// After so many in a row that crash before doing anything, the user should know.
const USELESS_LIMIT: u32 = 5;

#[derive(Clone, Copy, PartialEq)]
enum End {
    /// It asked to be replaced, or we stopped it because another app is stuck.
    Planned,
    /// It crashed after it had done some work.
    Useful,
    Useless,
}

/// What is known about the helper that runs now.
struct Run {
    if_it_crashes: End,
    /// It is reading something small, and another app may never hand that over.
    asking: Option<Generation>,
    /// It says that all is well. One that says so and then dies has done nothing
    /// yet, so this counts only once it has.
    promised: Option<Access>,
}

impl Shared {
    /// Keeps a helper running until this is dropped.
    pub(super) fn supervise(&self, first: BufReader<ChildStdout>) {
        let mut next = Ok(first);
        let mut useless = 0;
        loop {
            let end = match next {
                Ok(from) => {
                    let end = self.listen(from);
                    self.remove_helper();
                    end
                }
                Err(_) => End::Useless,
            };
            useless = if end == End::Useless { useless + 1 } else { 0 };
            if useless == USELESS_LIMIT {
                self.set_access(Access::Unsupported(
                    "the clipboard helper keeps stopping".into(),
                ));
            }
            // 50 ms, and then twice as long each time up to 6 s.
            let wait = if end == End::Planned {
                0
            } else {
                50 << useless.min(7)
            };
            let s = lock(&self.state);
            let wait = Duration::from_millis(wait);
            let s = self.changed.wait_timeout_while(s, wait, |s| !s.closing);
            if s.unwrap_or_else(PoisonError::into_inner).0.closing {
                return;
            }
            next = self.spawn();
        }
    }

    pub(super) fn spawn(&self) -> io::Result<BufReader<ChildStdout>> {
        let mut command = self.options.command();
        if let Some(every) = self.options.every {
            command.arg("--every-ms").arg(every.as_millis().to_string());
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let (input, output) = (child.stdin.take(), child.stdout.take());
        let (input, output) = input.zip(output).expect("both are piped");
        set_nonblocking(&input);
        let mut s = lock(&self.state);
        if s.closing {
            // Whoever is closing has not seen this one, and is waiting for us.
            drop(s);
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::ErrorKind::Interrupted.into());
        }
        s.helpers += 1;
        s.helper = Some(Running {
            number: s.helpers,
            child,
            input: Arc::new(input),
            ready: false,
            sending: false,
            unsent: Vec::new(),
        });
        (s.last_heard, s.resting, s.killed) = (awake(), false, false);
        Ok(BufReader::new(output))
    }

    /// Waits for the process, so that nothing of it is left.
    fn remove_helper(&self) {
        let gone = {
            let mut s = lock(&self.state);
            s.last_look = s.last_look.or(Some(now().saturating_sub(LONGEST_GAP)));
            s.helper.take()
        };
        self.changed.notify_all();
        if let Some(mut h) = gone {
            // It has closed its output, so it is dead or as good as dead.
            let _ = h.child.kill();
            let _ = h.child.wait();
        }
    }

    /// Passes on what the helper says until it ends.
    fn listen(&self, mut from: BufReader<ChildStdout>) -> End {
        let mut run = Run {
            if_it_crashes: End::Useless,
            asking: None,
            promised: None,
        };
        loop {
            if from.buffer().is_empty()
                && !self.wait_for_news(from.get_ref().as_raw_fd(), run.asking.is_some())
            {
                return self.fell_silent(&run);
            }
            let Ok(news) = wire::receive(&mut from) else {
                let late = lock(&self.state).killed;
                return if late {
                    End::Planned
                } else {
                    run.if_it_crashes
                };
            };
            lock(&self.state).last_heard = awake();
            if !matches!(news, News::Ready(_) | News::Access(_) | News::Asking(_)) {
                run.if_it_crashes = End::Useful;
                if let Some(access) = run.promised.take() {
                    self.set_access(access);
                }
            }
            if let Some(end) = self.on_news(news, &mut from, &mut run) {
                return end;
            }
        }
    }

    /// If it was busy with another app, that one is stuck and not the helper.
    fn fell_silent(&self, run: &Run) -> End {
        let mut s = lock(&self.state);
        s.stuck = run.asking.or(s.stuck);
        let silent = awake().saturating_sub(s.last_heard);
        s.last_look = Some(now().saturating_sub(silent + LONGEST_GAP));
        if run.asking.is_some() {
            End::Planned
        } else {
            run.if_it_crashes
        }
    }

    /// Some if the helper is done.
    fn on_news(&self, news: News, from: &mut impl Read, run: &mut Run) -> Option<End> {
        match news {
            News::Ready(access) => {
                self.on_ready();
                let gave_up = matches!(lock(&self.state).access, Access::Unsupported(_));
                if gave_up && access == Access::Allowed {
                    run.promised = Some(access);
                } else {
                    self.set_access(access);
                }
            }
            News::Access(access) => {
                run.promised = None;
                self.set_access(access);
            }
            News::Asking(at) => run.asking = at,
            News::Alive => {}
            News::Resting(since) => {
                let mut s = lock(&self.state);
                // Nobody looks meanwhile, however long it takes.
                (s.last_look, s.resting) = (since, since.is_some());
            }
            News::Changed(snapshot) => {
                let mut s = lock(&self.state);
                // Otherwise it is from before a pause.
                if s.seen.is_some() {
                    s.set_seen(&snapshot);
                    self.emit(s, Event::Changed(snapshot));
                }
            }
            News::Current(snapshot) => {
                let mut s = lock(&self.state);
                if s.activity != Activity::Paused {
                    s.set_seen(&snapshot);
                    self.emit(s, Event::Current(snapshot));
                }
            }
            News::Read { call, result, tiff } => {
                let result = match result.map(|sizes| wire::parts(from, &sizes)) {
                    Ok(Ok(parts)) => Ok(ClipData {
                        parts: parts.into_iter().map(|(f, b)| (f, b.into())).collect(),
                    }),
                    Ok(Err(_)) => return Some(run.if_it_crashes),
                    Err(e) => Err(e),
                };
                self.answer(call, Answer::Read { result, tiff });
            }
            News::Written {
                call,
                result,
                covered,
            } => {
                if let Ok(WriteOutcome::Written(g)) = result {
                    let mut s = lock(&self.state);
                    (s.seen, s.filled) = (s.seen.map(|_| g), Filled::Known);
                }
                if covered {
                    lock(&self.state).covered += 1;
                    eprintln!("Something was copied just as a clip arrived, and is lost.");
                }
                self.answer(call, Answer::Written(result));
            }
            News::Copied { call, result } => self.answer(call, Answer::Copied(result)),
            News::Leaving { last_look } => {
                lock(&self.state).last_look = Some(last_look);
                return Some(End::Planned);
            }
        }
        None
    }

    fn on_ready(&self) {
        let mut s = lock(&self.state);
        if let Some(h) = &mut s.helper {
            h.ready = true;
        }
        let start = Order::Start(s.start_info());
        s.send(start);
        s.last_look = None;
        self.changed.notify_all();
    }

    /// Waits for the helper to say something, or to end. False if it is late.
    fn wait_for_news(&self, helper: RawFd, asking: bool) -> bool {
        let nudge = self.nudge.0.as_raw_fd();
        loop {
            let due = lock(&self.state).deadline(asking, self.options.every);
            match wait_until_ready(&[(helper, libc::POLLIN), (nudge, libc::POLLIN)], due) {
                Some(0) => return true,
                Some(_) => _ = (&self.nudge.0).read(&mut [0; 64]),
                // It may have been given more time meanwhile.
                None => {
                    let due = lock(&self.state).deadline(asking, self.options.every);
                    if due.is_some_and(|d| awake() >= d) {
                        return false;
                    }
                }
            }
        }
    }
}
