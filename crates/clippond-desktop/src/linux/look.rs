//! Light or dark, the font, the accent colour and the contrast that the desktop is
//! set to. They come from its portal.

use crate::theme::{Font, Theme};
use futures_lite::StreamExt;
use gpui::{App, AppContext, Global, Rgba, Task, WindowAppearance};
use std::collections::HashMap;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use zbus::{OwnedVariant, Variant};

/// For a desktop whose own font won't do. The best comes first.
const FONTS: [&str; 5] = [
    "Inter",
    "Noto Sans",
    "Open Sans",
    "DejaVu Sans",
    "Liberation Sans",
];

#[derive(Clone, Default, Debug, PartialEq)]
pub(super) struct Look {
    dark: Option<bool>,
    font: Option<String>,
    accent: Option<Rgba>,
    more_contrast: bool,
}

impl Global for Look {}

/// GPUI may know first, but it doesn't tell while there is no window.
pub(super) fn is_dark(cx: &App) -> bool {
    let known = cx.try_global::<Look>().and_then(|look| look.dark);
    known.unwrap_or_else(|| {
        matches!(
            cx.window_appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        )
    })
}

pub(super) fn follow(look: Look, cx: &mut App) {
    choose_font(look.font.as_deref(), cx);
    cx.set_global(look);
    apply(cx);
}

/// The desktop's font, if headings stand out in it. GPUI draws a font that has all
/// its weights in one file with only the first of them, and the usual one of today's
/// desktops, Adwaita Sans, is such a font. Inter looks nearly the same.
pub(crate) fn choose_font(wanted: Option<&str>, cx: &mut App) {
    let installed = cx.text_system().all_font_names();
    let has_bold = |font: &str| {
        let normal = gpui::font(font.to_owned());
        let bold = normal.clone().bold();
        let fonts = cx.text_system();
        fonts.resolve_font(&normal) != fonts.resolve_font(&bold)
    };
    let mut there = wanted
        .into_iter()
        .chain(FONTS)
        .filter(|f| installed.iter().any(|i| i == f));
    let first = there.clone().next();
    if let Some(font) = there.find(|f| has_bold(f)).or(first) {
        cx.set_global(Font(font.to_owned().into()));
    }
}

/// Sets the colours from what is known by now.
pub(super) fn apply(cx: &mut App) {
    let look = cx.try_global::<Look>().cloned().unwrap_or_default();
    let mut theme = Theme::standard(is_dark(cx));
    theme.contrast = look.more_contrast;
    if let Some(accent) = look.accent {
        theme.accent = accent.into();
        theme.ring = theme.accent.opacity(0.5);
    }
    cx.set_global(theme.readable());
    cx.refresh_windows();
}

/// What the desktop is set to, now and after each change. Nothing comes if it has
/// no portal.
pub(super) fn watch(cx: &App) -> (UnboundedReceiver<Look>, Task<()>) {
    let (tell, looks) = unbounded_channel();
    let watching = cx.background_spawn(async move {
        let _ = tell_looks(tell).await;
    });
    (looks, watching)
}

#[zbus::proxy(
    default_service = "org.freedesktop.portal.Desktop",
    default_path = "/org/freedesktop/portal/desktop",
    interface = "org.freedesktop.portal.Settings"
)]
trait Settings {
    fn read_all(&self, groups: &[&str]) -> zbus::Result<Groups>;
    #[zbus(signal)]
    fn setting_changed(&self, group: String, key: String, value: Variant<'_>) -> zbus::Result<()>;
}

type Groups = HashMap<String, HashMap<String, OwnedVariant>>;

const APPEARANCE: &str = "org.freedesktop.appearance";
const INTERFACE: &str = "org.gnome.desktop.interface";

async fn tell_looks(tell: UnboundedSender<Look>) -> zbus::Result<()> {
    let bus = zbus::Connection::session().await?;
    let settings = SettingsProxy::new(&bus).await?;
    let mut changes = settings.receive_setting_changed().await?;
    let mut last = None;
    loop {
        // It may fail while the portal starts. The next change is another chance.
        let all = settings.read_all(&[APPEARANCE, INTERFACE]).await;
        if let Some(look) = all.ok().map(|all| read(&all))
            && last.as_ref() != Some(&look)
        {
            last = Some(look.clone());
            let _ = tell.send(look);
        }
        if changes.next().await.is_none() {
            return Ok(());
        }
    }
}

fn read(all: &Groups) -> Look {
    let find = |group: &str, key: &str| all.get(group)?.get(key);
    let accent = find(APPEARANCE, "accent-color")
        .and_then(|v| <(f64, f64, f64)>::try_from(v.try_clone().ok()?).ok());
    let number = |key| find(APPEARANCE, key).and_then(|v| u32::try_from(v).ok());
    Look {
        dark: number("color-scheme").map(|scheme| scheme == 1),
        font: find(INTERFACE, "font-name")
            .and_then(|v| <&str>::try_from(v).ok())
            .map(family),
        accent: accent.and_then(|(r, g, b)| {
            // Anything else stands for none.
            let real = [r, g, b].iter().all(|v| (0. ..=1.).contains(v));
            real.then_some(Rgba {
                r: r as f32,
                g: g as f32,
                b: b as f32,
                a: 1.,
            })
        }),
        more_contrast: number("contrast") == Some(1),
    }
}

/// "Adwaita Sans 11" without the size.
fn family(font: &str) -> String {
    match font.rsplit_once(' ') {
        Some((family, size)) if size.parse::<f32>().is_ok() => family.into(),
        _ => font.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_desktop() {
        let value = |v: Variant<'_>| OwnedVariant::try_from(v).unwrap();
        let of = |accent: (f64, f64, f64), contrast: u32| {
            let appearance = [
                ("accent-color".into(), value(accent.into())),
                ("contrast".into(), value(contrast.into())),
                ("color-scheme".into(), value(1u32.into())),
            ];
            let interface = [("font-name".into(), value("Adwaita Sans 11".into()))];
            read(&HashMap::from([
                (APPEARANCE.into(), HashMap::from(appearance)),
                (INTERFACE.into(), HashMap::from(interface)),
            ]))
        };
        let look = of((0.5, 0., 1.), 1);
        assert_eq!(look.font.as_deref(), Some("Adwaita Sans"));
        assert_eq!(look.dark, Some(true));
        assert!(look.more_contrast && look.accent.is_some_and(|a| a.r == 0.5));
        // How the portal says that there is none.
        let look = of((-1., -1., -1.), 0);
        assert!(!look.more_contrast && look.accent.is_none());
        assert_eq!(read(&HashMap::new()), Look::default());
    }

    #[test]
    fn the_font_without_its_size() {
        assert_eq!(family("Noto Sans Bold 10.5"), "Noto Sans Bold");
        assert_eq!(family("Mine"), "Mine");
    }
}
