//! Look and feel: the palette of the color scheme in force (schemes.rs),
//! toolkit-free sRGB colors, and the company badge hues.

/// An opaque sRGB color, toolkit-free.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const BLACK: Self = Self::from_rgb(0, 0, 0);
    pub const WHITE: Self = Self::from_rgb(255, 255, 255);

    pub const fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub const fn r(self) -> u8 {
        self.r
    }

    pub const fn g(self) -> u8 {
        self.g
    }

    pub const fn b(self) -> u8 {
        self.b
    }
}

/// Colors for one mode. Every color in the app comes from here.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub bg: Rgb,
    pub surface: Rgb,
    pub sidebar: Rgb,
    pub hover: Rgb,
    pub selected: Rgb,
    pub border: Rgb,
    pub text: Rgb,
    pub muted: Rgb,
    pub faint: Rgb,
    pub accent: Rgb,
    pub accent_soft: Rgb,
    pub positive: Rgb,
    pub negative: Rgb,
    pub warning: Rgb,
    pub warning_soft: Rgb,
    pub negative_soft: Rgb,
    pub positive_soft: Rgb,
    pub new_highlight: Rgb,
    /// Chart series, in order.
    pub series: [Rgb; 6],
}

pub const LIGHT: Palette = Palette {
    bg: Rgb::from_rgb(0xF6, 0xF6, 0xF4),
    surface: Rgb::from_rgb(0xFF, 0xFF, 0xFF),
    sidebar: Rgb::from_rgb(0xEF, 0xEF, 0xEC),
    hover: Rgb::from_rgb(0xF2, 0xF2, 0xF0),
    selected: Rgb::from_rgb(0xE8, 0xE9, 0xFB),
    border: Rgb::from_rgb(0xE4, 0xE4, 0xE0),
    text: Rgb::from_rgb(0x1B, 0x1B, 0x1F),
    muted: Rgb::from_rgb(0x67, 0x67, 0x70),
    faint: Rgb::from_rgb(0x9C, 0x9C, 0xA4),
    accent: Rgb::from_rgb(0x4F, 0x46, 0xE5),
    accent_soft: Rgb::from_rgb(0xEE, 0xEE, 0xFD),
    positive: Rgb::from_rgb(0x15, 0x80, 0x3D),
    negative: Rgb::from_rgb(0xB9, 0x1C, 0x1C),
    warning: Rgb::from_rgb(0xB4, 0x53, 0x09),
    warning_soft: Rgb::from_rgb(0xFE, 0xF3, 0xE2),
    negative_soft: Rgb::from_rgb(0xFD, 0xEC, 0xEC),
    positive_soft: Rgb::from_rgb(0xE8, 0xF5, 0xEC),
    new_highlight: Rgb::from_rgb(0xFF, 0xF7, 0xD6),
    series: [
        Rgb::from_rgb(0x4F, 0x46, 0xE5),
        Rgb::from_rgb(0x0D, 0x94, 0x88),
        Rgb::from_rgb(0xD9, 0x77, 0x06),
        Rgb::from_rgb(0xDB, 0x27, 0x77),
        Rgb::from_rgb(0x25, 0x63, 0xEB),
        Rgb::from_rgb(0x64, 0x74, 0x8B),
    ],
};

pub const DARK: Palette = Palette {
    bg: Rgb::from_rgb(0x11, 0x12, 0x14),
    surface: Rgb::from_rgb(0x19, 0x1A, 0x1D),
    sidebar: Rgb::from_rgb(0x15, 0x16, 0x18),
    hover: Rgb::from_rgb(0x22, 0x23, 0x27),
    selected: Rgb::from_rgb(0x26, 0x27, 0x45),
    border: Rgb::from_rgb(0x2A, 0x2B, 0x30),
    text: Rgb::from_rgb(0xEC, 0xEC, 0xEE),
    muted: Rgb::from_rgb(0xA3, 0xA3, 0xAC),
    faint: Rgb::from_rgb(0x6E, 0x6E, 0x78),
    accent: Rgb::from_rgb(0x8B, 0x93, 0xFA),
    accent_soft: Rgb::from_rgb(0x24, 0x25, 0x45),
    positive: Rgb::from_rgb(0x4A, 0xDE, 0x80),
    negative: Rgb::from_rgb(0xF8, 0x71, 0x71),
    warning: Rgb::from_rgb(0xFB, 0xBF, 0x24),
    warning_soft: Rgb::from_rgb(0x33, 0x29, 0x16),
    negative_soft: Rgb::from_rgb(0x3A, 0x1C, 0x1E),
    positive_soft: Rgb::from_rgb(0x16, 0x30, 0x22),
    new_highlight: Rgb::from_rgb(0x36, 0x31, 0x18),
    series: [
        Rgb::from_rgb(0x8B, 0x93, 0xFA),
        Rgb::from_rgb(0x2D, 0xD4, 0xBF),
        Rgb::from_rgb(0xFB, 0xBF, 0x24),
        Rgb::from_rgb(0xF4, 0x72, 0xB6),
        Rgb::from_rgb(0x60, 0xA5, 0xFA),
        Rgb::from_rgb(0x94, 0xA3, 0xB8),
    ],
};

#[cfg(test)]
/// The company badges' hues, light and dark: one per company, chosen by
/// [`hue_index`] from the id of its books. Each is dark enough (light) or
/// bright enough (dark) that its letter (black or white, whichever reads
/// better) has 4.5:1 on it and it has 3:1 on every surface a badge sits
/// on, in the viewer's own two themes (the test below).
const BADGE_HUES: [(Rgb, Rgb); 8] = [
    // indigo
    (
        Rgb::from_rgb(0x4F, 0x46, 0xE5),
        Rgb::from_rgb(0x8B, 0x93, 0xFA),
    ),
    // teal
    (
        Rgb::from_rgb(0x0F, 0x76, 0x6E),
        Rgb::from_rgb(0x2D, 0xD4, 0xBF),
    ),
    // orange
    (
        Rgb::from_rgb(0xB4, 0x53, 0x09),
        Rgb::from_rgb(0xFB, 0xBF, 0x24),
    ),
    // rose
    (
        Rgb::from_rgb(0xBE, 0x18, 0x5D),
        Rgb::from_rgb(0xF4, 0x72, 0xB6),
    ),
    // blue
    (
        Rgb::from_rgb(0x1D, 0x4E, 0xD8),
        Rgb::from_rgb(0x60, 0xA5, 0xFA),
    ),
    // green
    (
        Rgb::from_rgb(0x15, 0x80, 0x3D),
        Rgb::from_rgb(0x4A, 0xDE, 0x80),
    ),
    // violet
    (
        Rgb::from_rgb(0x7E, 0x22, 0xCE),
        Rgb::from_rgb(0xC0, 0x84, 0xFC),
    ),
    // cyan
    (
        Rgb::from_rgb(0x0E, 0x74, 0x90),
        Rgb::from_rgb(0x22, 0xD3, 0xEE),
    ),
];

/// Which hue a company has: FNV-1a over the bytes of the id of its books,
/// modulo the number of hues. A function of the id alone (no seed, no
/// machine, no order of opening), so a company keeps its hue for ever and
/// on every machine; it is never changed without a new decision.
#[cfg(test)]
fn hue_index(book_id: &str) -> usize {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in book_id.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    (h % BADGE_HUES.len() as u64) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The saturation of a colour in HSL (0 for a grey).
    fn hsl_saturation(c: Rgb) -> f32 {
        let [r, g, b] = [c.r(), c.g(), c.b()].map(|v| f32::from(v) / 255.0);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let l = (max + min) / 2.0;
        if max == min {
            0.0
        } else {
            (max - min) / (1.0 - (2.0 * l - 1.0).abs())
        }
    }

    /// WCAG AA for each badge hue in both themes: its letter 4.5:1 on
    /// it, and 3:1 for the badge against every surface it is drawn on.
    /// Prints every measured ratio (`--nocapture`), and no hue is a grey
    /// (HSL saturation at least 0.4: a grey badge reads as disabled).
    #[test]
    fn every_badge_hue_reads_in_both_themes() {
        use crate::schemes::{contrast, on};
        let mut table = String::new();
        let mut failures = Vec::new();
        for (name, p, pick) in [("light", &LIGHT, 0), ("dark", &DARK, 1)] {
            for (i, hues) in BADGE_HUES.iter().enumerate() {
                let hue = if pick == 0 { hues.0 } else { hues.1 };
                let sat = hsl_saturation(hue);
                let letter = contrast(on(hue), hue);
                let mut line = format!("{name} hue {i} {hue:?}: sat {sat:.2} letter {letter:.2}");
                if sat < 0.4 {
                    failures.push(format!("{name} hue {i} {hue:?}: grey (sat {sat:.2})"));
                }
                if letter < 4.5 {
                    failures.push(format!("{name} hue {i} {hue:?}: letter {letter:.2}:1"));
                }
                // The tab's (in front, behind, hovered) and the card's.
                for (what, ground) in [
                    ("surface", p.surface),
                    ("sidebar", p.sidebar),
                    ("page", p.bg),
                    ("hover", p.hover),
                ] {
                    let r = contrast(hue, ground);
                    line.push_str(&format!(" {what} {r:.2}"));
                    if r < 3.0 {
                        failures.push(format!("{name} hue {i} {hue:?} on {what}: {r:.2}:1"));
                    }
                }
                table.push_str(&line);
                table.push('\n');
            }
        }
        println!("{table}");
        assert!(failures.is_empty(), "{failures:?}\n{table}");
    }

    #[test]
    fn a_hue_is_a_function_of_the_book_id_alone() {
        // Pinned: a change here recolours every company.
        assert_eq!(hue_index("alpha"), hue_index("alpha"));
        assert_eq!(hue_index(""), 0xcbf2_9ce4_8422_2325_u64 as usize % 8);
        let all: std::collections::HashSet<usize> =
            (0..200).map(|n| hue_index(&format!("books-{n}"))).collect();
        assert_eq!(all.len(), BADGE_HUES.len(), "every hue is used");
    }
}
