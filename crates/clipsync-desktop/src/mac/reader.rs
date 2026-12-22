//! Reads and works the popup the way VoiceOver does, from inside the process,
//! where it needs no permission. For `--by-accessibility`, which tests use.

use super::panel::Panel;
use objc2::{
    msg_send,
    rc::Retained,
    runtime::{AnyObject, Sel},
    sel,
};
use objc2_app_kit::{NSAccessibility, NSStatusBarButton};
use objc2_foundation::{NSArray, NSRect, NSString};
use serde::Serialize;

#[derive(Serialize)]
pub struct Element {
    /// How deep it sits. The popup's own group is 0.
    depth: usize,
    role: Option<String>,
    subrole: Option<String>,
    label: Option<String>,
    value: Option<String>,
    can_press: bool,
    can_focus: bool,
    focused: bool,
    enabled: bool,
    has_place: bool,
}

type Object = Retained<AnyObject>;

/// Every element in the order in which VoiceOver walks through them.
pub fn read(panel: &Panel) -> Vec<Element> {
    all(panel)
        .into_iter()
        .map(|(depth, o)| describe(depth, &o))
        .collect()
}

pub fn press(panel: &Panel, label: &str) -> bool {
    find(panel, label)
        .filter(|o| allows(o, sel!(accessibilityPerformPress)))
        // SAFETY: AppKit's own signature, and the element says it can.
        .is_some_and(|o| unsafe { msg_send![&o, accessibilityPerformPress] })
}

pub fn focus(panel: &Panel, label: &str) -> bool {
    let found = find(panel, label).filter(|o| allows(o, sel!(setAccessibilityFocused:)));
    if let Some(o) = &found {
        // SAFETY: as above.
        unsafe { msg_send![o, setAccessibilityFocused: true] }
    }
    found.is_some()
}

pub fn enter(panel: &Panel, label: &str, text: &str) -> bool {
    let found = find(panel, label).filter(|o| allows(o, sel!(setAccessibilityValue:)));
    if let Some(o) = &found {
        let text = NSString::from_str(text);
        // SAFETY: as above, and the value of a text field is a string.
        unsafe { msg_send![o, setAccessibilityValue: &*text] }
    }
    found.is_some()
}

fn find(panel: &Panel, wanted: &str) -> Option<Object> {
    let mut all = all(panel).into_iter().map(|(_, o)| o);
    all.find(|o| label(o).is_some_and(|l| l == wanted))
}

fn all(panel: &Panel) -> Vec<(usize, Object)> {
    let mut found = Vec::new();
    if let Some(content) = panel.window.contentView() {
        // SAFETY: AppKit's own signature.
        walk(
            unsafe { msg_send![&content, accessibilityChildren] },
            0,
            &mut found,
        );
    }
    found
}

fn walk(children: Option<Retained<NSArray>>, depth: usize, found: &mut Vec<(usize, Object)>) {
    for o in children.iter().flatten() {
        // SAFETY: every element answers this, with an array or nothing.
        let below: Option<Retained<NSArray>> = unsafe { msg_send![&o, accessibilityChildren] };
        found.push((depth, o));
        walk(below, depth + 1, found);
    }
}

fn describe(depth: usize, o: &AnyObject) -> Element {
    // SAFETY: AppKit's own signatures, which every element answers.
    let (focused, enabled, frame): (bool, bool, NSRect) = unsafe {
        (
            msg_send![o, isAccessibilityFocused],
            msg_send![o, isAccessibilityEnabled],
            msg_send![o, accessibilityFrame],
        )
    };
    Element {
        depth,
        role: string(o, sel!(accessibilityRole)),
        subrole: string(o, sel!(accessibilitySubrole)),
        label: label(o),
        value: string(o, sel!(accessibilityValue)),
        can_press: allows(o, sel!(accessibilityPerformPress)),
        can_focus: allows(o, sel!(setAccessibilityFocused:)),
        focused,
        enabled,
        has_place: frame.size.width > 0. && frame.size.height > 0.,
    }
}

fn allows(o: &AnyObject, what: Sel) -> bool {
    // SAFETY: AppKit's own signature, which every element answers.
    unsafe { msg_send![o, isAccessibilitySelectorAllowed: what] }
}

/// AccessKit gives it to macOS as the title. VoiceOver reads either.
fn label(o: &AnyObject) -> Option<String> {
    string(o, sel!(accessibilityTitle)).or_else(|| string(o, sel!(accessibilityLabel)))
}

/// Values can be numbers too, and those are written out.
fn string(o: &AnyObject, what: Sel) -> Option<String> {
    // SAFETY: only asked with selectors that take nothing and return an object,
    // and every object has a description.
    unsafe {
        let value: Option<Object> = msg_send![o, performSelector: what];
        let text: Retained<NSString> = msg_send![&value?, description];
        Some(text.to_string())
    }
}

/// The label of what has the focus, as the window tells it.
pub fn focused(panel: &Panel) -> Option<String> {
    let content = panel.window.contentView()?;
    // SAFETY: AppKit's own signature.
    let o: Option<Object> = unsafe { msg_send![&content, accessibilityFocusedUIElement] };
    label(&*o?)
}

/// The role, the label and the help of the menu bar icon.
pub fn icon(button: &NSStatusBarButton) -> [Option<String>; 3] {
    let text = |s: Option<Retained<NSString>>| s.map(|s| s.to_string());
    [
        text(button.accessibilityRole()),
        text(button.accessibilityLabel()),
        text(button.accessibilityHelp()),
    ]
}
