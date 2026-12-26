//! What there is to see, made once at the start: the icon, and a popup that has
//! been drawn before anyone asks for it.

use super::{icon::MenuBarIcon, look, window::PopupWindow};
use crate::{
    app::{Message, Sender},
    options::Options,
    popup::Popup,
};
use gpui::{App, Application, AsyncApp, Entity, FutureExt, Task, WindowingRequest};
use std::{rc::Rc, time::Duration};

/// How long the first picture may wait for the desktop to say how it looks.
const LOOK_LIMIT: Duration = Duration::from_millis(200);
/// Enough for the desktop to show a picture.
const REHEARSAL: Duration = Duration::from_millis(50);

pub fn application(o: &Options) -> Application {
    let app = gpui_platform::application();
    if o.window {
        app
    } else {
        app.with_windowing(WindowingRequest::Headless)
    }
}

pub fn open(
    o: &Options,
    popup: Entity<Popup>,
    tell: Sender,
    cx: &mut App,
) -> Task<Option<(Rc<MenuBarIcon>, PopupWindow)>> {
    let send = tell.clone();
    let icon = MenuBarIcon::new(look::is_dark(cx), cx, move |p| {
        drop(send.send(Message::MenuBar(p)))
    });
    let icon = Rc::new(icon);
    let window = PopupWindow::new(popup, o.focus, tell.clone());
    let same = window.clone();
    // The desktop closes it when its display goes away.
    cx.on_window_closed(move |_, id| {
        if same.is(id) {
            let _ = tell.send(Message::Displays);
        }
    })
    .detach();
    cx.spawn(async move |cx| {
        follow_look(icon.clone(), cx).await;
        window.rehearse(cx).await;
        cx.background_executor().timer(REHEARSAL).await;
        window.end_rehearsal(cx);
        Some((icon, window))
    })
}

/// Returns once the first look is known, or won't be soon.
async fn follow_look(icon: Rc<MenuBarIcon>, cx: &mut AsyncApp) {
    let (mut looks, watching) = cx.update(|cx| look::watch(cx));
    let executor = cx.background_executor().clone();
    let first = looks.recv().with_timeout(LOOK_LIMIT, &executor).await;
    let apply = move |look: Option<look::Look>, cx: &mut AsyncApp| {
        cx.update(|cx| {
            look::follow(look.unwrap_or_default(), cx);
            icon.set_dark(look::is_dark(cx));
        })
    };
    apply(first.ok().flatten(), cx);
    cx.spawn(async move |cx| {
        while let Some(look) = looks.recv().await {
            apply(Some(look), cx);
        }
        drop(watching);
    })
    .detach();
}
