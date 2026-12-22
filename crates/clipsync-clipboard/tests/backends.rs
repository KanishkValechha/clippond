//! The shared suite against every backend, and what only the macOS one has to
//! get right. It never touches the real clipboard: each test has a private one,
//! which it removes again.

use clipsync_clipboard::conformance::{self, FakeRig};

#[test]
fn fake() {
    conformance::run(&|access| Box::new(FakeRig::new(access)));
}

#[cfg(target_os = "macos")]
mod macos {
    use clipsync_clipboard::{
        conformance::{Act, Content, OtherApp, Rig, Steal, World, fingerprint, noise, unique_name},
        macos::{MacClipboard, Options, Pasteboard, now},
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

    const HELPER: &str = env!("CARGO_BIN_EXE_clipsync-clipboard-helper");
    const OTHER_APP: &str = env!("CARGO_BIN_EXE_clipsync-other-app");
    const TEXT: &str = "public.utf8-plain-text";
    const SOURCE: &str = "org.nspasteboard.source";
    const CLIP_ID: &str = "app.clipsync.clip-id";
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
            let mark =
                |on: bool, name: &'static str| on.then_some((name, Content::Text("".into())));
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

    use clipsync_clipboard::conformance;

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

    #[test]
    fn what_we_write_looks_right_to_others() {
        let (mut rig, _events) = MacRig::heard(20);
        let mut write = |data: ClipData| {
            rig.write(&data, ClipId([0xab; 16])).unwrap();
            rig.app.act(conformance::Act::Contents).contents
        };
        let has = |all: &[(String, usize, u64)], name: &str, what: &str| {
            all.iter()
                .any(|(n, _, f)| n == name && *f == fingerprint(what.as_bytes()))
        };
        let c = write(ClipData::text("https://a.b/c").with(Format::Html, "<i>x</i>"));
        assert!(has(&c, "public.url", "https://a.b/c"));
        assert!(has(&c, "public.html", "<meta charset=\"utf-8\"><i>x</i>"));
        assert!(has(&c, "app.clipsync.clip-id", &"ab".repeat(16)));
        assert!(has(&c, "org.nspasteboard.source", "app.clipsync"));
        let c = write(ClipData::text("see https://a.b/c"));
        assert!(!c.iter().any(|(n, ..)| n == "public.url"), "{c:?}");
    }

    #[test]
    fn copying_and_pasting_in_our_own_windows() {
        let (mut rig, events) = MacRig::heard(20);
        for secret in [false, true] {
            rig.clipboard.copy("a link", secret).unwrap();
            // The engine hears of it as of any copy, and keeps a secret one here.
            let s = changed(&events);
            assert_eq!((s.flags.concealed, s.own_clip), (secret, None));
            let there = rig.app.act(conformance::Act::Contents).contents;
            let marked = there
                .iter()
                .any(|(n, ..)| n == "org.nspasteboard.ConcealedType");
            assert_eq!(marked, secret);
            let taken = rig.read(&s);
            assert_eq!(taken.is_ok(), !secret, "{taken:?}");
            assert_eq!(
                rig.clipboard.paste(Limits::default()).as_deref(),
                Ok("a link")
            );
        }
        rig.app.copy(&[("public.png", Content::Text("x".into()))]);
        changed(&events);
        assert_eq!(rig.clipboard.paste(Limits::default()), Err(ReadError::Gone));

        let denied = MacRig::new(Access::Denied);
        assert_eq!(
            denied.clipboard.paste(Limits::default()),
            Err(ReadError::Denied)
        );

        // An app that never hands it over costs two seconds and nothing else.
        rig.promises(&[TEXT]);
        let start = Instant::now();
        assert_eq!(
            rig.clipboard.paste(Limits::default()),
            Err(ReadError::TimedOut)
        );
        assert!(
            (ms(1900)..ms(2600)).contains(&start.elapsed()),
            "{:?}",
            start.elapsed()
        );
        rig.clipboard.copy("again", false).unwrap();
        assert_eq!(
            rig.clipboard.paste(Limits::default()).as_deref(),
            Ok("again")
        );
    }

    #[test]
    fn markers_with_older_names_and_the_source() {
        let (mut rig, events) = MacRig::heard(20);
        let text = |s: &str| Content::Text(s.into());
        for (name, wanted) in [
            (
                "com.agilebits.onepassword",
                Flags {
                    concealed: true,
                    ..Flags::default()
                },
            ),
            (
                "Pasteboard generator type",
                Flags {
                    transient: true,
                    ..Flags::default()
                },
            ),
            (
                "com.typeit4me.clipping",
                Flags {
                    transient: true,
                    ..Flags::default()
                },
            ),
            (
                "de.petermaurer.TransientPasteboardType",
                Flags {
                    transient: true,
                    ..Flags::default()
                },
            ),
        ] {
            rig.app.copy(&[(TEXT, text("x")), (name, text("1"))]);
            assert_eq!(changed(&events).flags, wanted, "{name}");
        }
        rig.app.copy(&[
            (TEXT, text("x")),
            ("org.nspasteboard.source", text("com.example.app")),
        ]);
        assert_eq!(
            changed(&events).source_app.as_deref(),
            Some("com.example.app")
        );
        rig.app.copy(&[("public.url", text("https://a.b/"))]);
        let s = changed(&events);
        assert_eq!(s.formats, [Format::Url]);
        let got = rig
            .clipboard
            .read(s.generation, &[Format::Url], Limits::default());
        assert_eq!(
            got,
            Ok(ClipData::default().with(Format::Url, "https://a.b/"))
        );
    }

    #[test]
    fn an_old_clip_of_ours_is_recognised() {
        let (mut rig, events) = MacRig::heard(20);
        let marker = Content::Text("07".repeat(16));
        rig.app.copy(&[
            (TEXT, Content::Text("x".into())),
            ("app.clipsync.clip-id", marker),
        ]);
        assert_eq!(changed(&events).own_clip, Some(ClipId([7; 16])));
    }

    /// Even the names of the source and the clip have to be asked for, and an
    /// app may not answer that either.
    #[test]
    fn a_marker_that_never_comes() {
        let (mut rig, events) = MacRig::heard(20);
        let first = rig.helper();
        rig.promises(&[SOURCE]);
        // Nothing worth syncing, but it must not hold up what comes next.
        let start = Instant::now();
        let s = changed(&events);
        assert!(s.formats.is_empty());
        // 2 s for giving up, and the rest for another helper.
        let took = start.elapsed();
        assert!(
            took < ms(4000),
            "{took:?}, which an overloaded computer can cause as well"
        );
        assert_ne!(rig.helper(), first);
        rig.clipboard
            .write(&ClipData::text("x"), ClipId([1; 16]), s.generation)
            .unwrap();
        rig.app.die();
        rig.app.copy_text("next");
        assert_eq!(changed(&events).formats, [Format::Text]);
    }

    /// What it offered goes with it, names and all.
    #[test]
    fn an_app_that_dies_at_once() {
        let (mut rig, events) = MacRig::heard(20);
        rig.promise(None);
        rig.app.die();
        let s = changed(&events);
        let got = rig
            .clipboard
            .read(s.generation, &[Format::Text], Limits::default());
        assert_eq!(got, Err(ReadError::Gone), "{:?}", s.formats);
    }

    #[test]
    fn a_stuck_app_is_asked_once() {
        let (mut rig, events) = MacRig::heard(20);
        let first = rig.helper();
        rig.promise(None);
        let s = changed(&events);
        let read = || {
            rig.clipboard
                .read(s.generation, &[Format::Text], Limits::default())
        };
        assert_eq!(read(), Err(ReadError::TimedOut));
        let start = Instant::now();
        assert_eq!(read(), Err(ReadError::TimedOut));
        assert!(start.elapsed() < ms(10));
        gone_within(first, ms(1000));
        assert_ne!(rig.helper(), first);
        assert_eq!(
            events.recv_timeout(ms(500)),
            Err(mpsc::RecvTimeoutError::Timeout)
        );
    }

    /// Somebody copies while a read hangs, and somebody else has a clip to write.
    #[test]
    fn life_goes_on_during_a_stuck_read() {
        let (mut rig, events) = MacRig::heard(20);
        rig.promise(None);
        let s = changed(&events);
        let id = ClipId([1; 16]);
        std::thread::scope(|scope| {
            let read = scope.spawn(|| (rig.read(&s), Instant::now()));
            std::thread::sleep(ms(100));
            let clip = ClipData::text("ours");
            let done = rig.clipboard.write(&clip, id, s.generation).unwrap();
            assert!(matches!(done, WriteOutcome::Written(_)), "{done:?}");
            // All that it takes on top is another helper. How long that is for
            // people is judged in the end-to-end tests, on a quiet computer.
            let (got, gave_up) = read.join().unwrap();
            assert_eq!(got, Err(ReadError::TimedOut));
            assert!(gave_up.elapsed() < ms(1000), "{:?}", gave_up.elapsed());
        });
        rig.app.die();

        rig.promise(None);
        let s = changed(&events);
        // The app that is stuck can't copy, but another one can.
        let mut second = rig.app.beside();
        std::thread::scope(|scope| {
            let read = || {
                rig.clipboard
                    .read(s.generation, &[Format::Text], Limits::default())
            };
            let read = scope.spawn(read);
            std::thread::sleep(ms(200));
            second.copy_text("meanwhile");
            let got = read.join().unwrap();
            assert!(
                matches!(got, Err(ReadError::TimedOut | ReadError::Changed)),
                "{got:?}"
            );
        });
        let next = changed(&events);
        // It may have been copied as long ago as the hang began.
        assert!(next.age_at_most < ms(5000), "{:?}", next.age_at_most);
        let got = rig
            .clipboard
            .read(next.generation, &[Format::Text], Limits::default());
        assert_eq!(got, Ok(ClipData::text("meanwhile")));
    }

    #[test]
    fn a_helper_killed_from_outside_is_replaced() {
        let (mut rig, events) = MacRig::heard(20);
        for i in 0..5 {
            let old = rig.helper();
            signal(old, libc::SIGKILL);
            let killed = Instant::now();
            // Copied while nobody looks.
            rig.app.copy_text(format!("{i}"));
            let s = changed(&events);
            println!("noticed {:?} after the kill", killed.elapsed());
            assert!(killed.elapsed() < ms(1500));
            assert!(s.age_at_most < ms(4000));
            let got = rig
                .clipboard
                .read(s.generation, &[Format::Text], Limits::default());
            assert_eq!(got, Ok(ClipData::text(format!("{i}"))));
            assert_ne!(rig.helper(), old);
            assert!(!is_running(old), "nobody buried it");
            // One that is about to be asked for something.
            signal(rig.helper(), libc::SIGKILL);
            let done = rig
                .clipboard
                .write(&ClipData::text("x"), ClipId([1; 16]), s.generation);
            assert!(matches!(done, Ok(WriteOutcome::Written(_))), "{done:?}");
        }
        // Frozen, with more to write than a pipe holds.
        signal(rig.helper(), libc::SIGSTOP);
        let start = Instant::now();
        let big = ClipData::png(noise(5 << 20, 1));
        assert!(rig.write(&big, ClipId([2; 16])).is_err());
        assert!(start.elapsed() < ms(3500));
        assert!(rig.write(&big, ClipId([2; 16])).is_ok());
    }

    /// Nothing changed while it was away, so there is nothing to say.
    #[test]
    fn a_new_helper_repeats_nothing() {
        let (mut rig, events) = MacRig::heard(20);
        rig.app.copy_text("x");
        changed(&events);
        for paused in [false, true] {
            if paused {
                rig.clipboard.set_activity(Activity::Paused);
            }
            let old = rig.helper();
            signal(old, libc::SIGKILL);
            gone_within(old, ms(1000));
            assert_eq!(
                events.recv_timeout(ms(600)),
                Err(mpsc::RecvTimeoutError::Timeout)
            );
        }
        rig.app.copy_text("during the pause");
        rig.clipboard.set_activity(Activity::Active);
        assert!(matches!(
            events.recv_timeout(ms(2000)),
            Ok(Event::Current(_))
        ));
    }

    #[test]
    fn a_helper_that_never_works_is_admitted() {
        let name = unique_name();
        let mut o = options(&name, 20);
        o.helper = "/usr/bin/true".into();
        let c = MacClipboard::start(o).unwrap();
        let start = Instant::now();
        while c.access() == Access::Allowed {
            assert!(start.elapsed() < ms(5000));
            std::thread::sleep(ms(10));
        }
        assert!(matches!(c.access(), Access::Unsupported(_)));
        assert!(
            c.write(&ClipData::text("x"), ClipId([1; 16]), Generation(0))
                .is_err()
        );
        let mut o = options(&name, 20);
        o.helper = "/nonexistent".into();
        assert!(MacClipboard::start(o).is_err());
    }

    /// Runs as a program of its own, to be killed.
    #[test]
    #[ignore = "a part of no_orphans"]
    fn parent() {
        let name = std::env::var("CLIPSYNC_TEST_BOARD").unwrap();
        let c = MacClipboard::start(options(&name, 20)).unwrap();
        c.subscribe(Box::new(|_| {}));
        println!("helper {}", c.helper_pid().unwrap());
        if std::env::var_os("CLIPSYNC_TEST_HOLDER").is_some() {
            // By accident, another program gets everything that is open here.
            for fd in 3..100 {
                // SAFETY: no preconditions. Most of them are not even open.
                unsafe { libc::fcntl(fd, libc::F_SETFD, 0) };
            }
            let quiet = std::process::Stdio::null;
            let mut sleep = Command::new("/bin/sleep");
            let mut holder = sleep
                .arg("20")
                .stdout(quiet())
                .stderr(quiet())
                .spawn()
                .unwrap();
            println!("holder {}", holder.id());
            std::thread::spawn(move || holder.wait());
        }
        // Hangs in here in one of the two cases.
        let _ = c.read(Generation(u64::MAX), &[Format::Text], Limits::default());
        for g in 1..20 {
            let limits = Limits {
                timeout: Duration::from_secs(100),
                ..Limits::default()
            };
            let _ = c.read(Generation(g), &[Format::Text], limits);
        }
        println!("ready");
        std::thread::sleep(Duration::from_secs(60));
    }

    #[test]
    fn no_orphans() {
        // The last one is about a pipe that stays open when the parent is dead.
        for (stuck, held) in [(false, false), (true, false), (false, true)] {
            let mut app = OtherApp::start(Path::new(OTHER_APP), &unique_name());
            if stuck {
                app.act(Act::Promise {
                    names: vec![TEXT.into()],
                    after_ms: None,
                    mark: None,
                });
            }
            let mut parent = Command::new(std::env::current_exe().unwrap());
            parent
                .args(["--ignored", "--exact", "macos::parent", "--nocapture"])
                .env("CLIPSYNC_TEST_BOARD", &app.pasteboard)
                .stdout(std::process::Stdio::piped());
            if held {
                parent.env("CLIPSYNC_TEST_HOLDER", "1");
            }
            let mut parent = parent.spawn().unwrap();
            let out = std::io::BufReader::new(parent.stdout.take().unwrap());
            let mut lines = std::io::BufRead::lines(out).map_while(Result::ok);
            let mut pid_of = |who: &str| -> i32 {
                let line = lines.find(|l| l.contains(who)).unwrap();
                line.rsplit(' ').next().unwrap().parse().unwrap()
            };
            let helper = pid_of("helper ");
            let holder = held.then(|| pid_of("holder "));
            if stuck {
                std::thread::sleep(ms(500));
            } else {
                assert!(lines.any(|l| l.contains("ready")));
            }
            assert!(is_running(helper));
            parent.kill().unwrap();
            let took = gone_within(helper, ms(1000));
            println!("stuck: {stuck}, the helper left {took:?} after its parent was killed");
            parent.wait().unwrap();
            if let Some(h) = holder {
                assert!(is_running(h), "it held nothing");
                signal(h, libc::SIGKILL);
            }
            if stuck {
                app.die();
            }
        }
    }

    fn children() -> usize {
        let me = std::process::id().to_string();
        let out = Command::new("pgrep")
            .args(["-P", &me])
            .output()
            .unwrap()
            .stdout;
        // Leaving out `pgrep` itself, which leaves itself out.
        String::from_utf8_lossy(&out).lines().count()
    }

    /// Run by itself, because it counts this program's processes.
    #[test]
    #[ignore = "counts processes, so it has to run alone"]
    fn two_hundred_starts_and_stops() {
        let before = children();
        let fds = || std::fs::read_dir("/dev/fd").unwrap().count();
        let open = fds();
        let start = Instant::now();
        for i in 0..200 {
            let name = unique_name();
            let c = MacClipboard::start(options(&name, 20)).unwrap();
            // At every stage of coming up.
            if i % 4 > 0 {
                c.subscribe(Box::new(|_| {}));
            }
            if i % 4 > 1 {
                c.write(&ClipData::text("x"), ClipId([1; 16]), Generation(0))
                    .unwrap();
            }
            if i % 4 > 2 {
                std::thread::sleep(ms(10));
            }
            drop(c);
            let released = Command::new(OTHER_APP)
                .args(["--release", &name])
                .status()
                .unwrap();
            assert!(released.success());
        }
        println!("200 starts and stops in {:?}", start.elapsed());
        assert_eq!(children(), before, "processes were left over");
        assert_eq!(fds(), open, "pipes were left open");
    }

    #[test]
    fn stopping_is_quick_and_may_happen_in_the_sink() {
        let (rig, _events) = MacRig::heard(20);
        let helper = rig.helper();
        let start = Instant::now();
        drop(rig);
        assert!(start.elapsed() < ms(1000), "{:?}", start.elapsed());
        assert!(!is_running(helper));

        let name = unique_name();
        let mut app = OtherApp::start(Path::new(OTHER_APP), &name);
        let c = Arc::new(Mutex::new(None));
        let held = c.clone();
        let clipboard = MacClipboard::start(options(&name, 20)).unwrap();
        let helper = clipboard.helper_pid().unwrap() as i32;
        let (tell, done) = mpsc::channel();
        clipboard.subscribe(Box::new(move |e| {
            if let Event::Changed(_) = e {
                drop(held.lock().unwrap().take());
            }
            tell.send(()).unwrap();
        }));
        *c.lock().unwrap() = Some(clipboard);
        done.recv_timeout(ms(5000)).unwrap();
        app.copy_text("x");
        done.recv_timeout(ms(5000)).unwrap();
        gone_within(helper, ms(1000));
    }

    #[test]
    fn an_image_that_is_only_tiff() {
        let (mut rig, events) = MacRig::heard(20);
        let tiff = Content::Tiff {
            width: 640,
            height: 400,
        };
        rig.app.copy(&[("public.tiff", tiff)]);
        let s = changed(&events);
        assert_eq!(s.formats, [Format::Png]);
        let got = rig
            .clipboard
            .read(s.generation, &[Format::Png], Limits::default())
            .unwrap();
        assert_eq!(png_size(got.get(Format::Png).unwrap()), Some((640, 400)));
        // Not an image at all.
        rig.app.copy(&[(
            "public.tiff",
            Content::Noise {
                bytes: 1000,
                seed: 1,
            },
        )]);
        let s = changed(&events);
        let got = rig
            .clipboard
            .read(s.generation, &[Format::Png], Limits::default());
        assert_eq!(got, Err(ReadError::Gone));
        // A real PNG wins.
        let png = Content::Noise {
            bytes: 1000,
            seed: 2,
        };
        let tiff = Content::Tiff {
            width: 64,
            height: 40,
        };
        rig.app.copy(&[("public.tiff", tiff), ("public.png", png)]);
        let s = changed(&events);
        let got = rig
            .clipboard
            .read(s.generation, &[Format::Png], Limits::default())
            .unwrap();
        assert!(got.get(Format::Png).unwrap()[..] == noise(1000, 2));
    }

    #[test]
    fn a_copy_nobody_looked_at_for_long_has_its_age() {
        let (mut rig, events) = MacRig::heard(2500);
        std::thread::sleep(ms(200));
        rig.app.copy_text("x");
        let copied = now();
        let s = changed(&events);
        let age = (now() - copied).saturating_sub(ms(50));
        assert!(
            s.age_at_most >= age,
            "{:?} is less than {age:?}",
            s.age_at_most
        );
        assert!(s.age_at_most < ms(3000), "{:?}", s.age_at_most);
    }

    /// Without a fixed interval it goes by the real keyboard and mouse, and by
    /// whether the screen is locked. Either way the first look comes at once.
    #[test]
    fn by_itself_it_says_what_is_there() {
        let name = unique_name();
        let mut app = OtherApp::start(Path::new(OTHER_APP), &name);
        app.copy_text("x");
        let c = MacClipboard::start(Options {
            every: None,
            ..options(&name, 0)
        })
        .unwrap();
        let (tell, events) = mpsc::channel();
        c.subscribe(Box::new(move |e| _ = tell.send(e)));
        match events.recv_timeout(ms(2000)) {
            Ok(Event::Current(s)) => assert_eq!(s.formats, [Format::Text]),
            other => panic!("{other:?}"),
        }
    }

    /// The way back once the user has been to System Settings.
    #[test]
    fn a_change_of_access_is_noticed_without_a_copy() {
        let mut rig = MacRig::every(5000, Access::NeedsUser);
        let (tell, events) = mpsc::channel();
        rig.clipboard.subscribe(Box::new(move |e| _ = tell.send(e)));
        rig.clipboard.watch_access(true);
        while !matches!(events.recv_timeout(ms(3000)), Ok(Event::Current(_))) {}
        for paused in [false, true] {
            if paused {
                rig.clipboard.set_activity(Activity::Paused);
            }
            for access in [Access::Allowed, Access::Denied] {
                rig.set_access(access.clone());
                let told = events.recv_timeout(ms(2000));
                assert_eq!(told, Ok(Event::AccessChanged(access)));
            }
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

    /// Asking for anything would hang here, and with Universal Clipboard it would
    /// fetch from the other device.
    #[test]
    fn nothing_is_read_that_must_stay_here() {
        let (mut rig, events) = MacRig::heard(20);
        let first = rig.helper();
        for marker in [
            "com.apple.is-remote-clipboard",
            "org.nspasteboard.ConcealedType",
            "org.nspasteboard.TransientType",
            "org.nspasteboard.AutoGeneratedType",
        ] {
            rig.promises(&[marker, SOURCE, CLIP_ID, TEXT]);
            let start = Instant::now();
            let s = changed(&events);
            assert_ne!(s.flags, Flags::default(), "{marker}");
            assert_eq!(s.own_clip, None);
            assert_eq!(rig.read(&s), Err(ReadError::Gone), "{marker}");
            // Would like to know whether that is this very clip.
            let old = Generation(u64::MAX);
            let late = rig.clipboard.write(&ClipData::text("x"), ID, old);
            assert_eq!(late, Ok(WriteOutcome::Superseded));
            assert!(
                start.elapsed() < ms(1500),
                "{marker}: {:?}",
                start.elapsed()
            );
            assert_eq!(rig.helper(), first, "{marker}");
            rig.app.die();
        }
    }

    #[test]
    fn nothing_is_read_without_access() {
        for access in [Access::NeedsUser, Access::Denied] {
            let mut rig = MacRig::new(access);
            let events = rig.hear();
            let first = rig.helper();
            rig.promises(&[SOURCE, CLIP_ID, TEXT]);
            let start = Instant::now();
            let s = changed(&events);
            assert_eq!(s.own_clip, None);
            assert_eq!(rig.read(&s), Err(ReadError::Denied));
            let old = Generation(u64::MAX);
            let late = rig.clipboard.write(&ClipData::text("x"), ID, old);
            assert_eq!(late, Ok(WriteOutcome::Superseded));
            assert!(start.elapsed() < ms(1500), "{:?}", start.elapsed());
            assert_eq!(rig.helper(), first);
        }
    }

    /// The marker is also read to find out whether a write is already done.
    #[test]
    fn a_late_write_survives_a_marker_that_never_comes() {
        let (mut rig, events) = MacRig::heard(60_000);
        rig.promises(&[CLIP_ID, TEXT]);
        let old = Generation(u64::MAX);
        let late = rig.clipboard.write(&ClipData::text("x"), ID, old);
        assert_eq!(late, Ok(WriteOutcome::Superseded));
        let s = changed(&events);
        assert_eq!((s.formats, s.own_clip), (vec![Format::Text], None));
    }

    /// Password managers don't always add it at once. After the read it is too
    /// late, but not before.
    #[test]
    fn a_marker_that_comes_after_the_text() {
        let (mut rig, events) = MacRig::heard(20);
        for marker in [
            "org.nspasteboard.ConcealedType",
            "org.nspasteboard.TransientType",
        ] {
            let what = vec![(TEXT.into(), text("hunter2")), (marker.into(), text(""))];
            rig.app.begin(&Act::CopyInSteps { step_ms: 150, what });
            let s = changed(&events);
            assert_eq!(s.flags, Flags::default());
            rig.app.finish();
            assert_eq!(rig.read(&s), Err(ReadError::Gone));
        }
        // While it is being read.
        let mark = Some("org.nspasteboard.ConcealedType".into());
        rig.app.act(Act::Promise {
            names: vec![TEXT.into()],
            after_ms: Some(400),
            mark,
        });
        let s = changed(&events);
        assert_eq!(s.flags, Flags::default());
        assert_eq!(rig.read(&s), Err(ReadError::Gone));
    }

    /// As far as other processes can tell, this makes no difference on a private
    /// pasteboard. So the call itself is recorded.
    #[test]
    fn clips_do_not_travel_on_through_universal_clipboard() {
        let mut rig = MacRig::inside(World::default(), Some(20));
        for _ in 0..3 {
            rig.write(&ClipData::text("x"), ID).unwrap();
        }
        let how = std::fs::read_to_string(World::writes(&rig.app.pasteboard)).unwrap();
        assert_eq!(how, "1\n".repeat(3), "not for this computer only");
    }

    fn long_ago() -> World {
        World {
            moved: Some(Duration::ZERO),
            pressed: Some(Duration::ZERO),
            clicked: Some(Duration::ZERO),
            ..World::default()
        }
    }

    #[test]
    fn nobody_looks_while_nobody_is_there() {
        let mut rig = MacRig::inside(
            World {
                away: true,
                ..long_ago()
            },
            None,
        );
        let events = rig.hear();
        let helper = rig.helper();
        rig.app.copy_text("x");
        // It says nothing for longer than a helper that looks may.
        silent(&events, ms(7000));
        assert_eq!(rig.helper(), helper, "replaced for its silence");
        rig.change(|w| w.away = false);
        rig.post("NSWorkspaceDidWakeNotification");
        let s = changed(&events);
        assert!(s.age_at_most >= ms(6900), "{:?}", s.age_at_most);
    }

    #[test]
    fn the_system_says_when_somebody_leaves_and_returns() {
        // With somebody at the keyboard, nothing else would make it stop.
        let mut rig = MacRig::inside(World::default(), None);
        let events = rig.hear();
        for (gone, back) in [
            ("com.apple.screenIsLocked", "com.apple.screenIsUnlocked"),
            (
                "NSWorkspaceWillSleepNotification",
                "NSWorkspaceDidWakeNotification",
            ),
            (
                "NSWorkspaceScreensDidSleepNotification",
                "NSWorkspaceScreensDidWakeNotification",
            ),
            (
                "NSWorkspaceSessionDidResignActiveNotification",
                "NSWorkspaceSessionDidBecomeActiveNotification",
            ),
        ] {
            rig.post(gone);
            std::thread::sleep(ms(300));
            rig.app.copy_text("x");
            silent(&events, ms(700));
            rig.post(back);
            changed(&events);
        }
    }

    #[test]
    fn a_switch_between_apps_brings_a_look_forward() {
        // By itself it looks once a second.
        let mut rig = MacRig::inside(long_ago(), None);
        let events = rig.hear();
        for _ in 0..8 {
            rig.app.copy_text("x");
            rig.post("NSWorkspaceDidActivateApplicationNotification");
            let start = Instant::now();
            changed(&events);
            assert!(start.elapsed() < ms(400), "{:?}", start.elapsed());
            std::thread::sleep(ms(100));
        }
    }

    #[test]
    fn formats_that_come_one_by_one_are_reported_together() {
        let (mut rig, events) = MacRig::heard(5);
        let mut good = 0;
        for _ in 0..50 {
            let names = [TEXT, "public.html", "public.rtf"];
            let what = names.map(|n| (n.to_string(), text("x"))).into();
            let did = rig.app.act(Act::CopyInSteps { step_ms: 5, what });
            // On a busy computer the app itself can fall asleep in between. Up to
            // here, no single step took the 20 ms after which it seems done.
            if did.done_ns - did.began_ns > 30_000_000 {
                while events.recv_timeout(ms(300)).is_ok() {}
                continue;
            }
            assert_eq!(
                changed(&events).formats,
                [Format::Text, Format::Html, Format::Rtf]
            );
            silent(&events, ms(50));
            good += 1;
            if good == 10 {
                return;
            }
        }
        panic!("the computer is too busy to tell, only {good} of 50 copies were quick enough");
    }

    /// The change number moves when it clears, and never again.
    #[test]
    fn an_app_that_takes_seconds_to_fill_what_it_cleared() {
        let (mut rig, events) = MacRig::heard(100);
        for gap in [1300, 2600] {
            rig.app.begin(&Act::Copy {
                gap_ms: gap,
                what: vec![(TEXT.into(), text("x"))],
            });
            assert!(changed(&events).formats.is_empty());
            if gap > 2000 {
                // The next helper has to know as well.
                signal(rig.helper(), libc::SIGKILL);
            }
            let s = changed(&events);
            rig.app.finish();
            assert_eq!(s.formats, [Format::Text]);
            assert_eq!(rig.read(&s), Ok(ClipData::text("x")));
            silent(&events, ms(300));
        }
    }

    fn found(rig: &MacRig, events: &mpsc::Receiver<Event>) -> Snapshot {
        rig.clipboard.set_activity(Activity::Active);
        match events.recv_timeout(ms(5000)) {
            Ok(Event::Current(s)) => s,
            other => panic!("{other:?}"),
        }
    }

    /// Only the app that wrote it can paste it, but it is there.
    #[test]
    fn a_format_we_do_not_know_is_not_nothing() {
        let (mut rig, events) = MacRig::heard(100);
        for (name, there) in [("com.example.layer", true), (TEXT, true), ("", false)] {
            rig.clipboard.set_activity(Activity::Paused);
            match name {
                "" => rig.app.copy(&[]),
                name => rig.app.copy(&[(name, text("x"))]),
            };
            let s = found(&rig, &events);
            assert_eq!((s.empty, s.formats.is_empty()), (!there, name != TEXT));
        }
        // It may also come later, and under the same number.
        rig.app.begin(&Act::Copy {
            gap_ms: 1300,
            what: vec![("com.example.layer".into(), text("x"))],
        });
        let s = changed(&events);
        assert!(s.empty);
        let filled = changed(&events);
        rig.app.finish();
        assert!(!filled.empty && filled.formats.is_empty());
        assert_eq!(filled.generation, s.generation);
        silent(&events, ms(1200));
    }

    /// Watching begins between the moment when an app clears the clipboard and
    /// the moment when it writes.
    #[test]
    fn the_first_look_waits_a_little_for_an_app_that_is_copying() {
        let (mut rig, events) = MacRig::heard(100);
        let mut good = 0;
        for _ in 0..50 {
            rig.clipboard.set_activity(Activity::Paused);
            rig.app.copy(&[]);
            rig.app.begin(&Act::Copy {
                gap_ms: 50,
                what: vec![(TEXT.into(), text("x"))],
            });
            std::thread::sleep(ms(10));
            let s = found(&rig, &events);
            let did = rig.app.finish();
            // A busy computer can take longer over it than anybody waits.
            if did.done_ns - did.began_ns > 70_000_000 {
                while events.recv_timeout(ms(300)).is_ok() {}
                continue;
            }
            assert_eq!(s.formats, [Format::Text]);
            good += 1;
            if good == 5 {
                return;
            }
        }
        panic!("the computer is too busy to tell");
    }

    #[test]
    fn a_copy_during_a_read_is_noticed() {
        let (mut rig, events) = MacRig::heard(20);
        let mut second = rig.app.beside();
        for _ in 0..3 {
            rig.promise(Some(ms(400)));
            let s = changed(&events);
            std::thread::scope(|scope| {
                let read = scope.spawn(|| rig.read(&s));
                std::thread::sleep(ms(100));
                second.copy_text("newer");
                assert_eq!(read.join().unwrap(), Err(ReadError::Changed));
            });
            let s = changed(&events);
            assert_eq!(rig.read(&s), Ok(ClipData::text("newer")));
        }
    }

    #[test]
    fn a_copy_during_our_write_wins() {
        for steal in [Steal::BeforeWriting, Steal::BeforeWritingUnseen] {
            let world = World {
                steal: Some(steal),
                ..World::default()
            };
            let mut rig = MacRig::inside(world, Some(60_000));
            let events = rig.hear();
            let done = rig.write(&ClipData::text("ours"), ID);
            assert_eq!(done, Ok(WriteOutcome::Superseded), "{steal:?}");
            // Told before the answer came.
            let Ok(Event::Changed(s)) = events.try_recv() else {
                panic!("nobody was told")
            };
            assert_eq!(rig.read(&s), Ok(ClipData::text("stolen")));
            assert_eq!(rig.text(), Some(fingerprint(b"stolen")));
            assert_eq!(rig.clipboard.covered_copies(), 0);
        }
    }

    /// Too early to win and too late to be spared. Then ours is better than an
    /// empty clipboard, and somebody should know.
    #[test]
    fn a_copy_right_before_our_write_is_counted_as_lost() {
        let steal = Some(Steal::BeforeClearing);
        let mut rig = MacRig::inside(
            World {
                steal,
                ..World::default()
            },
            Some(60_000),
        );
        let _events = rig.hear();
        for _ in 0..2 {
            let done = rig.write(&ClipData::text("ours"), ID);
            assert!(matches!(done, Ok(WriteOutcome::Written(_))), "{done:?}");
            assert_eq!(rig.text(), Some(fingerprint(b"ours")));
            assert_eq!(rig.clipboard.covered_copies(), 1);
        }
    }

    #[test]
    fn a_write_is_not_repeated_after_a_crash() {
        let world = World {
            die_after_write: true,
            ..World::default()
        };
        let mut rig = MacRig::inside(world, Some(20));
        let events = rig.hear();
        let g = rig.app.act(Act::Contents).generation;
        let done = rig
            .clipboard
            .write(&ClipData::text("ours"), ID, Generation(g));
        assert_eq!(done, Ok(WriteOutcome::Written(Generation(g + 1))));
        assert_eq!(rig.text(), Some(fingerprint(b"ours")));
        let how = std::fs::read_to_string(World::writes(&rig.app.pasteboard)).unwrap();
        assert_eq!(how.lines().count(), 1);
        while let Ok(e) = events.recv_timeout(ms(300)) {
            assert!(
                matches!(&e, Event::Changed(s) if s.own_clip == Some(ID)),
                "{e:?}"
            );
        }
    }

    #[test]
    fn a_change_from_before_a_pause_is_kept_back() {
        let mut rig = MacRig::every(20, Access::Allowed);
        let (tell, events) = mpsc::channel();
        let (go_on, wait) = mpsc::channel();
        let wait = Mutex::new(wait);
        rig.clipboard.subscribe(Box::new(move |e| {
            tell.send(e).unwrap();
            let _ = wait.lock().unwrap().recv();
        }));
        assert!(matches!(
            events.recv_timeout(ms(5000)),
            Ok(Event::Current(_))
        ));
        go_on.send(()).unwrap();
        rig.app.copy_text("one");
        changed(&events);
        // Reported by the helper while the sink is still busy with the first.
        rig.app.copy_text("two");
        std::thread::sleep(ms(300));
        rig.clipboard.set_activity(Activity::Paused);
        go_on.send(()).unwrap();
        silent(&events, ms(500));
        rig.clipboard.set_activity(Activity::Active);
        assert!(matches!(
            events.recv_timeout(ms(2000)),
            Ok(Event::Current(_))
        ));
        drop(go_on);
    }

    #[test]
    fn a_large_clip_costs_no_memory_for_long() {
        let (mut rig, events) = MacRig::heard(100);
        let first = rig.helper();
        let big = ClipData::png(noise(50 << 20, 1));
        rig.write(&big, ID).unwrap();
        gone_within(first, ms(5000));
        silent(&events, ms(500));
        assert_ne!(rig.helper(), first);
        rig.app.copy_text("x");
        changed(&events);
    }

    /// Often the moment falls between the end of one helper and the start of the
    /// next.
    #[test]
    fn stopping_works_while_a_helper_is_being_replaced() {
        for i in 0..80 {
            let name = unique_name();
            let c = MacClipboard::start(options(&name, 20)).unwrap();
            signal(c.helper_pid().unwrap() as i32, libc::SIGKILL);
            // It waits for 100 ms after one that did nothing yet.
            std::thread::sleep(Duration::from_micros(98_000 + i * 250));
            let start = Instant::now();
            drop(c);
            assert!(start.elapsed() < ms(1000), "{i}: {:?}", start.elapsed());
            let out = Command::new("pgrep")
                .args(["-f", &format!("{name} ")])
                .output()
                .unwrap();
            assert!(out.stdout.is_empty(), "{i}: a helper was left over");
            Command::new(OTHER_APP)
                .args(["--release", &name])
                .status()
                .unwrap();
        }
    }

    #[test]
    fn stopping_does_not_wait_for_the_sink() {
        let rig = MacRig::every(20, Access::Allowed);
        let (told, inside) = mpsc::channel();
        rig.clipboard.subscribe(Box::new(move |_| {
            told.send(()).unwrap();
            std::thread::sleep(Duration::from_secs(20));
        }));
        inside.recv_timeout(ms(5000)).unwrap();
        let helper = rig.helper();
        let start = Instant::now();
        drop(rig);
        assert!(start.elapsed() < ms(4000), "{:?}", start.elapsed());
        // The supervisor would have buried it.
        // SAFETY: no preconditions. It is a child of ours.
        unsafe { libc::waitpid(helper, std::ptr::null_mut(), libc::WNOHANG) };
        gone_within(helper, ms(1000));
    }

    #[test]
    fn a_long_pause_is_not_held_against_a_helper() {
        let (rig, events) = MacRig::heard(100);
        let helper = rig.helper();
        rig.clipboard.set_activity(Activity::Paused);
        std::thread::sleep(ms(7000));
        for _ in 0..20 {
            rig.clipboard.set_activity(Activity::Active);
            assert!(matches!(
                events.recv_timeout(ms(5000)),
                Ok(Event::Current(_))
            ));
            assert_eq!(rig.helper(), helper);
            rig.clipboard.set_activity(Activity::Paused);
        }
    }

    #[test]
    fn a_frozen_helper_is_replaced_before_anybody_asks_it() {
        let (mut rig, events) = MacRig::heard(100);
        let frozen = rig.helper();
        // Nothing to report is no reason.
        std::thread::sleep(ms(6500));
        assert_eq!(rig.helper(), frozen);
        signal(frozen, libc::SIGSTOP);
        rig.app.copy_text("x");
        gone_within(frozen, ms(6500));
        let s = changed(&events);
        assert!(s.age_at_most > ms(4000), "{:?}", s.age_at_most);
        assert_eq!(rig.read(&s), Ok(ClipData::text("x")));

        // While paused nobody listens for it, and nobody needs it.
        rig.clipboard.set_activity(Activity::Paused);
        std::thread::sleep(ms(100));
        let frozen = rig.helper();
        signal(frozen, libc::SIGSTOP);
        std::thread::sleep(ms(6000));
        assert_eq!(rig.helper(), frozen);
        rig.clipboard.set_activity(Activity::Active);
        gone_within(frozen, ms(6500));
        assert!(matches!(
            events.recv_timeout(ms(5000)),
            Ok(Event::Current(_))
        ));
    }

    #[test]
    fn a_helper_that_only_says_it_is_ready_is_not_believed() {
        // Nobody listens yet, so it has nothing to do before it dies.
        let world = World {
            die_after_ms: Some(150),
            ..World::default()
        };
        let mut rig = MacRig::inside(world, Some(20));
        let c = &rig.clipboard;
        let gave_up = |a: &Access| matches!(a, Access::Unsupported(_));
        let start = Instant::now();
        while !gave_up(&c.access()) {
            assert!(start.elapsed() < ms(15_000), "nobody noticed");
            std::thread::sleep(ms(5));
        }
        // Through some more of them.
        let start = Instant::now();
        while start.elapsed() < ms(4000) {
            assert!(gave_up(&c.access()), "{:?}", c.access());
            std::thread::sleep(ms(1));
        }
        rig.change(|w| w.die_after_ms = None);
        let (tell, events) = mpsc::channel();
        rig.clipboard.subscribe(Box::new(move |e| _ = tell.send(e)));
        let start = Instant::now();
        while rig.clipboard.access() != Access::Allowed {
            assert!(start.elapsed() < ms(15_000), "it never recovered");
            std::thread::sleep(ms(5));
        }
        assert_eq!(
            events.recv_timeout(ms(1000)),
            Ok(Event::AccessChanged(Access::Allowed))
        );
    }

    #[test]
    fn a_helper_that_starts_slowly_gets_there() {
        let world = World {
            slow_start_ms: 4000,
            ..World::default()
        };
        let mut rig = MacRig::inside(world, Some(20));
        let first = rig.helper();
        let start = Instant::now();
        let clip = ClipData::text("x");
        assert!(rig.write(&clip, ID).is_err());
        assert!(start.elapsed() < ms(3500), "{:?}", start.elapsed());
        let done = rig.write(&clip, ID);
        assert!(matches!(done, Ok(WriteOutcome::Written(_))), "{done:?}");
        assert_eq!(rig.helper(), first);
        // A read is no reason to give up on the clip either.
        let Ok(WriteOutcome::Written(g)) = done else {
            unreachable!()
        };
        signal(first, libc::SIGKILL);
        gone_within(first, ms(1000));
        let read = |timeout| {
            rig.clipboard.read(
                g,
                &[Format::Text],
                Limits {
                    timeout,
                    ..Limits::default()
                },
            )
        };
        assert_eq!(read(ms(500)), Err(ReadError::Gone));
        assert_eq!(read(ms(10_000)), Ok(clip));
    }

    #[test]
    fn the_systems_own_pasteboards_are_refused() {
        for name in ["Apple CFPasteboard find", ""] {
            assert!(MacClipboard::start(options(name, 20)).is_err(), "{name}");
            let helper = Command::new(HELPER)
                .args(["--pasteboard", name])
                .stdin(std::process::Stdio::null())
                .output()
                .unwrap();
            assert_eq!(helper.status.code(), Some(2), "{name}");
        }
    }

    #[test]
    fn a_sink_may_fail_and_may_change_how_closely_to_look() {
        let mut rig = MacRig::every(20, Access::Allowed);
        let (tell, events) = mpsc::channel();
        let changes = AtomicUsize::new(0);
        rig.clipboard.subscribe(Box::new(move |e| {
            let change = matches!(e, Event::Changed(_));
            tell.send(e).unwrap();
            assert!(!change || changes.fetch_add(1, Relaxed) > 0, "on purpose");
        }));
        assert!(matches!(
            events.recv_timeout(ms(5000)),
            Ok(Event::Current(_))
        ));
        rig.app.copy_text("fails");
        changed(&events);
        rig.app.copy_text("after it failed");
        assert_eq!(
            rig.read(&changed(&events)),
            Ok(ClipData::text("after it failed"))
        );

        let name = unique_name();
        let mut app = OtherApp::start(Path::new(OTHER_APP), &name);
        let c = Arc::new(MacClipboard::start(options(&name, 60_000)).unwrap());
        let (tell, events) = mpsc::channel();
        let me = Arc::downgrade(&c);
        c.subscribe(Box::new(move |e| {
            if let Some(c) = me.upgrade() {
                c.set_activity(Activity::Background);
                c.set_activity(Activity::Active);
            }
            tell.send(e).unwrap();
        }));
        assert!(matches!(
            events.recv_timeout(ms(5000)),
            Ok(Event::Current(_))
        ));
        // It hears of this copy only in the middle of the write.
        let old = app.act(Act::Contents).generation;
        app.copy_text("theirs");
        let start = Instant::now();
        let done = c.write(&ClipData::text("x"), ID, Generation(old));
        assert_eq!(done, Ok(WriteOutcome::Superseded));
        assert!(start.elapsed() < ms(1000), "{:?}", start.elapsed());
    }

    #[test]
    fn a_read_that_yields_nothing_is_tried_again() {
        let copies = [
            (TEXT, Content::Text("x".into())),
            (
                "public.png",
                Content::Noise {
                    bytes: 1000,
                    seed: 1,
                },
            ),
        ];
        for (kind, content) in copies {
            let world = World {
                nothing_at_first: 3,
                ..World::default()
            };
            let mut rig = MacRig::inside(world, Some(20));
            let events = rig.hear();
            rig.app.copy(&[(kind, content)]);
            let s = changed(&events);
            let got = rig
                .clipboard
                .read(s.generation, &s.formats, Limits::default())
                .unwrap();
            assert_eq!(got.parts.len(), 1, "{kind}");
        }
        // But not for ever.
        let mut rig = MacRig::inside(
            World {
                nothing_at_first: 1000,
                ..World::default()
            },
            Some(20),
        );
        let events = rig.hear();
        rig.app.copy_text("x");
        let s = changed(&events);
        let start = Instant::now();
        assert_eq!(rig.read(&s), Err(ReadError::Gone));
        assert!(start.elapsed() < ms(1000), "{:?}", start.elapsed());
    }

    /// A copied picture, and a helper that does `first` before it converts one.
    fn slow_picture(first: &str) -> (MacRig, mpsc::Receiver<Event>, Generation, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let name = unique_name();
        let helper = std::env::temp_dir().join(format!("{name}.helper"));
        let script = format!(
            "#!/bin/sh\nif [ \"$1\" = --tiff-to-png ]; then {first}; fi\nexec '{HELPER}' \"$@\"\n"
        );
        std::fs::write(&helper, script).unwrap();
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o700)).unwrap();
        let app = OtherApp::start(Path::new(OTHER_APP), &name);
        let options = Options {
            helper: helper.clone(),
            ..options(&name, 20)
        };
        let clipboard = MacClipboard::start(options).unwrap();
        let mut rig = MacRig {
            clipboard,
            app,
            world: None,
        };
        let events = rig.hear();
        rig.app.copy(&[(
            "public.tiff",
            Content::Tiff {
                width: 64,
                height: 40,
            },
        )]);
        let at = changed(&events).generation;
        (rig, events, at, helper)
    }

    #[test]
    fn a_picture_may_take_longer_to_convert_than_an_app_to_answer() {
        let (rig, _events, at, helper) = slow_picture("sleep 3");
        let got = rig
            .clipboard
            .read(at, &[Format::Png], Limits::default())
            .unwrap();
        assert_eq!(png_size(got.get(Format::Png).unwrap()), Some((64, 40)));
        std::fs::remove_file(helper).unwrap();
    }

    #[test]
    fn a_picture_that_takes_too_long_is_no_missing_picture() {
        let (rig, _events, at, helper) = slow_picture("exec sleep 30");
        let start = Instant::now();
        let limits = Limits {
            timeout: ms(500),
            ..Limits::default()
        };
        assert_eq!(
            rig.clipboard.read(at, &[Format::Png], limits),
            Err(ReadError::TimedOut)
        );
        assert!(start.elapsed() < ms(5000), "{:?}", start.elapsed());
        std::fs::remove_file(helper).unwrap();
    }

    #[test]
    fn a_pause_does_not_wait_for_a_picture() {
        let (rig, _events, at, helper) = slow_picture("exec sleep 30");
        std::thread::scope(|scope| {
            let read = || rig.clipboard.read(at, &[Format::Png], Limits::default());
            let read = scope.spawn(move || (read(), Instant::now()));
            std::thread::sleep(ms(500));
            assert!(!read.is_finished());
            let paused = Instant::now();
            rig.clipboard.set_activity(Activity::Paused);
            let (got, ended) = read.join().unwrap();
            assert_eq!(got, Err(ReadError::Changed));
            assert!(ended - paused < ms(1500), "{:?}", ended - paused);
        });
        std::fs::remove_file(helper).unwrap();
    }

    #[test]
    fn a_newer_copy_does_not_wait_for_an_older_picture() {
        let (mut rig, events, at, helper) = slow_picture("exec sleep 30");
        std::thread::scope(|scope| {
            let clipboard = &rig.clipboard;
            let read = scope.spawn(move || {
                let got = clipboard.read(at, &[Format::Png], Limits::default());
                (got, Instant::now())
            });
            std::thread::sleep(ms(500));
            assert!(!read.is_finished());
            let copied = Instant::now();
            rig.app.copy_text("newer");
            let (got, ended) = read.join().unwrap();
            assert_eq!(got, Err(ReadError::Changed));
            assert!(ended - copied < ms(1500), "{:?}", ended - copied);
        });
        let s = changed(&events);
        assert_eq!(rig.read(&s).unwrap().as_text(), Some("newer"));
        std::fs::remove_file(helper).unwrap();
    }
}
