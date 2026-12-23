//! The process that touches the pasteboard, so that the app never has to wait
//! for another app. See `src/macos/helper/`. Not meant to be run by hand.

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    use clipsync_clipboard::{
        Access,
        macos::{helper, image, names},
    };
    use objc2_app_kit::NSPasteboard;
    use objc2_foundation::NSString;
    use std::{
        io::{Read, Write},
        process::ExitCode,
    };

    /// Others are never restricted.
    fn general_access(board: &NSPasteboard) -> Access {
        // Before macOS 15.4 there was nothing to ask about.
        if !objc2::runtime::NSObjectProtocol::respondsToSelector(board, objc2::sel!(accessBehavior))
        {
            return Access::Allowed;
        }
        helper::access_of(board.accessBehavior())
    }

    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (pasteboard, access, rest): (_, fn(&NSPasteboard) -> Access, _) = match &args[..] {
        ["--tiff-to-png"] => {
            let mut tiff = Vec::new();
            let read = std::io::stdin().read_to_end(&mut tiff).is_ok();
            let png = read.then(|| image::tiff_to_png(&tiff)).flatten();
            let sent = png.is_some_and(|p| std::io::stdout().write_all(&p).is_ok());
            return if sent {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            };
        }
        // The real clipboard. Nothing else in the project may name it.
        ["--general", rest @ ..] => (NSPasteboard::generalPasteboard(), general_access, rest),
        ["--pasteboard", name, rest @ ..] if names::is_private(name) => (
            NSPasteboard::pasteboardWithName(&NSString::from_str(name)),
            |_| Access::Allowed,
            rest,
        ),
        _ => return misused(),
    };
    let every = match rest {
        [] => None,
        ["--ask"] => helper::ask(&pasteboard),
        // Not on the real clipboard, where it matters who made a copy.
        ["--every-ms", n] if args[0] == "--pasteboard" => match n.parse() {
            Ok(n) => Some(std::time::Duration::from_millis(n)),
            Err(_) => return misused(),
        },
        _ => return misused(),
    };
    let user = helper::User::real();
    helper::run(helper::Setup {
        pasteboard,
        access: Box::new(access),
        user,
        every,
    })
}

#[cfg(target_os = "macos")]
fn misused() -> std::process::ExitCode {
    eprintln!("This is a part of Clip Sync, which starts it when needed.");
    std::process::ExitCode::from(2)
}

#[cfg(not(target_os = "macos"))]
fn main() {}
