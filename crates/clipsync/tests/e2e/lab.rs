//! Real `clipsync` processes, and what they say about themselves. Everything
//! started here ends with this program, however that happens.

use clipsync_clipboard::conformance::{OtherApp, unique_name};
use clipsync_core::{
    api::{Command as Order, Delivery, Device, DeviceState, Event, Stage, View},
    clock::trace_ns,
    control::{About, Client, Contents, Fake, Reply, Request},
    identity::DeviceId,
};
use std::{
    collections::HashMap,
    ffi::OsString,
    fs::DirBuilder,
    io::{BufRead, BufReader, Lines, Read, Write},
    net::TcpListener,
    os::unix::{fs::DirBuilderExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio},
    sync::{
        Arc, Condvar, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering::Relaxed},
        mpsc,
    },
    time::{Duration, Instant},
};

pub type ClipId = clipsync_clipboard::ClipId;

pub fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}
pub fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// A process that waits for this one to end, kills whatever is left of the
/// process group they were all put in, and removes the profiles.
struct Guard {
    shell: Child,
    /// Closed by the system when this process ends, which wakes the guard.
    _alive: ChildStdin,
    root: PathBuf,
}

fn guard() -> &'static Guard {
    static GUARD: OnceLock<Guard> = OnceLock::new();
    GUARD.get_or_init(|| {
        // Short, as the path of a socket may not be long.
        let names = (0..100).map(|n| format!("cs{}.{n}", std::process::id()));
        let mut folders = names.map(|n| std::env::temp_dir().join(n));
        let private = |p: &PathBuf| DirBuilder::new().mode(0o700).create(p).is_ok();
        let root = folders.find(private).expect("a new folder");
        // `pkill` spares the shell that runs it.
        let mut child = Command::new("/bin/sh")
            .args(["-c", "read -r _; pkill -9 -g $$; rm -rf \"$1\"", "guard"])
            .arg(&root)
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let alive = child.stdin.take().unwrap();
        Guard {
            shell: child,
            _alive: alive,
            root,
        }
    })
}

/// A new folder that goes away at the end.
pub fn folder(name: &str) -> PathBuf {
    static NUMBER: AtomicU64 = AtomicU64::new(0);
    let n = NUMBER.fetch_add(1, Relaxed);
    guard().root.join(format!("{n}{name}"))
}

/// The process group everything goes in.
fn group() -> i32 {
    guard().shell.id() as i32
}

/// A new process starts out with a copy of every open socket. One made at the
/// wrong moment would keep a port that [`free_port`] was only trying.
static STARTING: Mutex<()> = Mutex::new(());

fn spawn(c: &mut Command) -> Child {
    let _alone = STARTING.lock().unwrap();
    c.process_group(group())
        .spawn()
        .expect("the program starts")
}

/// Processes started here that are still running.
pub fn leftovers() -> Vec<i32> {
    let g = group();
    let mut c = Command::new("pgrep");
    // It leaves itself out.
    let child = spawn(c.args(["-g", &g.to_string()]).stdout(Stdio::piped()));
    let out = child.wait_with_output().unwrap();
    let all = String::from_utf8_lossy(&out.stdout);
    all.lines()
        .filter_map(|l| l.parse().ok())
        .filter(|p| *p != g)
        .collect()
}

/// The command line.
pub fn binary() -> PathBuf {
    path_from("CLIPSYNC_BIN", env!("CARGO_BIN_EXE_clipsync"))
}
fn proxy() -> PathBuf {
    path_from("CLIPSYNC_PROXY", env!("CARGO_BIN_EXE_clipsync-test-proxy"))
}
/// What serves the devices. None if that is the command line's own daemon.
fn other_daemon() -> Option<PathBuf> {
    set("CLIPSYNC_DAEMON").map(PathBuf::from)
}
pub fn is_own_daemon() -> bool {
    other_daemon().is_none()
}
/// What to call it in the results.
pub fn daemon_name() -> String {
    let name = |p: PathBuf| {
        p.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    other_daemon().map_or_else(|| "daemon".into(), name)
}
/// Plays the apps that people copy from. It is built into the same folder as the
/// command line.
fn other_app() -> PathBuf {
    let beside = Path::new(env!("CARGO_BIN_EXE_clipsync")).with_file_name("clipsync-other-app");
    path_from("CLIPSYNC_OTHER_APP", beside.to_str().expect("a plain path"))
}
/// One with a private pasteboard to itself, which goes away with it.
pub fn new_other_app() -> OtherApp {
    let _alone = STARTING.lock().unwrap();
    let path = other_app();
    assert!(
        path.exists(),
        "there is no {}. Use scripts/e2e.sh",
        path.display()
    );
    OtherApp::start(&path, &unique_name())
}
/// Another one for the same pasteboard.
pub fn beside(app: &OtherApp) -> OtherApp {
    let _alone = STARTING.lock().unwrap();
    app.beside()
}
fn path_from(name: &str, or: &str) -> PathBuf {
    set(name).unwrap_or_else(|| or.into()).into()
}
fn set(name: &str) -> Option<OsString> {
    std::env::var_os(name).filter(|v| !v.is_empty())
}
pub fn results() -> Option<PathBuf> {
    set("CLIPSYNC_RESULTS").map(PathBuf::from)
}
/// Cargo runs this in a folder that nobody would guess, so a relative path
/// would lead to the wrong place.
pub fn check_paths() -> Result<(), String> {
    let all = ["BIN", "PROXY", "DAEMON", "OTHER_APP", "RESULTS"].map(|n| format!("CLIPSYNC_{n}"));
    for name in all.iter().map(String::as_str) {
        let Some(path) = set(name).map(PathBuf::from) else {
            continue;
        };
        if !path.is_absolute() {
            return Err(format!(
                "{name} must be a full path, or use scripts/e2e.sh."
            ));
        }
        let needed = if name == "CLIPSYNC_RESULTS" {
            path.parent()
        } else {
            Some(&*path)
        };
        if !needed.is_some_and(Path::exists) {
            return Err(format!("{name}: there is no {}.", path.display()));
        }
    }
    Ok(())
}

/// What the program under test says it is.
pub fn about() -> About {
    match Daemon::start("about").ask(Request::About) {
        Reply::About(a) => a,
        other => panic!("{other:?}"),
    }
}

/// Killed when dropped.
pub struct Process(Child);

impl Process {
    pub fn start(c: &mut Command) -> Self {
        Self(spawn(c))
    }
    pub fn pid(&self) -> i32 {
        self.0.id() as i32
    }
    pub fn signal(&self, signal: i32) {
        // SAFETY: it has no preconditions, and the process has not been waited
        // for, so the number still belongs to it.
        assert_eq!(unsafe { libc::kill(self.pid(), signal) }, 0);
    }
    pub fn wait(&mut self, limit: Duration) -> ExitStatus {
        let start = Instant::now();
        loop {
            if let Some(s) = self.0.try_wait().unwrap() {
                return s;
            }
            assert!(start.elapsed() < limit, "still running after {limit:?}");
            std::thread::sleep(ms(1));
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // This works on a stopped process too.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// One that nothing listens on. It comes from below the range that the system
/// hands out by itself, or any program's next connection could take it.
pub fn free_port() -> u16 {
    const BLOCK: u16 = 200;
    // Several of these programs may be testing at once. Each keeps the first
    // port of a block to itself, and so the rest of it.
    static MINE: OnceLock<TcpListener> = OnceLock::new();
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let _alone = STARTING.lock().unwrap();
    let mine = MINE.get_or_init(|| {
        let mut blocks = (20_000..32_000).step_by(BLOCK.into());
        blocks
            .find_map(|p| TcpListener::bind(("127.0.0.1", p)).ok())
            .expect("a free block")
    });
    let first = mine.local_addr().unwrap().port();
    loop {
        let n = NEXT.fetch_add(1, Relaxed);
        assert!(n < BLOCK.into(), "this block of ports is used up");
        let port = first + n as u16;
        if TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
}

/// What a finished command said.
#[derive(Debug)]
pub struct Said {
    pub code: Option<i32>,
    pub out: String,
    pub err: String,
}

/// Runs the command line with this on its standard input.
pub fn cli(profile: &Path, args: &[&str], input: &str) -> Said {
    let mut c = Command::new(binary());
    c.arg("--profile").arg(profile).args(args);
    c.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut p = Process::start(&mut c);
    // It may have ended already without reading anything.
    let _ = p.0.stdin.take().unwrap().write_all(input.as_bytes());
    let read = |mut from: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut s = String::new();
            from.read_to_string(&mut s).unwrap();
            s
        })
    };
    let out = read(Box::new(p.0.stdout.take().unwrap()));
    let err = read(Box::new(p.0.stderr.take().unwrap()));
    let code = p.wait(secs(40)).code();
    Said {
        code,
        out: out.join().unwrap(),
        err: err.join().unwrap(),
    }
}

/// A command that goes on for a while, and the lines it prints.
pub struct Running {
    pub process: Process,
    lines: mpsc::Receiver<String>,
}

impl Running {
    pub fn start(c: &mut Command) -> Self {
        let mut process = Process::start(c.stdout(Stdio::piped()).stderr(Stdio::piped()));
        let (tell, lines) = mpsc::channel();
        let out: Box<dyn Read + Send> = Box::new(process.0.stdout.take().unwrap());
        let err: Box<dyn Read + Send> = Box::new(process.0.stderr.take().unwrap());
        for from in [out, err] {
            let tell = tell.clone();
            std::thread::spawn(move || {
                let mut lines = BufReader::new(from).lines().map_while(Result::ok);
                lines.try_for_each(|l| tell.send(l))
            });
        }
        Self { process, lines }
    }
    pub fn cli(profile: &Path, command: &str) -> Self {
        Self::start(
            Command::new(binary())
                .arg("--profile")
                .arg(profile)
                .arg(command),
        )
    }
    /// The rest of the next line with this in it.
    pub fn line(&self, with: &str, limit: Duration) -> String {
        let start = Instant::now();
        loop {
            let left = limit.saturating_sub(start.elapsed());
            let line = self.lines.recv_timeout(left);
            let line = line.unwrap_or_else(|e| panic!("it never said {with:?}: {e}"));
            if let Some((_, rest)) = line.split_once(with) {
                return rest.to_string();
            }
        }
    }
    /// What it said last, and its exit code.
    pub fn end(mut self) -> (String, Option<i32>) {
        let code = self.process.wait(secs(5)).code();
        (self.lines.iter().last().unwrap_or_default(), code)
    }
}

/// `clipsync pair`, waiting for the other device.
pub struct Pairing {
    pub running: Running,
    pub link: String,
    pub code: String,
    pub address: String,
}

impl Pairing {
    pub fn open(profile: &Path) -> Self {
        let running = Running::cli(profile, "pair");
        let find = |what| running.line(what, secs(10));
        let link = format!("clipsync://{}", find("clipsync://"));
        let code = find("Or this code: ");
        let address = find("with: clipsync join ");
        Self {
            running,
            link,
            code,
            address,
        }
    }

    /// What it said last, once it has ended well.
    pub fn done(self) -> String {
        let (last, code) = self.running.end();
        assert_eq!(code, Some(0), "{last}");
        last
    }
}

/// Pairs two running daemons the way a person would, and waits until each has
/// the other as connected.
pub fn pair(a: &Daemon, b: &Daemon) {
    let p = Pairing::open(&a.dir);
    let said = cli(&b.dir, &["join"], &p.link);
    assert_eq!(
        (said.code, said.out),
        (Some(0), format!("Paired with {}.\n", a.name))
    );
    assert_eq!(p.done(), format!("Paired with {}.", b.name));
    meet(&[a, b]);
}

pub fn meet(all: &[&Daemon]) {
    for a in all {
        for b in all.iter().filter(|b| b.name != a.name) {
            a.until("both are connected", secs(10), |s| {
                s.is_connected(&b.name).then_some(())
            });
        }
    }
}

/// Everything a daemon has reported so far.
#[derive(Default)]
pub struct Story {
    pub view: Option<View>,
    /// Clips copied here, and when that was noticed.
    pub copies: Vec<(ClipId, u64)>,
    pub stages: HashMap<ClipId, Vec<(Stage, u64)>>,
    /// How each device's state changed in the view, which is what people see,
    /// and when that got here.
    pub shown: Vec<(DeviceId, DeviceState, u64)>,
    /// The same for deliveries. Progress while sending is left out.
    pub deliveries: Vec<(ClipId, DeviceId, Delivery, u64)>,
    /// From the engine's events. Views can skip a state that didn't last.
    pub states: Vec<(DeviceId, DeviceState, u64)>,
    pub missed: u64,
    ended: bool,
}

impl Story {
    pub fn device(&self, name: &str) -> Option<&Device> {
        self.view.as_ref()?.devices.iter().find(|d| d.name == name)
    }
    pub fn is_connected(&self, name: &str) -> bool {
        self.device(name)
            .is_some_and(|d| d.state == DeviceState::Connected)
    }
    pub fn at(&self, clip: ClipId, stage: Stage) -> Option<u64> {
        self.stages
            .get(&clip)?
            .iter()
            .find(|(s, _)| *s == stage)
            .map(|(_, at)| *at)
    }
    /// How many clips from elsewhere were put on the clipboard.
    pub fn writes(&self) -> usize {
        self.stages
            .values()
            .flatten()
            .filter(|(s, _)| *s == Stage::Written)
            .count()
    }
    /// When, from `since`, the device was first shown in a state that matches.
    pub fn shown_since(
        &self,
        id: DeviceId,
        since: u64,
        f: impl Fn(DeviceState) -> bool,
    ) -> Option<u64> {
        let mut of = self
            .shown
            .iter()
            .filter(|(d, _, at)| *d == id && *at >= since);
        of.find(|(_, s, _)| f(*s)).map(|(.., at)| *at)
    }
    /// When the clip was first shown as being on that device.
    pub fn shown_delivered(&self, clip: ClipId, to: DeviceId) -> Option<u64> {
        let has_it = |d: &Delivery| matches!(d, Delivery::Received | Delivery::OnClipboard);
        self.first_delivery(clip, to, has_it)
    }
    pub fn first_delivery(
        &self,
        clip: ClipId,
        to: DeviceId,
        f: impl Fn(&Delivery) -> bool,
    ) -> Option<u64> {
        let mut of = self
            .deliveries
            .iter()
            .filter(|(c, d, ..)| *c == clip && *d == to);
        of.find(|(.., d, _)| f(d)).map(|(.., at)| *at)
    }

    fn add(&mut self, reply: Reply) {
        match reply {
            Reply::View(v) => self.see(*v),
            Reply::Event(e) => {
                if let Event::Trace {
                    clip, stage, at_ns, ..
                } = e
                {
                    if stage == Stage::Noticed {
                        self.copies.push((clip, at_ns));
                    }
                    self.stages.entry(clip).or_default().push((stage, at_ns));
                } else if let Event::DeviceState {
                    device,
                    state,
                    at_ns,
                } = e
                {
                    self.states.push((device, state, at_ns));
                }
            }
            Reply::Missed(n) => self.missed += n,
            other => panic!("not part of a stream: {other:?}"),
        }
    }

    fn see(&mut self, v: View) {
        let at = now();
        for d in &v.devices {
            let before = self.shown.iter().rev().find(|(id, ..)| *id == d.id);
            if before.is_none_or(|(_, s, _)| *s != d.state) {
                self.shown.push((d.id, d.state, at));
            }
        }
        if let Some(l) = &v.last {
            for (to, new) in &l.deliveries {
                let of =
                    |(clip, d, ..): &&(ClipId, DeviceId, Delivery, u64)| *clip == l.id && d == to;
                let before = self
                    .deliveries
                    .iter()
                    .rev()
                    .take_while(|(c, ..)| *c == l.id)
                    .find(of);
                let same = |old: &Delivery| {
                    old == new
                        || matches!(
                            (old, new),
                            (Delivery::Sending { .. }, Delivery::Sending { .. })
                        )
                };
                if before.is_none_or(|(_, _, old, _)| !same(old)) {
                    self.deliveries.push((l.id, *to, *new, at));
                }
            }
        }
        self.view = Some(v);
    }
}

type Shared = Arc<(Mutex<Story>, Condvar)>;

/// Not started yet.
pub struct Setup {
    pub name: String,
    pub dir: PathBuf,
    pub port: u16,
    pub more: Vec<String>,
    /// The options that say which clipboard to use.
    pub clipboard: Vec<String>,
}

impl Setup {
    pub fn new(name: &str) -> Self {
        let clipboard = vec!["--fake-clipboard".into()];
        Self {
            name: name.into(),
            dir: folder(name),
            port: free_port(),
            more: Vec::new(),
            clipboard,
        }
    }
    /// With a private pasteboard, looked at this often.
    pub fn on_pasteboard(mut self, app: &OtherApp, every_ms: u64) -> Self {
        let every = every_ms.to_string();
        let options = [
            "--pasteboard",
            &app.pasteboard,
            "--clipboard-every-ms",
            &every,
        ];
        self.clipboard = options.map(String::from).into();
        self
    }
    pub fn with(mut self, option: &str, value: &str) -> Self {
        self.more.extend([option.to_string(), value.to_string()]);
        self
    }
    pub fn command(&self) -> Command {
        let mut c = Command::new(other_daemon().unwrap_or_else(binary));
        match set("CLIPSYNC_DAEMON_ARGS") {
            Some(a) => c.args(a.to_str().expect("plain text").split_whitespace()),
            None if is_own_daemon() => c.arg("daemon"),
            None => &mut c,
        };
        c.arg("--profile")
            .arg(&self.dir)
            .args(["--name", &self.name]);
        c.args(["--bind", "127.0.0.1", "--no-mdns"])
            .args(&self.clipboard);
        c.args(["--port", &self.port.to_string()])
            .args(&self.more)
            .stdout(Stdio::null());
        c
    }
    pub fn start(self) -> Daemon {
        let process = Process::start(&mut self.command());
        let start = Instant::now();
        let connect = || loop {
            match Client::connect(&self.dir).unwrap() {
                Some(c) => return c,
                None => assert!(start.elapsed() < secs(10), "{} does not answer", self.name),
            }
            std::thread::sleep(ms(1));
        };
        let mut watch = connect();
        watch.send(&Request::Watch).unwrap();
        let story = Shared::default();
        let s = story.clone();
        std::thread::spawn(move || {
            // Ends with the daemon.
            while let Ok(Some(reply)) = watch.next(None) {
                s.0.lock().unwrap().add(reply);
                s.1.notify_all();
            }
            s.0.lock().unwrap().ended = true;
            s.1.notify_all();
        });
        let view = connect().view().unwrap();
        assert_eq!(view.port, Some(self.port), "someone took the port");
        let Self {
            name,
            dir,
            port,
            more,
            clipboard,
        } = self;
        Daemon {
            name,
            dir,
            port,
            more,
            clipboard,
            id: view.me,
            process,
            story,
        }
    }
}

pub struct Daemon {
    pub name: String,
    pub dir: PathBuf,
    pub port: u16,
    pub id: DeviceId,
    pub process: Process,
    more: Vec<String>,
    clipboard: Vec<String>,
    story: Shared,
}

/// A clip copied by [`Daemon::copy`].
pub struct Copied {
    pub id: ClipId,
    /// When the daemon noticed it.
    pub at: u64,
    pub digest: String,
}

impl Daemon {
    pub fn start(name: &str) -> Self {
        Setup::new(name).start()
    }

    /// Gone without a word, and ready to start again.
    pub fn kill(self) -> Setup {
        let Self {
            name,
            dir,
            port,
            more,
            clipboard,
            ..
        } = self;
        Setup {
            name,
            dir,
            port,
            more,
            clipboard,
        }
    }

    pub fn ask(&self, r: Request) -> Reply {
        Client::connect(&self.dir)
            .unwrap()
            .expect("it is running")
            .ask(&r)
            .unwrap()
    }
    pub fn order(&self, o: Order) {
        self.ask(Request::Do(o));
    }

    /// Waits until the story so far satisfies `f`.
    pub fn until<T>(&self, what: &str, limit: Duration, f: impl Fn(&Story) -> Option<T>) -> T {
        let start = Instant::now();
        let mut story = self.story.0.lock().unwrap();
        loop {
            if let Some(t) = f(&story) {
                return t;
            }
            let left = limit.saturating_sub(start.elapsed());
            if left.is_zero() || story.ended {
                let (view, ended) = (story.view.clone(), story.ended);
                // Or everyone else who looks would fail as well.
                drop(story);
                panic!(
                    "{}: not within {limit:?}: {what} (ended: {ended}) {view:#?}",
                    self.name
                );
            }
            story = self.story.1.wait_timeout(story, left).unwrap().0;
        }
    }
    pub fn look<T>(&self, f: impl Fn(&Story) -> T) -> T {
        f(&self.story.0.lock().unwrap())
    }

    pub fn copy(&self, what: Fake) -> Copied {
        let before = self.look(|s| s.copies.len());
        let digest = self.copy_unwatched(what);
        let (id, at) = self.until("the copy is noticed", secs(5), |s| {
            s.copies.get(before).copied()
        });
        Copied { id, at, digest }
    }
    /// Doesn't wait for the engine, which takes no notice while paused.
    pub fn copy_unwatched(&self, what: Fake) -> String {
        match self.ask(Request::Fake(what)) {
            Reply::Contents(c) => c.digest,
            other => panic!("{other:?}"),
        }
    }
    pub fn copy_text(&self, text: impl Into<String>) -> Copied {
        self.copy(Fake::CopyText(text.into()))
    }
    pub fn contents(&self) -> Contents {
        match self.ask(Request::Fake(Fake::Contents)) {
            Reply::Contents(c) => c,
            other => panic!("{other:?}"),
        }
    }
    /// What `clipsync status` says about something, by the start of its line.
    pub fn status_of(&self, start: &str) -> String {
        let said = cli(&self.dir, &["status"], "");
        assert_eq!(said.code, Some(0), "{said:?}");
        let line = said.out.lines().find_map(|l| l.strip_prefix(start));
        line.unwrap_or_else(|| panic!("nothing about {start:?}: {}", said.out))
            .to_string()
    }
    /// Whether people looking there are told that the other is connected.
    pub fn says_connected(&self, other: &Daemon) -> bool {
        self.status_of(&format!("{}  ", other.name))
            .starts_with("Connected")
    }

    /// When the clip reached a stage here, in nanoseconds.
    pub fn stage(&self, clip: &Copied, stage: Stage, limit: Duration) -> u64 {
        self.until(&format!("clip {:?} is {stage:?}", clip.id), limit, |s| {
            s.at(clip.id, stage)
        })
    }
    /// The same, checking that the right content is on the clipboard.
    pub fn receives(&self, clip: &Copied, limit: Duration) -> u64 {
        let at = self.stage(clip, Stage::Written, limit);
        assert_eq!(
            self.contents().digest,
            clip.digest,
            "{}: the wrong content",
            self.name
        );
        at
    }
    pub fn times_written(&self, clip: &Copied) -> usize {
        self.look(|s| {
            let stages = s.stages.get(&clip.id);
            stages
                .into_iter()
                .flatten()
                .filter(|(s, _)| *s == Stage::Written)
                .count()
        })
    }
}

/// Milliseconds between two moments.
pub fn between(from: u64, to: u64) -> f64 {
    to.saturating_sub(from) as f64 / 1e6
}
pub fn now() -> u64 {
    trace_ns()
}

pub struct Proxy {
    talk: Mutex<(ChildStdin, Lines<BufReader<ChildStdout>>)>,
    _process: Process,
}

impl Proxy {
    pub fn start() -> Self {
        let mut c = Command::new(proxy());
        let mut p = Process::start(c.stdin(Stdio::piped()).stdout(Stdio::piped()));
        let talk = (
            p.0.stdin.take().unwrap(),
            BufReader::new(p.0.stdout.take().unwrap()).lines(),
        );
        Self {
            talk: Mutex::new(talk),
            _process: p,
        }
    }

    pub fn tell(&self, command: &str) -> String {
        let mut t = self.talk.lock().unwrap();
        writeln!(t.0, "{command}").unwrap();
        let answer = t.1.next().expect("an answer").unwrap();
        let answer = answer
            .strip_prefix("ok ")
            .unwrap_or_else(|| panic!("{command}: {answer}"));
        answer.to_string()
    }

    /// An address that leads to this port along the route.
    pub fn address(&self, route: &str, port: u16) -> String {
        format!(
            "127.0.0.1:{}",
            self.tell(&format!("open {route} 127.0.0.1:{port}"))
        )
    }

    /// A device that others can find only through these routes, `vpn` being
    /// the one that counts as a VPN.
    pub fn device(&self, name: &str, routes: &[&str]) -> Setup {
        let mut s = Setup::new(name);
        for r in routes {
            let vpn = if *r == "vpn" { "vpn:" } else { "" };
            let address = format!("{vpn}{}", self.address(r, s.port));
            s = s.with("--advertise", &address);
        }
        s
    }
}

/// Bytes that look random and are the same for the same seed.
pub struct Dice(u64);

impl Dice {
    /// Different on every run, and printed so that a failure can be repeated.
    pub fn new(what: &str) -> Self {
        let given = std::env::var("CLIPSYNC_SEED")
            .ok()
            .and_then(|s| s.parse().ok());
        let seed = given.unwrap_or_else(now);
        println!("{what}: CLIPSYNC_SEED={seed}");
        Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }
    pub fn roll(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    pub fn below(&mut self, n: u64) -> u64 {
        (self.roll() >> 16) % n
    }
}
