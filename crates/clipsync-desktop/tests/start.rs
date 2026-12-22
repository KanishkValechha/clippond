//! How the process starts, without any window.

#![cfg(target_os = "macos")]

use std::{
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// Without this setting tens of megabytes stay after a few images. The allocator
/// reads it before `main`, so what counts is what the running process began with.
#[test]
fn runs_without_the_cache_for_large_blocks() {
    let dir = tempfile::Builder::new()
        .prefix("cs")
        .tempdir_in("/tmp")
        .unwrap();
    let own = env!("CARGO_BIN_EXE_clipsync-desktop").into();
    let app = std::env::var_os("CLIPSYNC_APP").unwrap_or(own);
    let mut app = Command::new(app)
        .args(["--no-window", "--fake-clipboard", "--no-mdns"])
        .args(["--bind", "127.0.0.1", "--port", "0", "--profile"])
        .arg(dir.path())
        .env_remove("MallocLargeCache")
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let started = Instant::now();
    let mut found = false;
    while !found && started.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(50));
        // The same process all along, so it has not simply started another.
        let out = Command::new("/bin/ps")
            .args(["eww", "-o", "command=", "-p", &app.id().to_string()])
            .output()
            .unwrap();
        let line = String::from_utf8_lossy(&out.stdout).to_string();
        found = line.split_whitespace().any(|w| w == "MallocLargeCache=0");
    }
    let _ = app.kill();
    let _ = app.wait();
    assert!(found, "it runs with the cache");
}
