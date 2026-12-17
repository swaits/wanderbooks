//! The Transactions page, drawn natively: every entry, newest first,
//! searchable and filterable (status, receipts, the account "Find in
//! transactions" hands over), grouped by month and paged; a row opens
//! the entry beside the list (or in its place, narrow). Every rule of
//! what a row says is pages/transactions.rs's (`rows`, `amount_text`,
//! `sub_text`, `badges`, `copy_items`); the entry is ui/entry.rs.

use super::accounts::copy_chip;
use super::app::WbApp;
use super::input::{TextField, TextFieldColors, TextFieldEvent};
use super::kit::{self, Tone};
use super::page::{PageCx, PageState};
use super::theme::Palette;
use crate::books::{Books, EntryInfo};
use crate::fmt;
use crate::icons as icon;
use crate::nav::Route;
use crate::pages::transactions::{
    self as model, Cash, FILTERS, Filter, amount_text, badges, copy_items, sub_text,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Role, SharedString, StatefulInteractiveElement, Styled, div, px,
};

/// Rows drawn at first, and added by each "Show more".
pub const PAGE: usize = 200;

/// Wider than this, an open entry sits beside the list.
const SPLIT_MIN: f32 = 900.0;

/// The Transactions page's state, per tab.
#[derive(Default)]
pub struct State {
    /// The search field, made on the page's first draw.
    pub search: Option<Entity<TextField>>,
    /// A books.show query waiting for the field to be created.
    pub(super) initial_query: Option<String>,
    pub filter: Filter,
    /// Rows shown past the first page (`PAGE` each).
    pub more: usize,
    /// The entry whose copy menu is open (right-click).
    pub menu: Option<u64>,
    /// The new-row highlight's timer.
    pub(super) flash: Flash,
}

/// A refresh's new rows stay highlighted for this long (the egui rows').
const FLASH: std::time::Duration = std::time::Duration::from_secs(8);

/// Which books a redraw is already scheduled for, to end their highlight.
#[derive(Default)]
pub(super) struct Flash(std::cell::Cell<Option<chrono::DateTime<chrono::Utc>>>);

impl Flash {
    /// Whether what the last refresh brought is still new; if it is, the
    /// window redraws once when it no longer is.
    pub(super) fn on(&self, b: &Books, cx: &mut Context<WbApp>) -> bool {
        let age = (chrono::Utc::now() - b.loaded_at)
            .to_std()
            .unwrap_or_default();
        let Some(left) = FLASH.checked_sub(age).filter(|l| !l.is_zero()) else {
            return false;
        };
        if self.0.replace(Some(b.loaded_at)) != Some(b.loaded_at) {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(left).await;
                this.update(cx, |_, cx| cx.notify()).ok();
            })
            .detach();
        }
        true
    }
}

/// The highlight under a new row, named `{kind}-fresh-{n}`.
pub(super) fn highlight(kind: &'static str, n: u64, color: gpui::Hsla) -> gpui::Div {
    div()
        .debug_selector(move || format!("{kind}-fresh-{n}"))
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .rounded(px(8.0))
        .bg(color)
}

/// The text field's colors, from the palette.
pub(super) fn field_colors(p: &Palette) -> TextFieldColors {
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

/// Where a page keeps its search field, and what typing resets.
pub(super) struct Search {
    pub id: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    pub initial: fn(&mut PageState) -> Option<String>,
    pub slot: fn(&mut PageState) -> &mut Option<Entity<TextField>>,
    pub typed: fn(&mut PageState),
}

/// A page's search field: drawn when made, else made right after this
/// draw (a page never changes the root view while it draws).
pub(super) fn search_field(
    field: Option<&Entity<TextField>>,
    s: Search,
    width: f32,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let holder = div()
        .id(s.id)
        .debug_selector(move || s.id.to_string())
        .role(Role::Group)
        .aria_label(s.label)
        .w(px(width))
        .min_h(px(32.0));
    if let Some(f) = field {
        return holder.child(f.clone()).into_any_element();
    }
    let colors = field_colors(p);
    let this = cx.weak_entity();
    cx.defer(move |cx| {
        let _ = this.update(cx, |this, cx| {
            let Some(t) = this.tab_mut() else { return };
            if (s.slot)(&mut t.pages).is_some() {
                return;
            }
            let f = cx.new(|cx| TextField::new(s.label, colors, cx).placeholder(s.hint));
            if let Some(text) = (s.initial)(&mut t.pages) {
                f.update(cx, |field, cx| field.set_text(&text, cx));
            }
            let typed = s.typed;
            cx.subscribe(&f, move |this: &mut WbApp, _, ev: &TextFieldEvent, cx| {
                if matches!(ev, TextFieldEvent::Changed | TextFieldEvent::Submitted) {
                    if let Some(t) = this.tab_mut() {
                        typed(&mut t.pages);
                    }
                    cx.notify();
                }
            })
            .detach();
            if let Some(t) = this.tab_mut() {
                *(s.slot)(&mut t.pages) = Some(f);
            }
            cx.notify();
        });
    });
    holder.into_any_element()
}

/// The text in a search field.
pub(super) fn query(field: Option<&Entity<TextField>>, cx: &Context<WbApp>) -> String {
    field
        .map(|f| f.read(cx).text().to_string())
        .unwrap_or_default()
}

/// The Transactions page (`Route::Transactions`), or an entry beside it
/// (`Route::Entry`).
pub fn render(pc: &PageCx<'_>, selected: Option<u64>, cx: &mut Context<WbApp>) -> AnyElement {
    let entry = selected.and_then(|id| pc.books.entry(id));
    match (entry, selected) {
        (Some(e), _) if pc.width >= SPLIT_MIN => {
            let detail_w = (pc.width * 0.5).max(420.0);
            div()
                .id("transactions-split")
                .debug_selector(|| "transactions-split".to_string())
                .w_full()
                .flex()
                .flex_row()
                .items_start()
                .gap(px(16.0))
                .child(div().flex_1().min_w(px(0.0)).child(list(
                    pc,
                    selected,
                    pc.width - detail_w - 16.0,
                    cx,
                )))
                .child(
                    div()
                        .w(px(detail_w))
                        .flex_shrink_0()
                        .child(super::entry::detail(pc, e, detail_w, cx)),
                )
                .into_any_element()
        }
        (Some(e), _) => super::entry::detail(pc, e, pc.width, cx),
        (None, Some(id)) => kit::card(&pc.p)
            .id("no-entry")
            .debug_selector(|| "no-entry".to_string())
            .child(kit::empty(
                icon::EMPTY,
                &format!("No entry #{id}"),
                "It isn't in these books.",
                &pc.p,
            ))
            .into_any_element(),
        (None, None) => list(pc, None, pc.width, cx),
    }
}

/// The list: header, search and filters, the rows by month, paged.
fn list(pc: &PageCx<'_>, selected: Option<u64>, width: f32, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let st = &pc.state.transactions;
    let narrow = width < 720.0;
    let account = pc.state.accounts.find_account;
    let filter = model::State {
        query: st
            .initial_query
            .clone()
            .unwrap_or_else(|| query(st.search.as_ref(), cx)),
        filter: st.filter,
        account,
    };
    let rows = model::rows(b, &filter);
    let mut page = div()
        .id("transactions")
        .debug_selector(|| "transactions".to_string())
        .role(Role::Region)
        .aria_label("Transactions")
        .w_full()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(kit::page_lead("Transactions", pc.narrow, &p))
        .child(div().text_size(px(13.0)).text_color(p.muted).child(format!(
            "{} recorded, newest first. Click one to see its lines, its receipt, and its history.",
            fmt::count(b.entries.len(), "entry", "entries")
        )));
    let search = search_field(
        st.search.as_ref(),
        Search {
            id: "transactions-search",
            initial: |s| s.transactions.initial_query.take(),
            label: "Search transactions",
            hint: "Search description, account, party, amount",
            slot: |s| &mut s.transactions.search,
            typed: |s| {
                s.transactions.more = 0;
                s.transactions.menu = None;
            },
        },
        if narrow {
            width.max(200.0) - 2.0
        } else {
            340.0
        },
        &p,
        cx,
    );
    let mut chips = div()
        .id("transactions-filters")
        .debug_selector(|| "transactions-filters".to_string())
        .role(Role::Group)
        .aria_label("Show")
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(6.0));
    for (i, (f, label)) in FILTERS.into_iter().enumerate() {
        let on = st.filter == f;
        chips = chips.child(
            kit::button(
                SharedString::from(format!("txn-filter-{i}")),
                label,
                if on { Tone::Accent } else { Tone::Plain },
                &p,
                cx.listener(move |this, _, _, cx| {
                    if let Some(t) = this.tab_mut() {
                        t.pages.transactions.filter = f;
                        t.pages.transactions.more = 0;
                        t.pages.transactions.menu = None;
                    }
                    cx.notify();
                }),
            )
            .aria_toggled(on.into()),
        );
    }
    if let Some(a) = account {
        chips = chips.child(
            kit::button(
                "txn-account-filter",
                format!("{}  ×", b.account_label(a)),
                Tone::Accent,
                &p,
                cx.listener(|this, _, _, cx| {
                    if let Some(t) = this.tab_mut() {
                        t.pages.accounts.find_account = None;
                        t.pages.transactions.more = 0;
                    }
                    cx.notify();
                }),
            )
            .aria_label(format!("Clear the account filter ({})", b.account_label(a))),
        );
    }
    page = page.child(
        div()
            .w_full()
            .flex()
            .when(narrow, |d| d.flex_col().items_start())
            .when(!narrow, |d| d.flex_row().items_center())
            .gap(px(8.0))
            .child(search)
            .child(chips),
    );
    if rows.is_empty() {
        // A company with no entries at all is not a failed search.
        let (glyph, title, why) = if b.entries.is_empty() {
            (
                icon::LIST_BULLETS,
                "No entries yet",
                "Nothing has been recorded in this company. Your assistant records entries; you review them here.",
            )
        } else {
            (
                icon::MAGNIFYING_GLASS,
                "No matching entries",
                "Try a different search or filter.",
            )
        };
        return page
            .child(
                kit::card(&p)
                    .id("transactions-none")
                    .debug_selector(|| "transactions-none".to_string())
                    .child(kit::empty(glyph, title, why, &p)),
            )
            .into_any_element();
    }
    let shown = (PAGE * (st.more + 1)).min(rows.len());
    let mut body = div()
        .id("transactions-rows")
        .debug_selector(|| "transactions-rows".to_string())
        .role(Role::List)
        .aria_label(format!("{} shown of {}", shown, rows.len()))
        .w_full()
        .flex()
        .flex_col()
        .gap(px(2.0));
    let mut last_month = None;
    for e in &rows[..shown] {
        let m = (
            chrono::Datelike::year(&e.date),
            chrono::Datelike::month(&e.date),
        );
        if last_month != Some(m) {
            last_month = Some(m);
            body = body.child(
                div()
                    .pt(px(8.0))
                    .pb(px(2.0))
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.muted)
                    .child(fmt::month(e.date)),
            );
        }
        body = body.child(row(pc, e, selected == Some(e.id), cx));
        if st.menu == Some(e.id) {
            let mut menu = div()
                .id(("txn-menu", e.id as usize))
                .debug_selector({
                    let id = e.id;
                    move || format!("txn-menu-{id}")
                })
                .role(Role::Menu)
                .aria_label("Copy from this entry")
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(6.0))
                .px(px(4.0))
                .py(px(4.0));
            for (i, (label, text)) in copy_items(e).into_iter().enumerate() {
                menu = menu.child(copy_chip(
                    &format!("txn-{}-{i}", e.id),
                    label,
                    text,
                    &pc.state.accounts,
                    &p,
                    cx,
                ));
            }
            body = body.child(menu);
        }
    }
    let mut card = kit::card(&p).child(body);
    if shown < rows.len() {
        let left = rows.len() - shown;
        card = card.child(div().pt(px(8.0)).child(kit::button(
            "transactions-more",
            format!("Show {} more of {left}", PAGE.min(left)),
            Tone::Plain,
            &p,
            cx.listener(|this, _, _, cx| {
                if let Some(t) = this.tab_mut() {
                    t.pages.transactions.more += 1;
                }
                cx.notify();
            }),
        )));
    }
    page.child(card).into_any_element()
}

/// One entry's row: its date, description and second line (cut with an
/// ellipsis), a receipt mark, its amount and badges. A click opens it; a
/// right-click opens its copy menu.
fn row(pc: &PageCx<'_>, e: &EntryInfo, on: bool, cx: &mut Context<WbApp>) -> AnyElement {
    let p = pc.p;
    let id = e.id;
    let (amount, look) = amount_text(e);
    let color = match look {
        Cash::In => p.positive,
        Cash::Out => p.text,
        Cash::None => p.muted,
    };
    let badges = badges(e);
    let clip = if !e.receipts.is_empty() {
        Some((icon::PAPERCLIP, p.muted, "has a receipt"))
    } else if e.missing_receipt {
        Some((icon::WARNING_CIRCLE, p.negative, "missing its receipt"))
    } else {
        None
    };
    let aria: SharedString = [
        fmt::date(e.date),
        e.description.clone(),
        amount.clone(),
        badges.join(" ").to_lowercase(),
        clip.map(|c| c.2.to_string()).unwrap_or_default(),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(", ")
    .into();
    let hover = p.hover;
    let fresh = !on && pc.books.fresh.contains(&id) && pc.state.transactions.flash.on(pc.books, cx);
    div()
        .id(("txn-row", id as usize))
        .relative()
        .debug_selector(move || format!("txn-row-{id}"))
        .role(Role::ListItem)
        .aria_label(aria)
        .w_full()
        .min_h(px(50.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .px(px(10.0))
        .py(px(5.0))
        .rounded(px(8.0))
        .when(on, |d| d.bg(p.selected))
        .when(!on, |d| d.hover(move |s| s.bg(hover)))
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, _, cx| this.go(Route::Entry(id), cx)))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, _, _, cx| {
                if let Some(t) = this.tab_mut() {
                    let m = &mut t.pages.transactions.menu;
                    *m = if *m == Some(id) { None } else { Some(id) };
                }
                cx.notify();
            }),
        )
        .children(fresh.then(|| highlight("txn", id, p.new_highlight)))
        .child(
            div()
                .w(px(34.0))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.faint)
                        .child(e.date.format("%b").to_string().to_uppercase()),
                )
                .child(
                    div()
                        .text_size(px(16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(e.date.format("%-d").to_string()),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .child(
                    div()
                        .overflow_x_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(e.description.clone()),
                )
                .child(
                    div()
                        .overflow_x_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(12.0))
                        .text_color(p.muted)
                        .child(sub_text(pc.books, e)),
                ),
        )
        .children(clip.map(|(g, c, _)| kit::icon(g, 16.0, c).flex_shrink_0()))
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .items_end()
                .child(
                    div()
                        .id(("txn-amount", id as usize))
                        .debug_selector(move || format!("txn-amount-{id}"))
                        .whitespace_nowrap()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color)
                        .child(amount),
                )
                .when(!badges.is_empty(), |d| {
                    d.child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(8.0))
                            .children(badges.into_iter().map(|t| {
                                div()
                                    .text_size(px(10.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if t == "DRAFT" { p.warning } else { p.muted })
                                    .child(t)
                            })),
                    )
                }),
        )
        .into_any_element()
}
