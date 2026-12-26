//! What the app and its helper say to each other, over the helper's standard
//! input and output. Each frame is a length, that much JSON, and then the
//! content the JSON announces, untouched.

use super::names::Filled;
use crate::*;
use serde::de::DeserializeOwned;
use std::io::{self, Read, Write};

/// From the app to the helper.
#[derive(Serialize, Deserialize, Debug)]
pub enum Order {
    /// Always the first. The helper before this one may have left something
    /// to know.
    Start(Start),
    Activity(Activity),
    /// Look every second whether the user has changed what we may read.
    WatchAccess(bool),
    Read {
        call: u64,
        at: Generation,
        want: Vec<Format>,
        max_bytes: u64,
    },
    /// The content follows, in this order.
    Write {
        call: u64,
        id: ClipId,
        expected: Generation,
        parts: Vec<(Format, u64)>,
    },
    /// The text there now, private or not. The answer is a `Read`.
    Paste {
        call: u64,
        max_bytes: u64,
    },
    /// As if the user had copied it in some app. That many bytes of text follow.
    Copy {
        call: u64,
        secret: bool,
        bytes: u64,
    },
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Start {
    pub activity: Activity,
    /// The last state that was reported. None if nobody has been told what is
    /// on the clipboard since watching began.
    pub seen: Option<Generation>,
    /// What was in it. Unless we know it, the app may still be busy.
    pub filled: Filled,
    /// When somebody last looked, by [`super::now`].
    pub last_look: Duration,
    /// The app that owns this one doesn't answer.
    pub stuck: Option<Generation>,
    pub watch_access: bool,
}

/// From the helper to the app.
#[derive(Serialize, Deserialize, Debug)]
pub enum News {
    /// The first, before touching the clipboard.
    Ready(Access),
    Access(Access),
    Changed(Snapshot),
    Current(Snapshot),
    /// Some when it starts to read small things that another app may never
    /// hand over, and None once it has them.
    Asking(Option<Generation>),
    /// Some when it stops looking because nobody is at the computer, with the
    /// time of the last look. None when it goes on.
    Resting(Option<Duration>),
    /// Nothing happened for a while, and it is still looking.
    Alive,
    /// The content follows, in this order. An image may be TIFF.
    Read {
        call: u64,
        result: Result<Vec<(Format, u64)>, ReadError>,
        tiff: bool,
    },
    Written {
        call: u64,
        result: Result<WriteOutcome, WriteError>,
        /// Somebody else copied in the last instant before it, and that is gone.
        covered: bool,
    },
    Copied {
        call: u64,
        result: Result<(), WriteError>,
    },
    /// It has grown and wants to be replaced. Nothing was wrong.
    Leaving {
        last_look: Duration,
    },
}

const SMALL: usize = 32 << 10;

/// A frame up to its content.
fn head(message: &impl Serialize) -> Vec<u8> {
    let mut out = vec![0; 4];
    serde_json::to_writer(&mut out, message).expect("plain data can be written as JSON");
    let len = (out.len() - 4) as u32;
    out[..4].copy_from_slice(&len.to_le_bytes());
    out
}

pub fn send(to: &mut impl Write, message: &impl Serialize, content: &[&[u8]]) -> io::Result<()> {
    let mut head = head(message);
    // One write wakes the other side once.
    if content.iter().map(|c| c.len()).sum::<usize>() <= SMALL {
        content.iter().for_each(|c| head.extend_from_slice(c));
        return to.write_all(&head);
    }
    to.write_all(&head)?;
    content.iter().try_for_each(|c| to.write_all(c))
}

pub fn receive<T: DeserializeOwned>(from: &mut impl Read) -> io::Result<T> {
    let mut len = [0; 4];
    from.read_exact(&mut len)?;
    let json = take(from, u32::from_le_bytes(len).into())?;
    Ok(serde_json::from_slice(&json)?)
}

/// The content after a frame's JSON.
pub fn parts(from: &mut impl Read, sizes: &[(Format, u64)]) -> io::Result<Vec<(Format, Vec<u8>)>> {
    sizes
        .iter()
        .map(|&(f, n)| Ok((f, take(from, n)?)))
        .collect()
}

/// More than this is never sent, so whoever says so is broken.
const MOST: u64 = 512 << 20;

fn take(from: &mut impl Read, n: u64) -> io::Result<Vec<u8>> {
    if n > MOST {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut out = Vec::with_capacity(n as usize);
    if from.take(n).read_to_end(&mut out)? as u64 == n {
        Ok(out)
    } else {
        Err(io::ErrorKind::UnexpectedEof.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nonsense_is_an_error_and_not_a_panic() {
        assert!(parts(&mut &b"abc"[..], &[(Format::Text, u64::MAX)]).is_err());
        assert!(parts(&mut &b"abc"[..], &[(Format::Text, 4)]).is_err());
        assert!(receive::<News>(&mut &b"\xff\xff\xff\xff{}"[..]).is_err());
        assert!(receive::<News>(&mut &b"\x02\0\0\0{}"[..]).is_err());
    }
}
