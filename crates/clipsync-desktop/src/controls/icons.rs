//! Small drawings, made of lines and discs.

use crate::theme::*;
use clipsync_core::api::DeviceState;
use gpui::{
    App, Bounds, IntoElement, PathBuilder, Pixels, Window, canvas, fill, point, prelude::*, px,
    size,
};
use std::f32::consts::{PI, TAU};

/// Small line drawings in a 16 point square.
#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Back,
    Forward,
    Down,
    Close,
    Settings,
    Warning,
    /// A ring, and a ring with a tick in it.
    Waiting,
    Done,
}

impl Icon {
    pub fn draw(self, colour: gpui::Hsla) -> impl IntoElement {
        let paint = move |b: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
            let at = |x: f32, y: f32| b.origin + point(px(x), px(y));
            let line = |points: &[(f32, f32)], window: &mut Window| {
                let mut p = PathBuilder::stroke(px(1.5));
                p.move_to(at(points[0].0, points[0].1));
                for &(x, y) in &points[1..] {
                    p.line_to(at(x, y));
                }
                if let Ok(path) = p.build() {
                    window.paint_path(path, colour);
                }
            };
            let dot = |x: f32, y: f32, r: f32, window: &mut Window| {
                let square = Bounds::new(at(x - r, y - r), size(px(r * 2.), px(r * 2.)));
                window.paint_quad(fill(square, colour).corner_radii(px(r)));
            };
            match self {
                Icon::Back => line(&[(10., 3.5), (5.5, 8.), (10., 12.5)], window),
                Icon::Forward => line(&[(6., 3.5), (10.5, 8.), (6., 12.5)], window),
                Icon::Down => line(&[(3.5, 6.), (8., 10.5), (12.5, 6.)], window),
                Icon::Close => {
                    line(&[(4.5, 4.5), (11.5, 11.5)], window);
                    line(&[(11.5, 4.5), (4.5, 11.5)], window);
                }
                Icon::Waiting | Icon::Done => {
                    let ring = Bounds::new(at(1.5, 1.5), size(px(13.), px(13.)));
                    window.paint_quad(
                        gpui::outline(ring, colour, gpui::BorderStyle::Solid)
                            .border_widths(px(1.5))
                            .corner_radii(px(6.5)),
                    );
                    if self == Icon::Done {
                        line(&[(5., 8.2), (7.2, 10.3), (11., 5.8)], window);
                    }
                }
                // Two sliders, because small gears turn to mush.
                Icon::Settings => {
                    line(&[(1.5, 5.), (8., 5.)], window);
                    line(&[(13., 5.), (14.5, 5.)], window);
                    line(&[(1.5, 11.), (3., 11.)], window);
                    line(&[(8., 11.), (14.5, 11.)], window);
                    dot(10.5, 5., 2.5, window);
                    dot(5.5, 11., 2.5, window);
                }
                Icon::Warning => {
                    line(
                        &[(8., 2.5), (14.5, 13.5), (1.5, 13.5), (8., 2.5), (8.4, 3.2)],
                        window,
                    );
                    line(&[(8., 6.5), (8., 10.)], window);
                    dot(8., 11.8, 0.9, window);
                }
            }
        };
        canvas(|_, _, _| (), paint).size(px(16.)).flex_none()
    }
}

/// The state of a device as a shape that differs without its colour too: a full
/// disc, a half one, an open arc, a crescent and an empty ring.
pub fn state_icon(state: DeviceState, theme: &Theme) -> impl IntoElement + use<> {
    let colour = match state {
        DeviceState::Connected => theme.good,
        DeviceState::Checking | DeviceState::Reconnecting => theme.waiting,
        DeviceState::Asleep | DeviceState::NotReachable => theme.quiet,
    };
    let paint = move |b: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        let centre = b.center();
        let r = 4.25_f32;
        let on = |a: f32, r: f32| centre + point(px(r * a.cos()), px(r * a.sin()));
        // From one angle to another, in small steps.
        let arc = |p: &mut PathBuilder, r: f32, from: f32, to: f32| {
            for i in 0..=24 {
                p.line_to(on(from + (to - from) * i as f32 / 24., r));
            }
        };
        let ring = |from: f32, to: f32, window: &mut Window| {
            let mut p = PathBuilder::stroke(px(1.5));
            p.move_to(on(from, r));
            arc(&mut p, r, from, to);
            if let Ok(path) = p.build() {
                window.paint_path(path, colour);
            }
        };
        let solid = |mut p: PathBuilder, window: &mut Window| {
            p.close();
            if let Ok(path) = p.build() {
                window.paint_path(path, colour);
            }
        };
        match state {
            DeviceState::Connected => {
                let r = px(5.);
                let disc = Bounds::new(centre - point(r, r), size(r * 2., r * 2.));
                window.paint_quad(fill(disc, colour).corner_radii(r));
            }
            DeviceState::Checking => {
                ring(0., TAU, window);
                let mut p = PathBuilder::fill();
                p.move_to(on(PI / 2., r));
                arc(&mut p, r, PI / 2., PI * 1.5);
                solid(p, window);
            }
            DeviceState::Reconnecting => ring(-PI / 2., PI, window),
            DeviceState::Asleep => {
                // A disc without what a second one, to the upper right, covers.
                let (r, cut, away, towards) = (5.25_f32, 4.5_f32, 3.2_f32, -PI / 4.);
                let there = on(towards, away);
                let half = ((away * away + r * r - cut * cut) / (2. * away * r)).acos();
                let half_cut = ((away * away + cut * cut - r * r) / (2. * away * cut)).acos();
                let mut p = PathBuilder::fill();
                p.move_to(on(towards + half, r));
                arc(&mut p, r, towards + half, towards + TAU - half);
                for i in 0..=24 {
                    let a = towards + PI + half_cut * (1. - i as f32 / 12.);
                    p.line_to(there + point(px(cut * a.cos()), px(cut * a.sin())));
                }
                solid(p, window);
            }
            DeviceState::NotReachable => ring(0., TAU, window),
        }
    };
    canvas(|_, _, _| (), paint).size(px(12.)).flex_none()
}
