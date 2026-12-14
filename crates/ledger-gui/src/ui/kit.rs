//! The GPUI viewer's shared kit: cards, KPI tiles, buttons, links, pills,
//! copy buttons, navigation rows, tables, empty and "not ported yet"
//! states. Every page builds from these, so a look is decided once.
//!
//! Every interactive piece takes an `id` (its GPUI element id and its
//! `debug_selector`, which the headless tests click by), an accessible
//! role and label, and an `on_click` closure: pages pass
//! `cx.listener(...)` closures that act on the root view (ui/app.rs).

use super::theme::{Palette, icon_font};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, ClickEvent, ClipboardItem, Div, ElementId, FontWeight, Hsla,
    InteractiveElement, IntoElement, ParentElement, Role, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Window, div, px,
};

/// A click handler, as GPUI's `on_click` takes it.
pub type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// A click on the `usize`th of several (rows, bars).
pub type OnPick = std::rc::Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// A stable id for a kit element, also its test selector.
fn sel(id: &SharedString) -> impl Fn() -> String + 'static {
    let s = id.to_string();
    move || s.clone()
}

/// A glyph of the Phosphor icon font (`crate::icons::*`
/// constants are plain strings, shared with the egui viewer).
pub fn icon(glyph: &str, size: f32, color: Hsla) -> Div {
    div()
        .font(icon_font())
        .text_size(px(size))
        .text_color(color)
        .flex_shrink_0()
        .child(SharedString::from(glyph.to_string()))
}

/// A rounded surface with a border, the page's building block.
pub fn card(p: &Palette) -> Div {
    div()
        .w_full()
        .rounded(px(12.0))
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
        .p(px(16.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
}

/// A card with a heading row: `title` at the left, `right` (a link, pills,
/// a date range) at the right, `body` under them. A region named `title`.
pub fn titled_card(
    id: impl Into<SharedString>,
    p: &Palette,
    title: impl Into<SharedString>,
    right: Option<AnyElement>,
    body: impl IntoElement,
) -> Stateful<Div> {
    let id: SharedString = id.into();
    let title: SharedString = title.into();
    card(p)
        .id(ElementId::Name(id.clone()))
        .debug_selector(sel(&id))
        .role(Role::Region)
        .aria_label(title.clone())
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(heading(title, 2, p))
                .children(right),
        )
        .child(body)
}

/// A heading of `level`, in the card heading's size.
pub fn heading(text: impl Into<SharedString>, level: usize, p: &Palette) -> Stateful<Div> {
    let text: SharedString = text.into();
    div()
        .id(ElementId::Name(format!("heading-{text}").into()))
        .role(Role::Heading)
        .aria_level(level)
        .aria_label(text.clone())
        .text_size(px(if level <= 1 { 20.0 } else { 14.0 }))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.text)
        .child(text)
}

/// A compact page title with an explanatory line underneath.
pub fn page_intro(title: &'static str, lead: &'static str, narrow: bool, p: &Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(heading(title, 1, p).text_size(px(if narrow { 20.0 } else { 26.0 })))
        .child(
            div()
                .max_w(px(860.0))
                .text_size(px(if narrow { 13.5 } else { 15.0 }))
                .text_color(p.muted)
                .child(lead),
        )
}

/// The sentence at the head of a page (egui's widgets::page_lead).
pub fn page_lead(text: impl Into<SharedString>, narrow: bool, p: &Palette) -> Stateful<Div> {
    let text: SharedString = text.into();
    div()
        .id("page-lead")
        .debug_selector(|| "page-lead".to_string())
        .role(Role::Heading)
        .aria_level(1)
        .aria_label(text.clone())
        .max_w(px(860.0))
        .text_size(px(if narrow { 16.5 } else { 20.0 }))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.text)
        .child(text)
}

/// A text link (role link) in the accent color.
pub fn link(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    p: &Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let id: SharedString = id.into();
    let label: SharedString = label.into();
    div()
        .id(ElementId::Name(id.clone()))
        .debug_selector(sel(&id))
        .role(Role::Link)
        .aria_label(label.clone())
        .text_size(px(12.5))
        .text_color(p.accent)
        .cursor_pointer()
        .hover(|s| s.underline())
        .on_click(on_click)
        .child(label)
}

/// How a button looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Surface with a border.
    Plain,
    /// Accent-tinted: on, current, primary.
    Accent,
    /// Positive-tinted: done ("Copied").
    Done,
    /// No frame: a text button in the accent color.
    Bare,
}

/// A button (role button) with `label`.
pub fn button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    tone: Tone,
    p: &Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let id: SharedString = id.into();
    let label: SharedString = label.into();
    let (bg, border, fg) = match tone {
        Tone::Plain => (Some(p.surface), Some(p.border), p.text),
        Tone::Accent => (Some(p.accent_soft), Some(p.accent), p.accent),
        Tone::Done => (Some(p.positive_soft), Some(p.positive), p.positive),
        Tone::Bare => (None, None, p.accent),
    };
    let hover = p.hover;
    div()
        .id(ElementId::Name(id.clone()))
        .debug_selector(sel(&id))
        .role(Role::Button)
        .aria_label(label.clone())
        .flex_shrink_0()
        .when(tone != Tone::Bare, |d| d.px(px(10.0)).py(px(5.0)))
        .rounded(px(8.0))
        .when_some(bg, |d, bg| d.bg(bg))
        .when_some(border, |d, b| d.border_1().border_color(b))
        .text_size(px(12.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(on_click)
        .child(label)
}

/// An icon-only button (back, forward, close) with an accessible label;
/// drawn faint and inert when not `enabled`.
pub fn icon_button(
    id: impl Into<SharedString>,
    glyph: &str,
    label: impl Into<SharedString>,
    enabled: bool,
    p: &Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let id: SharedString = id.into();
    let label: SharedString = label.into();
    let hover = p.hover;
    div()
        .id(ElementId::Name(id.clone()))
        .debug_selector(sel(&id))
        .role(Role::Button)
        .aria_label(if enabled {
            label
        } else {
            format!("{label} (nothing to go to)").into()
        })
        .w(px(28.0))
        .h(px(28.0))
        .flex_shrink_0()
        .rounded(px(6.0))
        .flex()
        .items_center()
        .justify_center()
        .child(icon(glyph, 16.0, if enabled { p.text } else { p.faint }))
        .when(enabled, |d| {
            d.cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(on_click)
        })
}

/// A rounded count or state label.
pub fn pill(text: impl Into<SharedString>, fg: Hsla, bg: Hsla) -> Div {
    div()
        .px(px(8.0))
        .py(px(2.0))
        .rounded(px(999.0))
        .bg(bg)
        .text_size(px(11.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg)
        .child(text.into())
}

/// A button that puts `text` on the clipboard and says so once it has.
/// `copied`: this button's text is the one last copied (the caller keeps
/// which one that is, so it says "Copied" until another is copied).
pub fn copy_button(
    id: impl Into<SharedString>,
    what: &str,
    text: String,
    copied: bool,
    p: &Palette,
    after: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let label = if copied { "Copied ✓" } else { "Copy prompt" };
    let aria = format!("Copy assistant prompt for {what}");
    button(
        id,
        label,
        if copied { Tone::Done } else { Tone::Plain },
        p,
        move |_, window, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            after(window, cx);
        },
    )
    .aria_label(aria)
}

/// One KPI tile's content (egui's widgets::Kpi).
pub struct Kpi {
    /// Element id and test selector.
    pub id: &'static str,
    pub label: &'static str,
    pub value: String,
    pub sub: Option<(String, Hsla)>,
    pub spark: Option<AnyElement>,
    /// How the number is worked out (its accessible description).
    pub how: &'static str,
}

/// A KPI tile: a button that opens where the number comes from.
pub fn kpi_tile(
    k: Kpi,
    value_size: f32,
    p: &Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let id: SharedString = k.id.into();
    let hover = p.hover;
    div()
        .id(ElementId::Name(id.clone()))
        .debug_selector(sel(&id))
        .role(Role::Button)
        .aria_label(format!("{}: {}", k.label, k.value))
        .aria_description(k.how)
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(104.0))
        .p(px(14.0))
        .rounded(px(12.0))
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(on_click)
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(div().text_size(px(12.5)).text_color(p.muted).child(k.label))
        .child(
            div()
                .text_size(px(value_size))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .overflow_x_hidden()
                .whitespace_nowrap()
                .child(k.value),
        )
        .children(k.sub.map(|(t, c)| {
            div()
                .id(ElementId::Name(SharedString::from(format!("{id}-sub"))))
                .role(Role::Note)
                .aria_label(t.clone())
                .text_size(px(12.0))
                .text_color(c)
                .child(t)
        }))
        .children(k.spark)
}

/// How many columns of at least `min` wide (with `gap` between) fit in
/// `width`, at most `max`.
pub fn fit_columns(width: f32, min: f32, gap: f32, max: usize) -> usize {
    let n = ((width + gap) / (min + gap)).floor();
    (n.max(1.0) as usize).min(max.max(1))
}

/// Lay `items` out in balanced rows of equal-width cells: as many columns
/// as fit at `min` wide, the rows evened out (8 tiles in 6 columns are two
/// rows of 4, not 6 and 2).
pub fn grid(
    id: &'static str,
    width: f32,
    min: f32,
    max: usize,
    items: Vec<AnyElement>,
) -> Stateful<Div> {
    let fit = fit_columns(width, min, 16.0, max);
    let n = items.len().max(1);
    let rows = n.div_ceil(fit);
    let per_row = n.div_ceil(rows);
    let mut out = div()
        .id(id)
        .debug_selector(move || id.to_string())
        .w_full()
        .flex()
        .flex_col()
        .gap(px(16.0));
    let mut items = items.into_iter().peekable();
    while items.peek().is_some() {
        let mut row = div().w_full().flex().flex_row().gap(px(16.0));
        let mut k = 0;
        for it in items.by_ref().take(per_row) {
            row = row.child(it);
            k += 1;
        }
        for _ in k..per_row {
            row = row.child(div().flex_1());
        }
        out = out.child(row);
    }
    out
}

/// A hairline between rows.
pub fn rule(p: &Palette) -> Div {
    div().w_full().h(px(1.0)).bg(p.border)
}

/// Nothing to show yet: an icon, a title, a line of why.
pub fn empty(glyph: &str, title: &str, why: &str, p: &Palette) -> Stateful<Div> {
    let title_str = title.to_string();
    let why_id = SharedString::from(format!("empty-{title}-why"));
    div()
        .id(ElementId::Name(SharedString::from(format!(
            "empty-{title}"
        ))))
        .role(Role::Status)
        .aria_label(title_str.clone())
        .w_full()
        .py(px(24.0))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(6.0))
        .child(icon(glyph, 28.0, p.faint))
        .child(
            div()
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.muted)
                .child(title_str),
        )
        .when(!why.is_empty(), |d| {
            let why_str = why.to_string();
            d.child(
                div()
                    .id(ElementId::Name(why_id))
                    .role(Role::Note)
                    .aria_label(why_str.clone())
                    .text_size(px(12.5))
                    .text_color(p.faint)
                    .child(why_str),
            )
        })
}

/// A page the GPUI viewer does not draw yet, said plainly (never a stub
/// that looks like it works): what it is, and that the egui viewer still
/// has it.
pub fn unported(title: &str, p: &Palette) -> Stateful<Div> {
    card(p)
        .id("unported")
        .debug_selector(|| "unported".to_string())
        .role(Role::Status)
        .aria_label(format!("{title}: not in the new viewer yet"))
        .child(heading(title.to_string(), 1, p))
        .child(
            div()
                .text_size(px(13.5))
                .text_color(p.muted)
                .child(format!(
                    "{title} is not in the new viewer yet. It is still in the current viewer (run without the gpui-ui feature)."
                )),
        )
}

/// A plain table: a header row and rows of cells, the first column
/// growing and the others right-aligned (amounts). `on_row` makes each row
/// a button that opens it.
pub struct Table {
    pub id: &'static str,
    pub header: Vec<SharedString>,
    pub rows: Vec<Vec<SharedString>>,
}

pub fn table(t: Table, p: &Palette, on_row: Option<OnPick>) -> Stateful<Div> {
    let cells =
        |cells: Vec<SharedString>, color: Hsla, weight: FontWeight| {
            div().w_full().flex().flex_row().gap(px(12.0)).children(
                cells.into_iter().enumerate().map(move |(i, c)| {
                    div()
                        .when(i == 0, |d| d.flex_1().min_w(px(0.0)).overflow_x_hidden())
                        .when(i > 0, |d| d.flex_shrink_0().min_w(px(80.0)).text_right())
                        .whitespace_nowrap()
                        .text_size(px(13.0))
                        .font_weight(weight)
                        .text_color(color)
                        .child(c)
                }),
            )
        };
    let id = t.id;
    let hover = p.hover;
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .role(Role::Table)
        .w_full()
        .flex()
        .flex_col()
        .child(
            div()
                .id((id, usize::MAX))
                .role(Role::Row)
                .py(px(6.0))
                .border_b_1()
                .border_color(p.border)
                .child(cells(t.header, p.muted, FontWeight::SEMIBOLD)),
        )
        .children(t.rows.into_iter().enumerate().map(|(i, r)| {
            let label: SharedString = r.join(", ").into();
            let row = div()
                .id((id, i))
                .debug_selector(move || format!("{id}-row-{i}"))
                .role(Role::Row)
                .aria_label(label)
                .px(px(4.0))
                .py(px(6.0))
                .rounded(px(6.0))
                .child(cells(r, p.text, FontWeight::NORMAL));
            match &on_row {
                Some(f) => {
                    let f = f.clone();
                    row.cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_click(move |_, w, cx| f(i, w, cx))
                }
                None => row,
            }
        }))
}
