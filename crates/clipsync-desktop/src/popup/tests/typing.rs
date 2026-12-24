//! Typing and editing in the fields.

use super::*;

#[gpui::test]
fn typing_in_a_field(cx: &mut TestAppContext) {
    let mut b = bench(cx, offering());
    b.go(Page::Join(None));
    b.cx.simulate_input("one two");
    b.keys("alt-backspace");
    assert_eq!(b.says("link"), "one ");
    b.keys("cmd-left delete right shift-right backspace");
    b.cx.simulate_input("é");
    assert_eq!(b.says("link"), "né ");
    b.keys("cmd-a");
    b.cx.simulate_input("x");
    assert_eq!(b.says("link"), "x");
    b.keys("cmd-v");
    assert_eq!(b.says("link"), "x");
    assert_eq!(b.says("wrong"), "There is no text to paste.");
    b.clipboard.set_access(Access::Denied);
    b.keys("cmd-v");
    assert!(
        b.says("wrong")
            .starts_with("macOS doesn't let Clip Sync paste.")
    );
}

#[gpui::test]
fn editing_as_everywhere_on_the_mac(cx: &mut TestAppContext) {
    let mut b = bench(cx, offering());
    b.go(Page::Join(None));
    b.cx.simulate_input("one two three");
    // What was typed in one go is undone in one go.
    b.keys("cmd-z");
    assert_eq!(b.node("link").unwrap().value, "");
    b.keys("cmd-shift-z");
    assert_eq!(b.says("link"), "one two three");
    b.keys("alt-shift-left cmd-c");
    assert_eq!(b.clipboard.contents().as_text(), Some("three"));
    b.keys("alt-left alt-shift-left cmd-x");
    assert_eq!(b.clipboard.contents().as_text(), Some("one "));
    assert_eq!(b.says("link"), "two three");
    b.keys("ctrl-e cmd-v");
    assert_eq!(b.says("link"), "two threeone ");
    b.keys("cmd-z cmd-z");
    assert_eq!(b.says("link"), "one two three");
    b.keys("ctrl-a alt-shift-right backspace");
    assert_eq!(b.says("link"), " two three");
    b.keys("alt-right ctrl-k");
    assert_eq!(b.says("link"), " two");
    b.keys("cmd-backspace");
    assert_eq!(b.node("link").unwrap().value, "");
    // Nothing brings back a code once it is used.
    b.view(View {
        attempt: Some(PairingAttempt::Paired {
            device: DeviceId([2; 32]),
            name: "Phone".into(),
        }),
        ..connected()
    });
    b.go(Page::Join(None));
    b.keys("cmd-z");
    assert_eq!(b.node("link").unwrap().value, "");
}

#[gpui::test]
fn two_clicks_take_a_word_and_three_take_all(cx: &mut TestAppContext) {
    let mut b = bench(cx, offering());
    b.go(Page::Join(None));
    b.cx.simulate_input("one two three");
    let place = b.focused_bounds().unwrap();
    // On the first word.
    let position = point(place.left() + px(16.), place.center().y);
    for (click_count, taken) in [(2, "one"), (3, "one two three")] {
        let (button, modifiers) = (MouseButton::Left, Modifiers::default());
        b.cx.simulate_event(MouseDownEvent {
            button,
            position,
            modifiers,
            click_count,
            first_mouse: false,
        });
        b.cx.simulate_event(MouseUpEvent {
            button,
            position,
            modifiers,
            click_count,
        });
        b.keys("cmd-c");
        assert_eq!(b.clipboard.contents().as_text(), Some(taken));
    }
}
