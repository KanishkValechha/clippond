//! What macOS wants of a process and its threads.

use crate::options::Options;
use std::os::unix::process::CommandExt;

/// How to end one that no longer answers.
pub const QUIT_THE_OTHER: &str = "Quit that one in Activity Monitor, then open this one again.";

/// macOS keeps freed blocks of the size of an image for later, about 30 MB after a
/// few of them. Its allocator looks at this variable once, before `main`. Started
/// from Finder the app has it from its Info.plist. Otherwise it starts over here,
/// as the same process.
///
/// Never fails. That it could is for Linux.
pub fn prepare(_: &Options) -> Result<(), String> {
    const NAME: &str = "MallocLargeCache";
    if std::env::var_os(NAME).is_none()
        && let Ok(me) = std::env::current_exe()
    {
        // Comes back only if it fails, and then it does without.
        let _ = std::process::Command::new(me)
            .args(std::env::args_os().skip(1))
            .env(NAME, "0")
            .exec();
    }
    Ok(())
}

/// For a thread that someone is waiting for. By default a busy computer lets them
/// wait for tens of milliseconds.
pub fn hurry_this_thread() {
    // SAFETY: it changes this thread and nothing else.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INITIATED, 0);
    }
}
