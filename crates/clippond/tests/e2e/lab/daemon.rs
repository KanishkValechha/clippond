//! One device: a running daemon, or what is needed to start one.

use super::programs::{daemon_program, set};
use super::{ClipId, Pairing, Process, Story, binary, cli, folder, free_port, ms, secs};
use clippond_clipboard::conformance::OtherApp;
use clippond_core::{
    api::{Command as Order, Stage},
    control::{Client, Contents, Fake, Reply, Request},
    identity::DeviceId,
};
use std::{
    path::PathBuf,
    process::{Command, Stdio},
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

type Shared = Arc<(Mutex<Story>, Condvar)>;

/// Not started yet.
pub struct Setup {
    pub name: String,
    pub dir: PathBuf,
    pub port: u16,
    pub more: Vec<String>,
    /// The options that say which clipboard to use.
    pub clipboard: Vec<String>,
    /// Another program than the one under test.
    pub program: Option<PathBuf>,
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
            program: None,
        }
    }
    pub fn run_by(mut self, program: PathBuf) -> Self {
        self.program = Some(program);
        self
    }
    /// With a private pasteboard. Where the system doesn't say when something is
    /// copied, it is looked at this often.
    pub fn on_pasteboard(mut self, app: &OtherApp, every_ms: u64) -> Self {
        self.clipboard = vec!["--pasteboard".into(), app.pasteboard.clone()];
        if cfg!(target_os = "macos") {
            let every = ["--clipboard-every-ms".into(), every_ms.to_string()];
            self.clipboard.extend(every);
        }
        self
    }
    pub fn with(mut self, option: &str, value: &str) -> Self {
        self.more.extend([option.to_string(), value.to_string()]);
        self
    }
    pub fn command(&self) -> Command {
        let program = self.program.clone().unwrap_or_else(daemon_program);
        let is_command_line = program.file_name() == binary().file_name();
        let mut c = Command::new(program);
        match set("CLIPPOND_DAEMON_ARGS") {
            Some(a) => c.args(a.to_str().expect("plain text").split_whitespace()),
            None if is_command_line => c.arg("daemon"),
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
            program,
        } = self;
        Daemon {
            name,
            dir,
            port,
            more,
            clipboard,
            program,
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
    program: Option<PathBuf>,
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
            program,
            ..
        } = self;
        Setup {
            name,
            dir,
            port,
            more,
            clipboard,
            program,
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
    /// What `clippond status` says about something, by the start of its line.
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

/// Pairs two running daemons the way a person would, and waits until each has
/// the other as connected.
pub fn pair(a: &Daemon, b: &Daemon) {
    let p = Pairing::open(&a.dir);
    let said = cli(&b.dir, &["join"], &p.link);
    assert_eq!(
        (said.code, said.out),
        (Some(0), format!("Paired with {}.\n", a.name)),
        "{}",
        said.err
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
