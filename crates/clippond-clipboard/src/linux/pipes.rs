//! Content on its way through a pipe, without ever waiting for the other end.

use bytes::Bytes;
use rustix::{
    buffer::spare_capacity,
    io::{Errno, ioctl_fionbio, read, write},
    pipe::{PipeFlags, fcntl_setpipe_size, pipe_with},
};
use std::{
    io,
    os::fd::{AsFd, OwnedFd},
};

/// The most a pipe may hold without special rights. With room for this much
/// instead of 64 KB, two processes wait for each other sixteen times less often.
const LARGE: usize = 1 << 20;

/// Where most pipes start, and enough for nearly all text.
const ORDINARY: usize = 64 << 10;

/// Whether there is more to come.
#[derive(PartialEq, Eq, Debug)]
pub enum Progress {
    Goes,
    Done,
    /// More than was allowed. Only for what comes in.
    TooMuch,
    /// It ended before all was through. Only for what comes in.
    Broken,
}

/// Content that an app is handing over to us.
pub struct Incoming {
    from: OwnedFd,
    got: Vec<u8>,
    max: u64,
}

impl Incoming {
    /// With the end that the app writes to.
    pub fn new(max: u64) -> io::Result<(Self, OwnedFd)> {
        let (from, to) = pipe_with(PipeFlags::CLOEXEC)?;
        // Only our end. The app may not expect that its own doesn't block.
        ioctl_fionbio(&from, true)?;
        let _ = fcntl_setpipe_size(&from, LARGE);
        let got = Vec::new();
        Ok((Self { from, got, max }, to))
    }

    /// Takes what is there, once, so that others get their turn.
    pub fn advance(&mut self) -> Progress {
        if self.got.capacity() - self.got.len() < ORDINARY {
            self.got.reserve(ORDINARY.max(self.got.len()));
        }
        match read(&self.from, spare_capacity(&mut self.got)) {
            Ok(0) => Progress::Done,
            Ok(_) if self.got.len() as u64 > self.max => Progress::TooMuch,
            Ok(_) | Err(Errno::AGAIN | Errno::INTR) => Progress::Goes,
            Err(_) => Progress::Broken,
        }
    }

    pub fn into_bytes(mut self) -> Bytes {
        self.got.shrink_to_fit();
        self.got.into()
    }
    pub fn so_far(&self) -> &[u8] {
        &self.got
    }
    pub fn end(&self) -> &OwnedFd {
        &self.from
    }
}

/// Content that we are handing over to an app.
pub struct Outgoing {
    to: OwnedFd,
    left: Bytes,
}

impl Outgoing {
    pub fn new(to: OwnedFd, content: Bytes) -> io::Result<Self> {
        ioctl_fionbio(&to, true)?;
        if content.len() > ORDINARY {
            let _ = fcntl_setpipe_size(to.as_fd(), LARGE);
        }
        Ok(Self { to, left: content })
    }

    /// Gives what fits, once. An app that has gone away is done too.
    pub fn advance(&mut self) -> Progress {
        match write(&self.to, &self.left) {
            Ok(n) => _ = self.left.split_to(n),
            Err(Errno::AGAIN | Errno::INTR) => {}
            Err(_) => return Progress::Done,
        }
        if self.left.is_empty() {
            Progress::Done
        } else {
            Progress::Goes
        }
    }

    pub fn left(&self) -> usize {
        self.left.len()
    }
    pub fn end(&self) -> &OwnedFd {
        &self.to
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_arrives_whole_and_no_more_than_allowed() {
        for (size, max, end) in [
            (0, 10, Progress::Done),
            (3 << 20, 3 << 20, Progress::Done),
            (3 << 20, (3 << 20) - 1, Progress::TooMuch),
        ] {
            let sent = Bytes::from(vec![7; size]);
            let (mut from, to) = Incoming::new(max).unwrap();
            let mut to = Some(Outgoing::new(to, sent.clone()).unwrap());
            let last = loop {
                // Closes our end once everything is through.
                if to.as_mut().is_some_and(|o| o.advance() == Progress::Done) {
                    to = None;
                }
                match from.advance() {
                    Progress::Goes => {}
                    last => break last,
                }
            };
            assert_eq!(last, end);
            if end == Progress::Done {
                assert!(from.into_bytes() == sent);
            }
        }
    }
}
