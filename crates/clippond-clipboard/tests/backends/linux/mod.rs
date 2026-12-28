//! What every test here needs: a private desktop, our clipboard on it, and
//! another app. Outside `scripts/private-desktop.sh` the tests run themselves
//! again in there, all at once, so they never see the user's clipboard.

mod broken_desktops;
mod marking;
mod pasting;
mod reading;
mod stopping;

use clippond_clipboard::{
    conformance::{self, Act, Content, OtherApp, Rig, fingerprint, names, noise, unique_name},
    linux::{Display, LinuxClipboard, Options},
    *,
};
use std::{
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{OnceLock, mpsc},
    time::{Duration, Instant},
};

const OTHER_APP: &str = env!("CARGO_BIN_EXE_clippond-other-app");

const ID: ClipId = ClipId([1; 16]);

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// Every test begins with this, and ends at once if it is true. Then the same
/// test has run elsewhere, and passed.
fn has_run_elsewhere() -> bool {
    static ELSEWHERE: OnceLock<Option<i32>> = OnceLock::new();
    let run = || conformance::run_in_private_desktop().map(|s| s.code().unwrap_or(-1));
    match ELSEWHERE.get_or_init(run) {
        None => false,
        Some(0) => true,
        // This computer can't. The script has said why.
        Some(2) => true,
        Some(other) => panic!("failed in the private desktop, see above ({other})"),
    }
}

struct LinuxRig {
    clipboard: LinuxClipboard,
    app: OtherApp,
}

fn options(display: &str) -> Options {
    Options {
        display: Display::Private(display.into()),
    }
}

impl LinuxRig {
    fn new() -> Self {
        Self::with(LinuxClipboard::start)
    }
    fn with(start: fn(Options) -> std::io::Result<LinuxClipboard>) -> Self {
        let name = unique_name();
        let app = OtherApp::start(Path::new(OTHER_APP), &name);
        let clipboard = start(options(&name)).unwrap();
        assert_eq!(clipboard.access(), Access::Allowed);
        Self { clipboard, app }
    }

    /// With everything it reports from now on, and what is there.
    fn heard() -> (Self, mpsc::Receiver<Event>, Snapshot) {
        let rig = Self::new();
        let (events, now) = hear(&rig.clipboard);
        (rig, events, now)
    }

    fn write(&self, clip: &ClipData, at: &Snapshot) -> Generation {
        match self.clipboard.write(clip, ID, at.generation) {
            Ok(WriteOutcome::Written(g)) => g,
            other => panic!("{other:?}"),
        }
    }
    fn read_text(&self, at: &Snapshot) -> Result<ClipData, ReadError> {
        self.clipboard
            .read(at.generation, &[Format::Text], Limits::default())
    }

    /// Another app offers these, and never hands them over.
    fn promise_for_ever(&mut self, names: &[&str]) {
        let names = names.iter().map(ToString::to_string).collect();
        self.app.act(Act::Promise {
            names,
            after_ms: None,
            mark: None,
        });
    }

    /// An app that does this one thing, and stays until it is killed.
    fn bystander(&self, args: &[&str]) -> Bystander {
        let mut app = Command::new(OTHER_APP);
        app.arg(args[0]).arg(&self.app.pasteboard).args(&args[1..]);
        let app = app.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn();
        let mut app = Bystander(app.unwrap());
        let mut done = String::new();
        let out = app.0.stdout.as_mut().unwrap();
        BufReader::new(out).read_line(&mut done).unwrap();
        assert_eq!(done, "done\n");
        app
    }
}

struct Bystander(Child);

impl Drop for Bystander {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn hear(c: &LinuxClipboard) -> (mpsc::Receiver<Event>, Snapshot) {
    let (tell, events) = mpsc::channel();
    c.subscribe(Box::new(move |e| _ = tell.send(e)));
    match events.recv_timeout(ms(5000)) {
        Ok(Event::Current(s)) => (events, s),
        other => panic!("{other:?}"),
    }
}

fn changed(events: &mpsc::Receiver<Event>) -> Snapshot {
    match events.recv_timeout(ms(5000)) {
        Ok(Event::Changed(s)) => s,
        other => panic!("{other:?}"),
    }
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

impl Rig for LinuxRig {
    fn clipboard(&self) -> &dyn Clipboard {
        &self.clipboard
    }
    fn copy_after(&mut self, gap: Duration, data: &ClipData, flags: Flags) {
        let mut what = Vec::new();
        if flags.concealed {
            what.push((names::PASSWORD_HINT, Content::Text("secret".into())));
        }
        for (f, b) in &data.parts {
            let text = || String::from_utf8(b.to_vec()).unwrap();
            what.push(match f {
                Format::Text => (names::TEXT, Content::Text(text())),
                Format::Html => (names::HTML, Content::Text(text())),
                Format::Rtf => (names::RTF, Content::Text(text())),
                Format::Url => (names::URL, moz_url(&text())),
                Format::Png => {
                    let seed = (0..10).find(|s| noise(64, *s) == b[..64]).unwrap();
                    let bytes = b.len();
                    (names::PNG, Content::Noise { bytes, seed })
                }
                Format::Files => {
                    self.app.act(Act::CopyFiles(vec![text()]));
                    return;
                }
            });
        }
        self.app.copy_after(gap.as_millis() as u64, &what);
    }
    fn promise(&mut self, after: Option<Duration>) {
        self.app.act(Act::Promise {
            names: vec![names::TEXT.into()],
            after_ms: after.map(|d| d.as_millis() as u64),
            mark: None,
        });
    }
    fn promise_and_die(&mut self) {
        self.promise(None);
        self.app.die();
    }
    fn rewrite_next(&mut self, write: &mut dyn FnMut(&dyn Clipboard)) {
        self.app.begin(&Act::RewriteNext { within_ms: 5000 });
        write(&self.clipboard);
        assert!(self.app.finish().well);
    }
    fn contents(&mut self) -> Vec<(Format, u64)> {
        let found = self.app.act(Act::Contents).contents;
        let formats = [
            (Format::Text, names::TEXT),
            (Format::Html, names::HTML),
            (Format::Rtf, names::RTF),
            (Format::Png, names::PNG),
        ];
        // The only HTML in the suite, with the marker in front.
        let html = fingerprint(format!("{HTML_CHARSET}<a>ü</a>").as_bytes());
        let bare = fingerprint("<a>ü</a>".as_bytes());
        let of = |name| found.iter().find(|(n, ..)| n == name).map(|(.., f)| *f);
        let plain = |h| if h == html { bare } else { h };
        let all = formats.iter().filter_map(|(f, n)| Some((*f, of(n)?)));
        all.map(|(f, h)| (f, plain(h))).collect()
    }
    fn set_access(&mut self, _: Access) {
        unreachable!("nothing restricts a clipboard here");
    }
    fn markers(&self) -> Flags {
        Flags {
            concealed: true,
            ..Flags::default()
        }
    }
    fn has_restrictions(&self) -> bool {
        false
    }
    fn names_outlive_their_app(&self) -> bool {
        false
    }
}

/// An address and a title, as browsers write them. Plain letters in UTF-16 are
/// also UTF-8, with zeroes in between.
fn moz_url(address: &str) -> Content {
    let both = format!("{address}\nA page");
    let bytes = both.encode_utf16().flat_map(u16::to_le_bytes).collect();
    Content::Text(String::from_utf8(bytes).unwrap())
}

#[test]
fn suite() {
    if has_run_elsewhere() {
        return;
    }
    conformance::run(&|_| Box::new(LinuxRig::new()));
}

/// With the protocol that older desktops have.
#[test]
fn suite_with_the_older_protocol() {
    if has_run_elsewhere() {
        return;
    }
    conformance::run(&|_| Box::new(LinuxRig::with(LinuxClipboard::start_with_older_protocol)));
}
