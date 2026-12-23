//! The real helper, with a pretended user, screen and permission.

use super::{
    interference::{die, interfere},
    playing::board,
};
use clipsync_clipboard::{
    conformance::World,
    macos::{helper, now, pace::Input},
};
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2_app_kit::NSPasteboard;
use objc2_foundation::{NSNotificationCenter, NSString};
use std::{cell::RefCell, time::Duration};

/// The real helper in a pretended [`World`]. The system never restricts private
/// pasteboards, and tests must not lock the screen or press keys.
pub fn run(name: &str, rest: &[&str]) {
    let world = World::of(name);
    std::thread::sleep(Duration::from_millis(world.slow_start_ms));
    if let Some(ms) = world.die_after_ms {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(ms));
            die();
        });
    }
    let every = match rest {
        ["--every-ms", n] => Some(Duration::from_millis(n.parse().unwrap())),
        _ => None,
    };
    let of = |name: &str| {
        let name = name.to_string();
        move || World::of(&name)
    };
    let (access, input, away) = (of(name), of(name), of(name));
    let user = helper::User {
        input: Box::new(move || hands(&input())),
        away: Box::new(move || away().away),
        // Of its own, or the whole system would hear of it.
        workspace: NSNotificationCenter::new(),
        system: NSNotificationCenter::new(),
    };
    let centers = [user.workspace.clone(), user.system.clone()];
    CENTERS.set(Some(centers));
    std::thread::spawn({
        let world = of(name);
        move || post(&world)
    });
    let pasteboard = board(name);
    interfere(name, &pasteboard);
    let access = Box::new(move |_: &NSPasteboard| access().access);
    helper::run(helper::Setup {
        pasteboard,
        access,
        user,
        every,
    })
}

fn hands(w: &World) -> Input {
    let since = |t: Option<Duration>| t.map_or(Duration::ZERO, |t| now().saturating_sub(t));
    let since_click = since(w.clicked);
    let since_press = since(w.pressed).min(since_click);
    Input {
        since_any: since(w.moved).min(since_press),
        since_press,
        since_click,
        command_held: w.command_held,
        button_held: w.button_held,
    }
}

thread_local! {
    static CENTERS: RefCell<Option<[Retained<NSNotificationCenter>; 2]>> =
        const { RefCell::new(None) };
}

/// Passes on the notifications that a test wants, on the main thread like the
/// real ones.
fn post(world: &dyn Fn() -> World) {
    let mut done = 0;
    loop {
        std::thread::sleep(Duration::from_millis(5));
        let (n, name) = world().post;
        if n == std::mem::replace(&mut done, n) {
            continue;
        }
        DispatchQueue::main().exec_async(move || {
            let centers = CENTERS.with_borrow(|c| c.clone().unwrap());
            for c in centers {
                // SAFETY: nothing goes along that could have the wrong type.
                unsafe { c.postNotificationName_object(&NSString::from_str(&name), None) };
            }
        });
    }
}
