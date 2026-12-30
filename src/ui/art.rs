use gpui::{Bounds, IntoElement, PathBuilder, Pixels, Window, canvas, point, prelude::*, px, rgb};
use std::f32::consts::TAU;

fn draw(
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
            path.move_to(p)
        } else {
            path.line_to(p)
        }
    }
    if width == 0. {
        path.close()
    }
    if let Ok(p) = path.build() {
        window.paint_path(p, rgb(color));
    }
}

pub(super) fn mark() -> impl IntoElement {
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
                super::theme::RED,
            );
            draw(
                w,
                b,
                &[(1., 13.), (7., 19.), (1., 25.)],
                0.,
                super::theme::RED,
            );
        },
    )
    .size(px(26.))
}

pub(super) fn radar() -> impl IntoElement {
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
                super::theme::RED,
            );
            for (x, y, r, c) in [
                (160., 90., 5., super::theme::RED),
                (199., 53., 4., super::theme::RED),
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

pub(super) fn badge(color: u32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            draw(
                w,
                b,
                &[(8., 1.), (15., 8.), (8., 17.), (1., 8.), (8., 1.)],
                1.4,
                color,
            );
            draw(w, b, &[(8., 5.), (11., 8.), (8., 12.), (5., 8.)], 0., color);
        },
    )
    .w(px(16.))
    .h(px(18.))
}

/// Vertical bracket connecting adjacent players queued in the same party.
pub(super) fn party_bracket(color: u32, top: bool, bottom: bool, height: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let mid = height * 0.5;
            let x = 6.0;
            let y0 = if top { 0.0 } else { mid };
            let y1 = if bottom { height } else { mid };
            if y1 > y0 {
                draw(w, b, &[(x, y0), (x, y1)], 2.5, color);
            }
            draw(w, b, &[(x, mid), (13.0, mid)], 2.5, color);
            draw(
                w,
                b,
                &[
                    (x - 1.25, mid - 1.25),
                    (x + 1.25, mid - 1.25),
                    (x + 1.25, mid + 1.25),
                    (x - 1.25, mid + 1.25),
                ],
                0.,
                color,
            );
        },
    )
    .w(px(16.))
    .h(px(height))
    .flex_shrink_0()
}
