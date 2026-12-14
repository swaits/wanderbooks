//! Isolated GPUI 0.3.0 evaluation prototype for Wanderbooks.
//!
//! Renders the real in-memory demo ledger Overview (`ledger-core` public
//! reports, bundled InterTab + Hack fonts, Wanderbooks Light/Dark themes,
//! responsive 360x400–1440x920 layout, custom charts, drilldowns, AccessKit
//! semantics) and an `alacritty_terminal`-backed local terminal experiment.

pub mod charts;
pub mod demo;
pub mod model;
pub mod overview;
pub mod terminal;
pub mod theme;
