//! Pipes and processes that may hang, with a limit on each wait.

use super::lock;
use crate::macos::awake;
use crate::*;
use std::{
    io::{self, Write},
    os::fd::{AsRawFd, RawFd},
    process::{Child, ChildStdin},
    sync::{Arc, Condvar, Mutex},
};

pub(super) fn set_nonblocking(fd: &impl AsRawFd) {
    let fd = fd.as_raw_fd();
    // SAFETY: the descriptor is open, and only our end of the pipe is changed.
    unsafe {
        libc::fcntl(
            fd,
            libc::F_SETFL,
            libc::fcntl(fd, libc::F_GETFL) | libc::O_NONBLOCK,
        )
    };
}

/// Waits until one of these is ready or closed, and says which. None if that
/// takes until `by`, on [`awake`]'s clock.
pub(super) fn wait_until_ready<const N: usize>(
    all: &[(RawFd, i16); N],
    by: Option<Duration>,
) -> Option<usize> {
    loop {
        let left = by.map_or(-1, |by| {
            // Rounded up, or the last millisecond would be spent in circles.
            by.saturating_sub(awake())
                .as_micros()
                .div_ceil(1000)
                .min(1 << 30) as i32
        });
        let mut p = all.map(|(fd, events)| libc::pollfd {
            fd,
            events,
            revents: 0,
        });
        // SAFETY: `p` holds N valid entries.
        match unsafe { libc::poll(p.as_mut_ptr(), N as libc::nfds_t, left) } {
            1.. => return p.iter().position(|p| p.revents != 0),
            0 => return None,
            // Interrupted by a signal.
            _ => {}
        }
    }
}

/// Writes to a pipe whose other end may be stuck, until `by`.
pub(super) struct DeadlineWriter<'a> {
    pub(super) to: &'a ChildStdin,
    pub(super) by: Duration,
}

impl Write for DeadlineWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        loop {
            match (&mut &*self.to).write(bytes) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    let to = [(self.to.as_raw_fd(), libc::POLLOUT)];
                    if wait_until_ready(&to, Some(self.by)).is_none() {
                        return Err(io::ErrorKind::TimedOut.into());
                    }
                }
                done => return done,
            }
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Waits for a process, and kills it if that takes until `by`, on [`awake`]'s
/// clock.
pub(super) fn wait_or_kill(mut child: Child, by: Duration) {
    let pid = child.id() as libc::pid_t;
    let done = Arc::new((Mutex::new(false), Condvar::new()));
    let told = done.clone();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let left = by.saturating_sub(awake());
            let late = told.1.wait_timeout_while(lock(&told.0), left, |d| !*d);
            if late.is_ok_and(|(_, w)| w.timed_out()) {
                // SAFETY: no preconditions. The number is still its own, because
                // it is waited for only below, or it has just ended and the
                // system does not reuse numbers that fast.
                unsafe { libc::kill(pid, libc::SIGKILL) };
            }
        });
        let _ = child.wait();
        *lock(&done.0) = true;
        done.1.notify_all();
    })
}
