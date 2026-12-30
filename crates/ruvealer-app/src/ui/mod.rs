//! GPUI presentation layer: design tokens, reusable primitives, window controller, and views.

pub(crate) mod components;
pub(crate) mod theme;
mod views;
mod window;

pub(crate) use theme::layout;
pub(crate) use window::TrackerWindow;
