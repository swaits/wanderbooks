//! Toolkit-independent Phosphor Regular icons and bundled offline font.
//!
//! Only the codepoints used by the GPUI viewer (`ui::*`) and shared viewer
//! modules (`nav`, `connections`, `schemes`) live here, avoiding a generated
//! table of thousands of unused glyphs while keeping every viewer icon in one
//! place.
//!
//! The font file (`assets/fonts/Phosphor.ttf`, MIT License, Phosphor Icons
//! v2.1) is bundled verbatim alongside `assets/fonts/Phosphor-LICENSE.txt`.

/// Family name embedded in `assets/fonts/Phosphor.ttf`.
pub const FONT_FAMILY: &str = "Phosphor";

/// Bundled Phosphor Regular TrueType font bytes.
pub const FONT_BYTES: &[u8] = include_bytes!("../assets/fonts/Phosphor.ttf");

macro_rules! define_icons {
    ($($name:ident = $code:literal),* $(,)?) => {
        $(pub const $name: &str = $code;)*

        /// Every icon constant defined by this module as `(name, glyph)`.
        pub const ALL: &[(&str, &str)] = &[
            $((stringify!($name), $name)),*
        ];
    };
}

define_icons! {
    ADDRESS_BOOK = "\u{E6F8}",
    ARCHIVE = "\u{E00C}",
    ARROWS_CLOCKWISE = "\u{E094}",
    ARROW_CLOCKWISE = "\u{E036}",
    ARROW_FAT_UP = "\u{E52E}",
    ARROW_LEFT = "\u{E058}",
    ARROW_RIGHT = "\u{E06C}",
    ARROW_SQUARE_OUT = "\u{E5DE}",
    ARROW_UP_RIGHT = "\u{E092}",
    BANK = "\u{E0B4}",
    BOOKS = "\u{E758}",
    BOOK_OPEN = "\u{E0E6}",
    BRIEFCASE = "\u{E0EE}",
    BUILDINGS = "\u{E102}",
    CALENDAR_BLANK = "\u{E10A}",
    CALENDAR_CHECK = "\u{E712}",
    CARET_DOWN = "\u{E136}",
    CARET_LEFT = "\u{E138}",
    CARET_RIGHT = "\u{E13A}",
    CARET_UP = "\u{E13C}",
    CHART_BAR = "\u{E150}",
    CHART_BAR_HORIZONTAL = "\u{E152}",
    CHAT_CENTERED_TEXT = "\u{E166}",
    CHECK = "\u{E182}",
    CHECK_CIRCLE = "\u{E184}",
    CHECK_SQUARE = "\u{E186}",
    CIRCLE = "\u{E18A}",
    CIRCLE_DASHED = "\u{E602}",
    CIRCLE_NOTCH = "\u{EB44}",
    CLOCK = "\u{E19A}",
    CLOCK_COUNTER_CLOCKWISE = "\u{E1A0}",
    CLOUD_ARROW_UP = "\u{E1AE}",
    COPY = "\u{E1CA}",
    EMPTY = "\u{EDBC}",
    FILE = "\u{E230}",
    FILES = "\u{E710}",
    FILE_ARROW_UP = "\u{E61E}",
    FILE_IMAGE = "\u{EA24}",
    FILE_PDF = "\u{E702}",
    FILE_TEXT = "\u{E23A}",
    FLAG = "\u{E244}",
    FOLDER = "\u{E24A}",
    FOLDER_OPEN = "\u{E256}",
    FUNNEL = "\u{E266}",
    HOURGLASS = "\u{E2B2}",
    INFO = "\u{E2CE}",
    LIST_BULLETS = "\u{E2F2}",
    LOCK = "\u{E2FA}",
    LOCK_OPEN = "\u{E306}",
    MAGNIFYING_GLASS = "\u{E30C}",
    MOON = "\u{E330}",
    PACKAGE = "\u{E390}",
    PALETTE = "\u{E6C8}",
    PAPERCLIP = "\u{E39A}",
    PLUGS = "\u{EB56}",
    PLUGS_CONNECTED = "\u{EB5A}",
    PLUS = "\u{E3D4}",
    RECEIPT = "\u{E3EC}",
    SCROLL = "\u{EB7A}",
    SEAL_CHECK = "\u{E606}",
    SORT_DESCENDING = "\u{E446}",
    SQUARE = "\u{E45E}",
    SQUARES_FOUR = "\u{E464}",
    SUN = "\u{E472}",
    TREE_STRUCTURE = "\u{E67C}",
    TREND_UP = "\u{E4AE}",
    USERS = "\u{E4D6}",
    WARNING = "\u{E4E0}",
    WARNING_CIRCLE = "\u{E4E2}",
    X = "\u{E4F6}",
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn constants_are_unique_single_pua_chars() {
        let mut names = HashSet::new();
        let mut chars = HashSet::new();
        for &(name, glyph) in ALL {
            assert!(names.insert(name), "duplicate icon name {name}");
            let mut it = glyph.chars();
            let ch = it.next().expect("non-empty icon");
            assert!(it.next().is_none(), "icon {name} must be a single scalar");
            assert!(
                ('\u{E000}'..='\u{F8FF}').contains(&ch),
                "icon {name} ({ch:?}) outside Private Use Area"
            );
            assert!(chars.insert(ch), "duplicate codepoint for {name}");
        }
    }

    #[test]
    fn every_icon_maps_to_a_non_empty_glyph_in_bundled_phosphor_ttf() {
        use skrifa::{prelude::*, string::StringId};

        let face = FontRef::new(FONT_BYTES).expect("bundled Phosphor font");
        let cmap = face.charmap();
        let metrics = face.glyph_metrics(Size::unscaled(), LocationRef::default());
        assert!(
            face.localized_strings(StringId::FAMILY_NAME)
                .any(|name| name.to_string() == FONT_FAMILY),
            "bundled font must declare family {FONT_FAMILY}"
        );
        for &(name, glyph) in ALL {
            let ch = glyph.chars().next().unwrap();
            let id = cmap
                .map(ch)
                .unwrap_or_else(|| panic!("{name} missing from Phosphor.ttf"));
            let bounds = metrics
                .bounds(id)
                .unwrap_or_else(|| panic!("{name} has no outline"));
            assert!(
                bounds.x_max > bounds.x_min && bounds.y_max > bounds.y_min,
                "{name} has an empty outline"
            );
        }
    }

    #[test]
    fn shared_nav_and_connection_icons_are_in_registry() {
        let glyphs: HashSet<&str> = ALL.iter().map(|&(_, g)| g).collect();
        for section in crate::nav::Section::ALL {
            assert!(
                glyphs.contains(section.icon()),
                "section {section:?} icon missing from icons::ALL"
            );
        }
        for link in [
            crate::connections::Link::None,
            crate::connections::Link::Connected,
        ] {
            let g = link.glyph().expect("link state has icon");
            assert!(
                glyphs.contains(g),
                "connection link {link:?} icon missing from icons::ALL"
            );
        }
    }
}
