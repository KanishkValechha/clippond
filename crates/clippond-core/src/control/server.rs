//! The running app's side of the socket.

use super::{
    fake::fake,
    messages::{About, Reply, Request},
    pairing_window::PairingWindow,
    profile::ProfileLock,
    socket::{SHORT, check_private, socket_path},
};
use crate::{api::Command, engine::Engine};
use clippond_clipboard::fake::FakeClipboard;
use std::{
    fs, io,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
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

pub(super) const MAX_CLIENTS: usize = 64;

/// A client that asks for nothing for this long gives up its place. Well below
/// [`ANSWER_LIMIT`](super::ANSWER_LIMIT), so that whoever waits for that place still gets an answer.
const SILENCE_LIMIT: Duration = Duration::from_secs(2);

/// A client that takes no data for this long is cut off.
pub(super) const WRITE_LIMIT: Duration = Duration::from_secs(5);

/// The program that the socket gives access to.
pub struct App {
    pub engine: Engine,
    /// Shared with the program's own pairing screen, if it has one.
    pub pairing: PairingWindow,
    /// Brings up the window, with a link if one was opened. It runs on one of the
    /// engine's threads and the client waits for it, so it must only post a message
    /// to the main thread.
    pub show: Option<Box<dyn Fn(Option<String>) + Send + Sync>>,
    /// Lets tests drive this clipboard. Only for `--fake-clipboard`.
    pub fake: Option<FakeClipboard>,
}

/// Answers clients until dropped, which hangs up on all of them.
pub struct Server {
    pub(super) path: PathBuf,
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

pub(super) fn serve_at(lock: &ProfileLock, app: App, short: &Path) -> io::Result<Server> {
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
                            _ = serve_client(stream, &app) => {}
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

async fn serve_client(stream: tokio::net::UnixStream, app: &App) -> io::Result<()> {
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
            return send_reply(&mut to, &Reply::Error("That request is too long.".into())).await;
        }
        let Ok(request) = serde_json::from_slice(&line) else {
            // What went wrong could quote the request, so don't pass it on.
            send_reply(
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
            Request::Show => show(app, None),
            Request::OpenLink(link) => show(app, Some(link)),
            Request::Do(Command::Shutdown) => {
                // Answered first, because the process may end at once.
                send_reply(&mut to, &Reply::Done).await?;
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
        send_reply(&mut to, &reply).await?;
    }
}

fn show(app: &App, link: Option<String>) -> Reply {
    match &app.show {
        Some(show) => {
            show(link);
            Reply::Done
        }
        None => Reply::Error("Clippond is running without a window.".into()),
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
        send_reply(to, &reply).await?;
    }
}

async fn send_reply(to: &mut unix::OwnedWriteHalf, reply: &Reply) -> io::Result<()> {
    let mut line = serde_json::to_vec(reply)?;
    line.push(b'\n');
    timeout(WRITE_LIMIT, to.write_all(&line)).await?
}
