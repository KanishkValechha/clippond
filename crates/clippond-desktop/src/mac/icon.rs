//! The icon in the menu bar.
//!
//! This is `NSStatusItem` itself and not the `tray-icon` crate. That crate puts
//! its own view over the button, so a press by VoiceOver never reaches it, and it
//! gives the icon's place only in pixels of one screen. A plain button has both.

use super::{notifications, panel::Anchor};
use crate::popup::Status;
use block2::RcBlock;
use gpui::{AsyncApp, FutureExt};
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
use std::time::Duration;

/// How long the app waits for macOS to put the icon in its place. It takes about a
/// tenth of a second, but an icon may never get one, and the popup has to open.
const PLACE_LIMIT: Duration = Duration::from_secs(1);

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
            button.setImage(Some(&picture(false)));
            // SAFETY: the target answers this selector and lives as long as `item`.
            unsafe {
                button.setTarget(Some(&target));
                button.setAction(Some(sel!(icon:)));
            }
            // As menus do, so that the popup is there before the finger is up.
            button.sendActionOn(NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown);
            button.setAccessibilityLabel(Some(&NSString::from_str("Clippond")));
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
        add("Quit Clippond", sel!(quit:), "q");
        Self { target, pause, mtm }
    }

    pub fn update(&self, status: &Status) {
        let title = if status.paused { "Resume" } else { "Pause" };
        self.pause.setTitle(&NSString::from_str(title));
        if let Some(button) = self.target.ivars().item.button(self.mtm) {
            button.setAppearsDisabled(status.paused);
            button.setImage(Some(&picture(status.has_news)));
            let status = NSString::from_str(&status.words);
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

    /// The window around the icon is as high as the menu bar.
    pub fn bar_height(&self) -> Option<f64> {
        let button = self.target.ivars().item.button(self.mtm)?;
        Some(button.window()?.frame().size.height)
    }

    pub fn anchor(&self) -> Option<Anchor> {
        find_anchor(&self.target.ivars().item, self.mtm)
    }

    /// Waits until macOS has put a new icon in its place. Before that nobody can
    /// tell where the popup belongs.
    pub async fn placed(&self, cx: &AsyncApp) {
        let (tell, mut moves) = tokio::sync::mpsc::unbounded_channel();
        notifications::on_window_moves(move || {
            let _ = tell.send(());
        });
        let placed = async {
            while !self.has_place() {
                moves.recv().await;
            }
        };
        let limited = placed.with_timeout(PLACE_LIMIT, cx.background_executor());
        let _ = limited.await;
    }

    fn has_place(&self) -> bool {
        let button = self.target.ivars().item.button(self.mtm);
        let window = button.and_then(|b| b.window());
        let screens = NSScreen::screens(self.mtm);
        let screens: Vec<_> = screens.iter().map(|s| s.frame()).collect();
        window.is_some_and(|w| is_place(w.frame(), &screens))
    }
}

/// Whether the window around an icon looks as if it had arrived. On its way it has no
/// height, is at 0, where the Apple menu is, or hangs too low. A hidden menu bar is
/// above its screen.
fn is_place(window: NSRect, screens: &[NSRect]) -> bool {
    let top = NSPoint::new(window.origin.x, window.origin.y + window.size.height);
    let too_low =
        |s: &NSRect| contains(s, top) && s.origin.y < top.y && top.y < s.origin.y + s.size.height;
    window.size.height > 0. && window.origin.x != 0. && !screens.iter().any(too_low)
}

/// Where the popup belongs. There may be an icon on every screen, and AppKit
/// answers for one of them, so a click elsewhere counts for more.
fn find_anchor(item: &NSStatusItem, mtm: MainThreadMarker) -> Option<Anchor> {
    let button = item.button(mtm)?;
    let window = button.window()?;
    let inside = button.convertRect_toView(button.bounds(), None);
    let event = NSApplication::sharedApplication(mtm).currentEvent();
    let mouse = event
        .filter(|e| is_mouse_down(e))
        .map(|_| NSEvent::mouseLocation());
    let screens = NSScreen::screens(mtm);
    let screens: Vec<_> = screens
        .iter()
        .map(|s| (s.frame(), s.visibleFrame().origin.y))
        .collect();
    anchor(window.frame(), inside, mouse, &screens)
}

fn contains(r: &NSRect, p: NSPoint) -> bool {
    (r.origin.x..=r.origin.x + r.size.width).contains(&p.x)
        && (r.origin.y..=r.origin.y + r.size.height).contains(&p.y)
}

/// `window` is the one around the icon, and `inside` is where the icon is in it.
/// `screens` are their frames, each with the lowest place for a window there.
fn anchor(
    window: NSRect,
    inside: NSRect,
    mouse: Option<NSPoint>,
    screens: &[(NSRect, f64)],
) -> Option<Anchor> {
    let corner = NSPoint::new(
        window.origin.x + inside.origin.x,
        window.origin.y + inside.origin.y,
    );
    let icon = NSRect::new(corner, inside.size);
    // The same on every screen. Not from where the window is, because that can still
    // be on its way.
    let bar = window.size.height - inside.origin.y;
    let middle = NSPoint::new(
        icon.origin.x + icon.size.width / 2.,
        icon.origin.y + icon.size.height / 2.,
    );
    let home = screens
        .iter()
        .find(|s| contains(&s.0, middle))
        .or(screens.first())?;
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
/// two places. A template, so macOS gives it the colour of the menu bar. A `dot`
/// says that there is something new.
fn picture(dot: bool) -> Retained<NSImage> {
    let draw = RcBlock::new(move |_: NSRect| {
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
        if dot {
            // In the corner where the cards leave room.
            card(12.5, 12.5, 5., 5., 2.5).fill();
        }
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
        let window = rect(1000., 862., 24., 38.);
        let inside = rect(0., 8., 24., 22.);
        // By VoiceOver, or with the mouse on that icon.
        let here = Anchor {
            x: 1012.,
            y: 870.,
            left: 0.,
            right: 1440.,
            bottom: 70.,
        };
        assert_eq!(anchor(window, inside, None, &screens), Some(here));
        assert_eq!(
            anchor(window, inside, Some(NSPoint::new(1005., 880.)), &screens),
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
            anchor(window, inside, Some(NSPoint::new(3500., 1625.)), &screens),
            Some(there)
        );
        assert_eq!(anchor(window, inside, None, &[]), None);
    }

    /// What macOS 27 did with the window of a new icon, on a screen below another.
    #[test]
    fn waits_for_an_icon_that_is_on_its_way() {
        let screens = [rect(0., 0., 1710., 1112.), rect(-400., 1112., 2560., 1440.)];
        for on_its_way in [
            rect(0., 0., 34., 0.),
            rect(0., -38., 34., 38.),
            rect(0., 1074., 34., 38.),
            rect(1082., 1074., 34., 0.),
            rect(1082., 1036., 34., 38.),
            rect(1082., 1055., 34., 38.),
        ] {
            assert!(!is_place(on_its_way, &screens), "{on_its_way:?}");
        }
        assert!(is_place(rect(1082., 1074., 34., 38.), &screens));
        assert!(is_place(rect(1404., 2514., 34., 38.), &screens));
        // Hidden above the only screen.
        assert!(is_place(rect(1082., 1112., 34., 38.), &screens[..1]));
    }

    /// The same windows, with the icon in them. The last one is where it stays.
    #[test]
    fn has_room_for_the_popup_wherever_the_icon_is() {
        let screens = [(rect(0., 0., 1710., 1112.), 0.)];
        let inside = rect(0., 8., 34., 22.);
        for y in [-38., 1036., 1055., 1074.] {
            let found = anchor(rect(1082., y, 34., 38.), inside, None, &screens).unwrap();
            assert_eq!((found.x, found.y, found.room()), (1099., 1082., 1070.));
        }
    }
}
