//! What there is to see, made once at the start: the icon, and the popup in its
//! hidden panel.

use super::{Message, Sender, ui::Ui};
use crate::{
    by_accessibility, field,
    mac::{colours, icon::MenuBarIcon, notifications, panel::Panel},
    measure,
    options::Options,
    popup::{self, Popup, PopupEvent},
    theme::POPUP_WIDTH,
};
use gpui::{
    App, AsyncApp, Bounds, WindowAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions,
    prelude::*, px, size,
};
use objc2::MainThreadMarker;
use std::{rc::Rc, time::Duration};

/// Enough for a few pictures at 60 a second.
const REHEARSAL: Duration = Duration::from_millis(50);

fn mtm() -> MainThreadMarker {
    MainThreadMarker::new().expect("GPUI runs on the main thread")
}

fn set_theme(cx: &mut App) {
    let dark = matches!(
        cx.window_appearance(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    );
    cx.set_global(colours::theme(mtm(), dark));
    cx.refresh_windows();
}

/// The icon first, because that is what people wait for. Then the popup, hidden,
/// so that the first click finds fonts, shaders and layout done.
pub(super) fn open(o: &Options, tell: Sender, cx: &mut App) -> gpui::Task<Option<Ui>> {
    let send = tell.clone();
    let icon = Rc::new(MenuBarIcon::new(mtm(), move |p| {
        drop(send.send(Message::MenuBar(p)))
    }));
    let (focus, clear, measured) = (o.focus, o.by_accessibility, o.measure.is_some());
    cx.bind_keys(popup::keys());
    cx.bind_keys(field::keys());
    cx.spawn(async move |cx| {
        if measured {
            let icon = icon.clone();
            cx.spawn(async move |cx| measure::started(&icon, cx).await)
                .detach();
        }
        // Lets the run loop come around, which is when the icon appears.
        cx.background_executor()
            .timer(Duration::from_millis(1))
            .await;
        cx.update(set_theme);
        let popup = open_popup(&tell, cx).await?;
        let panel = popup.update(cx, |_, window, _| Panel::of(window)).ok()??;
        // The first picture that goes to the display takes much longer than the
        // others. So here is one that nobody can see.
        panel.show(panel.window.frame(), 0., false);
        cx.background_executor().timer(REHEARSAL).await;
        panel.hide();
        let changed = cx.clone();
        colours::on_change(move || {
            changed.spawn(async |cx| cx.update(set_theme)).detach();
        });
        let send = tell.clone();
        notifications::on_displays_change(move || drop(send.send(Message::Displays)));
        if clear {
            let (icon, panel, send) = (icon.clone(), panel.clone(), tell.clone());
            let tell = move |m| drop(send.send(m));
            cx.spawn(async move |cx| by_accessibility::run(&icon, &panel, tell, cx).await)
                .detach();
        }
        Some(Ui {
            icon,
            panel,
            popup,
            running: None,
            shown: false,
            lost_focus_at: 0.,
            fades: Rc::default(),
            focus,
            clear,
            height: 0.,
            status: Default::default(),
            tell,
        })
    })
}

async fn open_popup(tell: &Sender, cx: &mut AsyncApp) -> Option<WindowHandle<Popup>> {
    let send = tell.clone();
    let window = cx.update(|cx| {
        cx.open_window(hidden_window(), move |window, cx| {
            let popup = cx.new(|cx| Popup::new(popup::system_clock(), window, cx));
            let to = send.clone();
            cx.subscribe(&popup, move |_, event: &PopupEvent, _| {
                drop(to.send(Message::Popup(*event)))
            })
            .detach();
            let to = send.clone();
            cx.observe(&popup, move |_, _| drop(to.send(Message::Changed)))
                .detach();
            popup.update(cx, |_, cx| {
                cx.observe_window_activation(window, move |_, window, _| {
                    if !window.is_window_active() {
                        let _ = send.send(Message::LostFocus);
                    }
                })
                .detach();
                cx.observe_window_appearance(window, |_, _, cx| cx.defer(set_theme))
                    .detach();
            });
            popup
        })
    });
    window.await.ok()
}

fn hidden_window() -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            size: size(POPUP_WIDTH, px(480.)),
            ..Default::default()
        })),
        titlebar: None,
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        // It draws only when something changes, so there is nothing to save. The
        // limit would halve the frames of the fade.
        inactive_frame_interval: None,
        low_power_frame_interval: None,
        ..Default::default()
    }
}
