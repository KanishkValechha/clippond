//! `--by-accessibility`: takes requests as lines of JSON on stdin and works the
//! app only by what it offers to a screen reader. The popup is clear as glass
//! meanwhile, so that a test disturbs nobody.

use super::{icon::MenuBarIcon, panel::Panel, power, screen_reader};
use crate::app::Message;
use gpui::AsyncApp;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{io::BufRead, time::Duration};

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Request {
    PressIcon,
    Read,
    Press(String),
    Focus(String),
    Enter(String, String),
    /// The way macOS asks at logout.
    SystemQuit,
    /// As if another app had opened a link.
    OpenLink(String),
    /// As if the Mac went to sleep, or woke up.
    Sleep(bool),
}

/// macOS counts the clear popup as hidden and asks for no pictures, but what a
/// screen reader gets comes with a picture. So each request asks for one.
pub async fn run(icon: &MenuBarIcon, panel: &Panel, tell: impl Fn(Message), cx: &AsyncApp) {
    let (heard, mut lines) = tokio::sync::mpsc::unbounded_channel();
    std::thread::spawn(move || {
        std::io::stdin()
            .lock()
            .lines()
            .map_while(Result::ok)
            .try_for_each(|l| heard.send(l))
    });
    while let Some(line) = lines.recv().await {
        let answer = match serde_json::from_str(&line) {
            Ok(Request::PressIcon) => Value::Bool(icon.press()),
            Ok(Request::Read) => json!({
                "icon": icon.spoken(),
                "open": panel.window.isVisible(),
                "at_menu_bar": icon.bar_height().is_some_and(|bar| panel.hangs_from(bar)),
                "focused": screen_reader::focused(panel),
                "elements": screen_reader::read(panel),
            }),
            Ok(Request::Press(label)) => screen_reader::press(panel, &label).into(),
            Ok(Request::Focus(label)) => screen_reader::focus(panel, &label).into(),
            Ok(Request::Enter(label, text)) => screen_reader::enter(panel, &label, &text).into(),
            Ok(Request::OpenLink(link)) => {
                tell(Message::Links(vec![link]));
                Value::Null
            }
            Ok(Request::Sleep(sleeps)) => {
                power::pretend(sleeps);
                Value::Null
            }
            Ok(Request::SystemQuit) => {
                icon.quit_app();
                Value::Null
            }
            Err(e) => json!({ "error": e.to_string() }),
        };
        tell(Message::Changed);
        // Presses take effect a moment later.
        cx.background_executor()
            .timer(Duration::from_millis(50))
            .await;
        println!("{answer}");
    }
}
