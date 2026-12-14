//! Parties, drawn natively: the directory (search, role, archived,
//! period and sort filters) and one party completely (its money over a
//! period, a member's capital account, facts, W-9 and W-4, records,
//! projects, entries, history). Every number and filter is the egui
//! page's model (pages/parties.rs: `sorted`, `role_counts`, `w9_status`,
//! `tin_on_file`, `in_kind_text`) or [`Books`]'s; this module lays them
//! out. A taxpayer ID is never drawn past its last four: the full number
//! is read from the vault only when its copy button is clicked, straight
//! to the clipboard.

use super::accounts::copy_chip;
use super::app::WbApp;
use super::input::{TextField, TextFieldColors, TextFieldEvent};
use super::kit::{self, OnPick, Tone};
use super::page::PageCx;
use super::theme::Palette;
use crate::books::{Books, PartyFlow, PartyInfo};
use crate::fmt;
use crate::icons as icon;
use crate::nav::{ReportKind, Route};
use crate::pages::parties::{
    self as model, Sort, W9Status, in_kind_text, listed_sub, masked_tin, role_counts, role_label,
    roles_text, sorted, tin_on_file, w9_status,
};
use chrono::Datelike;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, AppContext, ClipboardItem, Context, Div, Entity, FontWeight, Hsla,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Role as Aria, SharedString,
    Stateful, StatefulInteractiveElement, Styled, div, px,
};
use ledger_core::money::neg;
use ledger_core::{Party, PartyId, Role};
use rust_decimal::Decimal;
use std::rc::Rc;

/// The parties pages' state, per tab.
#[derive(Default)]
pub struct State {
    /// The directory's filters (the egui page's own model).
    pub filter: model::State,
    /// The search field, made the first time the directory is drawn.
    pub search: Option<Entity<TextField>>,
    /// The copy button that copied last (it says "Copied").
    pub copied: Option<SharedString>,
    /// Why the vault could not give a TIN, when it could not.
    tin_error: Option<(SharedString, String)>,
    /// The row or tile whose copy menu is open: (table, index).
    pub menu: Option<(&'static str, usize)>,
    /// What "Save the W-9" came to, for which party.
    pub w9_saved: Option<(PartyId, Result<String, String>)>,
    /// The month of the by-month chart last clicked.
    month: Option<(PartyId, usize)>,
}

// ---- pieces the parties and projects pages share ----

/// A filter chip: lit when `on`; its accessible label says so.
pub fn chip(
    id: impl Into<SharedString>,
    text: impl Into<SharedString>,
    on: bool,
    p: &Palette,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> Stateful<Div> {
    let text: SharedString = text.into();
    let aria = if on {
        format!("{text}, selected")
    } else {
        text.to_string()
    };
    kit::button(
        id,
        text,
        if on { Tone::Accent } else { Tone::Plain },
        p,
        on_click,
    )
    .rounded(px(999.0))
    .aria_label(aria)
}

/// A row of chips with a muted label in front.
pub fn chip_row(label: &str, glyph: &str, chips: Vec<AnyElement>, p: &Palette) -> Div {
    div()
        .w_full()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .flex_row()
                .gap(px(4.0))
                .items_center()
                .text_size(px(12.5))
                .text_color(p.muted)
                .child(kit::icon(glyph, 13.0, p.muted))
                .child(label.to_string()),
        )
        .children(chips)
}

/// A number tile that opens nothing: label, value, the line under it,
/// and how it is worked out (its accessible description).
pub fn tile(
    id: String,
    label: String,
    value: String,
    sub: Option<(String, Hsla)>,
    how: String,
    p: &Palette,
) -> AnyElement {
    let sub_id = SharedString::from(format!("{id}-sub"));
    div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .role(Aria::Group)
        .aria_label(format!("{label}: {value}"))
        .aria_description(how)
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(96.0))
        .p(px(14.0))
        .rounded(px(12.0))
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(div().text_size(px(12.5)).text_color(p.muted).child(label))
        .child(
            div()
                .text_size(px(22.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .whitespace_nowrap()
                .overflow_x_hidden()
                .child(value),
        )
        .children(sub.map(|(t, c)| {
            div()
                .id(sub_id)
                .role(Aria::Note)
                .aria_label(t.clone())
                .text_size(px(12.0))
                .text_color(c)
                .child(t)
        }))
        .into_any_element()
}

/// A facts card's row: a muted key, then its value.
pub fn fact(key: &str, value: impl IntoElement, p: &Palette) -> Div {
    div()
        .w_full()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(12.0))
        .text_size(px(13.0))
        .child(
            div()
                .w(px(130.0))
                .flex_shrink_0()
                .text_color(p.muted)
                .child(key.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_color(p.text)
                .child(value),
        )
}

/// A value that isn't recorded.
pub fn not_recorded(p: &Palette) -> Div {
    div().text_color(p.faint).child("not recorded")
}

/// Small muted text that wraps.
pub fn note(text: impl Into<SharedString>, p: &Palette) -> Div {
    div()
        .w_full()
        .text_size(px(11.5))
        .text_color(p.faint)
        .child(text.into())
}

/// A page's column of cards.
pub fn page_column(id: &'static str, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .role(Aria::Region)
        .aria_label(label)
        .w_full()
        .flex()
        .flex_col()
        .gap(px(16.0))
}

/// Two cards side by side when wide, stacked when not.
pub fn pair(wide: bool, a: AnyElement, b: AnyElement) -> Div {
    div()
        .w_full()
        .flex()
        .gap(px(16.0))
        .when(wide, |d| d.flex_row().items_start())
        .when(!wide, |d| d.flex_col())
        .child(div().flex_1().min_w(px(0.0)).child(a))
        .child(div().flex_1().min_w(px(0.0)).child(b))
}

/// A copy button for `text`, saying "Copied" while it was the last one
/// clicked.
pub fn copy(
    id: &str,
    label: &str,
    text: String,
    state: &State,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let sid: SharedString = id.to_string().into();
    let copied = state.copied.as_ref() == Some(&sid);
    let key = sid.clone();
    kit::button(
        sid,
        if copied { "Copied ✓" } else { label },
        if copied { Tone::Done } else { Tone::Bare },
        p,
        cx.listener(move |this, _, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            if let Some(t) = this.tab_mut() {
                t.pages.parties.copied = Some(key.clone());
            }
            cx.notify();
        }),
    )
    .aria_label(label.to_string())
    .into_any_element()
}

/// A value with its copy button.
pub fn copy_value(
    id: &str,
    text: &str,
    state: &State,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let label = format!("Copy {text}");
    let button = copy(id, "Copy", text.to_string(), state, p, cx);
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .child(div().min_w(px(0.0)).child(text.to_string()))
        .child(
            div()
                .id(SharedString::from(format!("{id}-value")))
                .aria_label(label)
                .child(button),
        )
        .into_any_element()
}

/// A route-opening listener.
fn go_to(
    r: Route,
    cx: &mut Context<WbApp>,
) -> impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static {
    cx.listener(move |this, _, _, cx| this.go(r.clone(), cx))
}

/// `row` with a right-click copy menu of `items` (label, text), as the
/// egui viewer's context menus.
pub fn copy_menu(
    table: &'static str,
    i: usize,
    row: AnyElement,
    items: Vec<(&'static str, String)>,
    pc: &PageCx<'_>,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let open = pc.state.parties.menu == Some((table, i));
    let p = pc.p;
    let chips: Vec<AnyElement> = if open {
        items
            .into_iter()
            .enumerate()
            .map(|(k, (label, text))| {
                let key = format!("{table}-{i}-{k}");
                copy_chip(&key, label, text, &pc.state.accounts, &p, cx).into_any_element()
            })
            .collect()
    } else {
        Vec::new()
    };
    div()
        .id(SharedString::from(format!("{table}-menu-at-{i}")))
        .w_full()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, _, _, cx| {
                if let Some(t) = this.tab_mut() {
                    let m = &mut t.pages.parties.menu;
                    *m = (*m != Some((table, i))).then_some((table, i));
                }
                cx.notify();
            }),
        )
        .child(row)
        .when(open, |d| {
            d.child(
                div()
                    .id(SharedString::from(format!("{table}-menu-{i}")))
                    .debug_selector(move || format!("{table}-menu-{i}"))
                    .role(Aria::Menu)
                    .aria_label("Copy")
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(6.0))
                    .p(px(4.0))
                    .children(chips),
            )
        })
        .into_any_element()
}

/// A column of [`rows_table`]. The first grows; the others are `width`
/// wide and right-aligned when `right`. A table narrower than `from`
/// folds the column into the line under the row.
pub struct Col {
    pub head: &'static str,
    pub width: f32,
    pub right: bool,
    pub from: f32,
    /// The head is lit: the table is sorted by it.
    pub lit: bool,
}

pub fn col(head: &'static str, width: f32, right: bool, from: f32) -> Col {
    Col {
        head,
        width,
        right,
        from,
        lit: false,
    }
}

/// A row of [`rows_table`].
#[derive(Default)]
pub struct Row {
    pub cells: Vec<(String, Option<Hsla>)>,
    pub sub: String,
    pub route: Option<Route>,
    pub copy: Vec<(&'static str, String)>,
}

/// A table whose rows carry a line under them, a color per cell, a place
/// to open and a copy menu; `width` is the room it has.
pub fn rows_table(
    id: &'static str,
    cols: Vec<Col>,
    rows: Vec<Row>,
    width: f32,
    pc: &PageCx<'_>,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let p = pc.p;
    let shown = |c: &Col, i: usize| i == 0 || width >= c.from;
    let line = |cells: Vec<(String, Hsla)>, weight: FontWeight| {
        let mut d = div().w_full().flex().flex_row().gap(px(10.0));
        for ((i, c), (text, color)) in cols
            .iter()
            .enumerate()
            .filter(|(i, c)| shown(c, *i))
            .zip(cells)
        {
            d = d.child(
                div()
                    .when(i == 0, |d| d.flex_1().min_w(px(0.0)))
                    .when(i > 0, |d| d.w(px(c.width)).flex_shrink_0())
                    .when(c.right, |d| d.text_right())
                    .overflow_x_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(13.0))
                    .font_weight(weight)
                    .text_color(color)
                    .child(text),
            );
        }
        d
    };
    let head = cols
        .iter()
        .enumerate()
        .filter(|(i, c)| shown(c, *i))
        .map(|(_, c)| (c.head.to_string(), if c.lit { p.accent } else { p.muted }))
        .collect();
    let mut table = div()
        .id(id)
        .debug_selector(move || id.to_string())
        .role(Aria::Table)
        .w_full()
        .flex()
        .flex_col()
        .child(
            div()
                .id((id, usize::MAX))
                .role(Aria::Row)
                .px(px(4.0))
                .py(px(6.0))
                .border_b_1()
                .border_color(p.border)
                .child(line(head, FontWeight::SEMIBOLD)),
        );
    for (i, r) in rows.into_iter().enumerate() {
        let mut label: Vec<String> = Vec::new();
        let mut cells = Vec::new();
        let mut folded = Vec::new();
        for (k, ((text, color), c)) in r.cells.into_iter().zip(&cols).enumerate() {
            if !text.is_empty() {
                label.push(if k == 0 || c.head.is_empty() {
                    text.clone()
                } else {
                    format!("{} {text}", c.head)
                });
            }
            if shown(c, k) {
                cells.push((text, color.unwrap_or(p.text)));
            } else if !text.is_empty() {
                folded.push(if c.head.is_empty() {
                    text
                } else {
                    format!("{} {text}", c.head)
                });
            }
        }
        if !r.sub.is_empty() {
            label.push(r.sub.clone());
            folded.push(r.sub);
        }
        let sub = folded.join(" · ");
        let hover = p.hover;
        let route = r.route;
        let row = div()
            .id((id, i))
            .debug_selector(move || format!("{id}-row-{i}"))
            .role(Aria::Row)
            .aria_label(label.join(", "))
            .w_full()
            .px(px(4.0))
            .py(px(6.0))
            .rounded(px(6.0))
            .flex()
            .flex_col()
            .child(line(cells, FontWeight::NORMAL))
            .when(!sub.is_empty(), |d| {
                d.child(
                    div()
                        .id((id, usize::MAX - 1 - i))
                        .debug_selector(move || format!("{id}-sub-{i}"))
                        .w_full()
                        .text_size(px(11.5))
                        .text_color(p.faint)
                        .child(sub),
                )
            })
            .when_some(route, |d, route| {
                d.cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_click(cx.listener(move |this, _, _, cx| this.go(route.clone(), cx)))
            })
            .into_any_element();
        table = table.child(if r.copy.is_empty() {
            row
        } else {
            copy_menu(id, i, row, r.copy, pc, cx)
        });
    }
    table.into_any_element()
}

/// Muted words where a list is empty.
pub fn muted(text: impl Into<SharedString>, p: &Palette) -> Div {
    div()
        .text_size(px(13.0))
        .text_color(p.muted)
        .child(text.into())
}

/// The journal events at `events` (indexes into [`Books::journal`]),
/// each opening its journal line.
pub fn history(
    id: &'static str,
    card_id: &'static str,
    events: &[usize],
    pc: &PageCx<'_>,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let rows: Vec<Row> = events
        .iter()
        .filter_map(|&i| b.journal.get(i))
        .map(|line| {
            let ev = crate::pages::journal::describe_any(b, line);
            Row {
                cells: vec![(ev.text, None)],
                sub: format!("event {} · {}", line.seq, fmt::timestamp(&line.ts)),
                route: Some(Route::JournalEvent(line.seq)),
                copy: Vec::new(),
            }
        })
        .collect();
    let body: AnyElement = if rows.is_empty() {
        muted("No journal events name it.", &p).into_any_element()
    } else {
        rows_table(
            id,
            vec![col("Event", 0.0, false, 0.0)],
            rows,
            pc.width - 34.0,
            pc,
            cx,
        )
    };
    kit::titled_card(card_id, &p, "History", None, body).into_any_element()
}

/// The text field's colors from the palette.
pub fn field_colors(p: &Palette) -> TextFieldColors {
    TextFieldColors {
        text: p.text,
        placeholder: p.faint,
        background: p.surface,
        border: p.border,
        border_focused: p.accent,
        selection: p.accent_soft,
        caret: p.accent,
    }
}

/// Make the directory's search field once: its text is the filter's
/// query.
fn ensure_search(this: &mut WbApp, cx: &mut Context<WbApp>) {
    if this.tab().is_none_or(|t| t.pages.parties.search.is_some()) {
        return;
    }
    let colors = field_colors(&this.mode().palette());
    let query = this
        .tab()
        .map(|t| t.pages.parties.filter.query.clone())
        .unwrap_or_default();
    let f = cx.new(|cx| {
        let mut f = TextField::new("Search names", colors, cx).placeholder("Search names");
        f.set_text(&query, cx);
        f
    });
    cx.subscribe(&f, |this: &mut WbApp, f, ev: &TextFieldEvent, cx| {
        if matches!(ev, TextFieldEvent::Changed | TextFieldEvent::Submitted) {
            let q = f.read(cx).text().to_string();
            if let Some(t) = this.tab_mut() {
                t.pages.parties.filter.query = q;
            }
            cx.notify();
        }
    })
    .detach();
    if let Some(t) = this.tab_mut() {
        t.pages.parties.search = Some(f);
    }
    cx.notify();
}

/// The period chips: each of [`Books::party_periods`], the chosen one lit.
fn period_chips(
    b: &Books,
    party: Option<PartyId>,
    st: &State,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> Div {
    let chips = b
        .party_periods(party)
        .into_iter()
        .enumerate()
        .map(|(i, x)| {
            chip(
                format!("party-period-{i}"),
                b.party_period_label(x),
                st.filter.period == x,
                p,
                cx.listener(move |this, _, _, cx| {
                    if let Some(t) = this.tab_mut() {
                        t.pages.parties.filter.period = x;
                    }
                    cx.notify();
                }),
            )
            .into_any_element()
        })
        .collect();
    chip_row("Period", icon::CALENDAR_BLANK, chips, p)
}

/// Money in a column: "—" when zero.
fn money_or_dash(d: Decimal) -> String {
    if d.is_zero() {
        "—".into()
    } else {
        fmt::money(d)
    }
}

/// The net column: paid out plain, more received with a plus.
pub fn net_text(net: Decimal) -> String {
    if net < Decimal::ZERO {
        format!("+{}", fmt::money(neg(net)))
    } else {
        money_or_dash(net)
    }
}

/// The party directory.
pub fn render_list(pc: &PageCx<'_>, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let st = &pc.state.parties;
    if st.search.is_none() {
        let e = cx.entity();
        cx.defer(move |cx| e.update(cx, ensure_search));
    }
    let page = page_column("parties", "Parties")
        .child(kit::heading("Parties", 1, &p))
        .child(
            div()
                .max_w(px(860.0))
                .text_size(px(13.5))
                .text_color(p.muted)
                .child("Everyone the company deals with — vendors, contractors, customers, platforms, agencies — and what the company paid each and received from each. Click one for everything the books hold about them."),
        );
    if b.ledger.parties().next().is_none() {
        return page
            .child(kit::card(&p).child(kit::empty(
                icon::ADDRESS_BOOK,
                "No parties yet",
                "Vendors, customers, contractors, and anyone else the company deals with appear here once your assistant adds them.",
                &p,
            )))
            .into_any_element();
    }
    let f = &st.filter;
    let archived = b.ledger.parties().filter(|x| x.archived).count();
    let search = div()
        .w_full()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .id("parties-search")
                .debug_selector(|| "parties-search".to_string())
                .w(if pc.narrow { px(pc.width) } else { px(280.0) })
                .children(st.search.clone()),
        )
        .when(archived > 0, |d| {
            let on = f.show_archived;
            d.child(chip(
                "parties-archived",
                format!("Show archived ({archived})"),
                on,
                &p,
                cx.listener(move |this, _, _, cx| {
                    if let Some(t) = this.tab_mut() {
                        t.pages.parties.filter.show_archived = !on;
                    }
                    cx.notify();
                }),
            ))
        });
    let all = b
        .ledger
        .parties()
        .filter(|x| f.show_archived || !x.archived)
        .count();
    let mut roles = vec![
        chip(
            "party-role-all",
            format!("All {all}"),
            f.role.is_none(),
            &p,
            cx.listener(|this, _, _, cx| {
                if let Some(t) = this.tab_mut() {
                    t.pages.parties.filter.role = None;
                }
                cx.notify();
            }),
        )
        .into_any_element(),
    ];
    for (r, n) in role_counts(b, f.show_archived) {
        let on = f.role == Some(r);
        roles.push(
            chip(
                format!("party-role-{}", role_label(r)),
                format!("{} {n}", role_label(r)),
                on,
                &p,
                cx.listener(move |this, _, _, cx| {
                    if let Some(t) = this.tab_mut() {
                        t.pages.parties.filter.role = if on { None } else { Some(r) };
                    }
                    cx.notify();
                }),
            )
            .into_any_element(),
        );
    }
    let sorts = [
        (Sort::Name, "Name"),
        (Sort::PaidOut, "Paid out"),
        (Sort::ReceivedIn, "Received in"),
        (Sort::Net, "Net"),
    ]
    .into_iter()
    .map(|(x, label)| {
        chip(
            format!("party-sort-{label}"),
            label,
            f.sort == x,
            &p,
            cx.listener(move |this, _, _, cx| {
                if let Some(t) = this.tab_mut() {
                    t.pages.parties.filter.sort = x;
                }
                cx.notify();
            }),
        )
        .into_any_element()
    })
    .collect();
    let page = page
        .child(search)
        .child(chip_row("Role", icon::USERS, roles, &p))
        .child(period_chips(b, None, st, &p, cx))
        .child(chip_row("Sort", icon::SORT_DESCENDING, sorts, &p));
    let missing: Vec<&str> = b
        .ledger
        .parties()
        .filter(|x| !x.archived && w9_status(b, x) == W9Status::Missing)
        .map(|x| x.label())
        .collect();
    let page = page.when(!missing.is_empty(), |d| {
        d.child(
            div()
                .id("parties-w9-missing")
                .debug_selector(|| "parties-w9-missing".to_string())
                .role(Aria::Alert)
                .w_full()
                .p(px(12.0))
                .rounded(px(10.0))
                .bg(p.warning_soft)
                .text_size(px(13.0))
                .text_color(p.warning)
                .child(format!(
                    "No W-9 on file for {}: collect one before the next payment.",
                    missing.join(", ")
                )),
        )
    });
    let rows = sorted(b, f);
    if rows.is_empty() {
        return page
            .child(
                kit::card(&p)
                    .id("parties-none")
                    .debug_selector(|| "parties-none".to_string())
                    .role(Aria::Status)
                    .child(kit::empty(
                        icon::MAGNIFYING_GLASS,
                        "No matching parties",
                        "Try a different search or role.",
                        &p,
                    )),
            )
            .into_any_element();
    }
    let width = pc.width - 34.0;
    let lit = |head, sort, width, from| Col {
        lit: f.sort == sort,
        ..col(head, width, true, from)
    };
    let cols = vec![
        Col {
            lit: f.sort == Sort::Name,
            ..col("Name", 0.0, false, 0.0)
        },
        col("Roles", 130.0, false, 940.0),
        col("W-9", 150.0, false, 720.0),
        col("Entries", 56.0, true, 840.0),
        lit("Paid out", Sort::PaidOut, 96.0, 480.0),
        lit("Received in", Sort::ReceivedIn, 96.0, 480.0),
        lit("Net", Sort::Net, 96.0, 320.0),
    ];
    let table_rows = rows
        .iter()
        .map(|(x, flow)| {
            let status = w9_status(b, x);
            let w9_color = match status {
                W9Status::Missing => Some(p.warning),
                W9Status::MarkedOnFile => Some(p.muted),
                _ => None,
            };
            let net = flow.net();
            Row {
                cells: vec![
                    (x.label().to_string(), x.archived.then_some(p.muted)),
                    (roles_text(x), Some(p.muted)),
                    (status.text(), w9_color),
                    (flow.entries.to_string(), Some(p.muted)),
                    (money_or_dash(flow.paid), None),
                    (
                        money_or_dash(flow.received),
                        (!flow.received.is_zero()).then_some(p.positive),
                    ),
                    (net_text(net), (net < Decimal::ZERO).then_some(p.positive)),
                ],
                sub: listed_sub(x),
                route: Some(Route::Party(x.id)),
                copy: vec![
                    ("Copy name", x.name.clone()),
                    ("Copy party id", x.id.to_string()),
                    ("Copy paid out", flow.paid.to_string()),
                    ("Copy received in", flow.received.to_string()),
                ],
            }
        })
        .collect();
    let period_label = b.party_period_label(f.period);
    let list = rows_table("party-list", cols, table_rows, width, pc, cx);
    page.child(kit::card(&p).child(list))
    .child(note(
        format!("{period_label}, cash basis: Paid out is the money each party's posted entries paid it, from cash, a card, or a member or lender paying for the company; Received in is the money that came in from it; Net is paid out less received (a plus means more came in). Property contributed or distributed in kind is on each party's page. Entries counts the posted ones in the period. The 1099 amount, on each party's page, is the 1099 worksheet's."),
        &p,
    ))
    .into_any_element()
}

/// The money tiles over the chosen period.
fn tiles(
    pc: &PageCx<'_>,
    party: &Party,
    flow: &PartyFlow,
    cx: &mut Context<WbApp>,
) -> Vec<AnyElement> {
    let (b, p, st) = (pc.books, &pc.p, &pc.state.parties);
    let info = b.party(party.id).cloned().unwrap_or_default();
    let year = b.today.year();
    let period = st.filter.period;
    let span = b.party_span(period);
    let label = b.party_period_label(period);
    let span_words = format!("{} – {}", fmt::date(span.0), fmt::date(span.1));
    let basis = Some((format!("{label} · cash basis"), p.muted));
    let net = flow.net();
    // What each tile's copy menu copies, in the tiles' order.
    let mut amounts = vec![Some(flow.paid), Some(flow.received), Some(net.abs())];
    let mut out = vec![
        tile(
            "party-paid".into(),
            "Paid out".into(),
            fmt::dollars(flow.paid),
            basis.clone(),
            format!(
                "{label}, {span_words}, cash basis: the money this party's posted entries paid it, net of reversals. A bill counts once it is paid."
            ),
            p,
        ),
        tile(
            "party-received".into(),
            "Received in".into(),
            fmt::dollars(flow.received),
            basis,
            format!(
                "{label}, {span_words}, cash basis: the money this party's posted entries brought in (net of reversals)."
            ),
            p,
        ),
        tile(
            "party-net".into(),
            "Net".into(),
            fmt::dollars(net.abs()),
            Some(if net < Decimal::ZERO {
                ("more received than paid".into(), p.positive)
            } else if net.is_zero() {
                ("even".into(), p.muted)
            } else {
                ("more paid than received".into(), p.muted)
            }),
            "Paid out less received in.".into(),
            p,
        ),
    ];
    if party.customer.is_some() {
        amounts.extend([info.invoiced_ytd, info.open_invoices]);
        out.push(tile(
            "party-invoiced".into(),
            format!("Invoiced in {year}"),
            fmt::dollars_or(info.invoiced_ytd),
            None,
            "The totals of its invoices dated since January 1.".into(),
            p,
        ));
        out.push(tile(
            "party-open-invoices".into(),
            "Open invoices".into(),
            fmt::dollars_or(info.open_invoices),
            None,
            "What its invoices still have owing to the company today.".into(),
            p,
        ));
    }
    if party.vendor.is_some() {
        amounts.push(info.open_bills);
        out.push(tile(
            "party-open-bills".into(),
            "Open bills".into(),
            fmt::dollars_or(info.open_bills),
            (!info.bills.is_empty()).then(|| {
                (
                    format!("{} billed in {year}", fmt::dollars_or(info.billed_ytd)),
                    p.muted,
                )
            }),
            "What the company still owes on its bills today.".into(),
            p,
        ));
    }
    let tax_year = b.party_period_year(period);
    let form = if tax_year == year {
        info.form_1099.clone().zip(info.threshold_1099)
    } else {
        b.party_1099(party.id, tax_year)
    };
    if let Some((l, threshold)) = &form {
        use ledger_core::Status1099 as S;
        let sub = match l.status {
            S::Reportable => (
                format!("Reportable · threshold {}", fmt::dollars(*threshold)),
                p.warning,
            ),
            S::UnderThreshold => (
                format!("Under the {} threshold", fmt::dollars(*threshold)),
                p.muted,
            ),
            S::NotReportable => ("Not reportable".into(), p.muted),
            S::Undetermined if l.decision_needed => ("Needs a 1099 decision".into(), p.warning),
            S::Undetermined => ("Undetermined: how was it paid?".into(), p.warning),
        };
        amounts.push(Some(l.paid));
        out.push(tile(
            "party-1099".into(),
            format!("1099 amount, {tax_year}"),
            fmt::dollars(l.paid),
            Some(sub),
            "What counts toward its 1099 in the calendar year, from the 1099 worksheet: posted entries tagged with its vendor record, paid by check, ACH, transfer or cash, net of refunds and reversals.".into(),
            p,
        ));
    }
    out.into_iter()
        .zip(amounts)
        .enumerate()
        .map(|(i, (t, a))| {
            let items = a.map(|a| ("Copy amount", a.to_string()));
            copy_menu("party-tile", i, t, items.into_iter().collect(), pc, cx)
        })
        .collect()
}

/// Who they are: names, website, address, ids, the TIN's last four.
fn facts_card(
    b: &Books,
    party: &Party,
    st: &State,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let mut text = |key: &str, v: Option<&String>| -> AnyElement {
        match v {
            Some(t) => copy_value(key, t, st, p, cx),
            None => not_recorded(p).into_any_element(),
        }
    };
    let name = text("party-copy-name", Some(&party.name));
    let display = text("party-copy-display", party.display_name.as_ref());
    let website = text("party-copy-website", party.website.as_ref());
    let address = text("party-copy-address", party.address.as_ref());
    let id = party.id;
    let tin: AnyElement = match &party.tin {
        Some(t) => tin_field(
            "party-tin",
            id,
            MaskedTin::on_file(t),
            t.vault_record.is_some(),
            st,
            p,
            cx,
        ),
        None => not_recorded(p).into_any_element(),
    };
    let mut body = div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(fact("Name", name, p))
        .child(fact("Display name", display, p))
        .child(fact("Website", website, p))
        .child(fact("Address", address, p))
        .child(fact(
            "Party id",
            div()
                .flex()
                .flex_row()
                .gap(px(8.0))
                .child(id.to_string())
                .child(copy(
                    "party-copy-id",
                    "Copy party id",
                    id.to_string(),
                    st,
                    p,
                    cx,
                )),
            p,
        ))
        .child(fact("Taxpayer ID", tin, p));
    for (i, &a) in party.creditor_of.iter().enumerate() {
        body = body.child(fact(
            if i == 0 { "Owed on" } else { "" },
            kit::link(
                format!("party-owed-{a}"),
                b.account_name(a),
                p,
                go_to(Route::Account(a), cx),
            ),
            p,
        ));
    }
    if let Some(v) = party.vendor {
        body = body.child(fact(
            "Vendor record",
            kit::link(
                "party-vendor-record",
                format!("vendor {v}"),
                p,
                go_to(Route::Company, cx),
            ),
            p,
        ));
    }
    if let Some(c) = party.customer {
        body = body.child(fact(
            "Customer record",
            kit::link(
                "party-customer-record",
                format!("customer {c}"),
                p,
                go_to(Route::Company, cx),
            ),
            p,
        ));
    }
    if let Some(n) = &party.notes {
        body = body.child(fact("Notes", div().child(n.clone()), p));
    }
    kit::titled_card("party-facts", p, "Facts", None, body).into_any_element()
}

/// Masked taxpayer ID text constructed only from redacted facts
/// (`TinFacts` / W-9 last four), shared identically between displayed
/// text and the accessibility tree so full digits cannot enter either.
struct MaskedTin(SharedString);

impl MaskedTin {
    fn on_file(t: &ledger_core::TinFacts) -> Self {
        Self(tin_on_file(t).into())
    }

    fn w9(last4: &str) -> Self {
        Self(masked_tin(last4).into())
    }

    fn label(&self) -> SharedString {
        self.0.clone()
    }
}

/// The button that copies a full TIN from the vault to the clipboard:
/// never drawn, never kept.
fn tin_field(
    id: &'static str,
    party: PartyId,
    mask: MaskedTin,
    available: bool,
    st: &State,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let label = mask.label();
    let field = div()
        .id(id)
        .debug_selector(move || id.into())
        .aria_label(label.clone());
    if !available {
        return field.role(Aria::Label).child(label).into_any_element();
    }
    let key: SharedString = format!("{id}-{party}").into();
    let copied = st.copied.as_ref() == Some(&key);
    let error = st.tin_error.as_ref().filter(|(k, _)| k == &key);
    let action = field
        .role(Aria::Button)
        .aria_description(
            "Copy the full taxpayer ID from the encrypted vault (right-click: digits only)",
        )
        .flex()
        .flex_wrap()
        .gap(px(8.))
        .cursor_pointer()
        .child(label)
        .child(
            div()
                .id(format!("{id}-copy"))
                .debug_selector(move || format!("{id}-copy"))
                .text_color(p.accent)
                .child(if copied {
                    "Copied ✓"
                } else {
                    "Copy full TIN"
                }),
        )
        .on_click({
            let key = key.clone();
            cx.listener(move |app, _, _, cx| copy_tin(app, party, key.clone(), false, cx))
        })
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |app, _, _, cx| copy_tin(app, party, key.clone(), true, cx)),
        );
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(action)
        .children(error.map(|(_, why)| {
            div()
                .id(format!("{id}-error"))
                .role(Aria::Alert)
                .aria_label(why.clone())
                .text_size(px(12.))
                .text_color(p.negative)
                .child(why.clone())
        }))
        .into_any_element()
}

/// Read a full TIN from the vault, on a click only, straight to the
/// clipboard: never drawn, never kept.
fn copy_tin(
    app: &mut WbApp,
    party: PartyId,
    key: SharedString,
    digits_only: bool,
    cx: &mut Context<WbApp>,
) {
    let Some(t) = app.tab_mut() else { return };
    let Some(books) = &t.books else { return };
    let state = &mut t.pages.parties;
    match books.tin_from_vault(party) {
        Ok(mut number) => {
            if digits_only {
                number.retain(|c| c.is_ascii_digit());
            }
            cx.write_to_clipboard(ClipboardItem::new_string(number));
            state.copied = Some(key);
            state.tin_error = None;
        }
        Err(why) => {
            state.copied = None;
            state.tin_error = Some((key, why));
        }
    }
    cx.notify();
}

/// The W-9: what it said (never more of the TIN than its last four), or
/// that it's missing, with the prompt that collects one.
fn w9_card(
    b: &Books,
    party: &Party,
    st: &State,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let status = w9_status(b, party);
    let pill = match &status {
        W9Status::OnFile { .. } => Some(kit::pill("On file", p.positive, p.positive_soft)),
        W9Status::Missing => Some(kit::pill("Missing", p.warning, p.warning_soft)),
        W9Status::MarkedOnFile => Some(kit::pill("Facts not recorded", p.muted, p.hover)),
        W9Status::NotNeeded => None,
    };
    let body: AnyElement = match &party.w9 {
        None => {
            let text = if status == W9Status::MarkedOnFile {
                "Its vendor record says a W-9 is on file, but what the form says isn't recorded here. Record its facts so the 1099 worksheet can be checked against it."
            } else {
                "No W-9 on file. Collect one before the next payment: the 1099 the company files for them needs their taxpayer identification number."
            };
            let prompt = model::collect_w9_prompt(b, party);
            let copied = st.copied.as_deref() == Some("party-w9-prompt");
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(if status == W9Status::Missing {
                            p.warning
                        } else {
                            p.muted
                        })
                        .child(text),
                )
                .child(kit::copy_button(
                    "party-w9-prompt",
                    "collecting the W-9",
                    prompt,
                    copied,
                    p,
                    {
                        let e = cx.entity();
                        move |_, cx| {
                            e.update(cx, |this, cx| {
                                if let Some(t) = this.tab_mut() {
                                    t.pages.parties.copied = Some("party-w9-prompt".into());
                                }
                                cx.notify();
                            })
                        }
                    },
                ))
                .into_any_element()
        }
        Some(w) => {
            let tin = tin_field(
                "party-w9-tin",
                party.id,
                MaskedTin::w9(&w.tin_last4),
                w.vault_record.is_some(),
                st,
                p,
                cx,
            );
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(fact("Received", div().child(fmt::date(w.received)), p))
                .child(fact("Entity type", div().child(w.entity_type.clone()), p))
                .child(fact(
                    "Exempt payee code",
                    div().child(w.exempt_payee_code.clone().unwrap_or("none".into())),
                    p,
                ))
                .child(fact(
                    "FATCA code",
                    div().child(w.fatca_code.clone().unwrap_or("none".into())),
                    p,
                ))
                .child(fact("TIN", tin, p))
                .child(fact("Kept at", div().child(w.kept_at.clone()), p))
                .when_some(w.vault_record.clone(), |d, h| {
                    let short = format!("sha256 {}…", &h[..h.len().min(12)]);
                    let copy = copy("party-copy-vault", "Copy", h, st, p, cx);
                    d.child(fact(
                        "Vault record",
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(8.0))
                            .child(short)
                            .child(copy),
                        p,
                    ))
                    .child(fact("The form", w9_save(party.id, st, p, cx), p))
                })
                .into_any_element()
        }
    };
    kit::titled_card(
        "party-w9",
        p,
        "W-9",
        pill.map(IntoElement::into_any_element),
        body,
    )
    .into_any_element()
}

/// "Save the W-9": read from the vault only on this click, saved as a new
/// file in the downloads folder; what came of it shows under the button.
fn w9_save(party: PartyId, st: &State, p: &Palette, cx: &mut Context<WbApp>) -> AnyElement {
    let said = st.w9_saved.as_ref().filter(|(id, _)| *id == party);
    let button = kit::button(
        "party-w9-save",
        "Save the W-9",
        Tone::Plain,
        p,
        cx.listener(move |app, _, _, cx| {
            let Some(t) = app.tab_mut() else { return };
            let Some(b) = t.books.clone() else { return };
            let dir = t
                .pages
                .documents
                .downloads
                .clone()
                .unwrap_or_else(crate::export::downloads_dir);
            t.pages.parties.w9_saved = Some((party, model::save_w9_in(&b, party, &dir)));
            cx.notify();
        }),
    )
    .aria_description("Save a copy of the signed form in your Downloads folder");
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap(px(4.0))
        .child(button)
        .children(said.map(|(_, r)| {
            let (id, text, color) = match r {
                Ok(path) => ("party-w9-saved", format!("Saved {path}"), p.muted),
                Err(why) => ("party-w9-save-error", why.clone(), p.warning),
            };
            div()
                .id(id)
                .debug_selector(move || id.to_string())
                .role(Aria::Status)
                .aria_label(text.clone())
                .text_size(px(12.0))
                .text_color(color)
                .child(text)
        }))
        .into_any_element()
}

/// The W-4: what it said (never the SSN), or that it's missing.
fn w4_card(party: &Party, p: &Palette) -> AnyElement {
    let (pill, body): (Div, AnyElement) = match &party.w4 {
        Some(w) => (
            kit::pill("On file", p.positive, p.positive_soft),
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(fact("Received", div().child(fmt::date(w.received)), p))
                .child(fact("Work state", div().child(w.state.clone()), p))
                .child(fact("Kept at", div().child(w.kept_at.clone()), p))
                .into_any_element(),
        ),
        None => (
            kit::pill("Missing", p.warning, p.warning_soft),
            div()
                .text_size(px(12.5))
                .text_color(p.warning)
                .child("No W-4 facts recorded for this employee.")
                .into_any_element(),
        ),
    };
    kit::titled_card("party-w4", p, "W-4", Some(pill.into_any_element()), body).into_any_element()
}

/// Its vendor and customer records' counts, and the 1099 worksheet.
fn records_card(b: &Books, party: &Party, p: &Palette, cx: &mut Context<WbApp>) -> AnyElement {
    let info = b.party(party.id).cloned().unwrap_or_default();
    let mut body = div().flex().flex_col().gap(px(6.0));
    if let Some(v) = party.vendor.and_then(|v| b.ledger.get_vendor(v)) {
        let decision = match v.decision_on(b.today) {
            Some(ledger_core::Decision1099::Files(f)) => {
                Some(kit::pill(f.label(), p.accent, p.accent_soft))
            }
            Some(ledger_core::Decision1099::NotReportable { .. }) => {
                Some(kit::pill("No 1099", p.muted, p.hover))
            }
            // Undecided: nothing (Needs attention asks).
            _ => None,
        };
        body = body
            .child(fact(
                "Vendor",
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(format!("{} · vendor {}", v.name, v.id))
                    .children(decision),
                p,
            ))
            .child(fact(
                "Bills",
                div().child(fmt::count(info.bills.len(), "bill", "bills")),
                p,
            ));
    }
    if let Some(c) = party.customer.and_then(|c| b.ledger.get_customer(c)) {
        body = body
            .child(fact(
                "Customer",
                div().child(format!("{} · customer {}", c.name, c.id)),
                p,
            ))
            .child(fact(
                "Invoices",
                div().child(fmt::count(info.invoices.len(), "invoice", "invoices")),
                p,
            ));
    }
    if info.form_1099.is_some() {
        body = body.child(kit::link(
            "party-1099-report",
            "Open the 1099 worksheet",
            p,
            go_to(Route::Reports(ReportKind::Vendor1099), cx),
        ));
    }
    if party.vendor.is_none() && party.customer.is_none() {
        body = body.child(div().text_size(px(12.5)).text_color(p.muted).child(
            "No vendor or customer record: it isn't billed or invoiced, only tagged on entries.",
        ));
    }
    kit::titled_card("party-records", p, "Linked records", None, body).into_any_element()
}

/// What the money paid out went to, by account; each opens its register.
fn what_for_card(
    pc: &PageCx<'_>,
    flow: &PartyFlow,
    label: &str,
    width: f32,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let (b, p) = (pc.books, pc.p);
    let body: AnyElement = if flow.what_for.is_empty() {
        let msg = "No posted entries with them in this period.";
        muted(msg, &p)
            .id("party-what-for-empty")
            .role(Aria::Status)
            .aria_label(msg)
            .into_any_element()
    } else {
        let signed = |d: Decimal| {
            if d < Decimal::ZERO {
                (format!("+{}", fmt::money(neg(d))), Some(p.positive))
            } else {
                (fmt::money(d), None)
            }
        };
        let mut rows: Vec<Row> = flow
            .what_for
            .iter()
            .map(|(a, d)| Row {
                cells: vec![(b.account_label(*a), None), signed(*d)],
                sub: model::what_for_note(b, *a).unwrap_or_default().into(),
                route: Some(Route::Account(*a)),
                copy: Vec::new(),
            })
            .collect();
        rows.push(Row {
            cells: vec![("Net".into(), None), signed(flow.net())],
            ..Row::default()
        });
        let cols = vec![
            col("Account", 0.0, false, 0.0),
            col("Amount", 100.0, true, 0.0),
        ];
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(rows_table("party-what-for", cols, rows, width, pc, cx))
            .child(note(model::WHAT_FOR_NOTE, &p))
            .into_any_element()
    };
    let right = muted(label.to_string(), &p).into_any_element();
    kit::titled_card("party-what-for-card", &p, "What for", Some(right), body).into_any_element()
}

/// The money by month over the period (its last 24 months at most).
fn months_card(
    pc: &PageCx<'_>,
    id: PartyId,
    span: (chrono::NaiveDate, chrono::NaiveDate),
    label: &str,
    width: f32,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let (b, p) = (pc.books, &pc.p);
    let clipped = Books::last_months(span, 24);
    let months = b.party_months(id, clipped);
    let body: AnyElement = if months
        .iter()
        .all(|m| m.paid.is_zero() && m.received.is_zero())
    {
        kit::empty(icon::CHART_BAR, "No money moved", "", p).into_any_element()
    } else {
        let groups: Vec<super::cash::Group> = months
            .iter()
            .map(|m| super::cash::Group {
                label: m.month.format("%b").to_string(),
                full_label: m.month.format("%B %Y").to_string(),
                values: vec![m.paid, m.received],
            })
            .collect();
        let chosen = pc
            .state
            .parties
            .month
            .filter(|(of, i)| *of == id && *i < months.len())
            .map_or(months.len() - 1, |(_, i)| i);
        let said = months.get(chosen).map(|m| {
            format!(
                "{}: paid out {}, received in {}",
                m.month.format("%B %Y"),
                fmt::dollars(m.paid),
                fmt::dollars(m.received)
            )
        });
        let entity = cx.entity();
        let pick: OnPick = Rc::new(move |i, _, cx| {
            entity.update(cx, |this, cx| {
                if let Some(t) = this.tab_mut() {
                    t.pages.parties.month = Some((id, i));
                }
                cx.notify();
            })
        });
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(super::cash::bars(
                "party-month",
                &groups,
                &[("Paid out", p.series[2]), ("Received in", p.series[1])],
                *p,
                width,
                Some(pick),
            ))
            .children(said.map(|t| {
                div()
                    .id("party-month-figures")
                    .debug_selector(|| "party-month-figures".to_string())
                    .role(Aria::Status)
                    .aria_label(t.clone())
                    .text_size(px(12.5))
                    .text_color(p.text)
                    .child(t)
            }))
            .into_any_element()
    };
    let span_words = if clipped.0 > span.0 {
        format!("{label}, last {} months", months.len())
    } else {
        label.to_string()
    };
    let right = muted(span_words, p).into_any_element();
    kit::titled_card("party-months-card", p, "By month", Some(right), body).into_any_element()
}

/// Its invoices and bills; a row opens its entry.
fn documents_card(pc: &PageCx<'_>, info: &PartyInfo, cx: &mut Context<WbApp>) -> AnyElement {
    let (b, p) = (pc.books, pc.p);
    let cols = vec![
        col("Document", 0.0, false, 0.0),
        col("Date", 90.0, false, 760.0),
        col("Due", 90.0, false, 520.0),
        col("Status", 90.0, false, 620.0),
        col("Total", 96.0, true, 460.0),
        col("Still owed", 96.0, true, 0.0),
    ];
    let rows = model::party_documents(b, info)
        .into_iter()
        .map(|d| Row {
            cells: vec![
                (d.name, None),
                (fmt::date(d.date), None),
                (fmt::date(d.due), d.late.then_some(p.warning)),
                (d.status.to_string(), Some(p.muted)),
                (fmt::money_or(d.total), None),
                (fmt::money_or(d.owed), None),
            ],
            route: Some(Route::Entry(d.entry)),
            ..Row::default()
        })
        .collect();
    let table = rows_table("party-doc-list", cols, rows, pc.width - 34.0, pc, cx);
    kit::titled_card("party-docs", &p, "Invoices and bills", None, table).into_any_element()
}

/// The payroll runs that name them, with their line of each.
fn payroll_card(
    pc: &PageCx<'_>,
    party: &Party,
    info: &PartyInfo,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let cols = vec![
        col("Pay date", 0.0, false, 0.0),
        col("Run", 70.0, false, 460.0),
        col("Employee", 140.0, false, 620.0),
        col("Gross", 96.0, true, 420.0),
        col("Net", 96.0, true, 0.0),
    ];
    let rows = model::payroll_rows(pc.books, party, info)
        .into_iter()
        .map(|l| Row {
            cells: vec![
                (fmt::date(l.date), None),
                (format!("Run {}", l.run), Some(pc.p.muted)),
                (l.employee, None),
                (fmt::money(l.gross), None),
                (fmt::money_or(l.net), None),
            ],
            route: Some(Route::Entry(l.entry)),
            ..Row::default()
        })
        .collect();
    let table = rows_table("party-payroll-list", cols, rows, pc.width - 34.0, pc, cx);
    kit::titled_card("party-payroll", &pc.p, "Payroll runs", None, table).into_any_element()
}

/// Every entry tagged with the party, newest first.
fn entries_card(pc: &PageCx<'_>, info: &PartyInfo, cx: &mut Context<WbApp>) -> AnyElement {
    let (b, p) = (pc.books, pc.p);
    let rows: Vec<Row> = model::entry_rows(b, info)
        .into_iter()
        .map(|e| {
            let text = e.draft.then_some(p.muted);
            let mut copy = vec![("Copy entry number", format!("#{}", e.id))];
            if let Some(a) = e.amount {
                copy.push(("Copy amount", a.to_string()));
            }
            Row {
                cells: vec![
                    (e.description, text),
                    (fmt::date(e.date), text),
                    (format!("#{}", e.id), Some(p.muted)),
                    (e.kind, Some(if e.draft { p.warning } else { p.muted })),
                    (fmt::money_or(e.amount), text),
                ],
                sub: e.sub,
                route: Some(Route::Entry(e.id)),
                copy,
            }
        })
        .collect();
    let body = if rows.is_empty() {
        let msg = "No entry in the books is tagged with them yet.";
        muted(msg, &p)
            .id("party-entries-empty")
            .role(Aria::Status)
            .aria_label(msg)
            .into_any_element()
    } else {
        let cols = vec![
            col("Description", 0.0, false, 0.0),
            col("Date", 90.0, false, 520.0),
            col("Entry", 50.0, false, 620.0),
            col("Kind", 130.0, false, 760.0),
            col("Amount", 96.0, true, 0.0),
        ];
        rows_table("party-entries", cols, rows, pc.width - 34.0, pc, cx)
    };
    let count = muted(fmt::count(info.entries.len(), "entry", "entries"), &p).into_any_element();
    kit::titled_card("party-entries-card", &p, "Entries", Some(count), body).into_any_element()
}

/// The projects for or with the party (BS-statement-5): status and net to
/// date; a row opens its project.
fn projects_card(
    pc: &PageCx<'_>,
    projects: &[ledger_core::ClassId],
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let (b, p) = (pc.books, pc.p);
    let rows = projects
        .iter()
        .map(|&c| {
            let f = b.ledger.project_facts(c).unwrap_or_default();
            let net = ledger_core::project_to_date(&b.ledger, c, b.today)
                .ok()
                .map(|t| t.net());
            let net = match net {
                Some(n) if n.is_zero() => ("—".to_string(), Some(p.faint)),
                Some(n) => (
                    fmt::accounting(n),
                    (n < Decimal::ZERO).then_some(p.negative),
                ),
                None => (fmt::CANT_COMPUTE.to_string(), Some(p.faint)),
            };
            Row {
                cells: vec![
                    (b.project_label(c), None),
                    (
                        f.status.words().to_string(),
                        Some(super::projects::status_colors(f.status, &p).0),
                    ),
                    net,
                ],
                sub: format!(
                    "{} · net to date",
                    crate::pages::projects::kind_words(f.kind)
                ),
                route: Some(Route::Project(c)),
                copy: Vec::new(),
            }
        })
        .collect();
    let cols = vec![
        col("Project", 0.0, false, 0.0),
        col("Status", 90.0, false, 420.0),
        col("Net to date", 100.0, true, 0.0),
    ];
    let table = rows_table("party-project-list", cols, rows, pc.width - 34.0, pc, cx);
    let count = kit::pill(projects.len().to_string(), p.muted, p.hover).into_any_element();
    kit::titled_card("party-projects", &p, "Projects", Some(count), table).into_any_element()
}

/// One party, completely.
pub fn render_party(pc: &PageCx<'_>, id: PartyId, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let st = &pc.state.parties;
    let Some(party) = b.ledger.get_party(id) else {
        return page_column("party", "Party")
            .child(kit::card(&p).child(kit::empty(
                icon::ADDRESS_BOOK,
                "No such party",
                "It isn't in these books.",
                &p,
            )))
            .into_any_element();
    };
    let info = b.party(id).cloned().unwrap_or_default();
    let roles = party.all_roles();
    let wide = pc.width >= 860.0;
    let col_w = if wide {
        (pc.width - 16.0) / 2.0
    } else {
        pc.width
    } - 34.0;
    let top = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .child(
            kit::link("party-back", "← Parties", &p, go_to(Route::Parties, cx))
                .aria_label("Back to Parties"),
        )
        .child(
            div()
                .text_size(px(12.5))
                .text_color(p.muted)
                .child(format!("· Party {id}")),
        )
        .child(copy(
            "party-copy-head-id",
            "Copy id",
            id.to_string(),
            st,
            &p,
            cx,
        ));
    let mut pills: Vec<AnyElement> = Vec::new();
    if roles.is_empty() {
        pills.push(kit::pill("No role yet", p.muted, p.hover).into_any_element());
    }
    for r in &roles {
        let (fg, bg) = if r.gets_1099() {
            (p.accent, p.accent_soft)
        } else {
            (p.muted, p.hover)
        };
        pills.push(kit::pill(role_label(*r), fg, bg).into_any_element());
    }
    if party.archived {
        pills.push(kit::pill("Archived", p.warning, p.warning_soft).into_any_element());
    }
    let span = b.party_span(st.filter.period);
    let flow = b.party_flow(id, span, true);
    let label = b.party_period_label(st.filter.period);
    let mut page = page_column("party", "Party")
        .child(top)
        .child(kit::heading(party.label().to_string(), 1, &p))
        .when(party.display_name.is_some(), |d| {
            d.child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(px(12.5))
                    .text_color(p.muted)
                    .child(format!("Legal name {}", party.name))
                    .child(copy(
                        "party-copy-legal",
                        "Copy",
                        party.name.clone(),
                        st,
                        &p,
                        cx,
                    )),
            )
        })
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(6.0))
                .children(pills),
        )
        .child(period_chips(b, Some(id), st, &p, cx))
        .child(kit::grid(
            "party-tiles",
            pc.width,
            170.0,
            6,
            tiles(pc, party, &flow, cx),
        ))
        .children(in_kind_text(&flow).map(|t| {
            div()
                .id("party-in-kind")
                .debug_selector(|| "party-in-kind".to_string())
                .role(Aria::Note)
                .aria_label(t.clone())
                .text_size(px(12.5))
                .text_color(p.muted)
                .child(t)
        }));
    // A member's page is their capital account statement too.
    if let Some(cs) = b.capital_statement(id, span) {
        page = page.child(super::capital::card(
            b,
            &cs,
            party.label(),
            &pc.state.capital,
            &p,
            cx,
        ));
    }
    page = page.child(pair(
        wide,
        what_for_card(pc, &flow, &label, col_w, cx),
        months_card(pc, id, span, &label, col_w, cx),
    ));
    let mut right = div().flex().flex_col().gap(px(16.0));
    let mut any = false;
    if b.files_1099(party) || party.w9.is_some() {
        right = right.child(w9_card(b, party, st, &p, cx));
        any = true;
    }
    if roles.contains(&Role::Employee) || party.w4.is_some() {
        right = right.child(w4_card(party, &p));
        any = true;
    }
    if !any || party.vendor.is_some() || party.customer.is_some() {
        right = right.child(records_card(b, party, &p, cx));
    }
    page = page.child(pair(
        wide,
        facts_card(b, party, st, &p, cx),
        right.into_any_element(),
    ));
    let projects = b.ledger.projects_of_party(id);
    if !projects.is_empty() {
        page = page.child(projects_card(pc, &projects, cx));
    }
    page = page.child(entries_card(pc, &info, cx));
    if !info.invoices.is_empty() || !info.bills.is_empty() {
        page = page.child(documents_card(pc, &info, cx));
    }
    if !info.payroll_runs.is_empty() {
        page = page.child(payroll_card(pc, party, &info, cx));
    }
    let subjects = model::document_subjects(&info);
    page.child(super::documents::card(
        pc,
        "party-documents",
        "Documents",
        &subjects,
        &[ledger_store::Subject::Party(id)],
        model::NO_DOCUMENTS,
        cx,
    ))
    .child(history(
        "party-history",
        "party-history-card",
        &info.events,
        pc,
        cx,
    ))
    .into_any_element()
}
