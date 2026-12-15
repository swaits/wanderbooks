//! Color schemes: the viewer's own (Wanderbooks Light and Dark) and twenty
//! families of popular editor schemes, each with all its variants, from
//! each scheme's official palette (table.rs names the sources).
//!
//! ```text
//! GOAL: the viewer can wear any of the well-known editor color schemes,
//!       and whichever it wears, every figure stays plainly legible.
//! SOURCE: owner, 2026-10-19 ("full blown colorscheme support … all the top
//!         neovim style colorschemes"; "on the order of 20 families, each
//!         with a flyout of all its variants"; "a light/dark/all filter").
//! INVARIANTS:
//!   1. A scheme only colors the viewer: it changes no figure, no text and
//!      nothing in the books, and the choice is kept with the viewer's own
//!      preferences.
//!   2. Every palette a scheme gives keeps every color that carries text
//!      or a figure (text, secondary and faintest text, gains, losses,
//!      warnings, links) at WCAG AA contrast (4.5:1) on every background
//!      it is drawn on (grounds()); a scheme's own color that falls short
//!      keeps its hue and saturation and is made lighter (dark schemes) or
//!      darker (light ones) just far enough. Gains, losses and text stay
//!      plainly different to the eye, and so do the chart series shown
//!      together. The scheme holds whatever the system's light or dark
//!      mode does later.
//!   3. Each scheme is light or dark as its background is; the filter
//!      shows exactly the schemes of the mode chosen.
//!   4. A remembered scheme that no longer exists falls back to the
//!      viewer's own scheme of the same mode.
//!   5. The menu lists the families alphabetically (case and accents
//!      aside), and each family's variants alphabetically (owner,
//!      2026-10-19).
//! ```

use crate::theme::{Palette, Rgb};

mod table;

/// A scheme's own colors, as its authors named them (see the table's
/// source, docs/color-schemes.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Core {
    /// The main background.
    pub bg: Rgb,
    /// A panel or sidebar background beside it.
    pub dim: Rgb,
    /// A raised surface (floats, the status line).
    pub raised: Rgb,
    /// The selection.
    pub sel: Rgb,
    /// Borders and splits.
    pub border: Rgb,
    /// The main text.
    pub fg: Rgb,
    /// Secondary text.
    pub muted: Rgb,
    /// Comments: the faintest text.
    pub faint: Rgb,
    /// The scheme's signature accent.
    pub accent: Rgb,
    /// Its named colors.
    pub red: Rgb,
    pub green: Rgb,
    pub yellow: Rgb,
    pub orange: Rgb,
    pub blue: Rgb,
    pub purple: Rgb,
    pub cyan: Rgb,
}

/// One scheme: a family's variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scheme {
    /// Its family ("Catppuccin").
    pub family: &'static str,
    /// Its variant ("Mocha").
    pub name: &'static str,
    /// Whether it is dark.
    pub dark: bool,
    /// Its colors; `None` for the viewer's own, whose palettes are
    /// hand-made (theme::LIGHT, theme::DARK).
    pub core: Option<Core>,
}

/// Which schemes the menu shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Filter {
    /// Light and dark.
    #[default]
    All,
    /// Light ones.
    Light,
    /// Dark ones.
    Dark,
}

impl Filter {
    /// What it is called in the menu and in the viewer's preferences.
    pub fn name(self) -> &'static str {
        match self {
            Filter::All => "All",
            Filter::Light => "Light",
            Filter::Dark => "Dark",
        }
    }

    /// The filter of that name, if any.
    pub fn from_name(name: &str) -> Option<Self> {
        [Filter::All, Filter::Light, Filter::Dark]
            .into_iter()
            .find(|f| f.name() == name)
    }

    /// Whether it shows `scheme` (INVARIANT 3).
    pub fn shows(self, scheme: &Scheme) -> bool {
        match self {
            Filter::All => true,
            Filter::Light => !scheme.dark,
            Filter::Dark => scheme.dark,
        }
    }
}

/// The viewer's own family.
pub const OWN: &str = "Wanderbooks";

/// The viewer's own schemes.
static OWN_SCHEMES: [Scheme; 2] = [
    Scheme {
        family: OWN,
        name: "Light",
        dark: false,
        core: None,
    },
    Scheme {
        family: OWN,
        name: "Dark",
        dark: true,
        core: None,
    },
];

/// Every scheme: the viewer's own first, then the families in menu order.
pub fn all() -> impl Iterator<Item = &'static Scheme> {
    OWN_SCHEMES.iter().chain(table::SCHEMES.iter())
}

/// How a name sorts: without case or accents ("Rosé" as "rose").
fn sort_key(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'ç' => 'c',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ñ' => 'n',
            'ò' | 'ó' | 'ô' | 'ö' | 'õ' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            c => c.to_ascii_lowercase(),
        })
        .collect()
}

/// The families in alphabetical order (INVARIANT 5), each with its
/// variants that `filter` shows, also alphabetical; a family none of whose
/// variants it shows is left out.
pub fn families(filter: Filter) -> Vec<(&'static str, Vec<&'static Scheme>)> {
    let mut out: Vec<(&'static str, Vec<&'static Scheme>)> = Vec::new();
    for s in all().filter(|s| filter.shows(s)) {
        match out.iter_mut().find(|(family, _)| *family == s.family) {
            Some((_, variants)) => variants.push(s),
            None => out.push((s.family, vec![s])),
        }
    }
    out.sort_by_key(|(family, _)| sort_key(family));
    for (_, variants) in &mut out {
        variants.sort_by_key(|s| sort_key(s.name));
    }
    out
}

/// The viewer's own scheme for light or dark.
pub fn own(dark: bool) -> &'static Scheme {
    &OWN_SCHEMES[usize::from(dark)]
}

impl Scheme {
    /// How it is kept in the viewer's preferences: "Family/Variant".
    pub fn key(&self) -> String {
        format!("{}/{}", self.family, self.name)
    }

    /// The scheme kept as `key`, else the viewer's own of mode `dark`
    /// (INVARIANT 4).
    pub fn from_key(key: &str, dark: bool) -> &'static Scheme {
        all().find(|s| s.key() == key).unwrap_or_else(|| own(dark))
    }

    /// How the menu names it.
    pub fn label(&self) -> String {
        if self.family == self.name {
            self.name.to_string()
        } else {
            format!("{} {}", self.family, self.name)
        }
    }

    /// The palette the viewer paints with (INVARIANT 2), made once per
    /// scheme.
    pub fn palette(&self) -> Palette {
        static MADE: std::sync::OnceLock<Vec<Palette>> = std::sync::OnceLock::new();
        let made = MADE.get_or_init(|| all().map(Scheme::make_palette).collect());
        all()
            .position(|s| s == self)
            .map_or_else(|| self.make_palette(), |i| made[i])
    }

    fn make_palette(&self) -> Palette {
        readable(match &self.core {
            None if self.dark => crate::theme::DARK,
            None => crate::theme::LIGHT,
            Some(core) => derive(core),
        })
    }

    /// A few of its colors, for the menu's swatch.
    pub fn swatch(&self) -> [Rgb; 5] {
        let p = self.palette();
        [p.bg, p.accent, p.positive, p.warning, p.negative]
    }
}

/// `a` moved toward `b` by `t` (0: `a`, 1: `b`).
pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let f = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Rgb::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}

/// WCAG relative luminance.
pub fn luminance(c: Rgb) -> f32 {
    let lin = |v: u8| {
        let s = f32::from(v) / 255.0;
        if s <= 0.039_28 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
}

/// WCAG contrast ratio of two colors (1 to 21).
pub fn contrast(a: Rgb, b: Rgb) -> f32 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// The least the readable colors reach on every background (INVARIANT 2).
pub const READABLE: f32 = 4.5;

/// `c`, or `c` with its hue and saturation kept and its lightness moved
/// toward `toward` (black or white) just far enough to reach `min`
/// contrast on each of `on` (INVARIANT 2).
pub fn legible(c: Rgb, toward: Rgb, on: &[Rgb], min: f32) -> Rgb {
    let ok = |c: Rgb| on.iter().all(|b| contrast(c, *b) >= min);
    if ok(c) {
        return c;
    }
    let (h, s, l) = hsl(c);
    let end = if luminance(toward) > 0.5 { 1.0 } else { 0.0 };
    (1..=100)
        .map(|i| from_hsl(h, s, l + (end - l) * i as f32 / 100.0))
        .find(|c| ok(*c))
        .unwrap_or(toward)
}

/// Hue (0 to 1), saturation and lightness of `c`.
fn hsl(c: Rgb) -> (f32, f32, f32) {
    let [r, g, b] = [c.r(), c.g(), c.b()].map(|v| f32::from(v) / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    if max == min {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h / 6.0, s, l)
}

/// The color of hue `h` (0 to 1), saturation `s` and lightness `l`.
fn from_hsl(h: f32, s: f32, l: f32) -> Rgb {
    let l = l.clamp(0.0, 1.0);
    if s == 0.0 {
        let v = (l * 255.0).round() as u8;
        return Rgb::from_rgb(v, v, v);
    }
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let channel = |t: f32| {
        let t = t.rem_euclid(1.0);
        let v = if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        };
        (v.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    Rgb::from_rgb(channel(h + 1.0 / 3.0), channel(h), channel(h - 1.0 / 3.0))
}

/// A color in CIELAB (D65): lightness, then the two color axes.
fn lab(c: Rgb) -> [f32; 3] {
    let lin = |v: u8| {
        let s = f32::from(v) / 255.0;
        if s <= 0.040_45 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (lin(c.r()), lin(c.g()), lin(c.b()));
    let x = (0.412_456_4 * r + 0.357_576_1 * g + 0.180_437_5 * b) / 0.950_47;
    let y = 0.212_672_9 * r + 0.715_152_2 * g + 0.072_175 * b;
    let z = (0.019_333_9 * r + 0.119_192 * g + 0.950_304_1 * b) / 1.088_83;
    let f = |t: f32| {
        if t > 216.0 / 24_389.0 {
            t.cbrt()
        } else {
            (24_389.0 / 27.0 * t + 16.0) / 116.0
        }
    };
    let (fx, fy, fz) = (f(x), f(y), f(z));
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

/// How different two colors look: CIE76 ΔE (about 2: just noticeable;
/// 20 and more: plainly different colors).
pub fn distance(a: Rgb, b: Rgb) -> f32 {
    let (a, b) = (lab(a), lab(b));
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// How far apart a chart's series colors are kept, at least.
pub const SERIES_APART: f32 = 20.0;

/// The chart's series colors (the charts use the first three together:
/// Net, Income, Spending): the scheme's own named colors in this order,
/// each one that looks like one already taken passed over (some schemes
/// name one color twice: Monokai Pro's cyan is its blue); when none is
/// left that is plainly different, the one most unlike those taken.
/// `muted` is last. Each is first made readable on the cards, as
/// `readable` would, so two that only part once lifted aren't taken for
/// different.
fn series(k: &Core, card: Rgb, muted: Rgb) -> [Rgb; 6] {
    let end = readable_end(card);
    let mut left: Vec<Rgb> = [
        k.blue, k.cyan, k.yellow, k.purple, k.orange, k.green, k.red, k.accent,
    ]
    .into_iter()
    .map(|c| legible(c, end, &[card], 3.0))
    .collect();
    let mut out: Vec<Rgb> = vec![left.remove(0)];
    while out.len() < 5 {
        let nearest = |c: &Rgb| {
            out.iter()
                .map(|t| distance(*t, *c))
                .fold(f32::INFINITY, f32::min)
        };
        let at = left
            .iter()
            .position(|c| nearest(c) >= SERIES_APART)
            .unwrap_or_else(|| {
                (0..left.len())
                    .max_by(|&i, &j| nearest(&left[i]).total_cmp(&nearest(&left[j])))
                    .expect("eight colors for five places")
            });
        out.push(left.remove(at));
    }
    [out[0], out[1], out[2], out[3], out[4], muted]
}

/// The viewer's palette from a scheme's colors.
fn derive(k: &Core) -> Palette {
    // The page is the darker of the scheme's two backgrounds, the cards the
    // lighter: cards stand out in light and dark schemes alike. A scheme
    // with one background gets a second a shade toward its text: the cards
    // in a dark scheme (lighter), the page in a light one (darker).
    let (page, card) = if luminance(k.dim) <= luminance(k.bg) {
        (k.dim, k.bg)
    } else {
        (k.bg, k.dim)
    };
    let (page, card) = if page != card {
        (page, card)
    } else if luminance(k.bg) < luminance(k.fg) {
        (page, mix(page, k.fg, 0.04))
    } else {
        (mix(card, k.fg, 0.04), card)
    };
    // Secondary text sits between the text and the comments; a scheme
    // whose "subtle" tone is no dimmer than its text (Nord's) gets one
    // in between.
    let muted = if contrast(k.muted, page) >= contrast(k.fg, page) {
        mix(k.fg, k.faint, 0.45)
    } else {
        k.muted
    };
    let sidebar = mix(page, k.fg, 0.02);
    let hover = mix(card, k.fg, 0.06);
    let selected = mix(card, k.accent, 0.14);
    // A tint light enough that amounts on it keep their own colors (at
    // 0.22 it bleached Nord's red to a pink; review, 2026-10-19).
    let new_highlight = mix(card, k.yellow, 0.10);
    let soft = |c: Rgb| mix(card, c, 0.14);
    Palette {
        bg: page,
        surface: card,
        sidebar,
        hover,
        selected,
        border: mix(card, k.fg, 0.14),
        text: k.fg,
        muted,
        faint: k.faint,
        accent: k.accent,
        accent_soft: soft(k.accent),
        positive: k.green,
        negative: k.red,
        warning: k.orange,
        warning_soft: soft(k.orange),
        negative_soft: soft(k.red),
        positive_soft: soft(k.green),
        new_highlight,
        series: series(k, card, muted),
    }
}

/// Every background text or a figure is drawn on: the page, cards, the
/// sidebar, hovered, selected and new rows, and the soft fills of pills
/// and badges.
pub fn grounds(p: &Palette) -> [Rgb; 10] {
    [
        p.bg,
        p.surface,
        p.sidebar,
        p.hover,
        p.selected,
        p.new_highlight,
        p.accent_soft,
        p.warning_soft,
        p.negative_soft,
        p.positive_soft,
    ]
}

/// `p` with every color that carries text or a figure (the faintest
/// text included: it carries chart amounts and entry numbers) readable on
/// every background it is drawn on (INVARIANT 2): its lightness moved
/// toward black or white, whichever the cards are farther from, just far
/// enough.
fn readable(mut p: Palette) -> Palette {
    let grounds = grounds(&p);
    let end = readable_end(p.surface);
    let read = |c: Rgb| legible(c, end, &grounds, READABLE);
    // The faintest text first, then each level above it reading at least
    // STEP times better: text over secondary over faint, always.
    p.faint = read(p.faint);
    let above = |c: Rgb, below: Rgb| {
        legible(
            c,
            end,
            &grounds,
            (worst(below, &grounds) * STEP).max(READABLE),
        )
    };
    p.muted = above(p.muted, p.faint);
    p.text = above(p.text, p.muted);
    p.positive = read(p.positive);
    p.negative = read(p.negative);
    p.warning = read(p.warning);
    p.accent = read(p.accent);
    // Chart bars sit on the cards, and on the hover tint when pointed at.
    let (surface, hover) = (p.surface, p.hover);
    p.series = p.series.map(|c| legible(c, end, &[surface, hover], 3.0));
    p
}

/// How much better each level of text reads than the one below it, at
/// least, on the ground it reads worst on: text over secondary text over
/// the faintest (review, 2026-10-19: lifting each alone made them alike).
pub const STEP: f32 = 1.2;

/// The contrast `c` has on the ground it reads worst on.
pub fn worst(c: Rgb, grounds: &[Rgb]) -> f32 {
    grounds
        .iter()
        .map(|g| contrast(c, *g))
        .fold(f32::INFINITY, f32::min)
}

/// Black or white, whichever reads better on `c`: for text on a filled
/// color (the logo's initial on the accent).
#[cfg(test)]
pub fn on(c: Rgb) -> Rgb {
    readable_end(c)
}

/// Black or white, whichever reads better on `c`.
fn readable_end(c: Rgb) -> Rgb {
    if contrast(Rgb::BLACK, c) >= contrast(Rgb::WHITE, c) {
        Rgb::BLACK
    } else {
        Rgb::WHITE
    }
}

/// `Rgb` from three bytes (the table's shorthand).
pub(crate) const fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    Rgb::from_rgb(r, g, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twenty_families_each_with_all_its_variants() {
        let families = families(Filter::All);
        // The viewer's own, and twenty more.
        assert!(families.len() > 20, "{} families", families.len());
        // Alphabetical, families and variants (INVARIANT 5).
        let keys: Vec<String> = families.iter().map(|f| sort_key(f.0)).collect();
        let mut sorted = keys.clone();
        sorted.sort();
        assert_eq!(keys, sorted);
        assert_eq!(families[0].0, "Ayu");
        assert_eq!(families.last().unwrap().0, OWN);
        for (family, variants) in &families {
            let names: Vec<String> = variants.iter().map(|s| sort_key(s.name)).collect();
            let mut sorted = names.clone();
            sorted.sort();
            assert_eq!(names, sorted, "{family}");
        }
        let rose = families.iter().position(|f| f.0 == "Rosé Pine").unwrap();
        assert_eq!(families[rose - 1].0, "Oxocarbon", "Rosé sorts as Rose");
        let names: Vec<&str> = families.iter().map(|f| f.0).collect();
        for want in [
            "Catppuccin",
            "Tokyo Night",
            "Gruvbox",
            "Kanagawa",
            "Rosé Pine",
            "Ayu",
            "Nord",
            "Dracula",
            "One Dark",
            "Solarized",
        ] {
            assert!(names.contains(&want), "{want} missing: {names:?}");
        }
        let ayu = &families.iter().find(|f| f.0 == "Ayu").unwrap().1;
        let ayu: Vec<&str> = ayu.iter().map(|s| s.name).collect();
        assert_eq!(ayu, ["Dark", "Light", "Mirage"]);
        // A family appears once, its variants together; keys are unique.
        let mut seen = std::collections::BTreeSet::new();
        for (family, _) in &families {
            assert!(seen.insert(*family), "{family} twice");
        }
        let mut keys = std::collections::BTreeSet::new();
        for s in all() {
            assert!(keys.insert(s.key()), "{} twice", s.key());
        }
    }

    #[test]
    fn every_scheme_keeps_figures_and_text_readable() {
        for s in all() {
            let p = s.palette();
            for (what, c) in [
                ("text", p.text),
                ("secondary text", p.muted),
                ("faint text", p.faint),
                ("positive amounts", p.positive),
                ("negative amounts", p.negative),
                ("warnings", p.warning),
                ("links", p.accent),
            ] {
                for g in grounds(&p) {
                    let ratio = contrast(c, g);
                    assert!(
                        ratio >= READABLE,
                        "{}: {what} {c:?} on {g:?} is {ratio:.2}:1",
                        s.label()
                    );
                }
            }
            for c in p.series {
                assert!(
                    contrast(c, p.surface) >= 3.0,
                    "{}: a chart series",
                    s.label()
                );
            }
            // The series the charts show together (Net, Income and
            // Spending: 0, 1 and 2) look plainly different.
            for i in 0..3 {
                for j in 0..i {
                    let d = distance(p.series[i], p.series[j]);
                    assert!(
                        d >= SERIES_APART,
                        "{}: series {j} and {i} alike (ΔE {d:.1})",
                        s.label()
                    );
                }
            }
            // Gains, losses and plain text look different to the eye.
            for (what, a, b) in [
                ("gains and losses", p.positive, p.negative),
                ("gains and text", p.positive, p.text),
                ("losses and text", p.negative, p.text),
            ] {
                let d = distance(a, b);
                assert!(d >= 20.0, "{}: {what} alike (ΔE {d:.1})", s.label());
            }
            // Text over secondary over faint, each plainly above the next.
            let g = grounds(&p);
            let (t, m, f) = (worst(p.text, &g), worst(p.muted, &g), worst(p.faint, &g));
            assert!(
                t >= m * STEP * 0.999 && m >= f * STEP * 0.999,
                "{}: text {t:.2}, secondary {m:.2}, faint {f:.2}",
                s.label()
            );
            for c in p.series {
                assert!(
                    contrast(c, p.hover) >= 3.0,
                    "{}: a series on hover",
                    s.label()
                );
            }
            // The logo's initial reads on the accent.
            assert!(
                contrast(on(p.accent), p.accent) >= READABLE,
                "{}",
                s.label()
            );
            // Gains and losses never look alike: their hues lie at least
            // 30 degrees apart (or, for a scheme with greyish ones, the
            // colors plainly differ).
            let ((h0, s0, _), (h1, s1, _)) = (hsl(p.positive), hsl(p.negative));
            let apart = (h0 - h1).abs().min(1.0 - (h0 - h1).abs());
            let d = {
                let f = |x: u8, y: u8| (f32::from(x) - f32::from(y)).powi(2);
                let (a, b) = (p.positive, p.negative);
                (f(a.r(), b.r()) + f(a.g(), b.g()) + f(a.b(), b.b())).sqrt()
            };
            assert!(
                (s0 > 0.15 && s1 > 0.15 && apart >= 30.0 / 360.0) || d > 60.0,
                "{}: + {:?} and - {:?} alike",
                s.label(),
                p.positive,
                p.negative
            );
            // Cards stand out from the page.
            assert_ne!(p.bg, p.surface, "{}", s.label());
        }
    }

    #[test]
    fn a_scheme_is_dark_exactly_when_its_background_is() {
        for s in all() {
            let p = s.palette();
            let dark_bg = luminance(p.bg) < luminance(p.text);
            assert_eq!(s.dark, dark_bg, "{}", s.label());
        }
    }

    #[test]
    fn the_filter_shows_exactly_its_mode() {
        let count = |f| families(f).iter().map(|(_, v)| v.len()).sum::<usize>();
        assert_eq!(count(Filter::All), all().count());
        assert_eq!(count(Filter::Light) + count(Filter::Dark), all().count());
        for (_, variants) in families(Filter::Light) {
            assert!(variants.iter().all(|s| !s.dark));
        }
        for (_, variants) in families(Filter::Dark) {
            assert!(variants.iter().all(|s| s.dark));
        }
        // A family with no variant of the mode isn't listed (Nord has no
        // light one).
        assert!(!families(Filter::Light).iter().any(|(f, _)| *f == "Nord"));
        for f in [Filter::All, Filter::Light, Filter::Dark] {
            assert_eq!(Filter::from_name(f.name()), Some(f));
        }
        assert_eq!(Filter::from_name("Sepia"), None);
    }

    #[test]
    fn a_kept_scheme_comes_back_and_a_lost_one_falls_back() {
        for s in all() {
            assert!(std::ptr::eq(Scheme::from_key(&s.key(), !s.dark), s));
        }
        assert!(std::ptr::eq(Scheme::from_key("Nope/Gone", true), own(true)));
        assert!(std::ptr::eq(Scheme::from_key("", false), own(false)));
        assert_eq!(own(false).palette().bg, crate::theme::LIGHT.bg);
        assert_eq!(own(true).palette().bg, crate::theme::DARK.bg);
        assert_eq!(Scheme::from_key("Ayu/Mirage", false).label(), "Ayu Mirage");
        assert_eq!(Scheme::from_key("Nord/Nord", false).label(), "Nord");
    }

    #[test]
    fn hsl_round_trips_and_keeps_hue() {
        for c in [
            Rgb::from_rgb(0xe6, 0x7e, 0x80),
            Rgb::from_rgb(0xa7, 0xc0, 0x80),
            Rgb::from_rgb(0x12, 0x34, 0x56),
            Rgb::from_rgb(0x80, 0x80, 0x80),
            Rgb::WHITE,
            Rgb::BLACK,
        ] {
            let (h, s, l) = hsl(c);
            assert_eq!(from_hsl(h, s, l), c);
        }
        // A red made lighter is still a red, not a pink-grey.
        let red = Rgb::from_rgb(0xe6, 0x7e, 0x80);
        let dark = Rgb::from_rgb(0x30, 0x30, 0x30);
        let fixed = legible(red, Rgb::WHITE, &[dark], 7.0);
        assert!(contrast(fixed, dark) >= 7.0);
        let ((h0, s0, _), (h1, s1, _)) = (hsl(red), hsl(fixed));
        assert!(
            (h0 - h1).abs() < 0.02 && (s0 - s1).abs() < 0.05,
            "{fixed:?}"
        );
    }

    #[test]
    fn a_color_already_readable_is_left_as_it_is() {
        let white = Rgb::WHITE;
        let navy = Rgb::from_rgb(0x00, 0x00, 0x80);
        assert_eq!(legible(navy, Rgb::BLACK, &[white], READABLE), navy);
        // A pale yellow on white is darkened just enough.
        let pale = Rgb::from_rgb(0xFF, 0xEE, 0x88);
        let fixed = legible(pale, Rgb::BLACK, &[white], READABLE);
        assert!(contrast(fixed, white) >= READABLE);
        assert!(contrast(pale, white) < READABLE);
        assert!((contrast(fixed, white) - READABLE) < 1.0, "moved too far");
    }
}
