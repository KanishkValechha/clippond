//! Every colour, distance and text size. Colours come from the system, so accent,
//! light and dark, and more contrast are followed without lists of our own.

use gpui::{App, Global, Hsla, Pixels, SharedString, px};

/// The popup is this wide. Its height follows what is in it.
pub const POPUP_WIDTH: Pixels = px(320.);
/// Four nearby computers and a bit of the fifth, so that it shows there are more.
pub const MAX_NEARBY: Pixels = px(180.);
/// The QR code with its quiet zone.
pub const QR_SIZE: f32 = 240.;

/// Distances. Everything is one of these.
pub const SPACE_XS: Pixels = px(4.);
pub const SPACE_S: Pixels = px(8.);
pub const SPACE_M: Pixels = px(12.);
pub const SPACE_L: Pixels = px(16.);

pub const RADIUS: Pixels = px(6.);
pub const CARD_RADIUS: Pixels = px(10.);
/// macOS gives the popup its shape. Elsewhere it is ours to draw.
pub const POPUP_RADIUS: Pixels = if cfg!(target_os = "macos") {
    px(0.)
} else {
    px(10.)
};
pub const CONTROL_HEIGHT: Pixels = px(28.);

pub const SMALL_TEXT: Pixels = px(11.);
pub const BODY_TEXT: Pixels = px(13.);
pub const TITLE_TEXT: Pixels = px(15.);
pub const CODE_TEXT: Pixels = px(30.);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub window: Hsla,
    pub text: Hsla,
    pub quiet: Hsla,
    pub line: Hsla,
    pub field: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub ring: Hsla,
    pub good: Hsla,
    pub waiting: Hsla,
    pub bad: Hsla,
    /// Increase Contrast is on.
    pub contrast: bool,
}

impl Global for Theme {}

/// The font of the interface. Without one it is what GPUI takes for the system's.
#[derive(Clone)]
pub struct Font(pub SharedString);

impl Global for Font {}

impl Font {
    pub fn get(cx: &App) -> SharedString {
        cx.try_global::<Font>()
            .map_or(".SystemUIFont".into(), |f| f.0.clone())
    }
}

impl Theme {
    pub fn get(cx: &App) -> Theme {
        cx.try_global::<Theme>()
            .copied()
            .unwrap_or_else(|| Theme::standard(false))
    }

    /// What macOS says with its default settings. For tests.
    pub fn standard(dark: bool) -> Theme {
        let c = |light: u32, dark_: u32| -> Hsla {
            gpui::rgba(if dark { dark_ } else { light }).into()
        };
        Theme {
            window: c(0xffffffff, 0x1e1e1eff),
            text: c(0x000000d9, 0xffffffd9),
            quiet: c(0x00000080, 0xffffff8c),
            line: c(0x0000001a, 0xffffff1f),
            field: c(0xffffffff, 0x1e1e1eff),
            accent: c(0x007affff, 0x007affff),
            on_accent: c(0xffffffff, 0xffffffff),
            ring: c(0x0067f480, 0x1aa9ff80),
            good: c(0x34c759ff, 0x30d158ff),
            waiting: c(0xff8d28ff, 0xff9230ff),
            bad: c(0xff383cff, 0xff4245ff),
            contrast: false,
        }
        .readable()
    }

    /// What macOS gives for secondary text is a little too faint for small
    /// letters. This makes it just strong enough on the darkest thing it lies on.
    pub fn readable(mut self) -> Theme {
        let enough = if self.contrast { 7. } else { 4.5 };
        let under = self.window.blend(self.fill());
        while self.quiet.a < 1. && contrast(self.quiet, under) < enough {
            self.quiet.a = (self.quiet.a + 0.01).min(1.);
        }
        if self.contrast {
            self.line = self.quiet;
        }
        self
    }

    /// The face of a button that removes something. White has to stand out on it.
    pub fn danger(&self) -> Hsla {
        self.bad.blend(gpui::black().opacity(0.2))
    }

    /// The face of a button, and of a panel inside the window.
    pub fn fill(&self) -> Hsla {
        self.tint(0.07)
    }
    pub fn fill_hover(&self) -> Hsla {
        self.tint(0.11)
    }
    pub fn fill_pressed(&self) -> Hsla {
        self.tint(0.17)
    }
    fn tint(&self, strength: f32) -> Hsla {
        Hsla {
            a: strength,
            ..self.text
        }
    }
}

/// How well `text` can be told from an opaque ground, from 1 to 21, as WCAG has it.
pub fn contrast(text: Hsla, ground: Hsla) -> f32 {
    let light = |c: Hsla| {
        let c = gpui::Rgba::from(c);
        let linear = |v: f32| match v {
            ..=0.04045 => v / 12.92,
            _ => ((v + 0.055) / 1.055).powf(2.4),
        };
        0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
    };
    let (a, b) = (light(ground.blend(text)), light(ground));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_text_can_be_read() {
        assert!((contrast(gpui::black(), gpui::white()) - 21.).abs() < 0.01);
        for dark in [false, true] {
            let t = Theme::standard(dark);
            let more = Theme {
                contrast: true,
                ..t
            }
            .readable();
            for (t, enough) in [(t, 4.5), (more, 7.)] {
                for ground in [t.window, t.window.blend(t.fill())] {
                    let is = contrast(t.quiet, ground);
                    assert!(is >= enough, "{is} instead of {enough}, dark: {dark}");
                }
                assert!(contrast(t.on_accent, t.danger()) >= 4.5);
                // Still quieter than the rest.
                assert!(t.quiet.a < t.text.a, "{:?}", t.quiet);
            }
        }
    }
}
