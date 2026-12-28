//! Pairs two devices in both directions with nothing but what the app offers to
//! a screen reader. The popup can't be seen meanwhile, but the icon appears in
//! the menu bar for a few seconds, so this runs only when asked to:
//!
//!     cargo build -p clippond-clipboard --features testing --bins
//!     cargo test -p clippond-desktop --test by_accessibility -- --ignored
//!
//! The first line is for the private pasteboard that one of the tests uses.
//! CLIPPOND_APP=<path> tests another build, such as the one in the bundle.

#![cfg(target_os = "macos")]

use clippond_clipboard::conformance::{Act, OtherApp, unique_name};
use clippond_core::{
    api::{Command, DeviceState, Unreachable, View},
    control::{Client, Fake, Reply, Request},
};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};

fn app() -> PathBuf {
    let own = env!("CARGO_BIN_EXE_clippond-desktop");
    std::env::var_os("CLIPPOND_APP").map_or(own.into(), PathBuf::from)
}

const PATIENCE: Duration = Duration::from_secs(10);

struct Device {
    process: Child,
    dir: Arc<tempfile::TempDir>,
}

fn folder() -> Arc<tempfile::TempDir> {
    let dir = tempfile::Builder::new().prefix("cs").tempdir_in("/tmp");
    Arc::new(dir.unwrap())
}

impl Drop for Device {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

impl Device {
    fn start(name: &str, how: &str) -> Self {
        Self::with(name, &[how, "--fake-clipboard"])
    }
    fn with(name: &str, options: &[&str]) -> Self {
        let d = Self::launch(name, options, folder());
        until("it listens", || {
            d.view().is_some_and(|v| v.port.is_some()).then_some(())
        });
        d
    }
    fn launch(name: &str, options: &[&str], dir: Arc<tempfile::TempDir>) -> Self {
        let process = std::process::Command::new(app())
            .args(options)
            .args(["--no-mdns", "--bind", "127.0.0.1", "--port", "0"])
            .args(["--name", name, "--profile"])
            .arg(dir.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        Self { process, dir }
    }
    fn client(&self) -> Option<Client> {
        Client::connect(self.dir.path()).ok().flatten()
    }
    fn view(&self) -> Option<View> {
        self.client()?.view().ok()
    }
    fn address(&self) -> String {
        format!("127.0.0.1:{}", self.view().unwrap().port.unwrap())
    }
    fn tell(&self, command: Command) {
        self.client().unwrap().ask(&Request::Do(command)).unwrap();
    }
    fn signal(&self, signal: i32) {
        // SAFETY: it has no preconditions, and nobody has waited for the process.
        assert_eq!(unsafe { libc::kill(self.process.id() as i32, signal) }, 0);
    }
    fn ends(&mut self) {
        let status = until("it ends", || self.process.try_wait().unwrap());
        assert!(status.success());
        assert!(!Path::new(&self.dir.path().join("control.sock")).exists());
    }
}

fn until<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(start.elapsed() < PATIENCE, "waited in vain until {what}");
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// Without the marks around names.
fn plain(text: &str) -> String {
    text.replace(['\u{200e}', '\u{2068}', '\u{2069}'], "")
}

/// Someone who can't see the screen.
struct Listener {
    device: Device,
    to: ChildStdin,
    from: BufReader<ChildStdout>,
}

impl Listener {
    fn start(name: &str) -> Self {
        Self::to(Device::start(name, "--by-accessibility"))
    }
    fn to(mut device: Device) -> Self {
        let to = device.process.stdin.take().unwrap();
        let from = BufReader::new(device.process.stdout.take().unwrap());
        Self { device, to, from }
    }
    fn ask(&mut self, request: Value) -> Value {
        writeln!(self.to, "{request}").unwrap();
        let mut line = String::new();
        self.from.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }
    fn elements(&mut self) -> Vec<Value> {
        let all = self.ask(json!("read"));
        if std::env::var_os("SHOW_TREE").is_some() {
            println!("{all:#}");
        }
        all["elements"].as_array().unwrap().clone()
    }
    /// Waits for something that starts like this, and gives all of it.
    fn hears(&mut self, start: &str) -> String {
        until(start, || {
            self.elements().iter().find_map(|e| {
                let texts = [&e["value"], &e["label"]].map(|t| t.as_str().unwrap_or_default());
                texts
                    .into_iter()
                    .find(|t| plain(t).starts_with(&plain(start)))
                    .map(String::from)
            })
        })
    }
    /// Works everything that says so, and expects no answer.
    fn tells(&mut self, request: Value) {
        writeln!(self.to, "{request}").unwrap();
    }
    /// Pairs, from the engine's side.
    fn pairs_with(&self, other: &Device) {
        let mut shows = other.client().unwrap();
        shows.send(&Request::Pair).unwrap();
        let link = until("it offers", || other.view()?.pairing).link;
        self.device.tell(Command::PairWithLink { link });
        until("both have it", || {
            let all = [self.device.view()?, other.view()?];
            all.iter().all(|v| v.devices.len() == 1).then_some(())
        });
    }
    fn presses(&mut self, label: &str) {
        self.hears(label);
        assert_eq!(self.ask(json!({ "press": label })), true, "{label}");
    }
    fn enters(&mut self, label: &str, text: &str) {
        self.hears(label);
        assert_eq!(self.ask(json!({ "enter": [label, text] })), true, "{label}");
        self.hears(text);
    }
    /// Opens the popup and gets to the page with the devices. If the two were paired
    /// before the app was there to see it, that is the first page. Otherwise the one
    /// for the first copy comes before it.
    fn opens_the_devices(&mut self) {
        self.opens();
        until("the devices are there", || {
            let all = self.elements();
            let has = |label: &str| all.iter().any(|e| e["label"] == label);
            if has("Done") {
                self.ask(json!({ "press": "Done" }));
            }
            has("Pair another device").then_some(())
        });
    }
    fn opens(&mut self) {
        self.ask(json!("press_icon"));
        until("it opens", || {
            (self.ask(json!("read"))["open"] == true).then_some(())
        });
    }
}

#[test]
#[ignore = "puts an icon in the menu bar"]
fn gives_its_code_to_another_computer() {
    let mut me = Listener::start("alpha");
    let other = Device::start("beta", "--no-window");
    me.opens();
    me.hears("QR code. Scan it");
    let code = until("there is a code", || {
        let all = me.elements();
        let digits = |e: &Value| -> String {
            let value = e["value"].as_str().unwrap_or_default();
            value.chars().filter(char::is_ascii_digit).collect()
        };
        all.iter().map(digits).find(|d| d.len() == 6)
    });
    other.tell(Command::PairWithCode {
        target: me.device.address(),
        code,
    });
    // The first copy, and the tick that waits for it.
    me.hears("Copy something on either device.");
    let copy = Request::Fake(Fake::CopyText("hello".into()));
    other.client().unwrap().ask(&copy).unwrap();
    me.hears("It works. A clip came from beta.");
    me.presses("Done");
    me.hears("beta, Connected");
    me.hears("Connected to beta");

    // The rest of what there is to do.
    me.presses("Sync");
    me.hears("Paused.");
    assert!(me.device.view().unwrap().paused);
    me.presses("Sync");
    me.hears("Connected to beta");
    me.presses("Settings");
    me.hears("Name of this Mac");
    me.hears("Quit Clippond");
    // It may be gone before it can answer.
    me.tells(json!({ "press": "Quit Clippond" }));
    me.device.ends();
}

#[test]
#[ignore = "puts an icon in the menu bar"]
fn enters_what_another_computer_shows() {
    let mut me = Listener::start("alpha");
    let other = Device::start("beta", "--no-window");
    let mut shows = other.client().unwrap();
    shows.send(&Request::Pair).unwrap();
    let offer = until("it offers", || other.view()?.pairing);
    me.opens();
    me.presses("Enter a link or code");
    me.presses("Pair");
    me.hears("Enter a link or an address first.");
    let code = offer.code.unwrap();
    let wrong = if code == "000000" { "111111" } else { "000000" };
    let address = other.address();
    me.enters("Pairing link or address", &address);
    me.enters("Six-digit code", wrong);
    me.presses("Pair");
    me.hears("That code is wrong.");
    me.enters("Pairing link or address", &offer.link);
    me.presses("Pair");
    let copy = Request::Fake(Fake::CopyText("hello".into()));
    me.hears("Copy something on either device.");
    me.device.client().unwrap().ask(&copy).unwrap();
    me.hears("It works. beta has received a clip.");
    me.presses("Done");
    me.hears("beta, Connected");
    until("both have it", || {
        (other.view()?.devices.len() == 1).then_some(())
    });
}

#[test]
#[ignore = "puts an icon in the menu bar"]
fn says_what_everything_is() {
    let mut me = Listener::start("alpha");
    me.opens();
    me.hears("QR code. Scan it");
    // The popup gets its height one frame after its first contents are measured.
    until("the popup has its height", || {
        (me.elements()[1]["has_place"] == true).then_some(())
    });
    let read = me.ask(json!("read"));
    assert_eq!(read["icon"][1], "Clippond");
    let all = read["elements"].as_array().unwrap();
    // The first one is the window, and saying its name again would be a nuisance.
    for e in &all[1..] {
        let named = e["label"].is_string() || e["value"].is_string();
        assert!(
            named && e["enabled"] == true && e["has_place"] == true,
            "{e}"
        );
        assert_eq!(e["role"] == "AXButton", e["can_press"] == true, "{e}");
    }
    let roles: Vec<_> = all[1..]
        .iter()
        .map(|e| e["role"].as_str().unwrap())
        .collect();
    assert_eq!(roles[..4], ["AXGroup", "AXHeading", "AXButton", "AXImage"]);
    // Pressing the icon again closes it, and another start of the app opens it.
    me.ask(json!("press_icon"));
    until("it closes", || {
        (me.ask(json!("read"))["open"] == false).then_some(())
    });
    assert!(me.device.view().unwrap().pairing.is_none());
    let again = std::process::Command::new(app())
        .args(["--fake-clipboard", "--profile"])
        .arg(me.device.dir.path())
        .status()
        .unwrap();
    assert!(again.success());
    until("it opens", || {
        (me.ask(json!("read"))["open"] == true).then_some(())
    });
}

/// The first start opens the popup by itself, while macOS is still putting the icon
/// in its place. More than once, because it is a matter of milliseconds.
#[test]
#[ignore = "puts an icon in the menu bar"]
fn opens_in_its_place_right_after_the_start() {
    for _ in 0..20 {
        // Without waiting for the engine, so that the press is there first.
        let how = ["--by-accessibility", "--fake-clipboard"];
        let mut me = Listener::to(Device::launch("alpha", &how, folder()));
        me.opens();
        me.hears("QR code. Scan it");
        until("the popup has its height", || {
            (me.elements()[1]["has_place"] == true).then_some(())
        });
        assert_eq!(
            me.ask(json!("read"))["at_menu_bar"],
            true,
            "it hangs somewhere else"
        );
    }
}

/// The popup, macOS, a signal and the control socket. Each has to say goodbye,
/// or the other device would call this one "Not reachable" without knowing why.
#[test]
#[ignore = "puts an icon in the menu bar"]
fn says_goodbye_whoever_ends_it() {
    type Quit = fn(&mut Listener);
    let quit: [(&str, Quit); 4] = [
        ("popup", |me| me.tells(json!({ "press": "Quit Clippond" }))),
        ("system", |me| me.tells(json!("system_quit"))),
        ("signal", |me| me.device.signal(libc::SIGTERM)),
        ("socket", |me| me.device.tell(Command::Shutdown)),
    ];
    for (how, quit) in quit {
        let other = Device::start("beta", "--no-window");
        let mut me = Listener::start("alpha");
        me.pairs_with(&other);
        me.opens_the_devices();
        me.presses("Settings");
        me.hears("Quit Clippond");
        let asked = Instant::now();
        quit(&mut me);
        me.device.ends();
        let took = asked.elapsed();
        println!("{how}: gone after {} ms", took.as_millis());
        assert!(took < Duration::from_secs(1), "{how}: {took:?}");
        until("the other one knows", || {
            (other.view()?.devices[0].why == Some(Unreachable::Closed)).then_some(())
        });
    }
}

/// The other device is there, and answers nobody.
#[test]
#[ignore = "puts an icon in the menu bar"]
fn a_frozen_device_holds_up_nobody() {
    let other = Device::start("beta", "--no-window");
    let mut me = Listener::start("alpha");
    me.pairs_with(&other);
    other.signal(libc::SIGSTOP);
    let asked = Instant::now();
    me.tells(json!("system_quit"));
    me.device.ends();
    let took = asked.elapsed();
    println!("gone after {} ms", took.as_millis());
    assert!(took < Duration::from_secs(1), "{took:?}");
}

/// On a pasteboard of its own, which goes away with the pretended other app.
#[test]
#[ignore = "puts an icon in the menu bar"]
fn a_copied_link_stays_on_this_mac() {
    let path = Path::new(env!("CARGO_BIN_EXE_clippond-desktop"));
    let path = path.with_file_name("clippond-other-app");
    assert!(
        path.exists(),
        "build it first, as the top of this file says"
    );
    let name = unique_name();
    let mut app = OtherApp::start(&path, &name);
    let other = Device::start("beta", "--no-window");
    let options = [
        "--by-accessibility",
        "--clipboard-every-ms",
        "20",
        "--pasteboard",
        &name,
    ];
    let mut me = Listener::to(Device::with("alpha", &options));
    // It answers once the popup is there, so it sees them pair. The other tests
    // don't wait for that, and it can be either way.
    me.ask(json!("read"));
    me.pairs_with(&other);
    let writes = || {
        let reply = other.client().unwrap().ask(&Request::Fake(Fake::Writes));
        let Reply::Writes(all) = reply.unwrap() else {
            panic!("no writes")
        };
        all.len()
    };
    // What was there before the helper's first look doesn't count as copied.
    until("copies arrive", || {
        app.copy_text("before");
        std::thread::sleep(Duration::from_millis(200));
        (writes() > 0).then_some(())
    });
    let before = writes();

    me.opens_the_devices();
    me.presses("Pair another device");
    me.hears("This Mac: 127.0.0.1:");
    me.presses("Copy link");
    me.hears("Link copied.");
    let there = app.act(Act::Contents).contents;
    let marked = there
        .iter()
        .any(|(n, ..)| n == "org.nspasteboard.ConcealedType");
    let link = me.device.view().unwrap().pairing.unwrap().link;
    let sizes = there.iter().map(|(_, size, _)| *size);
    assert!(marked && sizes.max() == Some(link.len()), "{there:?}");

    // What is copied next arrives, and nothing did in between.
    app.copy_text("afterwards");
    until("it arrives", || {
        let last = other.view()?.last?;
        (last.size == "afterwards".len() as u64).then_some(())
    });
    assert_eq!(writes(), before + 1);
}

/// Whoever opens the app in Finder sees no stderr.
#[test]
#[ignore = "puts an icon in the menu bar"]
fn says_why_it_cannot_start() {
    let says = |dir: &Arc<tempfile::TempDir>, why: &str| {
        let how = ["--by-accessibility", "--fake-clipboard"];
        let mut me = Listener::to(Device::launch("late", &how, dir.clone()));
        let said = me.hears("Clippond can't start.");
        assert!(said.contains(why), "{said}");
        let read = me.ask(json!("read"));
        assert_eq!(read["open"], true, "nobody has to look for it");
        assert_eq!(read["icon"][2].as_str(), Some(&*said), "the icon's help");
        me.tells(json!({ "press": "Quit" }));
        until("it ends", || me.device.process.try_wait().unwrap());
    };
    // Something is in the way.
    let other_things = folder();
    std::fs::write(other_things.path().join("notes.txt"), "x").unwrap();
    says(&other_things, "it holds other things");
    // Its key is not one any more. A new one would make this another device.
    let damaged = folder();
    for (name, holds) in [("lock", ""), ("device.key", "no key")] {
        std::fs::write(damaged.path().join(name), holds).unwrap();
    }
    says(&damaged, "The key of this Mac is damaged.");
    says(&damaged, "delete it and pair your devices again");
    let key = std::fs::read(damaged.path().join("device.key")).unwrap();
    assert_eq!(key, b"no key", "it is left alone");
    // The other one can't show itself, and then it doesn't even answer.
    let first = Device::start("first", "--no-window");
    says(&first.dir, "without a window");
    first.signal(libc::SIGSTOP);
    says(
        &first.dir,
        "doesn't answer. Quit that one in Activity Monitor",
    );
}

/// Any web page can open one of these.
#[test]
#[ignore = "puts an icon in the menu bar"]
fn a_link_from_outside_waits_for_a_click() {
    let other = Device::start("beta", "--no-window");
    let mut me = Listener::start("alpha");
    let mut shows = other.client().unwrap();
    shows.send(&Request::Pair).unwrap();
    let link = until("it offers", || other.view()?.pairing).link;
    me.ask(json!({ "open_link": link }));
    me.hears("Somebody opened a pairing link.");
    me.hears("127.0.0.1:");
    assert_eq!(me.ask(json!("read"))["open"], true);
    std::thread::sleep(Duration::from_secs(1));
    for d in [&me.device, &other] {
        assert!(d.view().unwrap().devices.is_empty());
    }
    // It can be pressed only once there was time to read it.
    until("it is ready", || {
        (me.ask(json!({ "press": "Pair" })) == true).then_some(())
    });
    me.hears("Copy something on either device.");
    until("both have it", || {
        (other.view()?.devices.len() == 1).then_some(())
    });
}

#[test]
#[ignore = "puts an icon in the menu bar"]
fn removes_a_device_on_both_sides() {
    let other = Device::start("beta", "--no-window");
    let mut me = Listener::start("alpha");
    me.pairs_with(&other);
    me.opens_the_devices();
    let row = me.hears("beta, Connected");
    me.presses(&row);
    me.presses("Remove…");
    me.hears("It stops syncing with all your devices.");
    assert_eq!(me.device.view().unwrap().devices.len(), 1);
    me.presses("Remove");
    until("both have forgotten the other", || {
        let all = [me.device.view()?, other.view()?];
        all.iter().all(|v| v.devices.is_empty()).then_some(())
    });
    // Back to the beginning, and without a notice about it.
    me.hears("QR code.");
    until("the notice has gone", || {
        me.device.view()?.notices.is_empty().then_some(())
    });
}

/// The notifications that macOS sends, posted within the process.
#[test]
#[ignore = "puts an icon in the menu bar"]
fn says_goodbye_before_the_mac_sleeps() {
    let other = Device::start("beta", "--no-window");
    let mut me = Listener::start("alpha");
    me.pairs_with(&other);
    let state = |of: &Device| of.view().map(|v| v.devices[0].state);
    until("they are connected", || {
        (state(&other)? == DeviceState::Connected).then_some(())
    });
    // The answer comes when the Mac would be let go. 50 ms of it are the test's.
    let asked = Instant::now();
    me.ask(json!({ "sleep": true }));
    println!("asleep after {} ms", asked.elapsed().as_millis());
    assert_eq!(state(&other), Some(DeviceState::Asleep));
    assert!(asked.elapsed() < Duration::from_millis(500));
    let asked = Instant::now();
    me.ask(json!({ "sleep": false }));
    until("it is back", || {
        (state(&other)? == DeviceState::Connected).then_some(())
    });
    println!("back after {} ms", asked.elapsed().as_millis());
    // Somebody who doesn't answer holds up the Mac for a second at most.
    other.signal(libc::SIGSTOP);
    let asked = Instant::now();
    me.ask(json!({ "sleep": true }));
    let took = asked.elapsed();
    println!("with a frozen device: asleep after {} ms", took.as_millis());
    assert!(took < Duration::from_millis(1200), "{took:?}");
}
