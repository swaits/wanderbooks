//! Look and feel: exact Wanderbooks Light and Dark palettes from
//! `crates/ledger-gui/src/theme.rs`, plus registration of the repo's existing
//! bundled InterTab (tabular numerals) and Hack monospace fonts.

use gpui::{App, Font, FontWeight, Hsla, SharedString, rgb};
use std::borrow::Cow;

pub const UI_FONT_FAMILY: &str = "InterTab tnum";
pub const MONO_FONT_FAMILY: &str = "Hack";

/// Bundled font bytes shared directly from `crates/ledger-gui/assets/fonts/`.
pub fn bundled_fonts() -> Vec<Cow<'static, [u8]>> {
    vec![
        Cow::Borrowed(include_bytes!(
            "../../../crates/ledger-gui/assets/fonts/InterTab-Regular.ttf"
        )),
        Cow::Borrowed(include_bytes!(
            "../../../crates/ledger-gui/assets/fonts/InterTab-SemiBold.ttf"
        )),
        Cow::Borrowed(include_bytes!(
            "../../../crates/ledger-gui/assets/fonts/InterTab-Bold.ttf"
        )),
        Cow::Borrowed(include_bytes!(
            "../../../crates/ledger-gui/assets/fonts/Hack-Regular.ttf"
        )),
    ]
}

/// Register the repo's bundled fonts on GPUI's text system.
pub fn install_fonts(cx: &App) -> gpui::Result<()> {
    cx.text_system().add_fonts(bundled_fonts())
}

pub fn ui_font(weight: FontWeight) -> Font {
    Font {
        family: SharedString::from(UI_FONT_FAMILY),
        weight,
        ..Default::default()
    }
}

pub fn mono_font() -> Font {
    Font {
        family: SharedString::from(MONO_FONT_FAMILY),
        weight: FontWeight::NORMAL,
        ..Default::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode {
    Light,
    Dark,
}

impl ThemeMode {
    pub fn toggle(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::Light,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Light => "Wanderbooks Light",
            Self::Dark => "Wanderbooks Dark",
        }
    }

    pub fn palette(self) -> Palette {
        match self {
            Self::Light => Palette::light(),
            Self::Dark => Palette::dark(),
        }
    }
}

/// Colors matching `crates/ledger-gui/src/theme.rs` hex-for-hex.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub bg: Hsla,
    pub surface: Hsla,
    pub sidebar: Hsla,
    pub hover: Hsla,
    pub selected: Hsla,
    pub border: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub faint: Hsla,
    pub accent: Hsla,
    pub accent_soft: Hsla,
    pub positive: Hsla,
    pub negative: Hsla,
    pub warning: Hsla,
    pub warning_soft: Hsla,
    pub negative_soft: Hsla,
    pub positive_soft: Hsla,
    pub series: [Hsla; 6],
    pub term_bg: Hsla,
    pub term_fg: Hsla,
    pub term_cursor: Hsla,
}

fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

impl Palette {
    pub fn light() -> Self {
        Self {
            bg: c(0xF6F6F4),
            surface: c(0xFFFFFF),
            sidebar: c(0xEFEFEC),
            hover: c(0xF2F2F0),
            selected: c(0xE8E9FB),
            border: c(0xE4E4E0),
            text: c(0x1B1B1F),
            muted: c(0x676770),
            faint: c(0x9C9CA4),
            accent: c(0x4F46E5),
            accent_soft: c(0xEEEEFD),
            positive: c(0x15803D),
            negative: c(0xB91C1C),
            warning: c(0xB45309),
            warning_soft: c(0xFEF3E2),
            negative_soft: c(0xFDECEC),
            positive_soft: c(0xE8F5EC),
            series: [
                c(0x4F46E5),
                c(0x0D9488),
                c(0xD97706),
                c(0xDB2777),
                c(0x2563EB),
                c(0x64748B),
            ],
            term_bg: c(0x151618),
            term_fg: c(0xECECEE),
            term_cursor: c(0x8B93FA),
        }
    }

    pub fn dark() -> Self {
        Self {
            bg: c(0x111214),
            surface: c(0x191A1D),
            sidebar: c(0x151618),
            hover: c(0x222327),
            selected: c(0x262745),
            border: c(0x2A2B30),
            text: c(0xECECEE),
            muted: c(0xA3A3AC),
            faint: c(0x6E6E78),
            accent: c(0x8B93FA),
            accent_soft: c(0x242545),
            positive: c(0x4ADE80),
            negative: c(0xF87171),
            warning: c(0xFBBF24),
            warning_soft: c(0x332916),
            negative_soft: c(0x3A1C1E),
            positive_soft: c(0x163022),
            series: [
                c(0x8B93FA),
                c(0x2DD4BF),
                c(0xFBBF24),
                c(0xF472B6),
                c(0x60A5FA),
                c(0x94A3B8),
            ],
            term_bg: c(0x111214),
            term_fg: c(0xECECEE),
            term_cursor: c(0x8B93FA),
        }
    }
}
