//! The surface that the popup lies on. It covers the desktop below the bar, clear
//! as glass, for two reasons. A click beside the popup closes it, as with any menu.
//! And on desktops where the keyboard follows the mouse, the popup would lose the
//! keyboard as soon as the mouse left it.

use crate::{
    popup::{Popup, PopupEvent},
    theme::{POPUP_RADIUS, POPUP_WIDTH, SPACE_S, Theme},
};
use gpui::{
    Context, Entity, Window, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions,
    div,
    layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions},
    prelude::*,
};

pub(super) struct Sheet {
    popup: Entity<Popup>,
    /// Too faint to be seen, for having everything drawn once at the start.
    rehearsal: bool,
}

impl Sheet {
    pub(super) fn new(popup: Entity<Popup>, rehearsal: bool, cx: &mut Context<Self>) -> Self {
        cx.observe(&popup, |_, _, cx| cx.notify()).detach();
        Self { popup, rehearsal }
    }
}

impl Render for Sheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(cx);
        let room = window.viewport_size().height - SPACE_S * 2.;
        let height = self.popup.update(cx, |p, _| {
            p.set_max_height(room);
            p.height()
        });
        div()
            .size_full()
            .when(self.rehearsal, |d| d.opacity(0.002))
            .on_any_mouse_down(cx.listener(|me, _, _, cx| {
                me.popup.update(cx, |_, cx| cx.emit(PopupEvent::Close));
            }))
            .child(
                div()
                    .absolute()
                    .top(SPACE_S)
                    .right(SPACE_S)
                    .w(POPUP_WIDTH)
                    .h(height)
                    .rounded(POPUP_RADIUS)
                    .occlude()
                    .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
                    .child(self.popup.clone())
                    // On top of it, so that it takes no room.
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(POPUP_RADIUS)
                            .border_1()
                            .border_color(theme.line),
                    ),
            )
    }
}

pub(super) fn options(rehearsal: bool, focus: bool) -> WindowOptions {
    WindowOptions {
        // Nothing here has the desktop give it all there is.
        window_bounds: Some(WindowBounds::Windowed(Default::default())),
        titlebar: None,
        window_background: WindowBackgroundAppearance::Transparent,
        kind: WindowKind::LayerShell(LayerShellOptions {
            namespace: super::APP_ID.into(),
            layer: if rehearsal {
                Layer::Background
            } else {
                Layer::Overlay
            },
            anchor: Anchor::all(),
            keyboard_interactivity: if focus && !rehearsal {
                KeyboardInteractivity::OnDemand
            } else {
                KeyboardInteractivity::None
            },
            ..Default::default()
        }),
        ..Default::default()
    }
}
