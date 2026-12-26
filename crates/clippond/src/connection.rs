//! Talks to the running app over its control socket.

use crate::{Failure, Outcome};
use clippond_core::{
    api::{Command, View},
    control::{Client, Reply, Request},
};
use std::{
    io,
    path::Path,
    time::{Duration, Instant},
};

/// How long the app may take to act on a request.
pub const PATIENCE: Duration = Duration::from_secs(5);

pub fn connect(dir: &Path) -> Outcome<Client> {
    Client::connect(dir)?.ok_or_else(Failure::not_running)
}

pub fn watch(dir: &Path, request: &Request) -> Outcome<Client> {
    let mut c = connect(dir)?;
    c.send(request)?;
    Ok(c)
}

pub fn tell(dir: &Path, command: Command) -> Outcome {
    connect(dir)?.ask(&Request::Do(command))?;
    Ok(())
}

/// Passes on everything the app reports, until it quits.
pub fn follow(dir: &Path, mut tell: impl FnMut(Reply)) -> Outcome {
    let mut watch = watch(dir, &Request::Watch)?;
    let mut again = false;
    loop {
        while let Some(reply) = watch.next(None)? {
            if std::mem::take(&mut again) {
                eprintln!("This fell behind and missed some news. Going on from here.");
            }
            tell(reply);
        }
        // It hangs up on whoever is too slow, as well as when it quits.
        let Some(next) = Client::connect(dir)? else {
            return Ok(());
        };
        watch = next;
        // Fails if it quit just now, and then the next look tells.
        again = watch.send(&Request::Watch).is_ok();
    }
}

/// The next view. With no limit it waits for as long as it takes.
pub fn next_view(watch: &mut Client, by: Option<Instant>) -> Outcome<View> {
    loop {
        let left = match by {
            Some(by) => Some(
                by.checked_duration_since(Instant::now())
                    .filter(|d| !d.is_zero())
                    .ok_or(io::Error::from(io::ErrorKind::TimedOut))?,
            ),
            None => None,
        };
        match watch.next(left)? {
            Some(Reply::View(v)) => return Ok(*v),
            Some(_) => {}
            None => return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into()),
        }
    }
}

pub fn until<T>(watch: &mut Client, f: impl Fn(&View) -> Option<T>) -> Outcome<T> {
    let by = Instant::now() + PATIENCE;
    loop {
        if let Some(t) = f(&next_view(watch, Some(by))?) {
            return Ok(t);
        }
    }
}
