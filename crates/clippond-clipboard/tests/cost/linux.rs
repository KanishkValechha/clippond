//! What the Wayland backend costs, on a private desktop.

use clippond_clipboard::{
    conformance::{self, Act, Content, OtherApp, names, noise, unique_name},
    linux::{Display, LinuxClipboard, Options},
    *,
};
use std::{
    path::Path,
    process::ExitCode,
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

const OTHER_APP: &str = env!("CARGO_BIN_EXE_clippond-other-app");
const ID: ClipId = ClipId([1; 16]);

pub fn main() -> ExitCode {
    if cfg!(debug_assertions) {
        println!("Skipped: the numbers are for the release build. Add --release.");
        return ExitCode::SUCCESS;
    }
    if let Some(status) = conformance::run_in_private_desktop() {
        return ExitCode::from(status.code().unwrap_or(1) as u8);
    }
    let all: &[(&str, fn())] = &[("text", text), ("large", large), ("idle", idle)];
    let args: Vec<_> = std::env::args().skip(1).collect();
    let args: Vec<_> = args.iter().filter(|a| !a.starts_with("--")).collect();
    let load = || std::fs::read_to_string("/proc/loadavg").unwrap();
    println!("Load average {}", load().trim());
    for (name, run) in all {
        if args.is_empty() || args.iter().any(|a| a == name) {
            run();
        }
    }
    println!("Load average {}", load().trim());
    ExitCode::SUCCESS
}

struct Pair {
    clipboard: LinuxClipboard,
    app: OtherApp,
    /// With the moment in which each was heard.
    events: Receiver<(u64, Event)>,
}

impl Pair {
    fn new() -> Self {
        let name = unique_name();
        let app = OtherApp::start(Path::new(OTHER_APP), &name);
        let display = Display::Private(name.into());
        let clipboard = LinuxClipboard::start(Options { display }).unwrap();
        let (tell, events) = mpsc::channel();
        clipboard.subscribe(Box::new(move |e| _ = tell.send((clock(), e))));
        let pair = Self {
            clipboard,
            app,
            events,
        };
        pair.next();
        pair
    }
    fn next(&self) -> (u64, Snapshot) {
        match self.events.recv_timeout(Duration::from_secs(5)).unwrap() {
            (at, Event::Changed(s) | Event::Current(s)) => (at, s),
            other => panic!("{other:?}"),
        }
    }
    fn read(&self, at: Generation, format: Format) -> ClipData {
        let read = self.clipboard.read(at, &[format], Limits::default());
        read.unwrap()
    }
    fn write(&self, clip: &ClipData, at: Generation) {
        let done = self.clipboard.write(clip, ID, at).unwrap();
        assert!(matches!(done, WriteOutcome::Written(_)));
        self.next();
    }
}

/// The one that the other app uses.
fn clock() -> u64 {
    let t = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64
}

fn show(what: &str, mut times: Vec<f64>) {
    times.sort_by(f64::total_cmp);
    let at = |percent: usize| times[(times.len() - 1) * percent / 100];
    println!(
        "{what}: p50 {:.3} ms, p95 {:.3} ms, worst {:.3} ms",
        at(50),
        at(95),
        at(100)
    );
}

fn millis(from: u64, to: u64) -> f64 {
    to.saturating_sub(from) as f64 / 1e6
}

/// Each copy from the moment before the app tells the desktop of it.
fn text() {
    let mut pair = Pair::new();
    let [mut noticed, mut read, mut written, mut marked] = [const { Vec::new() }; 4];
    for i in 0..300 {
        let copied = pair.app.copy_text(format!("text {i}")).began_ns;
        let (at, s) = pair.next();
        pair.read(s.generation, Format::Text);
        noticed.push(millis(copied, at));
        read.push(millis(copied, clock()));
        std::thread::sleep(Duration::from_millis(3));

        let start = clock();
        pair.write(&ClipData::text(format!("ours {i}")), s.generation);
        written.push(millis(start, clock()));
        std::thread::sleep(Duration::from_millis(3));

        let hint = (names::PASSWORD_HINT, Content::Text("secret".into()));
        let secret = [(names::TEXT, Content::Text("x".into())), hint];
        let copied = pair.app.copy(&secret).began_ns;
        marked.push(millis(copied, pair.next().0));
        std::thread::sleep(Duration::from_millis(3));
    }
    show("text, copy until noticed", noticed);
    show("text, copy until read", read);
    show("text, writing", written);
    show("password, copy until noticed", marked);
}

fn large() {
    let mut pair = Pair::new();
    for mb in [10, 20] {
        let bytes = mb << 20;
        let clip = ClipData::png(noise(bytes, 1));
        let [mut read, mut pasted] = [const { Vec::new() }; 2];
        for _ in 0..20 {
            pair.app
                .copy(&[(names::PNG, Content::Noise { bytes, seed: 1 })]);
            let (_, s) = pair.next();
            let start = Instant::now();
            assert_eq!(pair.read(s.generation, Format::Png).len(), bytes);
            read.push(start.elapsed().as_secs_f64() * 1e3);
            pair.write(&clip, s.generation);
            // Includes 3 ms or more for a fingerprint.
            let did = pair.app.act(Act::Contents);
            pasted.push(millis(did.began_ns, did.done_ns));
        }
        show(&format!("{mb} MB, reading"), read);
        show(&format!("{mb} MB, an app pastes it"), pasted);
    }
    println!("memory afterwards: {} kB", memory());
}

fn idle() {
    let mut pair = Pair::new();
    pair.app.copy_text("x");
    pair.next();
    let before = thread_time();
    std::thread::sleep(Duration::from_secs(10));
    let used = thread_time() - before;
    println!("idle, processor time in 10 s: {used} ns");
    println!("idle, memory of this whole process: {} kB", memory());
}

/// How long the clipboard's own thread has run, in nanoseconds.
fn thread_time() -> u64 {
    let all = std::fs::read_dir("/proc/self/task").unwrap();
    let mut all = all.map(|t| t.unwrap().path());
    let ours = |p: &std::path::PathBuf| {
        std::fs::read(p.join("comm")).is_ok_and(|name| name == b"clipboard\n")
    };
    let ours = all.find(ours).unwrap();
    let times = std::fs::read_to_string(ours.join("schedstat")).unwrap();
    times.split_whitespace().next().unwrap().parse().unwrap()
}

/// What only this process has.
fn memory() -> String {
    let all = std::fs::read_to_string("/proc/self/smaps_rollup").unwrap();
    let line = all.lines().find_map(|l| l.strip_prefix("Pss_Anon:"));
    line.unwrap().trim_end_matches("kB").trim().into()
}
