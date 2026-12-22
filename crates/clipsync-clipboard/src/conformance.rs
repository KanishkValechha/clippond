//! Behaviour every clipboard backend must share, and the pretend "other app"
//! that makes life hard for them.

use crate::*;
use std::{
    io::{self, BufRead, BufReader, Lines, Write},
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering::Relaxed},
        mpsc::{Receiver, RecvTimeoutError, channel},
    },
    time::Instant,
};

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

// The other app

/// Something for `clipsync-other-app` to do. It gets one per line, as JSON, and
/// answers each with a [`Did`].
#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum Act {
    /// Clears the clipboard, and after the gap writes one item with all of this.
    Copy {
        gap_ms: u64,
        what: Vec<(String, Content)>,
    },
    CopyFiles(Vec<String>),
    /// Clears the clipboard and adds these one by one, with a pause before each.
    CopyInSteps {
        step_ms: u64,
        what: Vec<(String, Content)>,
    },
    /// Offers something and hands it over only when asked, and only after so
    /// long. None means never.
    Promise {
        names: Vec<String>,
        after_ms: Option<u64>,
        /// One more name, which turns up only then.
        mark: Option<String>,
    },
    /// Copies `flood 1`, `flood 2` and so on, and answers when it is done.
    Flood {
        every_ms: u64,
        times: u64,
    },
    /// Waits for a clip of ours and writes back its text in capitals.
    RewriteNext {
        within_ms: u64,
    },
    /// Answers once this text is there.
    AwaitText {
        text: String,
        within_ms: u64,
    },
    Contents,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum Content {
    Text(String),
    /// The same for the same seed.
    Noise {
        bytes: usize,
        seed: u64,
    },
    /// Pictures that look a little like photos.
    Tiff {
        width: usize,
        height: usize,
    },
    Png {
        width: usize,
        height: usize,
    },
}

/// What `clipsync-other-app`, when it stands in for the helper, takes for the
/// user, the screen and the rest of the system. It reads this from
/// [`World::file`] whenever it wants to know. Times are by the clock that the
/// helper uses, and None is right now.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct World {
    pub access: Access,
    pub away: bool,
    pub moved: Option<Duration>,
    pub pressed: Option<Duration>,
    pub clicked: Option<Duration>,
    pub command_held: bool,
    pub button_held: bool,
    /// A notification to act on, once for each number.
    pub post: (u64, String),
    /// Somebody else copies in the middle of our next write.
    pub steal: Option<Steal>,
    /// So many times the system has no data at hand, though it lists the format.
    pub nothing_at_first: u32,
    /// The helper dies once it has written, before it can say so.
    pub die_after_write: bool,
    /// How long the helper takes to start.
    pub slow_start_ms: u64,
    /// The helper dies this long after it started.
    pub die_after_ms: Option<u64>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub enum Steal {
    BeforeClearing,
    BeforeWriting,
    /// The same, but the change number moves only 5 ms later.
    BeforeWritingUnseen,
}

impl Default for World {
    /// Somebody is there, and busy with something else.
    fn default() -> Self {
        Self {
            access: Access::Allowed,
            away: false,
            moved: None,
            pressed: Some(Duration::ZERO),
            clicked: Some(Duration::ZERO),
            command_held: false,
            button_held: false,
            post: (0, String::new()),
            steal: None,
            nothing_at_first: 0,
            die_after_write: false,
            slow_start_ms: 0,
            die_after_ms: None,
        }
    }
}

impl World {
    pub fn file(pasteboard: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("{pasteboard}.world"))
    }
    /// The helper writes down here how each clip was put on the clipboard.
    pub fn writes(pasteboard: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("{pasteboard}.writes"))
    }
    pub fn of(pasteboard: &str) -> Self {
        let text = std::fs::read(Self::file(pasteboard)).unwrap_or_default();
        serde_json::from_slice(&text).unwrap_or_default()
    }
    pub fn save(&self, pasteboard: &str) {
        // Whole or not at all, because the helper may be reading.
        let (to, new) = (
            Self::file(pasteboard),
            Self::file(pasteboard).with_extension("new"),
        );
        std::fs::write(&new, serde_json::to_vec(self).unwrap()).unwrap();
        std::fs::rename(new, to).unwrap();
    }
    pub fn forget(pasteboard: &str) {
        let _ = std::fs::remove_file(Self::file(pasteboard));
        let _ = std::fs::remove_file(Self::writes(pasteboard));
    }
}

/// Times are on a clock that all processes share.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Did {
    pub well: bool,
    pub began_ns: u64,
    pub done_ns: u64,
    pub generation: u64,
    /// Names, sizes and [`fingerprint`]s, for `Contents` only.
    pub contents: Vec<(String, usize, u64)>,
}

/// Tells contents apart without sending them around.
pub fn fingerprint(bytes: &[u8]) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

pub fn noise(bytes: usize, seed: u64) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut out = Vec::with_capacity(bytes + 8);
    while out.len() < bytes {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        out.extend_from_slice(&x.to_le_bytes());
    }
    out.truncate(bytes);
    out
}

/// A running `clipsync-other-app`. Its clipboard goes when this is dropped.
pub struct OtherApp {
    child: Child,
    talk: (ChildStdin, Lines<BufReader<ChildStdout>>),
    path: std::path::PathBuf,
    pub pasteboard: String,
    /// Uses the clipboard of another, who will remove it.
    guest: bool,
}

/// A name for a private clipboard that nobody else uses.
pub fn unique_name() -> String {
    static NUMBER: AtomicU64 = AtomicU64::new(0);
    let n = NUMBER.fetch_add(1, Relaxed);
    format!("clipsync-test-{}-{n}", std::process::id())
}

impl OtherApp {
    pub fn start(path: &Path, pasteboard: &str) -> Self {
        let (child, talk) = Self::launch(&mut Command::new(path), pasteboard);
        Self {
            child,
            talk,
            path: path.into(),
            pasteboard: pasteboard.into(),
            guest: false,
        }
    }

    /// Another app at the same clipboard.
    pub fn beside(&self) -> Self {
        let mut other = Self::start(&self.path, &self.pasteboard);
        other.guest = true;
        other
    }

    fn launch(
        c: &mut Command,
        pasteboard: &str,
    ) -> (Child, (ChildStdin, Lines<BufReader<ChildStdout>>)) {
        c.args(["--play", pasteboard]);
        let mut child = c
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap()).lines();
        (child, (input, output))
    }

    /// Starts something and doesn't wait for it.
    pub fn begin(&mut self, act: &Act) {
        let line = serde_json::to_string(act).unwrap();
        writeln!(self.talk.0, "{line}").unwrap();
    }
    pub fn finish(&mut self) -> Did {
        let line = self.talk.1.next().expect("it is running").unwrap();
        serde_json::from_str(&line).unwrap()
    }
    pub fn act(&mut self, act: Act) -> Did {
        self.begin(&act);
        let did = self.finish();
        assert!(did.well, "the other app could not {act:?}");
        did
    }

    pub fn copy(&mut self, what: &[(&str, Content)]) -> Did {
        self.copy_after(0, what)
    }
    pub fn copy_after(&mut self, gap_ms: u64, what: &[(&str, Content)]) -> Did {
        let what = what
            .iter()
            .map(|(n, c)| (n.to_string(), c.clone()))
            .collect();
        self.act(Act::Copy { gap_ms, what })
    }
    pub fn copy_text(&mut self, text: impl Into<String>) -> Did {
        self.copy(&[("public.utf8-plain-text", Content::Text(text.into()))])
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }
    /// It crashes, with its promises unkept, and is started again.
    pub fn die(&mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
        let (child, talk) = Self::launch(&mut Command::new(&self.path), &self.pasteboard);
        (self.child, self.talk) = (child, talk);
    }
}

impl Drop for OtherApp {
    fn drop(&mut self) {
        // It may be stuck on purpose, so somebody else has to clean up.
        let _ = self.child.kill();
        let _ = self.child.wait();
        if !self.guest {
            let _ = Command::new(&self.path)
                .args(["--release", &self.pasteboard])
                .status();
        }
    }
}

/// The other app's side of the conversation. `None` ends it.
pub fn hear(from: &mut impl Iterator<Item = io::Result<String>>) -> Option<Act> {
    serde_json::from_str(&from.next()?.ok()?).ok()
}

// The tests

/// A backend, with a way to do things to its clipboard behind its back.
pub trait Rig {
    fn clipboard(&self) -> &dyn Clipboard;
    /// Another app copies this, and is slow between clearing and writing.
    fn copy_after(&mut self, gap: Duration, data: &ClipData, flags: Flags);
    fn copy(&mut self, data: &ClipData) {
        self.copy_after(Duration::ZERO, data, Flags::default());
    }
    /// Another app offers text and takes this long to hand it over, if it ever
    /// does.
    fn promise(&mut self, after: Option<Duration>);
    /// Another app offers text and dies.
    fn promise_and_die(&mut self);
    /// Another app writes the next clip of ours back in capitals.
    fn rewrite_next(&mut self, write: &mut dyn FnMut(&dyn Clipboard));
    /// What a paste would give.
    fn contents(&mut self) -> Vec<(Format, u64)>;
    fn set_access(&mut self, access: Access);
}

/// Makes a rig where reading is restricted like this from the start.
pub type NewRig<'a> = &'a dyn Fn(Access) -> Box<dyn Rig>;

struct Ears(Receiver<Event>);

const SOON: Duration = Duration::from_secs(5);
/// Long enough for anything that is on its way.
const QUIET: Duration = ms(400);

impl Ears {
    fn on(c: &dyn Clipboard) -> Self {
        let (tell, events) = channel();
        c.subscribe(Box::new(move |e| _ = tell.send(e)));
        Self(events)
    }
    fn next(&self) -> Event {
        self.0.recv_timeout(SOON).expect("something is reported")
    }
    fn current(&self) -> Snapshot {
        match self.next() {
            Event::Current(s) => s,
            other => panic!("not what is there now: {other:?}"),
        }
    }
    /// The next change with these formats. An app that writes in several steps
    /// may be seen half way.
    fn changed_to(&self, formats: &[Format]) -> Snapshot {
        let start = Instant::now();
        while start.elapsed() < SOON {
            match self.next() {
                Event::Changed(s) if s.formats == formats => return s,
                Event::Changed(_) => {}
                other => panic!("not a change: {other:?}"),
            }
        }
        panic!("no change to {formats:?}")
    }
    /// Our own writes may be reported, with our name on them.
    fn nothing_but_ours(&self, ours: Option<ClipId>) {
        loop {
            match self.0.recv_timeout(QUIET) {
                Err(RecvTimeoutError::Timeout) => return,
                Ok(Event::Changed(s)) if ours.is_some() && s.own_clip == ours => {}
                other => panic!("unexpected: {other:?}"),
            }
        }
    }
}

fn sizes(d: &ClipData) -> Vec<(Format, u64)> {
    let mut d = d.clone();
    normalise(&mut d);
    d.parts.iter().map(|(f, b)| (*f, fingerprint(b))).collect()
}

fn read(c: &dyn Clipboard, at: Generation) -> Result<ClipData, ReadError> {
    let all = [Format::Text, Format::Html, Format::Rtf, Format::Png];
    c.read(at, &all, Limits::default())
}

const ID: ClipId = ClipId([7; 16]);

/// Runs everything, each on a clipboard of its own.
pub fn run(new: NewRig) {
    type Scenario = fn(NewRig);
    let all: &[(&str, Scenario)] = &[
        ("begins with what is there", begins_with_what_is_there),
        ("copies are reported and read", copies_are_reported_and_read),
        ("markers", markers),
        ("files", files),
        ("an app that clears first", an_app_that_clears_first),
        ("only the newest can be read", only_the_newest_can_be_read),
        ("too large", too_large),
        ("addresses", addresses),
        ("writes", writes),
        ("a late write is refused", a_late_write_is_refused),
        ("pauses", pauses),
        ("slow and silent apps", slow_and_silent_apps),
        ("an app that died", an_app_that_died),
        ("rewriting", rewriting),
        ("restricted", restricted),
    ];
    for (name, test) in all {
        let start = Instant::now();
        test(new);
        println!("{name}: ok, {:.1} s", start.elapsed().as_secs_f64());
    }
}

fn allowed(new: NewRig) -> Box<dyn Rig> {
    new(Access::Allowed)
}

fn begins_with_what_is_there(new: NewRig) {
    let rig = allowed(new);
    let ears = Ears::on(rig.clipboard());
    let s = ears.current();
    assert!(s.formats.is_empty() && s.empty);
    ears.nothing_but_ours(None);

    let mut rig = allowed(new);
    let data = ClipData::text("from before");
    rig.copy(&data);
    let ears = Ears::on(rig.clipboard());
    let s = ears.current();
    assert_eq!((&s.formats[..], s.own_clip), (&[Format::Text][..], None));
    assert!(!s.empty);
    assert_eq!(read(rig.clipboard(), s.generation), Ok(data));
    ears.nothing_but_ours(None);
}

fn copies_are_reported_and_read(new: NewRig) {
    let mut rig = allowed(new);
    let ears = Ears::on(rig.clipboard());
    let first = ears.current().generation;
    // The order is the app's own, and says what it thinks matters most.
    let data = ClipData::default()
        .with(Format::Html, "<b>ü</b>")
        .with(Format::Text, "ü\r\n ")
        .with(Format::Png, noise(3 << 20, 1))
        .with(Format::Rtf, "{\\rtf1 x}");
    rig.copy(&data);
    let s = ears.changed_to(&[Format::Html, Format::Text, Format::Png, Format::Rtf]);
    assert_ne!(s.generation, first);
    assert_eq!((s.flags, s.own_clip), (Flags::default(), None));
    assert!(s.age_at_most < ms(1500), "{:?}", s.age_at_most);
    let c = rig.clipboard();
    let all = read(c, s.generation).unwrap();
    for (f, b) in &data.parts {
        assert!(all.get(*f) == Some(b), "{f:?} was changed on the way");
    }
    let one = c
        .read(s.generation, &[Format::Text], Limits::default())
        .unwrap();
    assert_eq!(one, ClipData::text("ü\r\n "));
    ears.nothing_but_ours(None);

    // The same again is a new copy.
    rig.copy(&data);
    let again = ears.changed_to(&s.formats);
    assert_ne!(again.generation, s.generation);
    let missing = ClipData::text("only text");
    rig.copy(&missing);
    let s = ears.changed_to(&[Format::Text]);
    let gone = rig
        .clipboard()
        .read(s.generation, &[Format::Png], Limits::default());
    assert_eq!(gone, Err(ReadError::Gone));
    assert_eq!(read(rig.clipboard(), s.generation), Ok(missing));
}

fn markers(new: NewRig) {
    let mut rig = allowed(new);
    let ears = Ears::on(rig.clipboard());
    ears.current();
    let none = Flags::default();
    for flags in [
        Flags {
            concealed: true,
            ..none
        },
        Flags {
            transient: true,
            ..none
        },
        Flags {
            auto_generated: true,
            ..none
        },
        Flags {
            apple_remote: true,
            ..none
        },
        Flags {
            concealed: true,
            transient: true,
            ..none
        },
        none,
    ] {
        rig.copy_after(Duration::ZERO, &ClipData::text("x"), flags);
        assert_eq!(ears.changed_to(&[Format::Text]).flags, flags);
    }
}

fn files(new: NewRig) {
    let mut rig = allowed(new);
    let ears = Ears::on(rig.clipboard());
    ears.current();
    rig.copy(&ClipData::default().with(Format::Files, "/tmp/a file"));
    let s = ears.changed_to(&[Format::Files]);
    // The path means nothing elsewhere.
    assert_eq!(read(rig.clipboard(), s.generation), Err(ReadError::Gone));
}

fn an_app_that_clears_first(new: NewRig) {
    let mut rig = allowed(new);
    let ears = Ears::on(rig.clipboard());
    ears.current();
    for (i, gap) in [30, 30, 30, 5, 120, 300].into_iter().enumerate() {
        let data = ClipData::text(format!("after {gap} ms, {i}"));
        rig.copy_after(ms(gap), &data, Flags::default());
        let s = ears.changed_to(&[Format::Text]);
        assert_eq!(read(rig.clipboard(), s.generation), Ok(data));
    }
}

fn only_the_newest_can_be_read(new: NewRig) {
    let mut rig = allowed(new);
    let ears = Ears::on(rig.clipboard());
    ears.current();
    rig.copy(&ClipData::text("a"));
    let a = ears.changed_to(&[Format::Text]).generation;
    rig.copy(&ClipData::text("b"));
    assert_eq!(read(rig.clipboard(), a), Err(ReadError::Changed));
    let b = ears.changed_to(&[Format::Text]).generation;
    assert_eq!(read(rig.clipboard(), b), Ok(ClipData::text("b")));
    // However fast they come, the last is never lost.
    for i in 0..50 {
        rig.copy(&ClipData::text(format!("{i}")));
    }
    let mut last = b;
    while let Ok(e) = ears.0.recv_timeout(QUIET) {
        if let Event::Changed(s) = e {
            last = s.generation;
        }
    }
    assert_eq!(read(rig.clipboard(), last), Ok(ClipData::text("49")));
}

fn too_large(new: NewRig) {
    let mut rig = allowed(new);
    let ears = Ears::on(rig.clipboard());
    ears.current();
    let data = ClipData::png(noise(5 << 20, 2));
    rig.copy(&data);
    let s = ears.changed_to(&[Format::Png]);
    let limits = |max_bytes| Limits {
        max_bytes,
        ..Limits::default()
    };
    let c = rig.clipboard();
    let read = |max| c.read(s.generation, &[Format::Png], limits(max));
    assert_eq!(read((5 << 20) - 1), Err(ReadError::TooLarge));
    assert!(read(5 << 20) == Ok(data));

    // What matters most is worth having without the rest.
    let data = ClipData::default()
        .with(Format::Rtf, "r".repeat(3000))
        .with(Format::Text, "t".repeat(100))
        .with(Format::Html, "h".repeat(1000));
    rig.copy(&data);
    let s = ears.changed_to(&[Format::Rtf, Format::Text, Format::Html]);
    let c = rig.clipboard();
    let read = |want: &[Format], max| {
        let data = c.read(s.generation, want, limits(max))?;
        Ok(data.parts.iter().map(|(f, _)| *f).collect::<Vec<_>>())
    };
    use Format::*;
    assert_eq!(read(&[Text, Html, Rtf], 4100), Ok(vec![Text, Html, Rtf]));
    assert_eq!(read(&[Text, Html, Rtf], 4099), Ok(vec![Text, Html]));
    assert_eq!(read(&[Text, Rtf, Html], 1100), Ok(vec![Text, Html]));
    assert_eq!(read(&[Text, Html, Rtf], 100), Ok(vec![Text]));
    assert_eq!(read(&[Text, Html, Rtf], 99), Err(ReadError::TooLarge));
}

fn addresses(new: NewRig) {
    let mut rig = allowed(new);
    let ears = Ears::on(rig.clipboard());
    ears.current();
    let data = ClipData::default()
        .with(Format::Url, "https://a.b/")
        .with(Format::Text, "A page");
    rig.copy(&data);
    let s = ears.changed_to(&[Format::Url, Format::Text]);
    let read = |want| rig.clipboard().read(s.generation, want, Limits::default());
    assert_eq!(read(&[Format::Text]), Ok(ClipData::text("A page")));
    assert_eq!(read(&[Format::Url, Format::Text]), Ok(data));
}

fn writes(new: NewRig) {
    let mut rig = allowed(new);
    let ears = Ears::on(rig.clipboard());
    let mut g = ears.current().generation;
    let long = ClipData::png(noise(20 << 20, 3)).with(Format::Text, "x".repeat(200_000));
    let mixed = ClipData::text("https://example.com/a?b=c")
        .with(Format::Html, "<a>ü</a>")
        .with(Format::Rtf, "{\\rtf1 x}");
    for (i, data) in [ClipData::text("short"), long, mixed]
        .into_iter()
        .enumerate()
    {
        let id = ClipId([i as u8 + 1; 16]);
        let outcome = rig.clipboard().write(&data, id, g).unwrap();
        let WriteOutcome::Written(now) = outcome else {
            panic!("{outcome:?}")
        };
        assert_ne!(now, g);
        g = now;
        assert_eq!(rig.contents(), sizes(&data));
        let mut back = read(rig.clipboard(), g).unwrap();
        normalise(&mut back);
        assert_eq!(sizes(&back), sizes(&data));
        ears.nothing_but_ours(Some(id));
    }
}

fn a_late_write_is_refused(new: NewRig) {
    let mut rig = allowed(new);
    let ears = Ears::on(rig.clipboard());
    let mut g = ears.current().generation;
    for i in 0..10 {
        let theirs = ClipData::text(format!("theirs {i}"));
        rig.copy(&theirs);
        let late = rig.clipboard().write(&ClipData::text("ours"), ID, g);
        assert_eq!(late, Ok(WriteOutcome::Superseded));
        // By now we have been told what came before it.
        g = match ears.0.try_recv() {
            Ok(Event::Changed(s)) => s.generation,
            other => panic!("not told first: {other:?}"),
        };
        assert_eq!(rig.contents(), sizes(&theirs));
        assert_eq!(read(rig.clipboard(), g), Ok(theirs));
    }
    let in_time = rig.clipboard().write(&ClipData::text("ours"), ID, g);
    assert!(matches!(in_time, Ok(WriteOutcome::Written(_))));
}

fn pauses(new: NewRig) {
    let mut rig = allowed(new);
    let ears = Ears::on(rig.clipboard());
    ears.current();
    for (again, text) in [(Activity::Active, "a"), (Activity::Background, "b")] {
        rig.clipboard().set_activity(Activity::Paused);
        ears.nothing_but_ours(None);
        rig.copy(&ClipData::text(text));
        ears.nothing_but_ours(None);
        rig.clipboard().set_activity(again);
        let s = ears.current();
        assert_eq!(
            read(rig.clipboard(), s.generation),
            Ok(ClipData::text(text))
        );
        ears.nothing_but_ours(None);
        // Changed or not.
        rig.clipboard().set_activity(Activity::Paused);
        rig.clipboard().set_activity(Activity::Active);
        assert_eq!(ears.current().generation, s.generation);
        ears.nothing_but_ours(None);
    }
    rig.copy(&ClipData::text("c"));
    ears.changed_to(&[Format::Text]);
}

fn slow_and_silent_apps(new: NewRig) {
    let limits = Limits {
        timeout: ms(2000),
        ..Limits::default()
    };
    for (after, answers) in [
        (Some(ms(3000)), false),
        (None, false),
        (Some(ms(300)), true),
    ] {
        let mut rig = allowed(new);
        let ears = Ears::on(rig.clipboard());
        ears.current();
        rig.promise(after);
        let s = ears.changed_to(&[Format::Text]);
        let c = rig.clipboard();
        let start = Instant::now();
        let got = c.read(s.generation, &[Format::Text], limits);
        let took = start.elapsed();
        if answers {
            assert!(got.is_ok_and(|d| d.as_text().is_some()));
            continue;
        }
        assert_eq!(got, Err(ReadError::TimedOut));
        assert!(took < limits.timeout + ms(300), "waited {took:?}");
        // The app may never answer, and what comes in still gets there.
        let start = Instant::now();
        let written = c.write(&ClipData::text("ours"), ID, s.generation);
        assert!(
            matches!(written, Ok(WriteOutcome::Written(_))),
            "{written:?}"
        );
        assert!(
            start.elapsed() < limits.timeout,
            "waited {:?}",
            start.elapsed()
        );
        ears.nothing_but_ours(Some(ID));
    }
}

fn an_app_that_died(new: NewRig) {
    let mut rig = allowed(new);
    let ears = Ears::on(rig.clipboard());
    ears.current();
    rig.promise_and_die();
    let s = ears.changed_to(&[Format::Text]);
    let start = Instant::now();
    assert_eq!(read(rig.clipboard(), s.generation), Err(ReadError::Gone));
    assert!(start.elapsed() < ms(1000));
}

fn rewriting(new: NewRig) {
    let mut rig = allowed(new);
    let ears = Ears::on(rig.clipboard());
    let g = ears.current().generation;
    let mut wrote = None;
    rig.rewrite_next(&mut |c| wrote = Some(c.write(&ClipData::text("ours"), ID, g)));
    assert!(matches!(wrote, Some(Ok(WriteOutcome::Written(_)))));
    let theirs = loop {
        match ears.next() {
            Event::Changed(s) if s.own_clip == Some(ID) => {}
            Event::Changed(s) => break s,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(theirs.own_clip, None);
    assert_eq!(
        read(rig.clipboard(), theirs.generation),
        Ok(ClipData::text("OURS"))
    );
}

fn restricted(new: NewRig) {
    for access in [Access::NeedsUser, Access::Denied] {
        let mut rig = new(access.clone());
        let ears = Ears::on(rig.clipboard());
        // It may take a moment to find out.
        let start = Instant::now();
        while rig.clipboard().access() != access {
            assert!(start.elapsed() < SOON);
            std::thread::sleep(ms(1));
        }
        let g = loop {
            match ears.next() {
                Event::Current(s) => break s.generation,
                Event::AccessChanged(a) => assert_eq!(a, access),
                other => panic!("{other:?}"),
            }
        };
        // Copies are noticed and not read.
        rig.copy(&ClipData::text("x"));
        let s = ears.changed_to(&[Format::Text]);
        assert_ne!(s.generation, g);
        assert_eq!(read(rig.clipboard(), s.generation), Err(ReadError::Denied));
        // What comes in is still written.
        let written = rig
            .clipboard()
            .write(&ClipData::text("ours"), ID, s.generation);
        assert!(matches!(written, Ok(WriteOutcome::Written(_))));

        rig.set_access(Access::Allowed);
        rig.copy(&ClipData::text("y"));
        let mut told = false;
        let s = loop {
            match ears.next() {
                Event::AccessChanged(a) => told = a == Access::Allowed,
                Event::Changed(s) if s.own_clip.is_none() => break s,
                Event::Changed(_) => {}
                other => panic!("{other:?}"),
            }
        };
        assert!(told, "access changed and nobody said so");
        assert_eq!(read(rig.clipboard(), s.generation), Ok(ClipData::text("y")));
    }
}

/// The pretend clipboard has to behave like the real ones, or tests against it
/// prove nothing.
pub struct FakeRig(pub fake::FakeClipboard);

impl FakeRig {
    pub fn new(access: Access) -> Self {
        let c = fake::FakeClipboard::new();
        c.set_access(access);
        Self(c)
    }
}

impl Rig for FakeRig {
    fn clipboard(&self) -> &dyn Clipboard {
        &self.0
    }
    fn copy_after(&mut self, gap: Duration, data: &ClipData, flags: Flags) {
        if !gap.is_zero() {
            self.0.user_copy(ClipData::default());
            std::thread::sleep(gap);
        }
        self.0.user_copy_with(data.clone(), flags);
    }
    fn promise(&mut self, after: Option<Duration>) {
        self.0.set_behaviour(fake::Behaviour {
            read_delay: after.unwrap_or_default(),
            never_answers: after.is_none(),
            ..Default::default()
        });
        self.0.user_copy(ClipData::text("promised"));
    }
    fn promise_and_die(&mut self) {
        self.0.user_copy(ClipData::text(""));
    }
    fn rewrite_next(&mut self, write: &mut dyn FnMut(&dyn Clipboard)) {
        let capitals = |d: &ClipData| ClipData::text(d.as_text().unwrap().to_uppercase());
        self.0.set_behaviour(fake::Behaviour {
            rewrite: Some(capitals),
            ..Default::default()
        });
        write(&self.0);
    }
    fn contents(&mut self) -> Vec<(Format, u64)> {
        sizes(&self.0.contents())
    }
    fn set_access(&mut self, access: Access) {
        self.0.set_access(access);
    }
}
