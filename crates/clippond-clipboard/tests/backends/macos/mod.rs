mod helper_life;
mod looking;
mod pictures;
mod reading;
mod stopping;
mod writing;

use clippond_clipboard::{
    conformance::{
        self, Act, Content, OtherApp, Rig, Steal, World, fingerprint, noise, unique_name,
    },
    macos::{MacClipboard, Options, Pasteboard},
    *,
};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering::Relaxed},
        mpsc,
    },
    time::{Duration, Instant},
};

const HELPER: &str = env!("CARGO_BIN_EXE_clippond-clipboard-helper");
const OTHER_APP: &str = env!("CARGO_BIN_EXE_clippond-other-app");
const TEXT: &str = "public.utf8-plain-text";
const SOURCE: &str = "org.nspasteboard.source";
const CLIP_ID: &str = "app.clippond.clip-id";
const ID: ClipId = ClipId([1; 16]);

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn options(name: &str, every: u64) -> Options {
    Options {
        helper: HELPER.into(),
        pasteboard: Pasteboard::Named(name.into()),
        every: Some(ms(every)),
    }
}

struct MacRig {
    clipboard: MacClipboard,
    // After the clipboard, or the helper would bring the pasteboard back.
    app: OtherApp,
    /// Only if the helper lives in a pretended one.
    world: Option<World>,
}

impl MacRig {
    fn new(access: Access) -> Self {
        Self::every(20, access)
    }

    fn every(every: u64, access: Access) -> Self {
        if access != Access::Allowed {
            return Self::inside(
                World {
                    access,
                    ..World::default()
                },
                Some(every),
            );
        }
        let name = unique_name();
        let app = OtherApp::start(Path::new(OTHER_APP), &name);
        let clipboard = MacClipboard::start(options(&name, every)).unwrap();
        Self {
            clipboard,
            app,
            world: None,
        }
    }

    /// Over whatever is there.
    fn write(&mut self, clip: &ClipData, id: ClipId) -> Result<WriteOutcome, WriteError> {
        let there = Generation(self.app.act(Act::Contents).generation);
        self.clipboard.write(clip, id, there)
    }

    /// The helper goes by this instead of the real keyboard and screen.
    fn inside(world: World, every: Option<u64>) -> Self {
        let name = unique_name();
        world.save(&name);
        let app = OtherApp::start(Path::new(OTHER_APP), &name);
        let options = Options {
            helper: OTHER_APP.into(),
            every: every.map(ms),
            ..options(&name, 0)
        };
        let clipboard = MacClipboard::start(options).unwrap();
        Self {
            clipboard,
            app,
            world: Some(world),
        }
    }

    fn change(&mut self, f: impl FnOnce(&mut World)) {
        let world = self.world.as_mut().unwrap();
        f(world);
        world.save(&self.app.pasteboard);
    }
    fn post(&mut self, name: &str) {
        self.change(|w| w.post = (w.post.0 + 1, name.into()));
    }

    /// Everything it reports, from the first look on.
    fn hear(&self) -> mpsc::Receiver<Event> {
        let (tell, events) = mpsc::channel();
        self.clipboard
            .subscribe(Box::new(move |e| _ = tell.send(e)));
        loop {
            match events.recv_timeout(ms(5000)) {
                Ok(Event::Current(_)) => return events,
                Ok(Event::AccessChanged(_)) => {}
                other => panic!("{other:?}"),
            }
        }
    }

    fn heard(every: u64) -> (Self, mpsc::Receiver<Event>) {
        let rig = Self::every(every, Access::Allowed);
        let events = rig.hear();
        (rig, events)
    }

    /// Another app offers these and hands over none of them.
    fn promises(&mut self, names: &[&str]) {
        let names = names.iter().map(ToString::to_string).collect();
        self.app.act(Act::Promise {
            names,
            after_ms: None,
            mark: None,
        });
    }
    fn read(&self, s: &Snapshot) -> Result<ClipData, ReadError> {
        self.clipboard
            .read(s.generation, &[Format::Text], Limits::default())
    }
    fn text(&mut self) -> Option<u64> {
        self.contents()
            .iter()
            .find(|(f, _)| *f == Format::Text)
            .map(|(_, b)| *b)
    }

    fn helper(&self) -> i32 {
        let start = Instant::now();
        loop {
            if let Some(p) = self.clipboard.helper_pid() {
                return p as i32;
            }
            assert!(start.elapsed() < ms(5000), "no helper");
            std::thread::sleep(ms(1));
        }
    }
}

impl Drop for MacRig {
    fn drop(&mut self) {
        if self.world.is_some() {
            World::forget(&self.app.pasteboard);
        }
    }
}

impl Rig for MacRig {
    fn clipboard(&self) -> &dyn Clipboard {
        &self.clipboard
    }
    fn copy_after(&mut self, gap: Duration, data: &ClipData, flags: Flags) {
        let mark = |on: bool, name: &'static str| on.then_some((name, Content::Text("".into())));
        let mut what: Vec<_> = [
            mark(flags.concealed, "org.nspasteboard.ConcealedType"),
            mark(flags.transient, "org.nspasteboard.TransientType"),
            mark(flags.auto_generated, "org.nspasteboard.AutoGeneratedType"),
            mark(flags.apple_remote, "com.apple.is-remote-clipboard"),
        ]
        .into_iter()
        .flatten()
        .collect();
        for (f, b) in &data.parts {
            let text = |b: &[u8]| Content::Text(String::from_utf8(b.to_vec()).unwrap());
            what.push(match f {
                Format::Text => (TEXT, text(b)),
                Format::Html => ("public.html", text(b)),
                Format::Rtf => ("public.rtf", text(b)),
                Format::Url => ("public.url", text(b)),
                Format::Png => {
                    let seed = (0..10).find(|s| noise(64, *s) == b[..64]).unwrap();
                    (
                        "public.png",
                        Content::Noise {
                            bytes: b.len(),
                            seed,
                        },
                    )
                }
                Format::Files => {
                    let path = String::from_utf8(b.to_vec()).unwrap();
                    self.app.act(conformance::Act::CopyFiles(vec![path]));
                    return;
                }
            });
        }
        self.app.copy_after(gap.as_millis() as u64, &what);
    }
    fn promise(&mut self, after: Option<Duration>) {
        let after_ms = after.map(|d| d.as_millis() as u64);
        self.app.act(conformance::Act::Promise {
            names: vec![TEXT.into()],
            after_ms,
            mark: None,
        });
    }
    fn promise_and_die(&mut self) {
        self.promise(None);
        // Time for it to be noticed. See `an_app_that_dies_at_once`.
        std::thread::sleep(ms(100));
        self.app.die();
    }
    fn rewrite_next(&mut self, write: &mut dyn FnMut(&dyn Clipboard)) {
        self.app
            .begin(&conformance::Act::RewriteNext { within_ms: 5000 });
        write(&self.clipboard);
        assert!(self.app.finish().well);
    }
    fn contents(&mut self) -> Vec<(Format, u64)> {
        let found = self.app.act(conformance::Act::Contents).contents;
        let of = |name| found.iter().find(|(n, ..)| n == name).map(|(.., f)| *f);
        let formats = [
            (Format::Text, TEXT),
            (Format::Html, "public.html"),
            (Format::Rtf, "public.rtf"),
            (Format::Png, "public.png"),
        ];
        // The only HTML in the suite, with the marker in front.
        let html = fingerprint(format!("{HTML_CHARSET}<a>ü</a>").as_bytes());
        let bare = fingerprint("<a>ü</a>".as_bytes());
        let all = formats.iter().filter_map(|(f, n)| Some((*f, of(n)?)));
        all.map(|(f, h)| {
            (
                f,
                if f == Format::Html && h == html {
                    bare
                } else {
                    h
                },
            )
        })
        .collect()
    }
    fn set_access(&mut self, access: Access) {
        self.change(|w| w.access = access);
    }
}

#[test]
fn suite() {
    conformance::run(&|access| Box::new(MacRig::new(access)));
}

fn changed(events: &mpsc::Receiver<Event>) -> Snapshot {
    match events.recv_timeout(ms(5000)) {
        Ok(Event::Changed(s)) => s,
        other => panic!("{other:?}"),
    }
}

fn is_running(pid: i32) -> bool {
    // SAFETY: no preconditions, and signal 0 does nothing.
    unsafe { libc::kill(pid, 0) == 0 }
}

fn signal(pid: i32, signal: i32) {
    // SAFETY: no preconditions. The process belongs to this test.
    assert_eq!(unsafe { libc::kill(pid, signal) }, 0);
}

fn gone_within(pid: i32, limit: Duration) -> Duration {
    let start = Instant::now();
    while is_running(pid) {
        assert!(start.elapsed() < limit, "{pid} is still running");
        std::thread::sleep(ms(1));
    }
    start.elapsed()
}

fn silent(events: &mpsc::Receiver<Event>, time: Duration) {
    assert_eq!(
        events.recv_timeout(time),
        Err(mpsc::RecvTimeoutError::Timeout)
    );
}

fn text(s: &str) -> Content {
    Content::Text(s.into())
}
