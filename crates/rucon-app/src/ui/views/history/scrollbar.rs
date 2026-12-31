//! Vertical scrollbar in the history list's existing right gutter.

use crate::ui::theme::colors;
use gpui::{prelude::*, *};
use std::cell::Cell;

fn thumb_length(height: Pixels, max: Pixels) -> Pixels {
    let min_len = px(28.).min(height);
    (height * (height / (height + max))).clamp(min_len, height)
}

pub(super) fn render(scroll: ScrollHandle) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, cx| {
            let grip = window.use_keyed_state("history-scrollbar-grip", cx, |_, _| {
                Cell::new(None::<Pixels>)
            });
            // Measure after list layout so resizing, refresh and the first frame agree.
            let max = scroll.max_offset().y;
            let height = bounds.size.height;
            if max <= px(0.) || height <= px(0.) {
                grip.read(cx).set(None);
                return;
            }
            let length = thumb_length(height, max);
            let travel = height - length;
            if travel <= px(0.) {
                grip.read(cx).set(None);
                return;
            }
            let top = bounds.top() + travel * (-scroll.offset().y / max).clamp(0., 1.);
            let active = grip.read(cx).get().is_some() || hitbox.is_hovered(window);
            let color = if active {
                colors::ACCENT_MINT
            } else {
                colors::TEXT_MUTED
            };
            let bar = |y, h, color| {
                let rect = Bounds::new(point(bounds.left() + px(4.), y), size(px(8.), h));
                fill(rect, rgb(color)).corner_radii(px(4.))
            };
            window.paint_quad(bar(bounds.top(), height, colors::BORDER_SUBTLE));
            window.paint_quad(bar(top, length, color));
            window.set_cursor_style(CursorStyle::PointingHand, &hitbox);

            let seek = move |y: Pixels, window: &mut Window| {
                let progress = ((y - bounds.top()) / travel).clamp(0., 1.);
                scroll.set_offset(point(px(0.), -max * progress));
                window.refresh();
            };
            let down_grip = grip.clone();
            let jump = seek.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase.bubble() && event.button == MouseButton::Left && hitbox.is_hovered(window)
                {
                    let y = event.position.y;
                    let offset = if y >= top && y <= top + length {
                        y - top
                    } else {
                        length / 2.
                    };
                    down_grip.read(cx).set(Some(offset));
                    window.capture_pointer(hitbox.id);
                    jump(y - offset, window);
                    cx.stop_propagation();
                }
            });
            let move_grip = grip.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase.capture() {
                    if event.pressed_button == Some(MouseButton::Left) {
                        if let Some(offset) = move_grip.read(cx).get() {
                            seek(event.position.y - offset, window);
                            cx.stop_propagation();
                        }
                    } else if move_grip.read(cx).take().is_some() {
                        window.refresh();
                    }
                }
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                if phase.capture()
                    && event.button == MouseButton::Left
                    && grip.read(cx).take().is_some()
                {
                    window.refresh();
                    cx.stop_propagation();
                }
            });
        },
    )
    .absolute()
    .right(px(4.))
    .top_0()
    .bottom_0()
    .w(px(16.))
}

#[cfg(test)]
mod tests {
    use super::thumb_length;
    use gpui::px;

    #[test]
    fn thumb_length_never_panics_when_viewport_is_shorter_than_min_thumb() {
        assert_eq!(thumb_length(px(12.), px(200.)), px(12.));
        assert_eq!(thumb_length(px(28.), px(200.)), px(28.));
        assert_eq!(thumb_length(px(200.), px(10_000.)), px(28.));
        assert_eq!(thumb_length(px(200.), px(200.)), px(100.));
    }
}
