use super::*;
use super::{
    client::Client,
    messages::{Fake, Reply, Request},
    pairing_window::PairingWindow,
    profile::{ProfileLock, is_running},
    server::{App, MAX_CLIENTS, Server, WRITE_LIMIT, serve, serve_at},
    socket::{SHORT, socket_path},
};
use crate::{
    api::DeviceState,
    clock::SystemClock,
    engine::{Config, Mdns, Timings},
    testing::MemNet,
};
use crate::{
    api::{Command, Event},
    engine::Engine,
    identity::Identity,
};
use clippond_clipboard::fake::FakeClipboard;
use std::os::unix::fs::PermissionsExt;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::time::timeout;

async fn engine(dir: &Path, clipboard: FakeClipboard) -> Engine {
    let config = Config {
        dir: dir.to_path_buf(),
        name: Some("here".into()),
        platform: "test".into(),
        listen: ([0, 0, 0, 0], 1).into(),
        advertise: None,
        extra_peers: Vec::new(),
        mdns: Mdns::Off,
        timings: Timings::default(),
        clipboard: Arc::new(clipboard),
        net: MemNet::default().host(&["10.0.0.1"]),
        clock: Arc::new(SystemClock { skew_ms: 0 }),
        inline_clipboard: None,
    };
    Engine::start(config).await.unwrap()
}

fn app(engine: &Engine) -> App {
    let pairing = PairingWindow::new(engine.clone());
    App {
        engine: engine.clone(),
        pairing,
        show: None,
        fake: None,
    }
}

async fn start(dir: &Path) -> (Engine, Server) {
    start_at(dir, Path::new(SHORT)).await
}

async fn start_at(dir: &Path, short: &Path) -> (Engine, Server) {
    let lock = ProfileLock::take(dir)
        .unwrap()
        .expect("nobody else is here");
    let clipboard = FakeClipboard::new();
    let engine = engine(dir, clipboard.clone()).await;
    let app = App {
        fake: Some(clipboard),
        ..app(&engine)
    };
    let server = serve_at(&lock, app, short).unwrap();
    (engine, server)
}

/// Clients block, so they need a thread of their own.
async fn aside<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(f).await.unwrap()
}

fn client(dir: &Path) -> Client {
    Client::connect(dir).unwrap().expect("it is running")
}

#[tokio::test(flavor = "multi_thread")]
async fn asks_and_answers() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("p");
    assert!(Client::connect(&dir).unwrap().is_none());
    let (_engine, server) = start(&dir).await;
    let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!((mode(&dir), mode(&server.path)), (0o700, 0o600));
    let d = dir.clone();
    aside(move || {
        assert!(is_running(&d) && ProfileLock::take(&d).unwrap().is_none());
        let mut c = client(&d);
        assert_eq!(c.view().unwrap().name, "here");
        assert!(c.ask(&Request::Show).is_err());
        let mut watch = client(&d);
        watch.send(&Request::Watch).unwrap();
        let name = Some("there".to_string());
        assert_eq!(
            c.ask(&Request::Do(Command::SetName { name })).unwrap(),
            Reply::Done
        );
        loop {
            match watch.next(Some(ANSWER_LIMIT)).unwrap().unwrap() {
                Reply::View(v) if v.name == "there" => break,
                _ => {}
            }
        }
        assert_eq!(c.ask(&Request::Do(Command::Shutdown)).unwrap(), Reply::Done);
        // Everything the engine still had to say, and then the end.
        while watch.next(Some(ANSWER_LIMIT)).unwrap().is_some() {}
    })
    .await;
    drop(server);
    assert!(Client::connect(&dir).unwrap().is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_window_is_asked_to_show() {
    let tmp = tempfile::tempdir().unwrap();
    let lock = ProfileLock::take(tmp.path()).unwrap().unwrap();
    let engine = engine(tmp.path(), FakeClipboard::new()).await;
    let shown = Arc::<Mutex<Vec<Option<String>>>>::default();
    let s = shown.clone();
    let show: Box<dyn Fn(Option<String>) + Send + Sync> =
        Box::new(move |link| s.lock().unwrap().push(link));
    let _server = serve(
        &lock,
        App {
            show: Some(show),
            ..app(&engine)
        },
    )
    .unwrap();
    let dir = tmp.path().to_path_buf();
    aside(move || {
        assert_eq!(client(&dir).ask(&Request::Show).unwrap(), Reply::Done);
        let link = Request::OpenLink("clippond://pair".into());
        assert_eq!(client(&dir).ask(&link).unwrap(), Reply::Done);
        assert!(client(&dir).ask(&Request::Fake(Fake::Contents)).is_err());
    })
    .await;
    let shown = shown.lock().unwrap();
    assert_eq!(*shown, [None, Some("clippond://pair".into())]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_crash_leaves_nothing_in_the_way() {
    let tmp = tempfile::tempdir().unwrap();
    drop(ProfileLock::take(tmp.path()).unwrap().unwrap());
    let path = socket_path(&tmp.path().canonicalize().unwrap(), Path::new(SHORT));
    drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
    assert!(path.exists() && Client::connect(tmp.path()).unwrap().is_none());
    let (_engine, _server) = start(tmp.path()).await;
    let dir = tmp.path().to_path_buf();
    aside(move || client(&dir).view().unwrap()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_path_too_long_for_a_socket() {
    let tmp = tempfile::tempdir().unwrap();
    let short = tempfile::tempdir_in("/tmp").unwrap();
    let dir = tmp.path().join("x".repeat(120));
    let (_engine, server) = start_at(&dir, short.path()).await;
    assert!(server.path.starts_with(short.path()));
    let (d, s) = (dir.clone(), short.path().to_path_buf());
    aside(move || Client::connect_at(&d, &s).unwrap().unwrap().view().unwrap()).await;

    // Others may look into the folder now, or it leads somewhere else.
    let folder = server.path.parent().unwrap().to_path_buf();
    let refused = || {
        let e = Client::connect_at(&dir, short.path())
            .err()
            .expect("refused");
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
    };
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
    refused();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
    let moved = short.path().join("moved");
    fs::rename(&folder, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &folder).unwrap();
    refused();
}

#[test]
fn only_new_empty_and_profile_folders_are_taken() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("p");
    let mode = || fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
    fs::create_dir(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(dir.join("holiday.jpg"), "").unwrap();
    let e = ProfileLock::take(&dir).err().expect("refused");
    assert_eq!((e.kind(), mode()), (io::ErrorKind::InvalidInput, 0o755));
    assert!(!dir.join("lock").exists());
    fs::remove_file(dir.join("holiday.jpg")).unwrap();
    fs::write(dir.join(".DS_Store"), "").unwrap();
    drop(
        ProfileLock::take(&dir)
            .unwrap()
            .expect("an empty folder will do"),
    );
    assert_eq!(mode(), 0o700);
    // A whole profile that someone has put something in.
    Identity::load_or_create(&dir.join("device.key")).unwrap();
    fs::write(dir.join("notes.txt"), "").unwrap();
    drop(ProfileLock::take(&dir).unwrap().unwrap());
}

/// Other programs have files with such names too.
#[test]
fn files_that_only_sound_like_ours_make_no_profile() {
    let tmp = tempfile::tempdir().unwrap();
    let of = |n: usize, names: &[&str]| {
        let dir = tmp.path().join(n.to_string());
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        for name in names {
            // An empty lock file is ours. The rest is somebody's.
            fs::write(
                dir.join(name),
                if *name == "lock" { "" } else { "something" },
            )
            .unwrap();
        }
        let taken = ProfileLock::take(&dir);
        let mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(
            (mode, dir.join("lock").exists() && !names.contains(&"lock")),
            match taken {
                Ok(_) => (0o700, !names.contains(&"lock")),
                Err(_) => (0o755, false),
            }
        );
        taken.is_ok()
    };
    let strange: [&[&str]; 9] = [
        &["device.key", "holiday.jpg"],
        &["device.key"],
        &["settings.json"],
        &["settings.json", "devices.json", "lock.rs"],
        &["lock", "settings.toml"],
        &["lock", "device.txt"],
        &["lock", "control"],
        &["lock", "device.tmpl"],
        &["device.tmp"],
    ];
    for (n, names) in strange.into_iter().enumerate() {
        assert!(!of(n, names), "{names:?}");
    }
    // What we leave if a first run ends early, or the key is damaged or gone.
    let ours: [&[&str]; 4] = [
        &["lock"],
        &["lock", "device.tmp123", ".DS_Store"],
        &[
            "lock",
            "device.key",
            "devices.json",
            "settings.json",
            "last-clip.json",
        ],
        &[
            "lock",
            "control.sock",
            "settings.damaged",
            "settings.json",
            "last-clip.tmp7",
        ],
    ];
    for (n, names) in ours.into_iter().enumerate() {
        assert!(of(100 + n, names), "{names:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn failing_to_serve_keeps_the_profile() {
    let tmp = tempfile::tempdir().unwrap();
    let lock = ProfileLock::take(tmp.path()).unwrap().unwrap();
    let engine = engine(tmp.path(), FakeClipboard::new()).await;
    // In the way, and no socket to clear out.
    fs::create_dir(tmp.path().join("control.sock")).unwrap();
    assert!(serve(&lock, app(&engine)).is_err());
    assert!(is_running(tmp.path()) && ProfileLock::take(tmp.path()).unwrap().is_none());
    fs::remove_dir(tmp.path().join("control.sock")).unwrap();
    drop(serve(&lock, app(&engine)).unwrap());
    assert!(is_running(tmp.path()));
    drop(lock);
    assert!(!is_running(tmp.path()));
}

#[tokio::test(flavor = "multi_thread")]
async fn dropping_the_server_hangs_up_on_everyone() {
    let tmp = tempfile::tempdir().unwrap();
    let (_engine, server) = start(tmp.path()).await;
    let dir = tmp.path().to_path_buf();
    let mut watch = aside(move || {
        let mut c = client(&dir);
        c.send(&Request::Watch).unwrap();
        assert!(c.next(Some(ANSWER_LIMIT)).unwrap().is_some());
        c
    })
    .await;
    drop(server);
    aside(move || while watch.next(Some(ANSWER_LIMIT)).unwrap().is_some() {}).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn silent_clients_do_not_lock_others_out() {
    let tmp = tempfile::tempdir().unwrap();
    let (_engine, _server) = start(tmp.path()).await;
    let dir = tmp.path().to_path_buf();
    aside(move || {
        let mut silent: Vec<_> = (0..MAX_CLIENTS).map(|_| client(&dir)).collect();
        // Half a request is silence too.
        for c in &mut silent[..10] {
            c.stream.get_mut().write_all(b"\"vi").unwrap();
        }
        client(&dir).view().unwrap();
        for c in &mut silent {
            assert!(c.next(Some(ANSWER_LIMIT)).unwrap().is_none());
        }
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn rubbish_and_endless_lines() {
    let tmp = tempfile::tempdir().unwrap();
    let (_engine, _server) = start(tmp.path()).await;
    let dir = tmp.path().to_path_buf();
    aside(move || {
        let error =
            |c: &mut Client| matches!(c.next(Some(ANSWER_LIMIT)).unwrap(), Some(Reply::Error(_)));
        let mut c = client(&dir);
        for junk in [
            &b"\n"[..],
            b"{\n",
            b"\xff\xfe\0\n",
            b"\"nonsense\"\n",
            b"[[[[\n",
        ] {
            c.stream.get_mut().write_all(junk).unwrap();
            assert!(error(&mut c));
        }
        // It still listens after all that.
        c.view().unwrap();

        let mut c = client(&dir);
        // Fails part of the way when the other side hangs up.
        let _ = c.stream.get_mut().write_all(&vec![b'x'; 1 << 20]);
        assert!(error(&mut c));
        assert!(c.next(Some(ANSWER_LIMIT)).unwrap().is_none());

        // Someone who hangs up in the middle of a request.
        client(&dir).stream.get_mut().write_all(b"{\"do").unwrap();
        client(&dir).view().unwrap();
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_stops_reading_is_cut_off() {
    let tmp = tempfile::tempdir().unwrap();
    let (_engine, _server) = start(tmp.path()).await;
    let dir = tmp.path().to_path_buf();
    aside(move || {
        let mut stuck = client(&dir);
        stuck.send(&Request::Watch).unwrap();
        let mut c = client(&dir);
        let start = Instant::now();
        let mut i = 0;
        // Asking all along, so it is not taken for a silent one.
        while start.elapsed() < WRITE_LIMIT + Duration::from_millis(1500) {
            c.ask(&Request::Fake(Fake::CopyText(format!("text {i}"))))
                .unwrap();
            i += 1;
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut seen = 0;
        while stuck.next(Some(ANSWER_LIMIT)).unwrap().is_some() {
            seen += 1;
        }
        assert!(seen < i, "{seen} messages for {i} copies");
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn everyone_shares_one_pairing_window() {
    let tmp = tempfile::tempdir().unwrap();
    let lock = ProfileLock::take(tmp.path()).unwrap().unwrap();
    let engine = engine(tmp.path(), FakeClipboard::new()).await;
    let app = app(&engine);
    let screen = app.pairing.clone();
    let _server = serve(&lock, app).unwrap();
    let mut view = engine.view();
    let limit = Duration::from_secs(5);
    let pause = || tokio::time::sleep(Duration::from_millis(200));

    let pair = |dir: PathBuf| {
        aside(move || {
            let mut c = client(&dir);
            c.send(&Request::Pair).unwrap();
            c
        })
    };
    let first = pair(tmp.path().into()).await;
    timeout(limit, view.wait_for(|v| v.pairing.is_some()))
        .await
        .unwrap()
        .unwrap();
    let offer = view.borrow().pairing.clone();
    // Another command and the app's own screen see the same offer.
    let second = pair(tmp.path().into()).await;
    let shown = screen.hold();
    pause().await;
    assert_eq!(view.borrow().pairing, offer);
    // Neither command takes it from the screen.
    drop((first, second));
    let dir = tmp.path().to_path_buf();
    let stop = Request::Do(Command::StopPairing);
    aside(move || assert!(client(&dir).ask(&stop).is_err())).await;
    pause().await;
    assert_eq!(view.borrow().pairing, offer);
    drop(shown);
    timeout(limit, view.wait_for(|v| v.pairing.is_none()))
        .await
        .unwrap()
        .unwrap();
}

#[test]
fn messages_are_plain_json() {
    let json = |r: &Request| serde_json::to_string(r).unwrap();
    assert_eq!(json(&Request::Watch), r#""watch""#);
    assert_eq!(
        json(&Request::Do(Command::SetPaused { paused: true })),
        r#"{"do":{"cmd":"set_paused","paused":true}}"#
    );
    let device = crate::identity::DeviceId([7; 32]);
    let e = Event::DeviceState {
        device,
        state: DeviceState::Asleep,
        at_ns: 1,
    };
    let text = serde_json::to_string(&Reply::Event(e.clone())).unwrap();
    assert_eq!(
        serde_json::from_str::<Reply>(&text).unwrap(),
        Reply::Event(e)
    );
}
