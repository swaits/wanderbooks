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

    fn be_u16(b: &[u8], off: usize) -> u16 {
        u16::from_be_bytes([b[off], b[off + 1]])
    }

    fn be_i16(b: &[u8], off: usize) -> i16 {
        i16::from_be_bytes([b[off], b[off + 1]])
    }

    fn be_u32(b: &[u8], off: usize) -> u32 {
        u32::from_be_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
    }

    fn ttf_table<'a>(ttf: &'a [u8], tag: &[u8; 4]) -> &'a [u8] {
        let num_tables = usize::from(be_u16(ttf, 4));
        for i in 0..num_tables {
            let rec = 12 + i * 16;
            if &ttf[rec..rec + 4] == tag {
                let off = be_u32(ttf, rec + 8) as usize;
                let len = be_u32(ttf, rec + 12) as usize;
                return &ttf[off..off + len];
            }
        }
        panic!("missing TTF table {:?}", std::str::from_utf8(tag));
    }

    fn cmap_glyph_id(cmap: &[u8], cp: u32) -> Option<u16> {
        let nsub = usize::from(be_u16(cmap, 2));
        for i in 0..nsub {
            let rec = 4 + i * 8;
            let pid = be_u16(cmap, rec);
            let eid = be_u16(cmap, rec + 2);
            let off = be_u32(cmap, rec + 4) as usize;
            // Unicode (0, 3) or Windows Unicode BMP (3, 1), format 4.
            if !((pid == 0 && eid == 3) || (pid == 3 && eid == 1)) {
                continue;
            }
            if be_u16(cmap, off) != 4 {
                continue;
            }
            let seg_count = usize::from(be_u16(cmap, off + 6)) / 2;
            let end_base = off + 14;
            let start_base = end_base + 2 * seg_count + 2;
            let delta_base = start_base + 2 * seg_count;
            let range_base = delta_base + 2 * seg_count;
            for s in 0..seg_count {
                let end = u32::from(be_u16(cmap, end_base + 2 * s));
                let start = u32::from(be_u16(cmap, start_base + 2 * s));
                if cp < start || cp > end || start == 0xFFFF {
                    continue;
                }
                let delta = i32::from(be_i16(cmap, delta_base + 2 * s));
                let roff = usize::from(be_u16(cmap, range_base + 2 * s));
                let gid = if roff == 0 {
                    ((cp as i32 + delta) & 0xFFFF) as u16
                } else {
                    let addr = range_base + 2 * s + roff + 2 * (cp - start) as usize;
                    let raw = be_u16(cmap, addr);
                    if raw == 0 {
                        0
                    } else {
                        ((i32::from(raw) + delta) & 0xFFFF) as u16
                    }
                };
                if gid != 0 {
                    return Some(gid);
                }
            }
        }
        None
    }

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
        assert_eq!(be_u32(FONT_BYTES, 0), 0x0001_0000, "TrueType sfnt tag");
        let name_tbl = ttf_table(FONT_BYTES, b"name");
        let head = ttf_table(FONT_BYTES, b"head");
        let cmap = ttf_table(FONT_BYTES, b"cmap");
        let loca = ttf_table(FONT_BYTES, b"loca");
        let long_loca = be_i16(head, 50) == 1;
        assert!(long_loca, "expected 32-bit loca offsets in Phosphor.ttf");

        // Confirm the font's family name record matches FONT_FAMILY.
        let count = usize::from(be_u16(name_tbl, 2));
        let str_off = usize::from(be_u16(name_tbl, 4));
        let mut has_family = false;
        for i in 0..count {
            let rec = 6 + i * 12;
            let pid = be_u16(name_tbl, rec);
            let nid = be_u16(name_tbl, rec + 6);
            let len = usize::from(be_u16(name_tbl, rec + 8));
            let off = usize::from(be_u16(name_tbl, rec + 10));
            if pid == 3 && nid == 1 {
                let raw = &name_tbl[str_off + off..str_off + off + len];
                let units: Vec<u16> = raw
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_be_bytes(*c))
                    .collect();
                if String::from_utf16(&units).ok().as_deref() == Some(FONT_FAMILY) {
                    has_family = true;
                }
            }
        }
        assert!(has_family, "bundled font must declare family {FONT_FAMILY}");

        for &(name, glyph) in ALL {
            let cp = u32::from(glyph.chars().next().unwrap());
            let gid = cmap_glyph_id(cmap, cp)
                .unwrap_or_else(|| panic!("icon {name} (U+{cp:04X}) missing from Phosphor.ttf"));
            let start = be_u32(loca, usize::from(gid) * 4);
            let end = be_u32(loca, usize::from(gid) * 4 + 4);
            assert!(
                end > start,
                "icon {name} (gid {gid}) has empty outline in Phosphor.ttf"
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
