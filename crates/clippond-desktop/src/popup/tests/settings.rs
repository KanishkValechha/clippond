//! The settings.

use super::*;

#[gpui::test]
fn the_name_is_edited_in_place(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    b.keys("cmd-,");
    assert_eq!(b.says("name"), "Studio");
    assert_eq!(
        b.tab_order(),
        ["back", "name", "at-login", "licences", "quit"]
    );
    b.asked();
    b.tab_to("name");
    b.keys("enter");
    assert_eq!(b.asked(), [], "nothing has changed");
    let set = |name: Option<&str>| Command::SetName {
        name: name.map(String::from),
    };
    b.keys("cmd-a");
    b.cx.simulate_input("Desk ");
    b.keys("enter");
    assert_eq!(b.asked(), [set(Some("Desk"))]);
    b.view(View {
        name: "Desk".into(),
        ..connected()
    });
    assert_eq!(b.says("name"), "Desk");
    // Leaving the field is enough. Nothing in it means the Mac's own name.
    b.keys("cmd-a backspace tab");
    assert_eq!(b.asked(), [set(None)]);
    b.view(View {
        name: "MacBook".into(),
        ..connected()
    });
    assert_eq!(b.says("name"), "MacBook");
    b.tab_to("name");
    b.keys("end");
    b.cx.simulate_input("!");
    b.show(false);
    assert_eq!(b.asked(), [set(Some("MacBook!"))]);
}

#[gpui::test]
fn open_at_login_is_what_macos_says(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    let nothing = Vec::<String>::new();
    b.keys("cmd-,");
    assert_eq!(b.node("at-login").unwrap().on, Some(false));
    assert_eq!(b.system.asked(), nothing);
    b.tab_to("at-login");
    b.keys("space");
    assert_eq!(b.system.asked(), ["at login: true"]);
    assert_eq!(b.node("at-login").unwrap().on, Some(true));
    // Changed in System Settings meanwhile.
    b.system.at_login.set(AtLogin::NeedsApproval);
    b.show(false);
    b.show(true);
    b.keys("cmd-,");
    assert_eq!(b.node("at-login").unwrap().on, Some(true));
    assert!(b.says("login-note").contains("allow"));
    b.tab_to("approve");
    b.keys("enter");
    assert_eq!(b.system.asked(), ["settings: LoginItems"]);
    // macOS refuses.
    b.system.at_login.set(AtLogin::Off);
    b.system.refuses.set(Some("No."));
    b.go(Page::Settings);
    b.tab_to("at-login");
    b.keys("space");
    assert_eq!(b.node("at-login").unwrap().on, Some(false));
    let note = b.node("login-note").unwrap();
    assert!(note.live && note.value == "No.");
    // Nothing to press where it can't work.
    b.system.at_login.set(AtLogin::Unavailable("Move it."));
    b.go(Page::Settings);
    assert!(b.node("at-login").is_none());
    assert_eq!(b.says("login-note"), "Move it.");
    b.system.asked();
    // And nobody has to touch it to get through the first run.
    b.go(Page::Home);
    b.view(offering());
    b.system.at_login.set(AtLogin::Off);
    b.view(connected());
    assert_eq!(b.node("at-login").unwrap().on, Some(false));
    assert_eq!(b.system.asked(), nothing);
}

#[gpui::test]
fn the_licences_open_in_another_app(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    b.keys("cmd-,");
    b.tab_to("licences");
    b.keys("enter");
    assert_eq!(b.system.asked(), ["open: LICENCES.txt"]);
    assert_eq!(b.said.take(), [PopupEvent::Close]);
    // A program that was only built has none to show.
    b.system.licences.set(false);
    b.go(Page::Settings);
    assert!(b.node("licences").is_none());
}

#[gpui::test]
fn escape_takes_back_a_name(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    b.keys("cmd-,");
    b.tab_to("name");
    b.cx.simulate_input("x");
    b.asked();
    b.keys("escape");
    assert_eq!((b.says("name"), b.said.take()), ("Studio".into(), vec![]));
    b.keys("escape");
    assert_eq!(b.said.take(), [PopupEvent::Close]);
    b.show(false);
    assert!(
        !b.asked()
            .iter()
            .any(|c| matches!(c, Command::SetName { .. }))
    );
}
