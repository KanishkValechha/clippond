//! Nothing in this crate goes near GPUI's clipboard. That one is always the real
//! one, and it reads on the main thread, where an app that doesn't answer would
//! hold up ours. `ByHand` in clippond-clipboard is the way.

use std::{fs, path::Path};

/// Put together here, so that this file doesn't have them.
const NAMES: [&str; 6] = [
    concat!("read_from_", "clipboard"),
    concat!("write_to_", "clipboard"),
    concat!("read_from_find_", "pasteboard"),
    concat!("write_to_find_", "pasteboard"),
    concat!("Clipboard", "Item"),
    concat!("NS", "Pasteboard"),
];

fn search(dir: &Path, seen: &mut usize) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            search(&path, seen);
        } else if path.extension().is_some_and(|e| e == "rs") {
            let code = fs::read_to_string(&path).unwrap();
            for name in NAMES {
                assert!(!code.contains(name), "{} has {name}", path.display());
            }
            *seen += 1;
        }
    }
}

/// Nor can anything but one file reach what opens at login: the login items of a
/// Mac, and the folder for it on Linux. That file gives them only to a run with the
/// real clipboard, which it tests itself.
#[test]
fn login_items_are_named_in_one_file() {
    let names = [
        (concat!("SMApp", "Service"), "src/mac/login.rs"),
        (concat!("\"auto", "start\""), "src/linux/login.rs"),
    ];
    let mut found = Vec::new();
    let mut dirs = vec![Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let code = fs::read_to_string(&path).unwrap();
                let named = names.iter().filter(|(name, _)| code.contains(name));
                found.extend(named.map(|(_, only)| (path.clone(), *only)));
            }
        }
    }
    let right = found.iter().all(|(path, only)| path.ends_with(only));
    assert!(found.len() == 2 && right, "{found:?}");
}

#[test]
fn is_reached_only_through_the_helper() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut seen = 0;
    for dir in ["src", "tests"] {
        search(&here.join(dir), &mut seen);
    }
    assert!(seen > 15, "only {seen} files");
}
