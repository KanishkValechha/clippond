use super::*;
use std::{net::IpAddr, time::Duration};

fn action(line: &str) -> Outcome<Action> {
    let args = ["clippond", "--profile", "/nowhere"]
        .into_iter()
        .chain(line.split(' '));
    parse(args.map(OsString::from)).map(|i| i.action)
}

#[test]
fn every_command_has_help() {
    for c in [
        "daemon", "status", "pair", "join", "devices", "remove", "fetch", "pause", "resume",
        "watch", "stop",
    ] {
        for line in [
            format!("{c} --help"),
            format!("--help {c}"),
            format!("help {c}"),
        ] {
            let Ok(Action::Print(text)) = action(&line) else {
                panic!("{line}")
            };
            assert!(text.contains(&format!("Usage: clippond {c}")), "{text}");
        }
        assert!(help::HELP.contains(&format!("\n  {c} ")), "{c}");
    }
}

#[test]
fn daemon_options() {
    let line = "daemon --port 5 --bind 127.0.0.1 --peer 127.0.0.1:6 --peer vpn:127.0.0.1:7 \
                    --no-mdns --clock-skew-ms -3600000 --fake-clipboard --name x";
    let Ok(Action::Daemon(d)) = action(line) else {
        panic!()
    };
    assert_eq!(
        (d.port, d.clock_skew_ms, d.fake_clipboard),
        (5, -3_600_000, true)
    );
    assert_eq!(d.bind, IpAddr::from([127, 0, 0, 1]));
    assert_eq!(
        d.peers.iter().map(ToString::to_string).collect::<Vec<_>>(),
        ["127.0.0.1:6", "vpn:127.0.0.1:7"]
    );
}

#[test]
fn which_clipboard() {
    // One of the system's own, and a display that is found by its short name.
    let public = if cfg!(target_os = "macos") {
        "Apple CFPasteboard find"
    } else {
        "wayland-1"
    };
    let public = ["clippond", "daemon", "--pasteboard", public];
    assert!(parse(public.map(OsString::from)).is_err());
    let of = |line: &str| {
        let Ok(Action::Daemon(d)) = action(line) else {
            panic!("{line}")
        };
        (d.fake_clipboard, d.pasteboard, d.clipboard_every)
    };
    assert_eq!(of("daemon"), (false, None, None));
    let private = of("daemon --pasteboard /x/y");
    assert_eq!(private, (false, Some("/x/y".into()), None));
    let often = "daemon --pasteboard /x/y --clipboard-every-ms 100";
    if cfg!(target_os = "macos") {
        assert_eq!(of(often).2, Some(Duration::from_millis(100)));
    } else {
        assert_eq!(action(often).err().map(|f| f.code), Some(2));
    }
}

#[test]
fn mistakes_are_refused() {
    for line in [
        "daemon --fake-clipboard --pasteboard /x",
        "daemon --pasteboard=",
        "daemon --clipboard-every-ms 100",
        "daemon --pasteboard /x --clipboard-every-ms 0",
        "nonsense",
        "status --port 5",
        "status extra",
        "daemon --port banana",
        "daemon --json",
        "daemon --mdns everywhere",
        "remove",
        "remove a b",
        "help dance",
        "join a b",
        "pause --code 1",
    ] {
        assert_eq!(action(line).err().map(|f| f.code), Some(2), "{line}");
    }
}

#[test]
fn an_id_may_start_with_a_dash() {
    for id in ["-abcdefg", "--bcdefg", "-hello12", "-", "plain", "-Vabcde1"] {
        for line in [
            format!("remove {id}"),
            format!("remove {id} --profile /elsewhere"),
        ] {
            let Ok(Action::Remove { device }) = action(&line) else {
                panic!("{line}")
            };
            assert_eq!(device, id);
        }
        assert!(matches!(
            action(&format!("fetch {id}")),
            Ok(Action::Fetch { .. })
        ));
    }
    assert!(matches!(action("remove -h"), Ok(Action::Print(_))));
}

#[test]
fn mistakes_never_repeat_a_link_or_a_code() {
    let link = "clippond://pair?v=1&k=kkkk&s=ssss&a=1.2.3.4:5&e=6";
    for line in [
        link.into(),
        "123456".into(),
        format!("remove x {link}"),
        "join 1.2.3.4 123456".into(),
        "join 1.2.3.4 123 456".into(),
        "status --123456".into(),
        "status --json=123456".into(),
        format!("--{link}"),
        format!("--{link} join"),
        "daemon --port 123456".into(),
        format!("daemon --peer {link}"),
        format!("daemon --mdns {link}"),
        "--code 123456".into(),
        "status --code=123456".into(),
        "pair -123456".into(),
    ] {
        let why = action(&line).err().expect(&line).why;
        let bad = ["123", "456", "ssss", "://"]
            .iter()
            .any(|b| why.contains(b));
        assert!(!bad, "{line}: {why}");
    }
}
