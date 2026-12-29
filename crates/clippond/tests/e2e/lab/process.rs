//! Processes that can't outlive the tests, and the folders and ports they use.

use super::ms;
use std::{
    fs::DirBuilder,
    net::TcpListener,
    os::unix::{fs::DirBuilderExt, process::CommandExt},
    path::PathBuf,
    process::{Child, ChildStdin, Command, ExitStatus, Stdio},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

/// A process that waits for this one to end, kills whatever is left of the
/// process group they were all put in or runs from its folder, and removes the
/// profiles.
struct Guard {
    shell: Child,
    /// Closed by the system when this process ends, which wakes the guard.
    _alive: ChildStdin,
    root: PathBuf,
}

/// On Linux this is part of the private desktop, which is taken away as a whole.
/// It ends together with this process, and the guard may not get that far.
fn temporary() -> PathBuf {
    let private = std::env::var_os("XDG_RUNTIME_DIR").filter(|_| cfg!(target_os = "linux"));
    private.map_or_else(std::env::temp_dir, PathBuf::from)
}

fn guard() -> &'static Guard {
    static GUARD: OnceLock<Guard> = OnceLock::new();
    GUARD.get_or_init(|| {
        // Short, as the path of a socket may not be long.
        let names = (0..100).map(|n| format!("cs{}.{n}", std::process::id()));
        let mut folders = names.map(|n| temporary().join(n));
        let private = |p: &PathBuf| DirBuilder::new().mode(0o700).create(p).is_ok();
        let root = folders.find(private).expect("a new folder");
        // `pkill` spares the shell that runs it.
        let mut child = Command::new("/bin/sh")
            .args([
                "-c",
                "read -r _; pkill -9 -g $$; pkill -9 -f \"$1/\"; rm -rf \"$1\"",
                "guard",
            ])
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
pub(super) static STARTING: Mutex<()> = Mutex::new(());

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

/// Killed when dropped.
pub struct Process(pub(super) Child);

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
    /// Returns once it does nothing any more. On Linux the signal takes effect only
    /// when the thread that gets it has its turn, and until then the others go on.
    pub fn freeze(&self) {
        self.signal(libc::SIGSTOP);
        #[cfg(target_os = "linux")]
        {
            let start = Instant::now();
            while !self.has_stopped() {
                assert!(
                    start.elapsed() < Duration::from_secs(5),
                    "it doesn't freeze"
                );
                std::thread::sleep(Duration::from_micros(200));
            }
        }
    }
    #[cfg(target_os = "linux")]
    fn has_stopped(&self) -> bool {
        let threads = std::fs::read_dir(format!("/proc/{}/task", self.pid())).unwrap();
        threads.flatten().all(|t| {
            // One that is gone has stopped as well.
            let stat = std::fs::read_to_string(t.path().join("stat")).unwrap_or_default();
            stat.rsplit_once(") ")
                .is_none_or(|(_, s)| s.starts_with('T'))
        })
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
