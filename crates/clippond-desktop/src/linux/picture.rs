//! Draws the icon in the bar: two cards, the front one full and the back one an
//! outline. The same clip in two places.

use ksni::Icon;

/// What bars ask for, at one and at two pixels a point.
const SIZES: [u32; 4] = [18, 24, 36, 48];
/// The picture is drawn on a square of this size.
const DRAWN: f32 = 18.;
/// Points looked at in each pixel, across and down.
const SAMPLES: u32 = 4;

/// A rectangle with round corners.
struct Card {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
}

impl Card {
    /// How far a point is outside. Inside it is less than nothing.
    fn distance(&self, x: f32, y: f32) -> f32 {
        let (half_w, half_h) = (self.w / 2., self.h / 2.);
        let dx = (x - self.x - half_w).abs() - half_w + self.r;
        let dy = (y - self.y - half_h).abs() - half_h + self.r;
        dx.max(0.).hypot(dy.max(0.)) + dx.max(dy).min(0.) - self.r
    }
}

const BACK: Card = Card {
    x: 2.75,
    y: 2.75,
    w: 8.5,
    h: 9.5,
    r: 2.,
};
/// A gap keeps the two apart.
const GAP: Card = Card {
    x: 5.5,
    y: 4.5,
    w: 11.,
    h: 12.,
    r: 3.,
};
const FRONT: Card = Card {
    x: 7.,
    y: 6.,
    w: 8.,
    h: 9.,
    r: 1.75,
};

/// The dot in the upper right corner, where the cards leave room.
const DOT: Card = Card {
    x: 12.5,
    y: 0.5,
    w: 5.,
    h: 5.,
    r: 2.5,
};
/// It stands clear of them as well.
const DOT_GAP: f32 = 1.;

fn is_drawn(x: f32, y: f32, dot: bool) -> bool {
    if dot && DOT.distance(x, y) <= DOT_GAP {
        return DOT.distance(x, y) <= 0.;
    }
    let outline = BACK.distance(x, y).abs() <= 0.75;
    FRONT.distance(x, y) <= 0. || (outline && GAP.distance(x, y) > 0.)
}

/// In white for a dark desktop, otherwise in black, and faint if `dimmed`. A `dot`
/// says that there is something new.
pub(super) fn draw(dark: bool, dimmed: bool, dot: bool) -> Vec<Icon> {
    let level = if dark { 255 } else { 0 };
    let strength = if dimmed { 0.4 } else { 1. };
    let all = SIZES.into_iter();
    all.map(|size| {
        let mut data = Vec::with_capacity((size * size * 4) as usize);
        for y in 0..size {
            for x in 0..size {
                let alpha = (covered(x, y, size, dot) * strength * 255.).round() as u8;
                data.extend([alpha, level, level, level]);
            }
        }
        Icon {
            width: size as i32,
            height: size as i32,
            data,
        }
    })
    .collect()
}

/// How much of this pixel the picture fills.
fn covered(x: u32, y: u32, size: u32, dot: bool) -> f32 {
    let at = |pixel: u32, sample: u32| {
        (pixel as f32 + (sample as f32 + 0.5) / SAMPLES as f32) * DRAWN / size as f32
    };
    let points = (0..SAMPLES * SAMPLES).map(|n| (at(x, n % SAMPLES), at(y, n / SAMPLES)));
    let inside = points.filter(|(x, y)| is_drawn(*x, *y, dot)).count();
    inside as f32 / (SAMPLES * SAMPLES) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_cards_with_a_gap() {
        for icon in draw(true, false, false) {
            let size = icon.width as f32;
            assert_eq!(icon.data.len(), (icon.width * icon.height * 4) as usize);
            let alpha = |x: f32, y: f32| {
                let at = |v: f32| (v * size / DRAWN) as usize;
                icon.data[(at(y) * icon.width as usize + at(x)) * 4]
            };
            assert_eq!(alpha(11., 10.5), 255, "the front card");
            assert_eq!(alpha(4.6, 5.), 0, "inside the outline");
            assert!(alpha(2.8, 7.) > 100, "the outline");
            assert_eq!(alpha(0.5, 0.5), 0, "the corner");
        }
        let (full, faint) = (draw(false, false, false), draw(false, true, false));
        let sum = |i: &Icon| i.data.iter().step_by(4).map(|a| u32::from(*a)).sum::<u32>();
        assert!(sum(&faint[0]) < sum(&full[0]) / 2);
        assert!(full[0].data.iter().skip(1).step_by(4).all(|c| *c == 0));
        // The dot is where nothing else was.
        let at = |i: &Icon| i.data[(3 * i.width as usize + 15) * 4];
        let news = draw(false, false, true);
        assert_eq!((at(&full[0]), at(&news[0])), (0, 255));
    }
}
