//! How the command line and a second launch talk to the running app: a Unix
//! socket in the profile folder that carries JSON, one message per line. A
//! request gets one reply, except the two that go on streaming.
//!
//! Clip content never travels here, apart from the pretend clipboard's, which
//! exists only when the daemon runs with `--fake-clipboard`.

use crate::{
    api::{Command, Event, View},
    engine::Engine,
    identity::Identity,
    lock,
    store::Store,
};
use bytes::Bytes;
use clipsync_clipboard::{ClipData, ClipId, fake::FakeClipboard};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Write},
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, MetadataExt},
        net::UnixStream,
    },
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt},
    net::{UnixListener, unix},
    sync::broadcast::error::RecvError,
    task::JoinSet,
    time::timeout,
};

/// No request comes near this.
const MAX_REQUEST: u64 = 64 << 10;
const MAX_CLIENTS: usize = 64;
/// A client that asks for nothing for this long gives up its place. Well below
/// [`ANSWER_LIMIT`], so that whoever waits for that place still gets an answer.
const SILENCE_LIMIT: Duration = Duration::from_secs(2);
/// A client that takes no data for this long is cut off.
const WRITE_LIMIT: Duration = Duration::from_secs(5);
/// How long a running app may take to answer a client.
const ANSWER_LIMIT: Duration = Duration::from_secs(5);
/// The system's limit for a socket's path, including the final zero.
#[cfg(target_os = "macos")]
const MAX_PATH: usize = 104;
#[cfg(not(target_os = "macos"))]
const MAX_PATH: usize = 108;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Request {
    /// Which build is running.
    About,
    /// The current view.
    View,
    /// The view now and each time it changes, and every event between.
    Watch,
    /// The same, with the pairing window open for as long as the connection
    /// is. A client that dies can't leave it open.
    Pair,
    /// The user started the app again, so bring up its window.
    Show,
    Do(Command),
    Fake(Fake),
}

/// Drives the pretend clipboard in tests.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fake {
    CopyText(String),
    /// Copies made-up content of this size, which passes for a PNG or is text.
    CopyNoise {
        png: bool,
        bytes: usize,
        seed: u64,
    },
    Contents,
    /// The clips written by the engine, oldest first.
    Writes,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Done,
    About(About),
    View(Box<View>),
    Event(Event),
    /// The client was too slow for this many events.
    Missed(u64),
    Contents(Contents),
    Writes(Vec<ClipId>),
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct About {
    pub version: String,
    /// Built for debugging, so how fast it is says little.
    pub debug_build: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contents {
    pub bytes: usize,
    /// The same for the same content.
    pub digest: String,
}

/// Held for as long as a profile is in use. The system lets go of it however
/// the process ends. Keep it until the process does, and take it before
/// starting the engine.
#[derive(Clone)]
pub struct ProfileLock {
    dir: PathBuf,
    _file: Arc<File>,
}

impl ProfileLock {
    /// None if another process is using the profile. Makes the folder if it is
    /// missing, and refuses one that holds other things.
    ///
    /// The other process may be about to quit. A second launch should ask it
    /// to [`Request::Show`] itself, and come back here if there is no answer.
    pub fn take(dir: &Path) -> io::Result<Option<Self>> {
        refuse_other_folders(dir)?;
        Store::open(dir)?;
        let dir = dir.canonicalize()?;
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("lock"))?;
        // `is_running` holds it for an instant, so one refusal means little.
        for _ in 0..5 {
            match file.try_lock() {
                Ok(()) => {
                    return Ok(Some(Self {
                        dir,
                        _file: Arc::new(file),
                    }));
                }
                Err(fs::TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(10)),
                Err(fs::TryLockError::Error(e)) => return Err(e),
            }
        }
        Ok(None)
    }
}

/// A profile folder is made private to the user. Doing that to somebody's home
/// or shared folder, given by mistake, could break other things.
fn refuse_other_folders(dir: &Path) -> io::Result<()> {
    let entries = match fs::read_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        r => r?,
    };
    // With a key of ours in it, it has been a profile before, whatever else
    // people have put there. Other programs have files with that name too.
    if fs::read(dir.join("device.key")).is_ok_and(|key| Identity::from_pkcs8(&key).is_ok()) {
        return Ok(());
    }
    let mut names = Vec::new();
    for e in entries {
        names.push(e?.file_name().to_string_lossy().into_owned());
    }
    names.retain(|n| n != ".DS_Store");
    // Without one, it is what a first run leaves if it ends early, or a profile
    // that has lost its key. We make the lock first and never write to it.
    let locked = || fs::metadata(dir.join("lock")).is_ok_and(|m| m.is_file() && m.len() == 0);
    if names.is_empty() || (names.iter().all(|n| is_ours(n)) && locked()) {
        return Ok(());
    }
    let why = "it holds other things. Choose a new or empty folder";
    Err(io::Error::new(io::ErrorKind::InvalidInput, why))
}

/// Do we ever make a file with this name in a profile?
fn is_ours(name: &str) -> bool {
    const KEPT: [&str; 6] = [
        "lock",
        "control.sock",
        "device.key",
        "devices.json",
        "settings.json",
        "last-clip.json",
    ];
    if KEPT.contains(&name) {
        return true;
    }
    // See `store`: a file that is being written, or was damaged.
    let Some((stem, extension)) = name.split_once('.') else {
        return false;
    };
    let number = extension.strip_prefix("tmp").unwrap_or_default();
    let being_written = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
    ["device", "devices", "settings", "last-clip"].contains(&stem)
        && (being_written || extension == "damaged")
}

/// Where sockets go whose own folder has too long a path. Anyone may write
/// here, so they go in a folder of the user's own.
const SHORT: &str = "/tmp";

/// The socket belongs in the profile folder. If that path is too long for the
/// system, both sides can work out the same short one.
fn socket_path(dir: &Path, short: &Path) -> PathBuf {
    let path = dir.join("control.sock");
    if path.as_os_str().len() < MAX_PATH {
        return path;
    }
    let name = blake3::hash(dir.as_os_str().as_bytes()).to_hex();
    short
        .join(format!("clipsync-{}", me()))
        .join(format!("{}.sock", &name[..32]))
}

fn me() -> u32 {
    // SAFETY: it has no preconditions.
    unsafe { libc::getuid() }
}

/// Another user could have made the folder first, to listen in or to answer in
/// our place.
fn check_private(folder: &Path) -> io::Result<()> {
    let m = fs::symlink_metadata(folder)?;
    if !m.is_dir() || m.uid() != me() || m.mode() & 0o077 != 0 {
        let why = format!("{} is not a private folder of yours", folder.display());
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, why));
    }
    Ok(())
}

/// Opens and closes the pairing window for everyone who wants it: the app's
/// own screen, and each `clipsync pair`. It opens for the first and closes
/// after the last, and they all show the same link and code.
///
/// The app must use this and never send `StopPairing` itself. It may send
/// `StartPairing` to replace a code that was entered wrongly too often.
#[derive(Clone)]
pub struct PairingWindow {
    engine: Engine,
    holders: Arc<Mutex<usize>>,
}

/// The window stays open until this is dropped.
pub struct WindowHold(PairingWindow);

impl PairingWindow {
    pub fn new(engine: Engine) -> Self {
        Self {
            engine,
            holders: Arc::default(),
        }
    }

    pub fn hold(&self) -> WindowHold {
        let mut holders = lock(&self.holders);
        let spent = {
            let view = self.engine.view();
            let view = view.borrow();
            view.pairing.as_ref().is_some_and(|p| p.code.is_none())
        };
        if *holders == 0 || spent {
            self.engine.send(Command::StartPairing);
        }
        *holders += 1;
        WindowHold(self.clone())
    }
}

impl Drop for WindowHold {
    fn drop(&mut self) {
        // Held while sending, so that a new holder's command comes after ours.
        let mut holders = lock(&self.0.holders);
        *holders -= 1;
        if *holders == 0 {
            self.0.engine.send(Command::StopPairing);
        }
    }
}

/// The program that the socket gives access to.
pub struct App {
    pub engine: Engine,
    /// Shared with the program's own pairing screen, if it has one.
    pub pairing: PairingWindow,
    /// Brings up the window. It runs on one of the engine's threads and the
    /// client waits for it, so it must only post a message to the main thread.
    pub show: Option<Box<dyn Fn() + Send + Sync>>,
    /// Lets tests drive this clipboard. Only for `--fake-clipboard`.
    pub fake: Option<FakeClipboard>,
}

/// Answers clients until dropped, which hangs up on all of them.
pub struct Server {
    path: PathBuf,
    /// Owns the tasks of the clients too.
    task: tokio::task::JoinHandle<()>,
    /// Released last, so that nobody else owns the socket while it is removed.
    _lock: ProfileLock,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
        let _ = fs::remove_file(&self.path);
    }
}

/// Call inside a tokio runtime. If this fails the caller still has the lock,
/// and can go on without a socket.
pub fn serve(lock: &ProfileLock, app: App) -> io::Result<Server> {
    serve_at(lock, app, Path::new(SHORT))
}

fn serve_at(lock: &ProfileLock, app: App, short: &Path) -> io::Result<Server> {
    let path = socket_path(&lock.dir, short);
    let parent = path.parent().unwrap_or(short);
    match fs::DirBuilder::new().mode(0o700).create(parent) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    check_private(parent)?;
    // We hold the lock, so whatever is there was left by a crash.
    match fs::remove_file(&path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let listener = UnixListener::bind(&path)?;
    crate::store::restrict(&path)?;
    let task = tokio::spawn(accept_loop(listener, Arc::new(app)));
    Ok(Server {
        path,
        task,
        _lock: lock.clone(),
    })
}

async fn accept_loop(listener: UnixListener, app: Arc<App>) {
    // Dropped with this task, which ends them all.
    let mut clients = JoinSet::new();
    loop {
        tokio::select! {
            // Whoever is one too many waits in the system's queue.
            new = listener.accept(), if clients.len() < MAX_CLIENTS => match new {
                Ok((stream, _)) => {
                    let app = app.clone();
                    clients.spawn(async move {
                        tokio::select! {
                            // First, so that nobody takes an engine that has
                            // stopped for one that is running.
                            biased;
                            () = app.engine.stopped() => {}
                            // An error means the client has gone, which is its
                            // business.
                            _ = converse(stream, &app) => {}
                        }
                    });
                }
                // Out of files for a moment, perhaps.
                Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
            },
            Some(_) = clients.join_next() => {}
        }
    }
}

async fn converse(stream: tokio::net::UnixStream, app: &App) -> io::Result<()> {
    let (from, mut to) = stream.into_split();
    let mut from = tokio::io::BufReader::new(from);
    let mut line = Vec::new();
    loop {
        line.clear();
        let mut request = (&mut from).take(MAX_REQUEST);
        let n = timeout(SILENCE_LIMIT, request.read_until(b'\n', &mut line)).await??;
        if n == 0 {
            return Ok(());
        }
        if line.last() != Some(&b'\n') {
            // Cut off by the client, or by the limit. There is no telling
            // where the next request would start.
            return say(&mut to, &Reply::Error("That request is too long.".into())).await;
        }
        let Ok(request) = serde_json::from_slice(&line) else {
            // What went wrong could quote the request, so don't pass it on.
            say(
                &mut to,
                &Reply::Error("That request makes no sense.".into()),
            )
            .await?;
            continue;
        };
        let engine = &app.engine;
        let reply = match request {
            Request::About => Reply::About(About {
                version: env!("CARGO_PKG_VERSION").into(),
                debug_build: cfg!(debug_assertions),
            }),
            Request::View => Reply::View(Box::new(engine.view().borrow().as_ref().clone())),
            Request::Watch => return stream_to(&mut from, &mut to, engine).await,
            Request::Pair => {
                let _open = app.pairing.hold();
                return stream_to(&mut from, &mut to, engine).await;
            }
            Request::Show => match &app.show {
                Some(show) => {
                    show();
                    Reply::Done
                }
                None => Reply::Error("Clip Sync is running without a window.".into()),
            },
            Request::Do(Command::Shutdown) => {
                // Answered first, because the process may end at once.
                say(&mut to, &Reply::Done).await?;
                engine.send(Command::Shutdown);
                continue;
            }
            Request::Do(Command::StartPairing | Command::StopPairing) => {
                // Others may be using the window.
                Reply::Error("Ask for \"pair\", and hang up when done.".into())
            }
            Request::Do(command) => {
                engine.send(command);
                Reply::Done
            }
            Request::Fake(f) => match &app.fake {
                Some(clipboard) => fake(f, clipboard),
                None => Reply::Error("This needs a daemon started with --fake-clipboard.".into()),
            },
        };
        say(&mut to, &reply).await?;
    }
}

async fn stream_to(
    from: &mut tokio::io::BufReader<unix::OwnedReadHalf>,
    to: &mut unix::OwnedWriteHalf,
    engine: &Engine,
) -> io::Result<()> {
    let mut events = engine.events();
    let mut view = engine.view();
    view.mark_changed();
    let mut ignored = [0; 256];
    loop {
        let reply = tokio::select! {
            e = events.recv() => match e {
                Ok(e) => Reply::Event(e),
                Err(RecvError::Lagged(n)) => Reply::Missed(n),
                Err(RecvError::Closed) => return Ok(()),
            },
            v = view.changed() => {
                if v.is_err() {
                    return Ok(());
                }
                let v = view.borrow_and_update().as_ref().clone();
                Reply::View(Box::new(v))
            }
            // Only to notice that the client has gone.
            n = from.read(&mut ignored) => match n? {
                0 => return Ok(()),
                _ => continue,
            },
        };
        say(to, &reply).await?;
    }
}

async fn say(to: &mut unix::OwnedWriteHalf, reply: &Reply) -> io::Result<()> {
    let mut line = serde_json::to_vec(reply)?;
    line.push(b'\n');
    timeout(WRITE_LIMIT, to.write_all(&line)).await?
}

fn fake(f: Fake, clipboard: &FakeClipboard) -> Reply {
    let copy = |data: ClipData| {
        let c = contents(&data);
        clipboard.user_copy(data);
        Reply::Contents(c)
    };
    match f {
        Fake::CopyText(text) => copy(ClipData::text(text)),
        Fake::CopyNoise { bytes, .. } if bytes > 64 << 20 => {
            Reply::Error("That is more than 64 MB.".into())
        }
        Fake::CopyNoise {
            png: true,
            bytes,
            seed,
        } => copy(ClipData::png(png(bytes, seed))),
        Fake::CopyNoise {
            png: false,
            bytes,
            seed,
        } => {
            let text: String = noise(bytes, seed)
                .iter()
                .map(|b| char::from(b'a' + b % 26))
                .collect();
            copy(ClipData::text(text))
        }
        Fake::Contents => Reply::Contents(contents(&clipboard.contents())),
        Fake::Writes => Reply::Writes(clipboard.writes().into_iter().map(|(id, _)| id).collect()),
    }
}

fn contents(data: &ClipData) -> Contents {
    let mut hash = blake3::Hasher::new();
    for (format, bytes) in &data.parts {
        hash.update(&[*format as u8])
            .update(&(bytes.len() as u64).to_le_bytes())
            .update(bytes);
    }
    Contents {
        bytes: data.len(),
        digest: hash.finalize().to_hex().to_string(),
    }
}

fn noise(bytes: usize, seed: u64) -> Vec<u8> {
    let mut out = vec![0; bytes];
    blake3::Hasher::new()
        .update(&seed.to_le_bytes())
        .finalize_xof()
        .fill(&mut out);
    out
}

/// Just enough of a header for its size to be read.
fn png(bytes: usize, seed: u64) -> Bytes {
    let mut out = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x04\0\0\0\x03\0".to_vec();
    out.extend(noise(bytes.saturating_sub(out.len()), seed));
    out.into()
}

/// The other end of the socket. It blocks, so that a command-line tool needs
/// no runtime.
pub struct Client {
    stream: BufReader<UnixStream>,
    /// The part of a line that came before a time limit ran out.
    partial: Vec<u8>,
}

impl Client {
    /// None if the app is not running with this profile.
    pub fn connect(dir: &Path) -> io::Result<Option<Self>> {
        Self::connect_at(dir, Path::new(SHORT))
    }

    fn connect_at(dir: &Path, short: &Path) -> io::Result<Option<Self>> {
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

/// Whether some process is using this profile.
pub fn is_running(dir: &Path) -> bool {
    let Ok(file) = File::open(dir.join("lock")) else {
        return false;
    };
    matches!(file.try_lock_shared(), Err(fs::TryLockError::WouldBlock))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        api::DeviceState,
        clock::SystemClock,
        engine::{Config, Mdns, Timings},
        testing::MemNet,
    };
    use std::{
        os::unix::fs::PermissionsExt,
        sync::atomic::{AtomicBool, Ordering::SeqCst},
    };

    async fn engine(dir: &Path, clipboard: FakeClipboard) -> Engine {
        let config = Config {
            dir: dir.to_path_buf(),
            name: Some("here".into()),
            platform: "test".into(),
            listen: ([0, 0, 0, 0], 1).into(),
            advertise: None,
            extra_peers: Vec::new(),
            mdns: Mdns::Off,
            timings: Timings::default(),
            clipboard: Arc::new(clipboard),
            net: MemNet::default().host(&["10.0.0.1"]),
            clock: Arc::new(SystemClock { skew_ms: 0 }),
            inline_clipboard: None,
        };
        Engine::start(config).await.unwrap()
    }

    fn app(engine: &Engine) -> App {
        let pairing = PairingWindow::new(engine.clone());
        App {
            engine: engine.clone(),
            pairing,
            show: None,
            fake: None,
        }
    }

    async fn start(dir: &Path) -> (Engine, Server) {
        start_at(dir, Path::new(SHORT)).await
    }

    async fn start_at(dir: &Path, short: &Path) -> (Engine, Server) {
        let lock = ProfileLock::take(dir)
            .unwrap()
            .expect("nobody else is here");
        let clipboard = FakeClipboard::new();
        let engine = engine(dir, clipboard.clone()).await;
        let app = App {
            fake: Some(clipboard),
            ..app(&engine)
        };
        let server = serve_at(&lock, app, short).unwrap();
        (engine, server)
    }

    /// Clients block, so they need a thread of their own.
    async fn aside<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        tokio::task::spawn_blocking(f).await.unwrap()
    }

    fn client(dir: &Path) -> Client {
        Client::connect(dir).unwrap().expect("it is running")
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn asks_and_answers() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("p");
        assert!(Client::connect(&dir).unwrap().is_none());
        let (_engine, server) = start(&dir).await;
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&dir), mode(&server.path)), (0o700, 0o600));
        let d = dir.clone();
        aside(move || {
            assert!(is_running(&d) && ProfileLock::take(&d).unwrap().is_none());
            let mut c = client(&d);
            assert_eq!(c.view().unwrap().name, "here");
            assert!(c.ask(&Request::Show).is_err());
            let mut watch = client(&d);
            watch.send(&Request::Watch).unwrap();
            let name = Some("there".to_string());
            assert_eq!(
                c.ask(&Request::Do(Command::SetName { name })).unwrap(),
                Reply::Done
            );
            loop {
                match watch.next(Some(ANSWER_LIMIT)).unwrap().unwrap() {
                    Reply::View(v) if v.name == "there" => break,
                    _ => {}
                }
            }
            assert_eq!(c.ask(&Request::Do(Command::Shutdown)).unwrap(), Reply::Done);
            // Everything the engine still had to say, and then the end.
            while watch.next(Some(ANSWER_LIMIT)).unwrap().is_some() {}
        })
        .await;
        drop(server);
        assert!(Client::connect(&dir).unwrap().is_none());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_window_is_asked_to_show() {
        let tmp = tempfile::tempdir().unwrap();
        let lock = ProfileLock::take(tmp.path()).unwrap().unwrap();
        let engine = engine(tmp.path(), FakeClipboard::new()).await;
        let shown = Arc::new(AtomicBool::new(false));
        let s = shown.clone();
        let show: Box<dyn Fn() + Send + Sync> = Box::new(move || s.store(true, SeqCst));
        let _server = serve(
            &lock,
            App {
                show: Some(show),
                ..app(&engine)
            },
        )
        .unwrap();
        let dir = tmp.path().to_path_buf();
        aside(move || {
            assert_eq!(client(&dir).ask(&Request::Show).unwrap(), Reply::Done);
            assert!(client(&dir).ask(&Request::Fake(Fake::Contents)).is_err());
        })
        .await;
        assert!(shown.load(SeqCst));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_crash_leaves_nothing_in_the_way() {
        let tmp = tempfile::tempdir().unwrap();
        drop(ProfileLock::take(tmp.path()).unwrap().unwrap());
        let path = socket_path(&tmp.path().canonicalize().unwrap(), Path::new(SHORT));
        drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
        assert!(path.exists() && Client::connect(tmp.path()).unwrap().is_none());
        let (_engine, _server) = start(tmp.path()).await;
        let dir = tmp.path().to_path_buf();
        aside(move || client(&dir).view().unwrap()).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_path_too_long_for_a_socket() {
        let tmp = tempfile::tempdir().unwrap();
        let short = tempfile::tempdir_in("/tmp").unwrap();
        let dir = tmp.path().join("x".repeat(120));
        let (_engine, server) = start_at(&dir, short.path()).await;
        assert!(server.path.starts_with(short.path()));
        let (d, s) = (dir.clone(), short.path().to_path_buf());
        aside(move || Client::connect_at(&d, &s).unwrap().unwrap().view().unwrap()).await;

        // Others may look into the folder now, or it leads somewhere else.
        let folder = server.path.parent().unwrap().to_path_buf();
        let refused = || {
            let e = Client::connect_at(&dir, short.path())
                .err()
                .expect("refused");
            assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
        };
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
        refused();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
        let moved = short.path().join("moved");
        fs::rename(&folder, &moved).unwrap();
        std::os::unix::fs::symlink(&moved, &folder).unwrap();
        refused();
    }

    #[test]
    fn only_new_empty_and_profile_folders_are_taken() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("p");
        let mode = || fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(dir.join("holiday.jpg"), "").unwrap();
        let e = ProfileLock::take(&dir).err().expect("refused");
        assert_eq!((e.kind(), mode()), (io::ErrorKind::InvalidInput, 0o755));
        assert!(!dir.join("lock").exists());
        fs::remove_file(dir.join("holiday.jpg")).unwrap();
        fs::write(dir.join(".DS_Store"), "").unwrap();
        drop(
            ProfileLock::take(&dir)
                .unwrap()
                .expect("an empty folder will do"),
        );
        assert_eq!(mode(), 0o700);
        // A whole profile that someone has put something in.
        Identity::load_or_create(&dir.join("device.key")).unwrap();
        fs::write(dir.join("notes.txt"), "").unwrap();
        drop(ProfileLock::take(&dir).unwrap().unwrap());
    }

    /// Other programs have files with such names too.
    #[test]
    fn files_that_only_sound_like_ours_make_no_profile() {
        let tmp = tempfile::tempdir().unwrap();
        let of = |n: usize, names: &[&str]| {
            let dir = tmp.path().join(n.to_string());
            fs::create_dir(&dir).unwrap();
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
            for name in names {
                // An empty lock file is ours. The rest is somebody's.
                fs::write(
                    dir.join(name),
                    if *name == "lock" { "" } else { "something" },
                )
                .unwrap();
            }
            let taken = ProfileLock::take(&dir);
            let mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
            assert_eq!(
                (mode, dir.join("lock").exists() && !names.contains(&"lock")),
                match taken {
                    Ok(_) => (0o700, !names.contains(&"lock")),
                    Err(_) => (0o755, false),
                }
            );
            taken.is_ok()
        };
        let strange: [&[&str]; 9] = [
            &["device.key", "holiday.jpg"],
            &["device.key"],
            &["settings.json"],
            &["settings.json", "devices.json", "lock.rs"],
            &["lock", "settings.toml"],
            &["lock", "device.txt"],
            &["lock", "control"],
            &["lock", "device.tmpl"],
            &["device.tmp"],
        ];
        for (n, names) in strange.into_iter().enumerate() {
            assert!(!of(n, names), "{names:?}");
        }
        // What we leave if a first run ends early, or the key is damaged or gone.
        let ours: [&[&str]; 4] = [
            &["lock"],
            &["lock", "device.tmp123", ".DS_Store"],
            &[
                "lock",
                "device.key",
                "devices.json",
                "settings.json",
                "last-clip.json",
            ],
            &[
                "lock",
                "control.sock",
                "settings.damaged",
                "settings.json",
                "last-clip.tmp7",
            ],
        ];
        for (n, names) in ours.into_iter().enumerate() {
            assert!(of(100 + n, names), "{names:?}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn failing_to_serve_keeps_the_profile() {
        let tmp = tempfile::tempdir().unwrap();
        let lock = ProfileLock::take(tmp.path()).unwrap().unwrap();
        let engine = engine(tmp.path(), FakeClipboard::new()).await;
        // In the way, and no socket to clear out.
        fs::create_dir(tmp.path().join("control.sock")).unwrap();
        assert!(serve(&lock, app(&engine)).is_err());
        assert!(is_running(tmp.path()) && ProfileLock::take(tmp.path()).unwrap().is_none());
        fs::remove_dir(tmp.path().join("control.sock")).unwrap();
        drop(serve(&lock, app(&engine)).unwrap());
        assert!(is_running(tmp.path()));
        drop(lock);
        assert!(!is_running(tmp.path()));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn dropping_the_server_hangs_up_on_everyone() {
        let tmp = tempfile::tempdir().unwrap();
        let (_engine, server) = start(tmp.path()).await;
        let dir = tmp.path().to_path_buf();
        let mut watch = aside(move || {
            let mut c = client(&dir);
            c.send(&Request::Watch).unwrap();
            assert!(c.next(Some(ANSWER_LIMIT)).unwrap().is_some());
            c
        })
        .await;
        drop(server);
        aside(move || while watch.next(Some(ANSWER_LIMIT)).unwrap().is_some() {}).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn silent_clients_do_not_lock_others_out() {
        let tmp = tempfile::tempdir().unwrap();
        let (_engine, _server) = start(tmp.path()).await;
        let dir = tmp.path().to_path_buf();
        aside(move || {
            let mut silent: Vec<_> = (0..MAX_CLIENTS).map(|_| client(&dir)).collect();
            // Half a request is silence too.
            for c in &mut silent[..10] {
                c.stream.get_mut().write_all(b"\"vi").unwrap();
            }
            client(&dir).view().unwrap();
            for c in &mut silent {
                assert!(c.next(Some(ANSWER_LIMIT)).unwrap().is_none());
            }
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn rubbish_and_endless_lines() {
        let tmp = tempfile::tempdir().unwrap();
        let (_engine, _server) = start(tmp.path()).await;
        let dir = tmp.path().to_path_buf();
        aside(move || {
            let error = |c: &mut Client| {
                matches!(c.next(Some(ANSWER_LIMIT)).unwrap(), Some(Reply::Error(_)))
            };
            let mut c = client(&dir);
            for junk in [
                &b"\n"[..],
                b"{\n",
                b"\xff\xfe\0\n",
                b"\"nonsense\"\n",
                b"[[[[\n",
            ] {
                c.stream.get_mut().write_all(junk).unwrap();
                assert!(error(&mut c));
            }
            // It still listens after all that.
            c.view().unwrap();

            let mut c = client(&dir);
            // Fails part of the way when the other side hangs up.
            let _ = c.stream.get_mut().write_all(&vec![b'x'; 1 << 20]);
            assert!(error(&mut c));
            assert!(c.next(Some(ANSWER_LIMIT)).unwrap().is_none());

            // Someone who hangs up in the middle of a request.
            client(&dir).stream.get_mut().write_all(b"{\"do").unwrap();
            client(&dir).view().unwrap();
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_client_that_stops_reading_is_cut_off() {
        let tmp = tempfile::tempdir().unwrap();
        let (_engine, _server) = start(tmp.path()).await;
        let dir = tmp.path().to_path_buf();
        aside(move || {
            let mut stuck = client(&dir);
            stuck.send(&Request::Watch).unwrap();
            let mut c = client(&dir);
            let start = Instant::now();
            let mut i = 0;
            // Asking all along, so it is not taken for a silent one.
            while start.elapsed() < WRITE_LIMIT + Duration::from_millis(1500) {
                c.ask(&Request::Fake(Fake::CopyText(format!("text {i}"))))
                    .unwrap();
                i += 1;
                std::thread::sleep(Duration::from_millis(5));
            }
            let mut seen = 0;
            while stuck.next(Some(ANSWER_LIMIT)).unwrap().is_some() {
                seen += 1;
            }
            assert!(seen < i, "{seen} messages for {i} copies");
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn everyone_shares_one_pairing_window() {
        let tmp = tempfile::tempdir().unwrap();
        let lock = ProfileLock::take(tmp.path()).unwrap().unwrap();
        let engine = engine(tmp.path(), FakeClipboard::new()).await;
        let app = app(&engine);
        let screen = app.pairing.clone();
        let _server = serve(&lock, app).unwrap();
        let mut view = engine.view();
        let limit = Duration::from_secs(5);
        let pause = || tokio::time::sleep(Duration::from_millis(200));

        let pair = |dir: PathBuf| {
            aside(move || {
                let mut c = client(&dir);
                c.send(&Request::Pair).unwrap();
                c
            })
        };
        let first = pair(tmp.path().into()).await;
        timeout(limit, view.wait_for(|v| v.pairing.is_some()))
            .await
            .unwrap()
            .unwrap();
        let offer = view.borrow().pairing.clone();
        // Another command and the app's own screen see the same offer.
        let second = pair(tmp.path().into()).await;
        let shown = screen.hold();
        pause().await;
        assert_eq!(view.borrow().pairing, offer);
        // Neither command takes it from the screen.
        drop((first, second));
        let dir = tmp.path().to_path_buf();
        let stop = Request::Do(Command::StopPairing);
        aside(move || assert!(client(&dir).ask(&stop).is_err())).await;
        pause().await;
        assert_eq!(view.borrow().pairing, offer);
        drop(shown);
        timeout(limit, view.wait_for(|v| v.pairing.is_none()))
            .await
            .unwrap()
            .unwrap();
    }

    #[test]
    fn messages_are_plain_json() {
        let json = |r: &Request| serde_json::to_string(r).unwrap();
        assert_eq!(json(&Request::Watch), r#""watch""#);
        assert_eq!(
            json(&Request::Do(Command::SetPaused { paused: true })),
            r#"{"do":{"cmd":"set_paused","paused":true}}"#
        );
        let device = crate::identity::DeviceId([7; 32]);
        let e = Event::DeviceState {
            device,
            state: DeviceState::Asleep,
            at_ns: 1,
        };
        let text = serde_json::to_string(&Reply::Event(e.clone())).unwrap();
        assert_eq!(
            serde_json::from_str::<Reply>(&text).unwrap(),
            Reply::Event(e)
        );
    }
}
