//! Look and feel of the GPUI viewer: the Wanderbooks Light and Dark
//! palettes (hex for hex with the egui viewer's theme.rs), the bundled
//! InterTab (tabular figures) and Hack fonts, the Phosphor icon font
//! the sections' and events' glyphs (nav.rs, journal.rs) are drawn in,
//! the Noto Emoji and emoji-icon-font symbol fallbacks, and the PDFs'
//! Noto script fallbacks (`ledger_import::fonts::FALLBACKS`).

use gpui::{App, Font, FontFallbacks, FontWeight, Hsla, SharedString, rgb};
use std::borrow::Cow;
use std::sync::LazyLock;

pub const UI_FONT_FAMILY: &str = "InterTab tnum";
pub const MONO_FONT_FAMILY: &str = "Hack";
pub const ICON_FONT_FAMILY: &str = crate::icons::FONT_FAMILY;
pub const EMOJI_FONT_FAMILY: &str = "Noto Emoji";
pub const SYMBOL_FONT_FAMILY: &str = "emoji";

/// The fonts the viewer draws with: InterTab, Hack, Phosphor, Noto Emoji,
/// emoji-icon-font, and the PDFs' Noto script fallbacks (`ledger_import::fonts::FALLBACKS`,
/// shared by static slice pointer so each font lives in the binary once).
pub fn bundled_fonts() -> Vec<Cow<'static, [u8]>> {
    let mut fonts: Vec<Cow<'static, [u8]>> = vec![
        Cow::Borrowed(include_bytes!("../../assets/fonts/InterTab-Regular.ttf")),
        Cow::Borrowed(include_bytes!("../../assets/fonts/InterTab-SemiBold.ttf")),
        Cow::Borrowed(include_bytes!("../../assets/fonts/InterTab-Bold.ttf")),
        Cow::Borrowed(include_bytes!("../../assets/fonts/Hack-Regular.ttf")),
        Cow::Borrowed(crate::icons::FONT_BYTES),
        Cow::Borrowed(include_bytes!("../../assets/fonts/NotoEmoji-Regular.ttf")),
        Cow::Borrowed(include_bytes!("../../assets/fonts/emoji-icon-font.ttf")),
    ];
    fonts.extend(
        ledger_import::fonts::FALLBACKS
            .iter()
            .map(|(_, bytes)| Cow::Borrowed(*bytes)),
    );
    fonts
}

/// Register the bundled fonts on GPUI's text system.
pub fn install_fonts(cx: &App) -> gpui::Result<()> {
    cx.text_system().add_fonts(bundled_fonts())
}

fn ui_fallbacks() -> Vec<String> {
    let mut list = vec![
        ICON_FONT_FAMILY.to_owned(),
        EMOJI_FONT_FAMILY.to_owned(),
        SYMBOL_FONT_FAMILY.to_owned(),
    ];
    list.extend(
        ledger_import::fonts::FALLBACKS
            .iter()
            .map(|(name, _)| (*name).to_owned()),
    );
    list
}

fn mono_fallbacks() -> Vec<String> {
    let mut list = vec![
        UI_FONT_FAMILY.to_owned(),
        EMOJI_FONT_FAMILY.to_owned(),
        SYMBOL_FONT_FAMILY.to_owned(),
    ];
    list.extend(
        ledger_import::fonts::FALLBACKS
            .iter()
            .map(|(name, _)| (*name).to_owned()),
    );
    list
}

pub fn ui_font(weight: FontWeight) -> Font {
    static FALLBACKS: LazyLock<FontFallbacks> =
        LazyLock::new(|| FontFallbacks::from_fonts(ui_fallbacks()));
    Font {
        family: SharedString::from(UI_FONT_FAMILY),
        weight,
        fallbacks: Some(FALLBACKS.clone()),
        ..Default::default()
    }
}

pub fn mono_font() -> Font {
    static FALLBACKS: LazyLock<FontFallbacks> =
        LazyLock::new(|| FontFallbacks::from_fonts(mono_fallbacks()));
    Font {
        family: SharedString::from(MONO_FONT_FAMILY),
        weight: FontWeight::NORMAL,
        fallbacks: Some(FALLBACKS.clone()),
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

    fn face_family_names(face: &ttf_parser::Face<'_>) -> Vec<String> {
        face.names()
            .into_iter()
            .filter(|n| n.name_id == ttf_parser::name_id::FAMILY)
            .filter_map(|n| n.to_string())
            .collect()
    }

    fn bundled_stack_covers(
        faces: &[(&str, ttf_parser::Face<'_>)],
        stack: &[&str],
        ch: char,
    ) -> bool {
        stack.iter().any(|family| {
            faces
                .iter()
                .filter(|(name, _)| name == family)
                .any(|(_, face)| {
                    face.glyph_index(ch).is_some_and(|gid| {
                        gid.0 != 0
                            && face
                                .glyph_bounding_box(gid)
                                .is_some_and(|bb| bb.width() > 0 && bb.height() > 0)
                    })
                })
        })
    }

    #[test]
    fn bundled_fonts_include_all_expected_families_and_share_fallback_pointers() {
        let fonts = bundled_fonts();
        let expected_len = 7 + ledger_import::fonts::FALLBACKS.len();
        assert_eq!(
            fonts.len(),
            expected_len,
            "bundled_fonts must contain the 7 viewer fonts plus {} PDF fallbacks",
            ledger_import::fonts::FALLBACKS.len()
        );
        for (name, bytes) in &ledger_import::fonts::FALLBACKS {
            assert!(
                fonts.iter().any(|b| std::ptr::eq(b.as_ref(), *bytes)),
                "{name} must be ledger-import's own bytes, not a copy"
            );
        }
        let mut parsed_families = Vec::new();
        for bytes in &fonts {
            let face = ttf_parser::Face::parse(bytes.as_ref(), 0).expect("valid bundled font");
            parsed_families.extend(face_family_names(&face));
        }
        for family in [
            UI_FONT_FAMILY,
            MONO_FONT_FAMILY,
            ICON_FONT_FAMILY,
            "Noto Emoji",
            "emoji",
        ] {
            assert!(
                parsed_families.iter().any(|f| f == family),
                "missing family `{family}` in bundled_fonts: {parsed_families:?}"
            );
        }
        for (family, _) in &ledger_import::fonts::FALLBACKS {
            assert!(
                parsed_families.iter().any(|f| f == family),
                "missing fallback family `{family}` in bundled_fonts: {parsed_families:?}"
            );
        }
    }

    #[test]
    fn ui_and_mono_fonts_keep_primary_families_and_order_fallbacks() {
        let fallback_names: Vec<&str> = ledger_import::fonts::FALLBACKS
            .iter()
            .map(|(n, _)| *n)
            .collect();
        for weight in [FontWeight::NORMAL, FontWeight::SEMIBOLD, FontWeight::BOLD] {
            let f = ui_font(weight);
            assert_eq!(f.family.as_ref(), UI_FONT_FAMILY);
            assert_eq!(f.weight, weight);
            let fb = f
                .fallbacks
                .as_ref()
                .expect("ui_font must configure FontFallbacks");
            let list: Vec<&str> = fb.fallback_list().iter().map(String::as_str).collect();
            assert_eq!(
                list,
                [
                    vec![ICON_FONT_FAMILY, "Noto Emoji", "emoji"],
                    fallback_names.clone()
                ]
                .concat()
            );
        }
        let mono = mono_font();
        assert_eq!(mono.family.as_ref(), MONO_FONT_FAMILY);
        assert_eq!(mono.weight, FontWeight::NORMAL);
        let mono_fb = mono
            .fallbacks
            .as_ref()
            .expect("mono_font must configure FontFallbacks");
        let mono_list: Vec<&str> = mono_fb.fallback_list().iter().map(String::as_str).collect();
        assert_eq!(
            mono_list,
            [vec![UI_FONT_FAMILY, "Noto Emoji", "emoji"], fallback_names].concat()
        );
        let icon = icon_font();
        assert_eq!(icon.family.as_ref(), ICON_FONT_FAMILY);
        assert!(icon.fallbacks.is_none());
    }

    #[test]
    fn bundled_fonts_cover_scripts_symbols_and_viewer_source() {
        let fonts = bundled_fonts();
        let mut faces = Vec::new();
        for bytes in &fonts {
            let face = ttf_parser::Face::parse(bytes.as_ref(), 0).expect("valid bundled font");
            for fam in face_family_names(&face) {
                faces.push((Box::leak(fam.into_boxed_str()) as &str, face.clone()));
            }
        }
        let ui_f = ui_font(FontWeight::NORMAL);
        let ui_stack: Vec<&str> = std::iter::once(UI_FONT_FAMILY)
            .chain(
                ui_f.fallbacks
                    .as_ref()
                    .map(|f| {
                        f.fallback_list()
                            .iter()
                            .map(String::as_str)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default(),
            )
            .collect();
        let mono_f = mono_font();
        let mono_stack: Vec<&str> = std::iter::once(MONO_FONT_FAMILY)
            .chain(
                mono_f
                    .fallbacks
                    .as_ref()
                    .map(|f| {
                        f.fallback_list()
                            .iter()
                            .map(String::as_str)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default(),
            )
            .collect();

        // Negative control: unassigned code point and uncovered script (Cherokee).
        for ch in ['\u{0378}', '\u{13E3}'] {
            assert!(
                !bundled_stack_covers(&faces, &ui_stack, ch),
                "unexpected bundled coverage for control char {ch:?}"
            );
        }

        for text in [
            "北京 東京 서울",
            "مكتب الرياض",
            "שכר דירה",
            "ค่าเช่า",
            "किराया",
        ] {
            for ch in text.chars().filter(|c| !c.is_whitespace()) {
                assert!(
                    bundled_stack_covers(&faces, &ui_stack, ch),
                    "ui stack missing glyph for {ch:?} in {text}"
                );
                assert!(
                    bundled_stack_covers(&faces, &mono_stack, ch),
                    "mono stack missing glyph for {ch:?} in {text}"
                );
            }
        }

        let symbols = "⏵⏴⏶⏷📆🗐✔❕💡💬🔴⚙•…";
        for ch in symbols.chars() {
            assert!(
                bundled_stack_covers(&faces, &ui_stack, ch),
                "ui stack missing symbol glyph for {ch:?}"
            );
        }

        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut queue = vec![src];
        let mut seen = 0usize;
        while let Some(path) = queue.pop() {
            if path.is_dir() {
                queue.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
                continue;
            }
            if path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            for (n, line) in std::fs::read_to_string(&path).unwrap().lines().enumerate() {
                let code = line.trim_start();
                if code.starts_with("//") {
                    continue;
                }
                for ch in code.chars().filter(|c| {
                    !c.is_ascii() && *c != '\u{FE0F}' && !('\u{E000}'..='\u{F8FF}').contains(c)
                }) {
                    seen += 1;
                    assert!(
                        bundled_stack_covers(&faces, &ui_stack, ch),
                        "ui stack missing source glyph for {ch:?} at {}:{}",
                        path.display(),
                        n + 1
                    );
                }
            }
        }
        assert!(seen > 50, "the source walk found only {seen} characters");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn offscreen_text_system_registers_all_families_and_shapes_scripts_and_symbols() {
        let text_system = gpui_platform::current_platform(true).text_system();
        let mut cx = gpui::HeadlessAppContext::new(text_system);
        cx.update(|app| {
            install_fonts(app).expect("bundled fonts register on GPUI text system");
            let families = app.text_system().all_font_names();
            for family in [
                UI_FONT_FAMILY,
                MONO_FONT_FAMILY,
                ICON_FONT_FAMILY,
                "Noto Emoji",
                "emoji",
            ] {
                assert!(
                    families.iter().any(|name| name == family),
                    "bundled family `{family}` missing from text system: {families:?}"
                );
            }
            for (family, _) in &ledger_import::fonts::FALLBACKS {
                assert!(
                    families.iter().any(|name| name == family),
                    "fallback family `{family}` missing from text system: {families:?}"
                );
            }
            let wts = gpui::WindowTextSystem::new(app.text_system().clone());
            for font in [
                ui_font(FontWeight::NORMAL),
                ui_font(FontWeight::SEMIBOLD),
                ui_font(FontWeight::BOLD),
                mono_font(),
            ] {
                let expected_family = font.family.clone();
                let resolved_id = app.text_system().resolve_font(&font);
                let resolved = app
                    .text_system()
                    .get_font_for_id(resolved_id)
                    .expect("primary family must resolve directly");
                assert_eq!(resolved.family, expected_family);

                for text in [
                    "北京 東京 서울",
                    "مكتب الرياض",
                    "שכר דירה",
                    "ค่าเช่า",
                    "किराया",
                ] {
                    let run = gpui::TextRun {
                        len: text.len(),
                        font: font.clone(),
                        color: gpui::black(),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let shaped =
                        wts.layout_line(SharedString::from(text), gpui::px(14.0), &[run], None);
                    assert!(
                        shaped.width > gpui::px(0.0),
                        "shaped width must be positive for `{text}` in {:?}",
                        font.family
                    );
                    assert!(
                        !shaped.runs.is_empty(),
                        "expected shaped runs for `{text}` in {:?}",
                        font.family
                    );
                    for srun in &shaped.runs {
                        for glyph in &srun.glyphs {
                            assert_ne!(
                                glyph.id.0, 0,
                                "missing glyph (.notdef) for `{text}` in {:?}",
                                font.family
                            );
                        }
                    }
                }
            }

            let symbols = "⏵⏴⏶⏷📆🗐✔❕💡💬🔴⚙•…";
            let run = gpui::TextRun {
                len: symbols.len(),
                font: ui_font(FontWeight::NORMAL),
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let shaped = wts.layout_line(SharedString::from(symbols), gpui::px(14.0), &[run], None);
            assert!(shaped.width > gpui::px(0.0));
            for srun in &shaped.runs {
                for glyph in &srun.glyphs {
                    assert_ne!(glyph.id.0, 0, "missing glyph (.notdef) in symbols");
                }
            }
        });
    }
}
