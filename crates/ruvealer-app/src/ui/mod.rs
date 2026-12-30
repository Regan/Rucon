//! GPUI presentation layer: design tokens, shared store, main & overlay windows, and views.

pub(crate) mod components;
mod overlay;
mod store;
pub(crate) mod theme;
mod views;
mod window;

pub(crate) use store::AppStore;
pub(crate) use theme::layout;
pub(crate) use window::TrackerWindow;
