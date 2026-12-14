//! Look and feel of the GPUI viewer: the Wanderbooks Light and Dark
//! palettes (hex for hex with the egui viewer's theme.rs), the bundled
//! InterTab (tabular figures) and Hack fonts, and the Phosphor icon font
//! the sections' and events' glyphs (nav.rs, journal.rs) are drawn in.

use gpui::{App, Font, FontWeight, Hsla, SharedString, rgb};
use std::borrow::Cow;

pub const UI_FONT_FAMILY: &str = "InterTab tnum";
pub const MONO_FONT_FAMILY: &str = "Hack";
pub const ICON_FONT_FAMILY: &str = crate::icons::FONT_FAMILY;

/// The fonts the viewer draws with, the same files the egui viewer ships.
pub fn bundled_fonts() -> Vec<Cow<'static, [u8]>> {
    vec![
        Cow::Borrowed(include_bytes!("../../assets/fonts/InterTab-Regular.ttf")),
        Cow::Borrowed(include_bytes!("../../assets/fonts/InterTab-SemiBold.ttf")),
        Cow::Borrowed(include_bytes!("../../assets/fonts/InterTab-Bold.ttf")),
        Cow::Borrowed(include_bytes!("../../assets/fonts/Hack-Regular.ttf")),
        Cow::Borrowed(crate::icons::FONT_BYTES),
    ]
}

/// Register the bundled fonts on GPUI's text system.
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

pub fn icon_font() -> Font {
    Font {
        family: SharedString::from(ICON_FONT_FAMILY),
        weight: FontWeight::NORMAL,
        ..Default::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Light,
    Dark,
}

impl Mode {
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

/// The egui viewer's palette, hex for hex.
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
    pub new_highlight: Hsla,
    pub series: [Hsla; 6],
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
            new_highlight: c(0xFFF7D6),
            series: [
                c(0x4F46E5),
                c(0x0D9488),
                c(0xD97706),
                c(0xDB2777),
                c(0x2563EB),
                c(0x64748B),
            ],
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
            new_highlight: c(0x363118),
            series: [
                c(0x8B93FA),
                c(0x2DD4BF),
                c(0xFBBF24),
                c(0xF472B6),
                c(0x60A5FA),
                c(0x94A3B8),
            ],
        }
    }
}

/// Window widths below which the sidebar folds to a rail of icons, as the
/// egui viewer's company.rs COMPACT_BELOW.
pub const COMPACT_BELOW: f32 = crate::company::COMPACT_BELOW;
/// Full sidebar width, and the rail's.
pub const SIDEBAR_W: f32 = 224.0;
pub const RAIL_W: f32 = 60.0;

#[cfg(all(test, feature = "gpui-tests"))]
mod tests {
    use super::*;

    #[test]
    fn bundled_fonts_include_independent_phosphor_bytes() {
        let fonts = bundled_fonts();
        assert!(
            fonts
                .iter()
                .any(|bytes| bytes.as_ref() == crate::icons::FONT_BYTES),
            "bundled_fonts must embed crate::icons::FONT_BYTES"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn offscreen_text_system_registers_phosphor_and_resolves_all_icons() {
        let text_system = gpui_platform::current_platform(true).text_system();
        let mut cx = gpui::HeadlessAppContext::new(text_system);
        cx.update(|app| {
            install_fonts(app).expect("bundled fonts register on GPUI text system");
            let families = app.text_system().all_font_names();
            for family in [UI_FONT_FAMILY, MONO_FONT_FAMILY, ICON_FONT_FAMILY] {
                assert!(
                    families.iter().any(|name| name == family),
                    "bundled family `{family}` missing from text system: {families:?}"
                );
            }
            let font_id = app.text_system().resolve_font(&icon_font());
            let resolved = app
                .text_system()
                .get_font_for_id(font_id)
                .expect("ICON_FONT_FAMILY must resolve directly, not via fallback");
            assert_eq!(resolved.family.as_ref(), ICON_FONT_FAMILY);

            for &(name, glyph) in crate::icons::ALL {
                let mut chars = glyph.chars();
                let ch = chars.next().expect("non-empty icon");
                assert!(chars.next().is_none(), "icon {name} must be 1 char");
                let adv = app
                    .text_system()
                    .advance(font_id, gpui::px(16.0), ch)
                    .unwrap_or_else(|e| {
                        panic!("icon {name} ({glyph:?}) missing in {ICON_FONT_FAMILY}: {e:#}")
                    });
                assert!(
                    adv.width > gpui::px(0.0),
                    "icon {name} advance width must be positive, got {:?}",
                    adv.width
                );
                let bounds = app
                    .text_system()
                    .typographic_bounds(font_id, gpui::px(16.0), ch)
                    .unwrap_or_else(|e| {
                        panic!("icon {name} bounds missing in {ICON_FONT_FAMILY}: {e:#}")
                    });
                assert!(
                    bounds.size.width > gpui::px(0.0) && bounds.size.height > gpui::px(0.0),
                    "icon {name} typographic bounds must be non-empty, got {bounds:?}"
                );
            }
        });
    }
}
