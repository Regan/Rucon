//! Procedural vector shapes rendered directly onto GPUI canvases.

use crate::ui::theme::colors;
use gpui::{Bounds, IntoElement, PathBuilder, Pixels, Window, canvas, point, prelude::*, px, rgba};
use std::f32::consts::TAU;

fn draw(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    points: &[(f32, f32)],
    width: f32,
    color: u32,
) {
    draw_rgba(window, bounds, points, width, (color << 8) | 0xff);
}

fn draw_rgba(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    points: &[(f32, f32)],
    width: f32,
    color: u32,
) {
    let mut path = if width == 0. {
        PathBuilder::fill()
    } else {
        PathBuilder::stroke(px(width))
    };
    for (i, &(x, y)) in points.iter().enumerate() {
        let p = bounds.origin + point(px(x), px(y));
        if i == 0 {
            path.move_to(p);
        } else {
            path.line_to(p);
        }
    }
    if width == 0. {
        path.close();
    }
    if let Ok(built) = path.build() {
        window.paint_path(built, rgba(color));
    }
}

fn draw_dashed(window: &mut Window, bounds: Bounds<Pixels>, x: f32, y0: f32, y1: f32, color: u32) {
    let faded = (color << 8) | 0x58;
    let pitch = 6.0;
    let dash = 2.8;
    let mut y = (y0 / pitch).floor() * pitch + 1.5;
    while y < y1 {
        let a = y.max(y0);
        let b = (y + dash).min(y1);
        if b > a + 0.4 {
            draw_rgba(window, bounds, &[(x, a), (x, b)], 1.5, faded);
        }
        y += pitch;
    }
}

fn draw_dot(window: &mut Window, bounds: Bounds<Pixels>, cx: f32, cy: f32, r: f32, color: u32) {
    let points: Vec<(f32, f32)> = (0..12)
        .map(|i| {
            let a = TAU * i as f32 / 12.0;
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect();
    draw(window, bounds, &points, 0., color);
}

/// Crisp external-link vector icon (open square with diagonal top-right arrow).
///
/// Drawn procedurally on a GPUI canvas to avoid broken Unicode arrow fallbacks
/// in Windows bold system fonts.
pub(crate) fn external_link(size: f32, color: u32) -> impl IntoElement {
    let scale = size / 12.0;
    let stroke = (1.35 * scale).max(1.1);
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let s = |x: f32, y: f32| (x * scale, y * scale);
            // Open frame (left, bottom, partial top & right edges).
            draw(
                w,
                b,
                &[
                    s(4.8, 2.2),
                    s(2.0, 2.2),
                    s(2.0, 10.0),
                    s(9.8, 10.0),
                    s(9.8, 7.2),
                ],
                stroke,
                color,
            );
            // Diagonal arrow shaft.
            draw(w, b, &[s(5.2, 6.8), s(9.8, 2.2)], stroke, color);
            // Arrowhead chevron.
            draw(
                w,
                b,
                &[s(6.8, 2.0), s(10.0, 2.0), s(10.0, 5.2)],
                stroke,
                color,
            );
        },
    )
    .size(px(size))
    .flex_shrink_0()
}

/// Crisp close (`×`) vector icon drawn on a GPUI canvas for consistent rendering.
pub(crate) fn close_icon(size: f32, color: u32) -> impl IntoElement {
    let scale = size / 12.0;
    let stroke = (1.5 * scale).max(1.2);
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let s = |x: f32, y: f32| (x * scale, y * scale);
            draw(w, b, &[s(2.4, 2.4), s(9.6, 9.6)], stroke, color);
            draw(w, b, &[s(9.6, 2.4), s(2.4, 9.6)], stroke, color);
        },
    )
    .size(px(size))
    .flex_shrink_0()
}

/// Crisp left-arrow (`←`) vector icon drawn on a GPUI canvas.
pub(crate) fn arrow_left(size: f32, color: u32) -> impl IntoElement {
    let scale = size / 12.0;
    let stroke = (1.45 * scale).max(1.15);
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let s = |x: f32, y: f32| (x * scale, y * scale);
            draw(w, b, &[s(10.2, 6.0), s(2.0, 6.0)], stroke, color);
            draw(
                w,
                b,
                &[s(5.4, 2.4), s(1.8, 6.0), s(5.4, 9.6)],
                stroke,
                color,
            );
        },
    )
    .size(px(size))
    .flex_shrink_0()
}

pub(crate) fn brand_mark() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |b, _, w, _| {
            draw(
                w,
                b,
                &[
                    (1., 3.),
                    (24., 3.),
                    (24., 10.),
                    (17., 17.),
                    (25., 25.),
                    (16., 25.),
                    (8., 17.),
                    (16., 9.),
                    (1., 9.),
                ],
                0.,
                colors::ACCENT_RED,
            );
            draw(
                w,
                b,
                &[(1., 13.), (7., 19.), (1., 25.)],
                0.,
                colors::ACCENT_RED,
            );
        },
    )
    .size(px(26.))
}

pub(crate) fn radar() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |b, _, w, _| {
            let pos = |r: f32, t: f32| (160. + r * (t * TAU).cos(), 90. + r * (t * TAU).sin());
            for i in -6..=6 {
                let x = 160. + i as f32 * 24.;
                let d = 74. - (i as f32).abs() * 6.;
                draw(w, b, &[(x, 90. - d), (x, 90. + d)], 1., 0x15212d);
            }
            for i in -3..=3 {
                let y = 90. + i as f32 * 24.;
                let d = 154. - (i as f32).abs() * 26.;
                draw(w, b, &[(160. - d, y), (160. + d, y)], 1., 0x15212d);
            }
            for i in 0..30 {
                let t = -0.27 + i as f32 * 0.005;
                draw(
                    w,
                    b,
                    &[pos(0., 0.), pos(70., t), pos(70., t + 0.0055)],
                    0.,
                    0x111a25 + i * 0x020000,
                );
            }
            for radius in [24., 47., 70.] {
                let points = (0..=120)
                    .map(|i| pos(radius, i as f32 / 120.))
                    .collect::<Vec<_>>();
                draw(w, b, &points, 1., 0x2a3947);
            }
            for i in 0..60 {
                let a = i as f32 / 60.;
                let major = i % 5 == 0;
                draw(
                    w,
                    b,
                    &[pos(75., a), pos(if major { 82. } else { 78. }, a)],
                    1.,
                    if major { 0x637687 } else { 0x30404f },
                );
            }
            draw(
                w,
                b,
                &[pos(0., 0.), pos(70., -0.12)],
                1.5,
                colors::ACCENT_RED,
            );
            for (x, y, r, c) in [
                (160., 90., 5., colors::ACCENT_RED),
                (199., 53., 4., colors::ACCENT_RED),
                (122., 106., 3., 0x647989),
                (171., 133., 2., 0x647989),
            ] {
                let points = (0..24)
                    .map(|i| {
                        let a = TAU * i as f32 / 24.;
                        (x + r * a.cos(), y + r * a.sin())
                    })
                    .collect::<Vec<_>>();
                draw(w, b, &points, 0., c);
            }
        },
    )
    .w(px(320.))
    .h(px(180.))
}

/// Single vertical bracket segment rendered inside a 16px party rail cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PartySegment {
    pub(crate) color: u32,
    pub(crate) x: f32,
    pub(crate) stroke: f32,
    pub(crate) top: bool,
    pub(crate) top_solid: bool,
    pub(crate) bottom: bool,
    pub(crate) bottom_solid: bool,
    pub(crate) member: bool,
}

/// Vertical bracket column connecting players queued in the same party.
///
/// Adjacent party members join with a solid full-brightness spine, while gaps
/// spanning non-party solo rows bridge with a subtle faded dashed line so solos
/// are unmistakably excluded. Actual party members display a bright terminal dot
/// pointing into their portrait.
pub(crate) fn party_rail(segments: Vec<PartySegment>, height: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let mid = height * 0.5;
            for seg in &segments {
                if seg.top {
                    if seg.top_solid {
                        draw(w, b, &[(seg.x, 0.0), (seg.x, mid)], seg.stroke, seg.color);
                    } else {
                        draw_dashed(w, b, seg.x, 0.0, mid, seg.color);
                    }
                }
                if seg.bottom {
                    if seg.bottom_solid {
                        draw(
                            w,
                            b,
                            &[(seg.x, mid), (seg.x, height)],
                            seg.stroke,
                            seg.color,
                        );
                    } else {
                        draw_dashed(w, b, seg.x, mid, height, seg.color);
                    }
                }
                if seg.member {
                    let half = seg.stroke * 0.5;
                    draw(w, b, &[(seg.x, mid), (12.0, mid)], seg.stroke, seg.color);
                    draw(
                        w,
                        b,
                        &[
                            (seg.x - half, mid - half),
                            (seg.x + half, mid - half),
                            (seg.x + half, mid + half),
                            (seg.x - half, mid + half),
                        ],
                        0.,
                        seg.color,
                    );
                    draw_dot(w, b, 12.2, mid, 2.4, seg.color);
                }
            }
        },
    )
    .w(px(16.))
    .h(px(height))
    .flex_shrink_0()
}
