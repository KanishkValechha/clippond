//! Plays the other apps on a private clipboard, with all their bad manners. On
//! macOS it also runs the helper in a pretended world. Tests only.

#[cfg(target_os = "macos")]
mod interference;
#[cfg(target_os = "macos")]
mod playing;
#[cfg(target_os = "macos")]
mod pretended_helper;
#[cfg(target_os = "linux")]
mod wayland;

#[cfg(target_os = "macos")]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match &args[..] {
        ["--play", name] => playing::play(name),
        ["--release", name] => playing::release(&playing::board(name)),
        ["--steal", name] => interference::steal(name),
        ["--pasteboard", name, rest @ ..] => pretended_helper::run(name, rest),
        _ => panic!("see src/conformance"),
    }
}

#[cfg(target_os = "linux")]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match &args[..] {
        ["--play", display] => wayland::play(display),
        ["--select", display] => wayland::select_only(display),
        ["--take-nothing", display, name] => wayland::take_nothing(display, name),
        _ => panic!("see src/conformance"),
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn main() {}
