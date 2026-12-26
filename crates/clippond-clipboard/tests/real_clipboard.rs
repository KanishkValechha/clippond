//! Only the helper may name the clipboard that people use, and only behind its
//! flag. Everything else goes through a name, so that no test can ever touch the
//! real one.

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

#[test]
fn is_named_in_one_place() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut all = Vec::new();
    sources(crates, &mut all);
    sources(&crates.parent().unwrap().join("scripts"), &mut all);
    assert!(all.len() > 20, "looked in the wrong place");
    // Put together, or this file would find itself. The last two are other ways
    // to reach the same thing.
    let names = [
        concat!("general", "Pasteboard"),
        concat!("NSPasteboard", "NameGeneral"),
        concat!("Apple CFPasteboard ", "general"),
        concat!("pb", "copy"),
        concat!("pb", "paste"),
    ];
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
    let [(path, line)] = &found[..] else {
        panic!("not in exactly one place: {found:#?}")
    };
    assert_eq!(path, Path::new("clippond-clipboard/src/bin/helper.rs"));
    assert!(
        line.starts_with("[\"--general\", "),
        "not behind the flag: {line}"
    );
}
