//! The icon in the menu bar.
//!
//! This is `NSStatusItem` itself and not the `tray-icon` crate. That crate puts
//! its own view over the button, so a press by VoiceOver never reaches it, and it
//! gives the icon's place only in pixels of one screen. A plain button has both.

use super::panel::Anchor;
use block2::RcBlock;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained,
    runtime::AnyObject, sel,
};
use objc2_app_kit::{
    NSAccessibility, NSApplication, NSBezierPath, NSColor, NSEvent, NSEventMask,
    NSEventModifierFlags, NSEventType, NSImage, NSMenu, NSMenuItem, NSScreen, NSStatusBar,
    NSStatusItem, NSVariableStatusItemLength, NSWindowOcclusionState,
};
use objc2_foundation::{NSObject, NSPoint, NSProcessInfo, NSRect, NSSize, NSString};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MenuBarEvent {
    /// The icon itself. `at` is when, in seconds since the computer started.
    Icon {
        at: f64,
        anchor: Option<Anchor>,
    },
    Pair,
    Pause,
    Settings,
    Quit,
}

struct Ivars {
    pressed: Box<dyn Fn(MenuBarEvent)>,
    item: Retained<NSStatusItem>,
    menu: Retained<NSMenu>,
}

define_class!(
    // SAFETY: NSObject has no rules for its subclasses, and there is no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    struct Target;

    impl Target {
        #[unsafe(method(icon:))]
        fn icon(&self, _: &AnyObject) {
            let mtm = self.mtm();
            let Ivars { pressed, item, menu } = self.ivars();
            let event = NSApplication::sharedApplication(mtm).currentEvent();
            if event.as_deref().is_some_and(wants_menu) {
                // The way to show a menu below the icon only now and then. It
                // returns when the menu has closed.
                item.setMenu(Some(menu));
                if let Some(button) = item.button(mtm) {
                    // SAFETY: no sender is needed.
                    unsafe { button.performClick(None) };
                }
                item.setMenu(None);
                return;
            }
            let at = when(event.as_deref());
            pressed(MenuBarEvent::Icon { at, anchor: find_anchor(item, mtm) });
        }
        #[unsafe(method(pair:))]
        fn pair(&self, _: &AnyObject) {
            (self.ivars().pressed)(MenuBarEvent::Pair);
        }
        #[unsafe(method(pause:))]
        fn pause(&self, _: &AnyObject) {
            (self.ivars().pressed)(MenuBarEvent::Pause);
        }
        #[unsafe(method(settings:))]
        fn settings(&self, _: &AnyObject) {
            (self.ivars().pressed)(MenuBarEvent::Settings);
        }
        #[unsafe(method(quit:))]
        fn quit(&self, _: &AnyObject) {
            (self.ivars().pressed)(MenuBarEvent::Quit);
        }
    }
);

fn is_mouse_down(e: &NSEvent) -> bool {
    matches!(
        e.r#type(),
        NSEventType::LeftMouseDown | NSEventType::RightMouseDown
    )
}

fn wants_menu(e: &NSEvent) -> bool {
    e.r#type() == NSEventType::RightMouseDown
        || (is_mouse_down(e) && e.modifierFlags().contains(NSEventModifierFlags::Control))
}

/// The time of the click, or now if this came from VoiceOver.
fn when(event: Option<&NSEvent>) -> f64 {
    let click = event.filter(|e| is_mouse_down(e)).map(NSEvent::timestamp);
    click.unwrap_or_else(uptime)
}

/// The clock that events carry.
pub fn uptime() -> f64 {
    NSProcessInfo::processInfo().systemUptime()
}

pub struct MenuBarIcon {
    target: Retained<Target>,
    pause: Retained<NSMenuItem>,
    mtm: MainThreadMarker,
}

impl MenuBarIcon {
    /// `pressed` is called on the main thread from inside AppKit.
    pub fn new(mtm: MainThreadMarker, pressed: impl Fn(MenuBarEvent) + 'static) -> Self {
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        let menu = NSMenu::new(mtm);
        let ivars = Ivars {
            pressed: Box::new(pressed),
            item: item.clone(),
            menu: menu.clone(),
        };
        let target = Target::alloc(mtm).set_ivars(ivars);
        // SAFETY: `init` is NSObject's designated initialiser.
        let target: Retained<Target> = unsafe { msg_send![super(target), init] };
        if let Some(button) = item.button(mtm) {
            button.setImage(Some(&picture()));
            // SAFETY: the target answers this selector and lives as long as `item`.
            unsafe {
                button.setTarget(Some(&target));
                button.setAction(Some(sel!(icon:)));
            }
            // As menus do, so that the popup is there before the finger is up.
            button.sendActionOn(NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown);
            button.setAccessibilityLabel(Some(&NSString::from_str("Clip Sync")));
        }
        let add = |title: &str, action, key: &str| {
            let (title, key) = (NSString::from_str(title), NSString::from_str(key));
            // SAFETY: the target answers each of these and outlives the menu.
            let entry = unsafe {
                let e = NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &title,
                    Some(action),
                    &key,
                );
                e.setTarget(Some(&target));
                e
            };
            menu.addItem(&entry);
            entry
        };
        add("Pair a Device…", sel!(pair:), "");
        let pause = add("Pause", sel!(pause:), "");
        add("Settings…", sel!(settings:), ",");
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        add("Quit Clip Sync", sel!(quit:), "q");
        Self { target, pause, mtm }
    }

    pub fn update(&self, paused: bool, status: &str) {
        let title = if paused { "Resume" } else { "Pause" };
        self.pause.setTitle(&NSString::from_str(title));
        if let Some(button) = self.target.ivars().item.button(self.mtm) {
            button.setAppearsDisabled(paused);
            let status = NSString::from_str(status);
            button.setToolTip(Some(&status));
            button.setAccessibilityHelp(Some(&status));
        }
    }

    /// Presses the button the way VoiceOver does, without any event.
    pub fn press(&self) -> bool {
        self.target
            .ivars()
            .item
            .button(self.mtm)
            .is_some_and(|b| b.accessibilityPerformPress())
    }

    /// What macOS does with the app when it is asked to quit it.
    pub fn quit_app(&self) {
        NSApplication::sharedApplication(self.mtm).terminate(None);
    }

    /// A click, given straight to the button and not posted to the system. The
    /// button waits for the finger to go up again, so that comes first.
    pub fn click(&self) {
        let Some(button) = self.target.ivars().item.button(self.mtm) else {
            return;
        };
        let Some(window) = button.window() else {
            return;
        };
        let app = NSApplication::sharedApplication(self.mtm);
        let middle = NSPoint::new(
            button.bounds().size.width / 2.,
            button.bounds().size.height / 2.,
        );
        let event = |kind| {
            NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                kind,
                button.convertPoint_toView(middle, None),
                NSEventModifierFlags::empty(),
                uptime(),
                window.windowNumber(),
                None,
                0,
                1,
                1.,
            )
        };
        if let (Some(down), Some(up)) = (
            event(NSEventType::LeftMouseDown),
            event(NSEventType::LeftMouseUp),
        ) {
            app.postEvent_atStart(&up, true);
            app.postEvent_atStart(&down, true);
        }
    }

    /// What VoiceOver says about it.
    pub fn spoken(&self) -> Option<[Option<String>; 3]> {
        self.target
            .ivars()
            .item
            .button(self.mtm)
            .map(|b| super::screen_reader::icon(&b))
    }

    /// Whether it has its place in the menu bar and can be seen there.
    pub fn visible(&self) -> bool {
        let button = self.target.ivars().item.button(self.mtm);
        let Some(window) = button.and_then(|b| b.window()) else {
            return false;
        };
        window
            .occlusionState()
            .contains(NSWindowOcclusionState::Visible)
            && window.frame().size.height > 0.
            && window.screen().is_some()
    }

    pub fn anchor(&self) -> Option<Anchor> {
        find_anchor(&self.target.ivars().item, self.mtm)
    }
}

/// Where the popup belongs. There may be an icon on every screen, and AppKit
/// answers for one of them, so a click elsewhere counts for more.
fn find_anchor(item: &NSStatusItem, mtm: MainThreadMarker) -> Option<Anchor> {
    let button = item.button(mtm)?;
    let window = button.window()?;
    let rect = window.convertRectToScreen(button.convertRect_toView(button.bounds(), None));
    let event = NSApplication::sharedApplication(mtm).currentEvent();
    let mouse = event
        .filter(|e| is_mouse_down(e))
        .map(|_| NSEvent::mouseLocation());
    let screens = NSScreen::screens(mtm);
    let screens: Vec<_> = screens
        .iter()
        .map(|s| (s.frame(), s.visibleFrame().origin.y))
        .collect();
    anchor(rect, mouse, &screens)
}

fn contains(r: &NSRect, p: NSPoint) -> bool {
    (r.origin.x..=r.origin.x + r.size.width).contains(&p.x)
        && (r.origin.y..=r.origin.y + r.size.height).contains(&p.y)
}

/// `screens` are their frames, each with the lowest place for a window there.
fn anchor(icon: NSRect, mouse: Option<NSPoint>, screens: &[(NSRect, f64)]) -> Option<Anchor> {
    let middle = NSPoint::new(
        icon.origin.x + icon.size.width / 2.,
        icon.origin.y + icon.size.height / 2.,
    );
    // The same distance below the top as on the screen AppKit told us about.
    let home = screens
        .iter()
        .find(|s| contains(&s.0, middle))
        .or(screens.first())?;
    let bar = home.0.origin.y + home.0.size.height - icon.origin.y;
    let ((screen, bottom), x) = match mouse {
        Some(m) if !contains(&icon, m) => {
            let there = screens.iter().find(|s| contains(&s.0, m));
            (*there.unwrap_or(home), m.x)
        }
        _ => (*home, middle.x),
    };
    let (left, right) = (screen.origin.x, screen.origin.x + screen.size.width);
    Some(Anchor {
        x,
        y: screen.origin.y + screen.size.height - bar,
        left,
        right,
        bottom,
    })
}

/// Two cards, the front one full and the back one an outline: the same clip in
/// two places. A template, so macOS gives it the colour of the menu bar.
fn picture() -> Retained<NSImage> {
    let draw = RcBlock::new(|_: NSRect| {
        let card = |x, y, w, h, r| {
            let rect = NSRect::new(NSPoint::new(x, y), NSSize::new(w, h));
            NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, r, r)
        };
        NSColor::blackColor().set();
        let back = card(2.75, 5.75, 8.5, 9.5, 2.);
        back.setLineWidth(1.5);
        back.stroke();
        if let Some(context) = objc2_app_kit::NSGraphicsContext::currentContext() {
            // A gap keeps the two apart.
            context.setCompositingOperation(objc2_app_kit::NSCompositingOperation::Clear);
            card(5.5, 1.5, 11., 12., 3.).fill();
            context.setCompositingOperation(objc2_app_kit::NSCompositingOperation::SourceOver);
        }
        card(7., 3., 8., 9., 1.75).fill();
        true.into()
    });
    let image = NSImage::imageWithSize_flipped_drawingHandler(NSSize::new(18., 18.), false, &draw);
    image.setTemplate(true);
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
        NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
    }

    #[test]
    fn hangs_below_the_icon_that_was_clicked() {
        let screens = [
            (rect(0., 0., 1440., 900.), 70.),
            (rect(1440., 200., 2560., 1440.), 200.),
        ];
        let icon = rect(1000., 870., 24., 30.);
        // By VoiceOver, or with the mouse on that icon.
        let here = Anchor {
            x: 1012.,
            y: 870.,
            left: 0.,
            right: 1440.,
            bottom: 70.,
        };
        assert_eq!(anchor(icon, None, &screens), Some(here));
        assert_eq!(
            anchor(icon, Some(NSPoint::new(1005., 880.)), &screens),
            Some(here)
        );
        // On the other screen's icon.
        let there = Anchor {
            x: 3500.,
            y: 1610.,
            left: 1440.,
            right: 4000.,
            bottom: 200.,
        };
        assert_eq!(
            anchor(icon, Some(NSPoint::new(3500., 1625.)), &screens),
            Some(there)
        );
        assert_eq!(anchor(icon, None, &[]), None);
    }
}
