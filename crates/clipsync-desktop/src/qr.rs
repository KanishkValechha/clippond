//! The QR code, drawn so that every module covers whole pixels.

use gpui::{Bounds, IntoElement, Pixels, Window, canvas, fill, point, prelude::*, px, size};
use qrcode::{Color, EcLevel, QrCode};
use std::sync::Arc;

/// Modules of white that a scanner needs around the code.
const MARGIN: usize = 4;

#[derive(Clone)]
pub struct Qr {
    side: usize,
    /// Dark runs: row, first column, length. A few hundred in place of
    /// thousands of single modules.
    runs: Arc<[(u16, u16, u16)]>,
}

impl Qr {
    /// None if the text is too long for any QR code.
    pub fn new(text: &str) -> Option<Self> {
        // Screens are clean, so the least correction gives the largest modules.
        let code = QrCode::with_error_correction_level(text, EcLevel::L).ok()?;
        let side = code.width();
        let mut runs = Vec::new();
        for (y, row) in code.into_colors().chunks(side).enumerate() {
            let mut x = 0;
            while x < side {
                let n = row[x..].iter().take_while(|&&c| c == Color::Dark).count();
                if n > 0 {
                    runs.push((y as u16, x as u16, n as u16));
                }
                x += n.max(1);
            }
        }
        Some(Self {
            side,
            runs: runs.into(),
        })
    }

    /// The width of a module in physical pixels, always a whole number.
    fn module(&self, width: f32, scale: f32) -> f32 {
        (width * scale / (self.side + 2 * MARGIN) as f32)
            .floor()
            .max(1.)
    }

    /// Black on white in dark mode too, because many scanners need that.
    pub fn draw(&self, width: f32) -> impl IntoElement + use<> {
        let me = self.clone();
        let paint = move |b: Bounds<Pixels>, (), window: &mut Window, _: &mut gpui::App| {
            let scale = window.scale_factor();
            let module = me.module(b.size.width.into(), scale);
            // In physical pixels from here on, so that nothing lands between two.
            let used = module * me.side as f32;
            let start = |origin: Pixels, extent: Pixels| {
                (f32::from(origin) * scale + (f32::from(extent) * scale - used) / 2.).round()
            };
            let (left, top) = (
                start(b.origin.x, b.size.width),
                start(b.origin.y, b.size.height),
            );
            for &(y, x, n) in me.runs.iter() {
                let at = |v: f32| px(v / scale);
                let origin = point(at(left + x as f32 * module), at(top + y as f32 * module));
                let area = size(at(n as f32 * module), at(module));
                window.paint_quad(fill(Bounds::new(origin, area), gpui::black()));
            }
        };
        canvas(|_, _, _| (), paint).size(px(width))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(addresses: usize) -> String {
        let mut l = format!(
            "clipsync://pair?v=1&k={}&s={}&a=",
            "k".repeat(43),
            "s".repeat(22)
        );
        l += &vec!["192.168.100.100:48653"; addresses].join(",");
        l + "&e=1766700000"
    }

    #[test]
    fn modules_are_large_enough_to_scan() {
        // Phones want about a third of a millimetre. At 110 points to the inch
        // that is 1.4 points.
        for n in [1, 2, 4, 8] {
            let qr = Qr::new(&link(n)).unwrap();
            let points = qr.module(crate::theme::QR_SIZE, 2.) / 2.;
            assert!(points >= 2.5, "{n} addresses: {points} points");
        }
    }

    #[test]
    fn runs_cover_every_dark_module() {
        let text = link(2);
        let qr = Qr::new(&text).unwrap();
        let code = QrCode::with_error_correction_level(&text, EcLevel::L).unwrap();
        let dark = code
            .to_colors()
            .iter()
            .filter(|c| **c == Color::Dark)
            .count();
        assert_eq!(qr.runs.iter().map(|r| r.2 as usize).sum::<usize>(), dark);
    }
}
