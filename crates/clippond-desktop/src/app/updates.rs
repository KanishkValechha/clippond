//! Starts what looks for new versions, with all that it needs from the app.

use super::{Message, Sender};
use crate::{
    engine_host::RunningEngine,
    options::{ClipboardChoice, Options},
    platform::{
        update::{RealOutside, system_version},
        window::PopupWindow,
    },
    popup,
    updates::{Leave, Moment, Updater, this_version},
};
use clippond_update::{Source, Updates};
use gpui::{AppContext, AsyncApp};
use std::sync::Arc;

/// Whether this version was put in place just now and has yet to show that it runs.
pub(super) fn is_on_trial(o: &Options) -> bool {
    let file = o.profile_folder().map(|p| p.join("updates.json"));
    file.is_some_and(|f| clippond_update::is_on_trial(&f, this_version()))
}

/// In a run that only pretends, there is nothing to look for, unless it was built
/// for that very test.
pub(super) fn start(
    o: &Options,
    engine: &RunningEngine,
    window: &PopupWindow,
    tell: &Sender,
    cx: &mut AsyncApp,
) {
    let pretends = o.clipboard != ClipboardChoice::Real;
    let (Some(source), Some(profile)) = (Source::built_in(pretends), o.profile_folder()) else {
        return;
    };
    let clock = popup::system_clock();
    let kept = Updates::open(
        profile.join("updates.json"),
        source,
        this_version(),
        &format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
        system_version(),
        clock(),
    );
    let (engine, tell) = (engine.clone(), tell.clone());
    window.update(cx, |popup, _, cx| {
        let me = cx.entity().downgrade();
        let views = engine.view();
        let moment = move |cx: &gpui::App| {
            let shown = me.upgrade().is_some_and(|p| p.read(cx).is_shown());
            Moment::new(&views.borrow(), engine.is_busy(), shown)
        };
        let folder = profile.join("update");
        let updates = cx.new(|cx| {
            let outside = Arc::new(RealOutside);
            Updater::new(kept, outside, folder, Box::new(moment), clock, cx)
        });
        cx.subscribe(&updates, move |_, _, _: &Leave, _| {
            drop(tell.send(Message::Leave));
        })
        .detach();
        popup.use_updates(updates, cx);
    });
}
