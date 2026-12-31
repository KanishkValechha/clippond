//! Drawing the popup into an image, though no window appears.

use super::*;
use gpui::{HeadlessAppContext, WindowHandle};

/// A context that draws, though no window appears.
pub(super) fn drawing() -> HeadlessAppContext {
    #[cfg(target_os = "macos")]
    let text = Arc::new(gpui_platform_apple::AppleTextSystem::new());
    #[cfg(target_os = "linux")]
    let text = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("sans-serif"));
    let cx = HeadlessAppContext::with_platform(text, Arc::new(()), || {
        gpui_platform::current_headless_renderer()
    });
    #[cfg(target_os = "linux")]
    let cx = {
        let mut cx = cx;
        cx.update(|cx| crate::linux::look::choose_font(None, cx));
        cx
    };
    cx
}

#[derive(Clone)]
pub(super) struct Scene {
    pub(super) view: View,
    pub(super) page: Page,
    pub(super) typed: Option<(&'static str, &'static str)>,
    pub(super) keys: &'static str,
    pub(super) room: Option<f32>,
    pub(super) at_login: AtLogin,
    pub(super) arrived: Option<Direction>,
    pub(super) open_link: Option<&'static str>,
    /// What there was before `view`, if it was something else.
    pub(super) before: Option<View>,
    /// How far an update is.
    pub(super) update: Option<updates::Stage>,
}

pub(super) fn scene(view: View) -> Scene {
    Scene {
        view,
        page: Page::Home,
        typed: None,
        keys: "",
        room: None,
        at_login: AtLogin::Off,
        arrived: None,
        open_link: None,
        before: None,
        update: None,
    }
}

/// Draws it the way the display would, at two pixels a point.
pub(super) fn draw(cx: &mut HeadlessAppContext, s: &Scene, theme: Theme) -> image::RgbaImage {
    cx.update(|cx| {
        cx.set_global(theme);
        cx.bind_keys(keys());
    });
    let make = |cx: &mut HeadlessAppContext, height: f32| -> WindowHandle<Popup> {
        let window = cx
            .open_window(size(POPUP_WIDTH, px(height)), |window, cx| {
                cx.new(|cx| {
                    let mut popup = Popup::new(Rc::new(|| NOW), cx);
                    popup.attach(window, cx);
                    popup
                })
            })
            .unwrap();
        cx.simulate_window_scale_factor_change(window.into(), 2.);
        let s = s.clone();
        cx.update(|cx| {
            window.update(cx, |p, window, cx| {
                let (engine, by_hand) = (FakeEngine::default(), FakeClipboard::new());
                let system = FakeSystem::new(None);
                system.at_login.set(s.at_login);
                p.started(
                    Rc::new(engine),
                    Arc::new(by_hand),
                    Rc::new(system),
                    Arc::new(s.before.unwrap_or(s.view.clone())),
                    cx,
                );
                if let Some(room) = s.room {
                    p.set_max_height(px(room));
                }
                p.set_shown(true, &mut *window, cx);
                p.go(s.page, &mut *window, cx);
                p.set_view(Arc::new(s.view), &mut *window, cx);
                if let Some(direction) = s.arrived {
                    p.clip_delivered(DeviceId([2; 32]), direction, cx);
                }
                if let Some(stage) = s.update {
                    p.use_updates(stage.pose(NOW, cx), cx);
                }
                if let Some(link) = s.open_link {
                    p.opened_link(link.into(), window, cx);
                }
                if let Some((link, code)) = s.typed {
                    p.link.update(cx, |f, cx| f.set_text(link, cx));
                    p.code.update(cx, |f, cx| f.set_text(code, cx));
                }
            })
        })
        .unwrap();
        let redraw = |cx: &mut HeadlessAppContext| {
            cx.run_until_parked();
            cx.update_window(window.into(), |_, w, cx| w.draw(cx).clear(cx))
                .unwrap();
        };
        redraw(cx);
        for key in s.keys.split_whitespace() {
            let keystroke = Keystroke::parse(key).unwrap();
            cx.update_window(window.into(), |_, w, cx| {
                w.dispatch_keystroke(keystroke.clone(), cx);
                w.dispatch_event(gpui::PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
            })
            .unwrap();
            redraw(cx);
            redraw(cx);
        }
        window
    };
    let window = make(cx, 480.);
    let height = cx.update(|cx| window.read(cx).unwrap().height());
    let window = make(cx, height.into());
    cx.capture_screenshot(window.into()).unwrap()
}

/// How many pixels differ inside of an area given in points.
pub(super) fn differ(
    a: &image::RgbaImage,
    b: &image::RgbaImage,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
) -> usize {
    let mut n = 0;
    for x in (x * 2.) as u32..((x + w) * 2.) as u32 {
        for y in (y * 2.) as u32..((y + h) * 2.) as u32 {
            n += usize::from(a.get_pixel(x, y) != b.get_pixel(x, y));
        }
    }
    n
}
