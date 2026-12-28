//! The clipboard that people use may be named in one place only, for each
//! system. Everything else goes through a name, so that no test can ever touch
//! the real one.

use std::path::{Path, PathBuf};

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if !path.ends_with("target") {
                sources(&path, out);
            }
        } else if path
            .extension()
            .is_some_and(|e| ["rs", "sh", "swift", "m"].iter().any(|x| e == *x))
        {
            out.push(path);
        }
    }
}

/// The lines with one of these names, and the files they are in, below `crates`.
fn places(names: &[&str]) -> Vec<(PathBuf, String)> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut all = Vec::new();
    sources(crates, &mut all);
    sources(&crates.parent().unwrap().join("scripts"), &mut all);
    assert!(all.len() > 20, "looked in the wrong place");
    let mut found = Vec::new();
    for path in &all {
        let text = std::fs::read_to_string(path).unwrap();
        for line in text.lines().filter(|l| names.iter().any(|n| l.contains(n))) {
            found.push((
                path.strip_prefix(crates).unwrap_or(path).to_owned(),
                line.trim().to_string(),
            ));
        }
    }
    found
}

// The names are put together, or this file would find itself.

/// Only the helper, and only behind its flag.
#[test]
fn is_named_in_one_place() {
    // The last two are other ways to reach the same thing.
    let found = places(&[
        concat!("general", "Pasteboard"),
        concat!("NSPasteboard", "NameGeneral"),
        concat!("Apple CFPasteboard ", "general"),
        concat!("pb", "copy"),
        concat!("pb", "paste"),
    ]);
    let [(path, line)] = &found[..] else {
        panic!("not in exactly one place: {found:#?}")
    };
    assert_eq!(path, Path::new("clippond-clipboard/src/bin/helper.rs"));
    assert!(
        line.starts_with("[\"--general\", "),
        "not behind the flag: {line}"
    );
}

/// On Linux it is reached through the display that a variable names.
/// The app does so as well, to ask what the desktop has before it opens a window.
#[test]
fn the_users_display_is_found_in_two_places() {
    let mut found = places(&[
        concat!("\"WAYLAND_", "DISPLAY\""),
        concat!("\"WAYLAND_", "SOCKET\""),
        concat!("connect_to", "_env"),
    ]);
    // Giving it to another program isn't finding it.
    found.retain(|(_, line)| !line.contains(".env("));
    found.sort();
    let found: Vec<_> = found.iter().filter_map(|(path, _)| path.to_str()).collect();
    let allowed = [
        "clippond-clipboard/src/linux/display.rs",
        "clippond-desktop/src/linux/desktop.rs",
    ];
    assert_eq!(found, allowed);

    // Programs that would find it by themselves.
    let programs = places(&[
        concat!("wl-", "copy"),
        concat!("wl-", "paste"),
        concat!("xcl", "ip"),
        concat!("xs", "el"),
    ]);
    assert!(programs.is_empty(), "{programs:#?}");

    // And no test asks for it.
    let mut asking = places(&[concat!("Display::", "User")]);
    asking.retain(|(path, _)| path.iter().any(|part| part == "tests"));
    assert!(asking.is_empty(), "{asking:#?}");
}
