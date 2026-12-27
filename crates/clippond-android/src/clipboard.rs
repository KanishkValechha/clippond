//! Android tells an app in the background nothing about the clipboard, unless it
//! is the keyboard. So this backend knows only what it is told: what the user sends
//! by hand, what our keyboard notices, and what we wrote ourselves.

use bytes::Bytes;
use clippond_clipboard::{
    Access, Activity, ClipData, ClipId, Clipboard, Event, EventSink, Flags, Format, Generation,
    Limits, ReadError, Snapshot, WriteError, WriteOutcome, fit,
};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

/// Android's clipboard, as far as Kotlin can use it.
#[uniffi::export(with_foreign)]
pub trait SystemClipboard: Send + Sync {
    /// Puts this on the clipboard, marked with `id`.
    fn write(&self, clip: ClipContent, id: ClipId) -> Result<(), ClipboardError>;
}

/// A clip from another device.
#[derive(Clone, uniffi::Record)]
pub struct ClipContent {
    pub text: Option<String>,
    pub html: Option<String>,
    /// A PNG file. It stays until the clip after the next one.
    pub image: Option<String>,
}

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum ClipboardError {
    #[error("Android refused the clip")]
    Refused,
}

impl From<uniffi::UnexpectedUniFFICallbackError> for ClipboardError {
    fn from(_: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Refused
    }
}

/// Something on this phone that may go to the other devices.
#[derive(Clone, Default, uniffi::Record)]
pub struct Copied {
    pub text: Option<String>,
    pub html: Option<String>,
    /// A PNG file, which is deleted once it has been read.
    pub image: Option<String>,
    /// It is a file, or something else that can't be sent.
    pub other: bool,
    /// Marked as private by the app it was copied in, so it stays here.
    pub sensitive: bool,
    /// The marker we left on it, if it is one of ours.
    pub marker: Option<ClipId>,
}

/// How something came to be sent.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Sent {
    /// The user asked for it.
    ByHand,
    /// It was copied, and the keyboard noticed.
    ByItself,
}

struct State {
    generation: u64,
    data: ClipData,
    formats: Vec<Format>,
    flags: Flags,
    own: Option<ClipId>,
    paused: bool,
}

impl State {
    fn snapshot(&self, since_input: Option<Duration>) -> Snapshot {
        Snapshot {
            generation: Generation(self.generation),
            formats: self.formats.clone(),
            empty: self.formats.is_empty() && self.own.is_none() && self.flags == Flags::default(),
            flags: self.flags,
            own_clip: self.own,
            source_app: None,
            age_at_most: Duration::ZERO,
            since_input,
        }
    }
}

pub struct PhoneClipboard {
    system: Arc<dyn SystemClipboard>,
    images: PathBuf,
    state: Mutex<State>,
    /// Held while something is written, so that a copy comes before it or after.
    turn: Mutex<()>,
    sink: Mutex<Option<Arc<EventSink>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl PhoneClipboard {
    /// `marker` names the clip of ours that is most likely still there.
    pub fn new(system: Arc<dyn SystemClipboard>, images: PathBuf, marker: Option<ClipId>) -> Self {
        Self {
            system,
            images,
            state: Mutex::new(State {
                generation: 1,
                data: ClipData::default(),
                formats: Vec::new(),
                flags: Flags::default(),
                own: marker,
                paused: false,
            }),
            turn: Mutex::default(),
            sink: Mutex::default(),
        }
    }

    fn emit(&self, e: Event) {
        let sink = lock(&self.sink).clone();
        if let Some(s) = sink {
            s(e);
        }
    }

    /// Something to send. False if it is the clip we already know of.
    pub fn send(&self, c: Copied, how: Sent) -> io::Result<bool> {
        let (data, formats) = content(&c)?;
        let _turn = lock(&self.turn);
        let mut s = lock(&self.state);
        if c.marker.is_some() && c.marker == s.own {
            return Ok(false);
        }
        s.generation += 1;
        // Now it is a new copy, whoever made it once.
        s.own = None;
        s.data = data;
        s.formats = formats;
        s.flags = Flags {
            concealed: c.sensitive,
            ..Flags::default()
        };
        // Another app may have copied it, so nobody can say that the user did.
        let since_input = (how == Sent::ByHand).then_some(Duration::ZERO);
        let (snapshot, paused) = (s.snapshot(since_input), s.paused);
        drop(s);
        if !paused {
            self.emit(Event::Changed(snapshot));
        }
        Ok(true)
    }

    fn save_image(&self, png: &[u8], id: ClipId) -> io::Result<String> {
        fs::create_dir_all(&self.images)?;
        // Whoever is pasting may still be reading the last one.
        keep_newest(&self.images, 1)?;
        let path = self.images.join(format!("{}.png", id.to_hex()));
        fs::write(&path, png)?;
        Ok(path.to_string_lossy().into_owned())
    }
}

fn content(c: &Copied) -> io::Result<(ClipData, Vec<Format>)> {
    if c.other {
        return Ok((ClipData::default(), vec![Format::Files]));
    }
    if c.sensitive {
        // Nobody needs it, so it doesn't stay in memory either.
        return Ok((ClipData::default(), vec![Format::Text]));
    }
    let mut data = ClipData::default();
    if let Some(text) = &c.text {
        data = data.with(Format::Text, text.clone());
    }
    if let Some(html) = &c.html {
        data = data.with(Format::Html, html.clone());
    }
    if let Some(path) = &c.image {
        let png = fs::read(path);
        let _ = fs::remove_file(path);
        data = data.with(Format::Png, png?);
    }
    let formats = data.parts.iter().map(|(f, _)| *f).collect();
    Ok((data, formats))
}

fn keep_newest(dir: &Path, count: usize) -> io::Result<()> {
    let mut files: Vec<_> = fs::read_dir(dir)?
        .filter_map(|f| {
            let f = f.ok()?;
            Some((f.metadata().ok()?.modified().ok()?, f.path()))
        })
        .collect();
    files.sort_by(|a, b| b.cmp(a));
    for (_, old) in files.into_iter().skip(count) {
        let _ = fs::remove_file(old);
    }
    Ok(())
}

impl Clipboard for PhoneClipboard {
    fn subscribe(&self, sink: EventSink) {
        *lock(&self.sink) = Some(Arc::new(sink));
        let now = lock(&self.state).snapshot(None);
        self.emit(Event::Current(now));
    }

    fn access(&self) -> Access {
        Access::Allowed
    }

    fn read(&self, at: Generation, want: &[Format], limits: Limits) -> Result<ClipData, ReadError> {
        let s = lock(&self.state);
        if s.generation != at.0 {
            return Err(ReadError::Changed);
        }
        let mut data = ClipData {
            parts: want
                .iter()
                .filter_map(|f| s.data.parts.iter().find(|(k, _)| k == f).cloned())
                .collect(),
        };
        if data.is_empty() {
            return Err(ReadError::Gone);
        }
        fit(&mut data.parts, limits.max_bytes, |(_, b): &(_, Bytes)| {
            b.len()
        })?;
        Ok(data)
    }

    fn write(
        &self,
        clip: &ClipData,
        id: ClipId,
        expected: Generation,
    ) -> Result<WriteOutcome, WriteError> {
        let failed = |e: io::Error| WriteError(e.to_string());
        let _turn = lock(&self.turn);
        {
            let s = lock(&self.state);
            if s.generation != expected.0 {
                return Ok(match s.own == Some(id) {
                    true => WriteOutcome::Written(Generation(s.generation)),
                    false => WriteOutcome::Superseded,
                });
            }
        }
        let text = |f| {
            let part = clip.get(f).and_then(|b| std::str::from_utf8(b).ok());
            part.map(String::from)
        };
        let image = clip.get(Format::Png);
        let content = ClipContent {
            text: text(Format::Text),
            html: text(Format::Html),
            image: image
                .map(|b| self.save_image(b, id))
                .transpose()
                .map_err(failed)?,
        };
        if content.text.is_none() && content.html.is_none() && content.image.is_none() {
            return Err(WriteError("nothing Android can hold".into()));
        }
        let written = self.system.write(content, id);
        written.map_err(|e| WriteError(e.to_string()))?;
        let mut s = lock(&self.state);
        s.generation += 1;
        s.own = Some(id);
        s.formats = clip.parts.iter().map(|(f, _)| *f).collect();
        (s.data, s.flags) = (ClipData::default(), Flags::default());
        Ok(WriteOutcome::Written(Generation(s.generation)))
    }

    fn sees_copies(&self) -> bool {
        false
    }

    fn set_activity(&self, activity: Activity) {
        let paused = activity == Activity::Paused;
        let resumed = {
            let mut s = lock(&self.state);
            let was = std::mem::replace(&mut s.paused, paused);
            (was && !paused).then(|| s.snapshot(None))
        };
        if let Some(now) = resumed {
            self.emit(Event::Current(now));
        }
    }
}
