//! The other side of the socket: the command line, or a second launch.

use super::{
    ANSWER_LIMIT,
    messages::{Reply, Request},
    profile::is_running,
    socket::{SHORT, check_private, socket_path},
};
use crate::api::View;
use std::{
    io::{self, BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    path::Path,
    time::{Duration, Instant},
};

/// The other end of the socket. It blocks, so that a command-line tool needs
/// no runtime.
pub struct Client {
    pub(super) stream: BufReader<UnixStream>,
    /// The part of a line that came before a time limit ran out.
    partial: Vec<u8>,
}

impl Client {
    /// None if the app is not running with this profile.
    pub fn connect(dir: &Path) -> io::Result<Option<Self>> {
        Self::connect_at(dir, Path::new(SHORT))
    }

    pub(super) fn connect_at(dir: &Path, short: &Path) -> io::Result<Option<Self>> {
        let started = Instant::now();
        loop {
            // The folder is missing until the first run.
            let full = match dir.canonicalize() {
                Ok(d) => d,
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(e),
            };
            let path = socket_path(&full, short);
            let trusted = match path.parent() {
                Some(p) if p != full => check_private(p),
                _ => Ok(()),
            };
            match trusted.and_then(|()| UnixStream::connect(&path)) {
                Ok(s) => {
                    match s.set_write_timeout(Some(ANSWER_LIMIT)) {
                        // See `next`.
                        Err(e) if e.kind() != io::ErrorKind::InvalidInput => return Err(e),
                        _ => {}
                    }
                    return Ok(Some(Self {
                        stream: BufReader::new(s),
                        partial: Vec::new(),
                    }));
                }
                Err(e) => {
                    use io::ErrorKind::{ConnectionRefused, NotFound};
                    if !matches!(e.kind(), ConnectionRefused | NotFound) {
                        return Err(e);
                    }
                    // It may be starting up, with the lock and no socket yet.
                    if !is_running(dir) {
                        return Ok(None);
                    }
                    if started.elapsed() > ANSWER_LIMIT {
                        return Err(e);
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
    }

    pub fn send(&mut self, request: &Request) -> io::Result<()> {
        let mut line = serde_json::to_vec(request)?;
        line.push(b'\n');
        self.stream.get_mut().write_all(&line)
    }

    /// Sends a request and waits for its reply.
    pub fn ask(&mut self, request: &Request) -> io::Result<Reply> {
        self.send(request)?;
        match self.next(Some(ANSWER_LIMIT))? {
            Some(Reply::Error(why)) => Err(io::Error::other(why)),
            Some(reply) => Ok(reply),
            None => Err(io::ErrorKind::UnexpectedEof.into()),
        }
    }

    pub fn view(&mut self) -> io::Result<View> {
        match self.ask(&Request::View)? {
            Reply::View(v) => Ok(*v),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }

    /// The next message of a stream. None when the app has quit. Trying again
    /// after a `TimedOut` error loses nothing.
    pub fn next(&mut self, limit: Option<Duration>) -> io::Result<Option<Reply>> {
        match self.stream.get_ref().set_read_timeout(limit) {
            // macOS says this once the other side has hung up. Reading what is
            // left can't block then.
            Err(e) if e.kind() != io::ErrorKind::InvalidInput => return Err(e),
            _ => {}
        }
        match self.stream.read_until(b'\n', &mut self.partial) {
            Ok(_) => {}
            // What a blocking socket says when time is up.
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                return Err(io::ErrorKind::TimedOut.into());
            }
            Err(e) if e.kind() == io::ErrorKind::ConnectionReset => return Ok(None),
            Err(e) => return Err(e),
        }
        let line = std::mem::take(&mut self.partial);
        if line.last() != Some(&b'\n') {
            return Ok(None);
        }
        Ok(Some(serde_json::from_slice(&line)?))
    }
}
