//! Fixed assets, drawn natively: the register (its date, tiles, notices,
//! table, and its reconciliation to the books) and one asset completely
//! (identity, cost and depreciation, tax basis, the schedule month by
//! month, its entries, documents and history). Every figure comes from
//! pages/assets.rs's model (`notices`, `TaxFacts`, `schedule`,
//! `unposted`, `status_text`, ...) and `Books`; this module lays it out.
//! Right-click a row for its copy menu (egui's context menus).

use super::accounts::{cells_row, copy_chip, go_pick};
use super::app::WbApp;
use super::documents;
use super::input::{TextField, TextFieldColors, TextFieldEvent};
use super::kit::{self, Kpi, Tone};
use super::page::PageCx;
use super::theme::Palette;
use crate::fmt;
use crate::icons as icon;
use crate::nav::{ReportKind, Route};
use crate::pages::accounts::RegisterRange;
use crate::pages::assets::{
    MonthStatus, Notice, TaxFacts, book_vs_tax, gain_or_loss, notices, rule_explained, schedule,
    status_text, unposted,
};
use chrono::NaiveDate;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, AppContext, ClipboardItem, Context, Entity, FontWeight, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Role, SharedString, StatefulInteractiveElement,
    Styled, div, px,
};
use ledger_core::AssetStatus;
use rust_decimal::Decimal;
use std::collections::BTreeMap;
use std::ops::Range;

/// The asset pages' state, per tab.
#[derive(Default)]
pub struct State {
    /// The register's date (None: today), kept across navigation.
    pub as_of: Option<NaiveDate>,
    /// The date field, while the date is being changed.
    pub field: Option<Entity<TextField>>,
    /// The field holds text that is not a date.
    pub invalid: bool,
    /// The row whose copy menu is open: (table, row).
    pub menu: Option<(&'static str, usize)>,
    /// Each asset's page of its schedule (0 first). One past the end (the
    /// schedule changed under it) draws as the last.
    pub schedule_page: BTreeMap<u64, usize>,
}

/// Months of a schedule drawn at once: a long life has many thousands.
const SCHEDULE_PAGE: usize = 120;

/// The months of a `total`-month schedule on `page` (held to the last).
fn page_rows(page: usize, total: usize) -> Range<usize> {
    let start = page.min(total.saturating_sub(1) / SCHEDULE_PAGE) * SCHEDULE_PAGE;
    start..total.min(start + SCHEDULE_PAGE)
}

/// What the pager says is shown: `121–240 of 400 months`.
pub(super) fn pager_range(page: usize, total: usize) -> String {
    let rows = page_rows(page, total);
    format!(
        "{}–{} of {}",
        rows.start + 1,
        rows.end,
        fmt::count(total, "month", "months")
    )
}

/// Open account `id`'s register on its default dates.
fn open_account(this: &mut WbApp, id: u64, cx: &mut Context<WbApp>) {
    if let Some(t) = this.tab_mut() {
        t.pages.account_range = RegisterRange::Default;
    }
    this.go(Route::Account(id), cx);
}

/// A row that opens its copy menu on a right-click: `items` (label,
/// text) as copy buttons under it while open.
fn with_menu(
    table: &'static str,
    i: usize,
    row: AnyElement,
    items: Vec<(&'static str, String)>,
    pc: &PageCx<'_>,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let open = pc.state.assets.menu == Some((table, i));
    let p = pc.p;
    let mut chips = Vec::new();
    for (k, (label, text)) in items.into_iter().enumerate() {
        let key = format!("{table}-{i}-{k}");
        chips.push(copy_chip(&key, label, text, &pc.state.accounts, &p, cx).into_any_element());
    }
    div()
        .id(SharedString::from(format!("{table}-menu-at-{i}")))
        .w_full()
        .flex()
        .flex_col()
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, _, _, cx| {
                if let Some(t) = this.tab_mut() {
                    let m = &mut t.pages.assets.menu;
                    *m = if *m == Some((table, i)) {
                        None
                    } else {
                        Some((table, i))
                    };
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
                    .role(Role::Menu)
                    .aria_label("Copy")
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(6.0))
                    .px(px(4.0))
                    .py(px(4.0))
                    .children(chips),
            )
        })
        .into_any_element()
}

fn notice_box(id: String, n: &Notice, p: &Palette) -> AnyElement {
    let (fg, bg) = if n.problem {
        (p.warning, p.warning_soft)
    } else {
        (p.muted, p.hover)
    };
    let sel = id.clone();
    div()
        .id(SharedString::from(id))
        .debug_selector(move || sel.clone())
        .role(Role::Note)
        .aria_label(n.text.clone())
        .w_full()
        .px(px(12.0))
        .py(px(8.0))
        .rounded(px(8.0))
        .bg(bg)
        .flex()
        .flex_row()
        .gap(px(8.0))
        .when(n.problem, |d| d.child(kit::icon(icon::WARNING, 14.0, fg)))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_size(px(13.0))
                .text_color(fg)
                .child(n.text.clone()),
        )
        .into_any_element()
}

/// A fact: a label at the left, its value beside it.
fn fact(label: impl Into<SharedString>, value: AnyElement, p: &Palette) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(12.0))
        .items_center()
        .child(
            div()
                .w(px(170.0))
                .flex_shrink_0()
                .text_size(px(12.5))
                .text_color(p.muted)
                .child(label.into()),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_size(px(13.5))
                .text_color(p.text)
                .child(value),
        )
        .into_any_element()
}

fn text(t: impl Into<SharedString>, color: gpui::Hsla) -> AnyElement {
    div().text_color(color).child(t.into()).into_any_element()
}

/// The buttons that turn a long schedule's pages, around what is shown.
fn pager(id: u64, page: usize, total: usize, p: &Palette, cx: &mut Context<WbApp>) -> AnyElement {
    let shown = page_rows(page, total);
    let page = shown.start / SCHEDULE_PAGE;
    let last = total.saturating_sub(1) / SCHEDULE_PAGE;
    let turn = |key: &'static str, label: &'static str, to: usize| {
        kit::button(
            key,
            label,
            Tone::Plain,
            p,
            cx.listener(move |this, _, _, cx| {
                if to != page
                    && let Some(t) = this.tab_mut()
                {
                    t.pages.assets.schedule_page.insert(id, to);
                    // Its copy menu, if open, was on the page left.
                    t.pages.assets.menu = None;
                    cx.notify();
                }
            }),
        )
        .when(to == page, |d| {
            d.text_color(p.faint)
                .cursor_default()
                .aria_label(format!("{label} (nothing to go to)"))
        })
    };
    let first = turn("month-first", "First", 0);
    let prev = turn("month-prev", "Previous", page.saturating_sub(1));
    let next = turn("month-next", "Next", (page + 1).min(last));
    let end = turn("month-last", "Last", last);
    let range = pager_range(page, total);
    div()
        .id("month-pager")
        .debug_selector(|| "month-pager".to_string())
        .role(Role::Group)
        .aria_label("Schedule pages")
        .w_full()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .child(first)
        .child(prev)
        .child(
            div()
                .id("month-range")
                .debug_selector(|| "month-range".to_string())
                .role(Role::Status)
                .aria_label(range.clone())
                .text_size(px(12.5))
                .text_color(p.muted)
                .child(range),
        )
        .child(next)
        .child(end)
        .into_any_element()
}

/// An amount with its copy button (the exact figure, as egui's copyable).
fn money(
    key: &str,
    d: Decimal,
    strong: bool,
    pc: &PageCx<'_>,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let p = pc.p;
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .when(strong, |d| d.font_weight(FontWeight::SEMIBOLD))
                .child(fmt::dollars(d)),
        )
        .child(copy_chip(
            key,
            "Copy",
            d.to_string(),
            &pc.state.accounts,
            &p,
            cx,
        ))
        .into_any_element()
}

/// Start changing the register's date: a field showing `d`.
fn edit_date(this: &mut WbApp, d: NaiveDate, cx: &mut Context<WbApp>) {
    let p = this.mode().palette();
    let colors = TextFieldColors {
        text: p.text,
        placeholder: p.faint,
        background: p.surface,
        border: p.border,
        border_focused: p.accent,
        selection: p.accent_soft,
        caret: p.accent,
    };
    let f = cx.new(|cx| {
        let mut f = TextField::new("As of date", colors, cx).placeholder("YYYY-MM-DD");
        f.set_text(&d.format("%Y-%m-%d").to_string(), cx);
        f
    });
    cx.subscribe(&f, |this: &mut WbApp, f, ev: &TextFieldEvent, cx| {
        if !matches!(ev, TextFieldEvent::Changed | TextFieldEvent::Submitted) {
            return;
        }
        let got = NaiveDate::parse_from_str(f.read(cx).text().trim(), "%Y-%m-%d").ok();
        let done = matches!(ev, TextFieldEvent::Submitted) && got.is_some();
        if let Some(t) = this.tab_mut() {
            let a = &mut t.pages.assets;
            a.invalid = got.is_none();
            if let Some(d) = got {
                a.as_of = Some(d);
            }
            if done {
                a.field = None;
            }
        }
        cx.notify();
    })
    .detach();
    if let Some(t) = this.tab_mut() {
        t.pages.assets.field = Some(f);
        t.pages.assets.invalid = false;
    }
    cx.notify();
}

/// The register's date: "As of", the date (or its field), Today, "As a
/// report", the books' basis.
fn date_controls(pc: &PageCx<'_>, as_of: NaiveDate, cx: &mut Context<WbApp>) -> AnyElement {
    let p = pc.p;
    let b = pc.books;
    let st = &pc.state.assets;
    let date: AnyElement = match &st.field {
        Some(f) => div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .child(div().w(px(130.0)).child(f.clone()))
            .child(kit::button(
                "assets-date-done",
                "Done",
                Tone::Plain,
                &p,
                cx.listener(|this, _, _, cx| {
                    if let Some(t) = this.tab_mut() {
                        t.pages.assets.field = None;
                        t.pages.assets.invalid = false;
                    }
                    cx.notify();
                }),
            ))
            .when(st.invalid, |d| {
                d.child(
                    div()
                        .id("assets-date-invalid")
                        .debug_selector(|| "assets-date-invalid".to_string())
                        .role(Role::Status)
                        .text_size(px(12.0))
                        .text_color(p.warning)
                        .child("Not a date: YYYY-MM-DD"),
                )
            })
            .into_any_element(),
        None => kit::button(
            "assets-date",
            fmt::date(as_of),
            Tone::Plain,
            &p,
            cx.listener(move |this, _, _, cx| edit_date(this, as_of, cx)),
        )
        .aria_label(format!("As of {}: change the date", fmt::date(as_of)))
        .into_any_element(),
    };
    let first = b.kpis.first_entry.unwrap_or(as_of).min(as_of);
    div()
        .id("assets-dates")
        .debug_selector(|| "assets-dates".to_string())
        .role(Role::Group)
        .aria_label("The register's date")
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .child(kit::icon(icon::CALENDAR_BLANK, 15.0, p.text))
        .child(
            div()
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .child("As of"),
        )
        .child(date)
        .when(st.as_of.is_some(), |d| {
            d.child(kit::button(
                "assets-today",
                "Today",
                Tone::Plain,
                &p,
                cx.listener(|this, _, _, cx| {
                    if let Some(t) = this.tab_mut() {
                        t.pages.assets.as_of = None;
                        t.pages.assets.field = None;
                    }
                    cx.notify();
                }),
            ))
        })
        .child(
            kit::button(
                "assets-as-report",
                format!("{} As a report", icon::FILE_TEXT),
                Tone::Plain,
                &p,
                cx.listener(move |this, _, _, cx| {
                    if let Some(t) = this.tab_mut() {
                        t.pages.report_range = crate::pages::reports::Range::Custom(first, as_of);
                    }
                    this.go(Route::Reports(ReportKind::FixedAssetRegister), cx);
                }),
            )
            .aria_description(
                "The same register on the Reports page, to save as a PDF or copy for a spreadsheet",
            ),
        )
        .child(
            div()
                .text_size(px(12.5))
                .text_color(p.muted)
                .child(format!("{} basis", b.settings.company.basis)),
        )
        .into_any_element()
}

fn missing(id: &'static str, title: &str, why: &str, p: &Palette) -> AnyElement {
    kit::card(p)
        .id(id)
        .debug_selector(move || id.to_string())
        .role(Role::Status)
        .child(kit::empty(icon::PACKAGE, title, why, p))
        .into_any_element()
}

/// The fixed asset register page.
pub fn render_register(pc: &PageCx<'_>, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let page = div()
        .id("assets")
        .debug_selector(|| "assets".to_string())
        .role(Role::Region)
        .aria_label("Fixed assets")
        .w_full()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(kit::page_intro("Fixed assets", "Everything the company owns as a fixed asset: its label, what it cost, how much has been depreciated, and what it's worth on the books, reconciled to the general ledger.", pc.narrow, &p));
    if b.ledger.registered_assets().next().is_none() {
        return page
            .child(missing(
                "assets-empty",
                "No fixed assets",
                "Equipment the company capitalizes appears here once your assistant registers it.",
                &p,
            ))
            .into_any_element();
    }
    let as_of = pc.state.assets.as_of.unwrap_or(b.today);
    let page = page.child(date_controls(pc, as_of, cx));
    let r = match b.asset_register(as_of) {
        Ok(r) => r,
        Err(e) => {
            return page
                .child(missing(
                    "assets-error",
                    "The register can't be computed",
                    &format!("{e}. Ask your assistant to find the record behind it."),
                    &p,
                ))
                .into_any_element();
        }
    };
    let size = if pc.narrow { 20.0 } else { 24.0 };
    let tile = |id: &'static str,
                label: &'static str,
                value: Decimal,
                how: &'static str,
                sub: Option<(String, gpui::Hsla)>,
                cx: &mut Context<WbApp>| {
        let key = id.to_string();
        kit::kpi_tile(
            Kpi {
                id,
                label,
                value: fmt::dollars(value),
                sub,
                spark: None,
                how,
            },
            size,
            &p,
            cx.listener(move |this, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(value.to_string()));
                if let Some(t) = this.tab_mut() {
                    t.pages.accounts.copied = Some(key.clone());
                }
                cx.notify();
            }),
        )
        .aria_description(format!("{how} Click to copy it."))
        .into_any_element()
    };
    let tiles = vec![
        tile(
            "assets-cost",
            "Cost",
            r.total_cost,
            "What the assets still held cost (for a member's contribution, its fair market value then), together.",
            None,
            cx,
        ),
        tile(
            "assets-posted",
            "Depreciation posted",
            r.total_accumulated_posted,
            "The book depreciation the books carry for them on the date: their depreciation runs, less any reversed.",
            (r.total_accumulated_scheduled != r.total_accumulated_posted).then(|| {
                (
                    format!("{} scheduled", fmt::dollars(r.total_accumulated_scheduled)),
                    p.muted,
                )
            }),
            cx,
        ),
        tile(
            "assets-book-value",
            "Book value",
            r.total_book_value,
            "Cost less the depreciation posted: what the books carry.",
            None,
            cx,
        ),
        tile(
            "assets-tax-basis",
            "Depreciable tax basis",
            r.total_depreciable_basis,
            "The federal depreciable basis of the assets held that have one recorded, at contribution or purchase: what tax depreciation (the CPA's) starts from.",
            (r.missing_basis > 0).then(|| {
                (
                    format!(
                        "{} not recorded",
                        fmt::count(r.missing_basis, "asset", "assets")
                    ),
                    p.warning,
                )
            }),
            cx,
        ),
    ];
    let copied = pc
        .state
        .accounts
        .copied
        .as_deref()
        .filter(|k| k.starts_with("assets-"))
        .map(|_| {
            div()
                .id("assets-copied")
                .debug_selector(|| "assets-copied".to_string())
                .role(Role::Status)
                .text_size(px(12.0))
                .text_color(p.positive)
                .child("Copied ✓")
        });
    let notes = div().flex().flex_col().gap(px(6.0)).children(
        notices(b, &r)
            .iter()
            .enumerate()
            .map(|(i, n)| notice_box(format!("assets-notice-{i}"), n, &p)),
    );
    let table = if r.rows.is_empty() {
        missing(
            "assets-none-yet",
            "Nothing acquired yet",
            &format!("No asset was acquired by {}.", fmt::date(as_of)),
            &p,
        )
    } else {
        let wide = pc.width >= 1100.0;
        let narrow = pc.narrow;
        let amt = if narrow { 92.0 } else { 112.0 };
        let tag_w = if narrow { 80.0 } else { 110.0 };
        let h = |t: &str, w: f32, right: bool| (t.to_string(), w, right, p.muted);
        let mut head = vec![h("Tag", tag_w, false), h("Description", 0.0, false)];
        if wide {
            head.push(h("In service", 104.0, false));
            head.push(h("Cost", amt, true));
            head.push(h("Posted", amt, true));
        }
        head.push(h("Book value", amt, true));
        if wide {
            head.push(h("Scheduled", amt, true));
            head.push(h("Depreciable basis", amt + 36.0, true));
            head.push(h("Status", 190.0, false));
        }
        let routes: Vec<Route> = r.rows.iter().map(|x| Route::Asset(x.asset_id)).collect();
        let pick = go_pick(routes, cx);
        let mut body = div()
            .id("asset-register")
            .debug_selector(|| "asset-register".to_string())
            .role(Role::Table)
            .flex()
            .flex_col()
            .child(cells_row("asset-row", 0, head, None, true, &p, None));
        for (i, x) in r.rows.iter().enumerate() {
            let disposed = x.disposed.is_some();
            let tc = if disposed { p.muted } else { p.text };
            let m = |d: Decimal| {
                if disposed {
                    String::new()
                } else {
                    fmt::money(d)
                }
            };
            let tax = TaxFacts::of_row(x);
            let mut sub = match &x.serial {
                Some(s) => format!("Serial {s} · {}", tax.summary()),
                None => tax.summary(),
            };
            if !wide {
                sub = format!("{} · {sub}", status_text(x.disposed));
            }
            let (tax_text, tax_color) = match tax.depreciable_basis {
                _ if disposed => (String::new(), tc),
                Some(t) => (fmt::money(t), tc),
                None => ("not recorded".to_string(), p.warning),
            };
            let mut cells = vec![
                (
                    x.tag.clone().unwrap_or_else(|| "no tag".into()),
                    tag_w,
                    false,
                    if x.tag.is_some() { tc } else { p.warning },
                ),
                (x.description.clone(), 0.0, false, tc),
            ];
            if wide {
                cells.push((fmt::date(x.in_service_date), 104.0, false, tc));
                cells.push((m(x.cost), amt, true, tc));
                cells.push((m(x.accumulated_posted), amt, true, tc));
            }
            cells.push((m(x.book_value), amt, true, tc));
            if wide {
                cells.push((m(x.accumulated_scheduled), amt, true, p.muted));
                cells.push((tax_text, amt + 36.0, true, tax_color));
                cells.push((status_text(x.disposed), 190.0, false, p.muted));
            }
            let dates = if x.acquired_date != x.in_service_date {
                format!(
                    "Acquired {}, in service {}.",
                    fmt::date(x.acquired_date),
                    fmt::date(x.in_service_date)
                )
            } else {
                format!("Acquired and in service {}.", fmt::date(x.in_service_date))
            };
            let how = if disposed {
                format!(
                    "Open this asset (it cost {}; it left the books when disposed). {dates} {}",
                    fmt::dollars(x.cost),
                    tax.detail()
                )
            } else {
                format!("Open this asset. {dates} {}", tax.detail())
            };
            let row = div()
                .id(("asset-row-how", i))
                .aria_description(how)
                .child(cells_row(
                    "asset-row",
                    i,
                    cells,
                    Some((sub, p.faint)),
                    false,
                    &p,
                    Some(pick.clone()),
                ))
                .into_any_element();
            let mut items = Vec::new();
            if let Some(t) = &x.tag {
                items.push(("Copy tag", t.clone()));
            }
            if let Some(s) = &x.serial {
                items.push(("Copy serial number", s.clone()));
            }
            items.push(("Copy book value", x.book_value.to_string()));
            if let Some(t) = x.depreciable_basis {
                items.push(("Copy depreciable basis", t.to_string()));
            }
            body = body.child(with_menu("asset-row", i, row, items, pc, cx));
        }
        let mut total = vec![
            ("Total held".to_string(), tag_w, false, p.text),
            (String::new(), 0.0, false, p.text),
        ];
        if wide {
            total.push((String::new(), 104.0, false, p.text));
            total.push((fmt::money(r.total_cost), amt, true, p.text));
            total.push((fmt::money(r.total_accumulated_posted), amt, true, p.text));
        }
        total.push((fmt::money(r.total_book_value), amt, true, p.text));
        if wide {
            total.push((
                fmt::money(r.total_accumulated_scheduled),
                amt,
                true,
                p.muted,
            ));
            total.push((
                fmt::money(r.total_depreciable_basis),
                amt + 36.0,
                true,
                p.text,
            ));
            total.push((String::new(), 190.0, false, p.text));
        }
        body = body.child(kit::rule(&p)).child(cells_row(
            "asset-total",
            0,
            total,
            None,
            true,
            &p,
            None,
        ));
        kit::card(&p).child(body).into_any_element()
    };
    page.child(kit::grid("assets-tiles", pc.width, 200.0, 4, tiles))
        .children(copied)
        .child(notes)
        .child(table)
        .child(
            div()
                .text_size(px(11.5))
                .text_color(p.faint)
                .child("Book value is cost less the depreciation posted (what the books carry); scheduled is what the schedule says is due by the date. Cost is what the company paid or, for a member's contribution, its fair market value then; the tax figures follow its rule (under each asset), at contribution or purchase, and can differ. Tax depreciation starts from the depreciable basis — the CPA's. Right-click a row to copy its figures."),
        )
        .child(reconciliation(pc, &r, cx))
        .into_any_element()
}

/// Register against the general ledger, line by line.
fn reconciliation(
    pc: &PageCx<'_>,
    r: &ledger_core::AssetRegister,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let held: Vec<_> = r
        .rows
        .iter()
        .filter_map(|x| b.ledger.get_asset(x.asset_id))
        .collect();
    let mut cost_accts: Vec<u64> = held.iter().map(|a| a.cost_account).collect();
    cost_accts.sort_unstable();
    cost_accts.dedup();
    let mut accum_accts: Vec<u64> = held.iter().map(|a| a.accum_depr_account).collect();
    accum_accts.sort_unstable();
    accum_accts.dedup();
    let amt = if pc.narrow { 100.0 } else { 140.0 };
    let diff = |d: Decimal| if d.is_zero() { p.positive } else { p.warning };
    let d = r.unposted_depreciation();
    // Only the month under way: not a problem, just not yet.
    let accruing = d > Decimal::ZERO
        && b.depreciation_due(r.as_of)
            .is_ok_and(|due| due.amount <= Decimal::ZERO);
    let lines: Vec<(&str, Decimal, bool, gpui::Hsla, bool)> = vec![
        ("Cost in the register", r.total_cost, false, p.text, false),
        ("Cost in the books", r.ledger_cost, false, p.text, false),
        (
            "Difference (not in the register)",
            r.unregistered_cost(),
            true,
            diff(r.unregistered_cost()),
            true,
        ),
        (
            "Accumulated depreciation by schedule",
            r.total_accumulated_scheduled,
            false,
            p.text,
            false,
        ),
        (
            "Accumulated depreciation in the books",
            r.ledger_accumulated,
            false,
            p.text,
            false,
        ),
        (
            "Difference (not yet posted)",
            d,
            true,
            if accruing { p.muted } else { diff(d) },
            true,
        ),
        (
            "Accumulated depreciation from the assets' runs",
            r.total_accumulated_posted,
            false,
            p.text,
            false,
        ),
        (
            "Difference (in the books, not from runs)",
            r.unattributed_accumulated(),
            true,
            diff(r.unattributed_accumulated()),
            false,
        ),
    ];
    let mut body = div().flex().flex_col();
    for (i, (label, v, strong, color, gap)) in lines.into_iter().enumerate() {
        let row = cells_row(
            "recon",
            i,
            vec![
                (label.to_string(), 0.0, false, p.text),
                (fmt::money(v), amt, true, color),
            ],
            None,
            strong,
            &p,
            None,
        );
        body = body.child(with_menu(
            "recon",
            i,
            row,
            vec![("Copy amount", v.to_string())],
            pc,
            cx,
        ));
        if gap {
            body = body.child(div().h(px(8.0)));
        }
    }
    let accounts = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(10.0))
        .child(
            div()
                .text_size(px(12.0))
                .text_color(p.muted)
                .child("Accounts:"),
        )
        .children(cost_accts.iter().chain(&accum_accts).map(|&id| {
            kit::link(
                SharedString::from(format!("recon-account-{id}")),
                b.account_label(id),
                &p,
                cx.listener(move |this, _, _, cx| open_account(this, id, cx)),
            )
        }));
    kit::titled_card(
        "assets-recon",
        &p,
        "Reconciliation to the books",
        None,
        body.child(div().h(px(8.0))).child(accounts),
    )
    .into_any_element()
}

/// One asset, completely.
pub fn render_asset(pc: &PageCx<'_>, id: u64, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let page = div()
        .id("asset")
        .debug_selector(|| "asset".to_string())
        .role(Role::Region)
        .w_full()
        .flex()
        .flex_col()
        .gap(px(14.0));
    let Some(a) = b.ledger.get_asset(id) else {
        return page
            .child(missing(
                "asset-missing",
                "No such asset",
                "It isn't in these books.",
                &p,
            ))
            .into_any_element();
    };
    let trail = b.asset_trail(id);
    let today = b
        .asset_register(b.today)
        .map(|r| r.rows.into_iter().find(|r| r.asset_id == id));
    let st = &pc.state.accounts;
    let crumbs = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .child(kit::link(
            "asset-back",
            "← Fixed assets",
            &p,
            cx.listener(|this, _, _, cx| this.go(Route::Assets, cx)),
        ))
        .child(
            div()
                .text_size(px(12.5))
                .text_color(p.muted)
                .child(format!("· Asset {id}")),
        )
        .child(copy_chip("asset-id", "Copy id", id.to_string(), st, &p, cx));
    let tag: AnyElement = match &a.tag {
        Some(tag) => div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(10.0))
            .child(
                div()
                    .id("asset-tag")
                    .debug_selector(|| "asset-tag".to_string())
                    .text_size(px(if pc.narrow { 22.0 } else { 30.0 }))
                    .font_weight(FontWeight::BOLD)
                    .font_family("monospace")
                    .text_color(p.text)
                    .child(tag.clone()),
            )
            .child(copy_chip("asset-tag", "Copy tag", tag.clone(), st, &p, cx))
            .into_any_element(),
        None => div()
            .id("asset-no-tag")
            .debug_selector(|| "asset-no-tag".to_string())
            .aria_description("Ask your assistant to label it.")
            .flex()
            .child(kit::pill("No tag yet", p.warning, p.warning_soft))
            .into_any_element(),
    };
    let pills = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(6.0))
        .child(match &a.status {
            AssetStatus::Active => kit::pill("Active", p.positive, p.positive_soft),
            AssetStatus::Disposed { date, proceeds } => kit::pill(
                status_text(Some((*date, proceeds.amount))),
                p.muted,
                p.hover,
            ),
        })
        .child(kit::pill("Straight line", p.muted, p.hover));
    // Identity.
    let mut identity = div().flex().flex_col().gap(px(6.0));
    identity = identity.child(fact(
        "Tag",
        match &a.tag {
            Some(t) => text(t.clone(), p.text),
            None => text("none", p.warning),
        },
        &p,
    ));
    identity = identity.child(fact(
        "Serial number",
        match &a.serial {
            Some(s) => div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(s.clone())
                .child(copy_chip("asset-serial", "Copy", s.clone(), st, &p, cx))
                .into_any_element(),
            None => text("not recorded", p.muted),
        },
        &p,
    ));
    identity = identity.child(fact("Asset id", text(id.to_string(), p.text), &p));
    for (k, (label, acct)) in [
        ("Cost account", a.cost_account),
        ("Accumulated depreciation", a.accum_depr_account),
        ("Depreciation expense", a.expense_account),
    ]
    .into_iter()
    .enumerate()
    {
        identity = identity.child(fact(
            label,
            kit::link(
                SharedString::from(format!("asset-account-{k}")),
                b.account_label(acct),
                &p,
                cx.listener(move |this, _, _, cx| open_account(this, acct, cx)),
            )
            .into_any_element(),
            &p,
        ));
    }
    // Cost and depreciation.
    let end = a
        .in_service_date
        .checked_add_months(chrono::Months::new(a.useful_life_months))
        .and_then(|d| d.pred_opt());
    let mut cost = div().flex().flex_col().gap(px(6.0));
    if let Some(acquired) = b.ledger.asset_acquired_date(a.id)
        && acquired != a.in_service_date
    {
        cost = cost.child(fact("Acquired", text(fmt::date(acquired), p.text), &p));
    }
    cost = cost
        .child(fact(
            "In service",
            text(fmt::date(a.in_service_date), p.text),
            &p,
        ))
        .child(fact(
            "Cost",
            money("asset-cost", a.cost.amount, false, pc, cx),
            &p,
        ))
        .child(fact(
            "Salvage value",
            money("asset-salvage", a.salvage_value.amount, false, pc, cx),
            &p,
        ))
        .child(fact(
            "Useful life",
            text(
                match end {
                    Some(e) => format!(
                        "{} · through {}",
                        fmt::count(a.useful_life_months as usize, "month", "months"),
                        fmt::date(e)
                    ),
                    None => fmt::count(a.useful_life_months as usize, "month", "months"),
                },
                p.text,
            ),
            &p,
        ));
    match &today {
        Ok(Some(r)) => {
            cost = cost
                .child(fact(
                    format!("Posted, {}", fmt::date_short(b.today)),
                    money("asset-posted", r.accumulated_posted, false, pc, cx),
                    &p,
                ))
                .child(fact(
                    format!("Scheduled, {}", fmt::date_short(b.today)),
                    money("asset-scheduled", r.accumulated_scheduled, false, pc, cx),
                    &p,
                ))
                .child(fact(
                    "Book value today",
                    money("asset-book-value", r.book_value, true, pc, cx),
                    &p,
                ));
        }
        Ok(None) => {}
        Err(e) => {
            cost = cost.child(fact(
                "Book value today",
                text(format!("can't be computed: {e}"), p.warning),
                &p,
            ));
        }
    }
    if let AssetStatus::Disposed { date, proceeds } = &a.status {
        cost = cost
            .child(fact("Disposed", text(fmt::date(*date), p.text), &p))
            .child(fact(
                "Proceeds",
                money("asset-proceeds", proceeds.amount, false, pc, cx),
                &p,
            ));
    }
    let split = super::cash::split(
        "asset-split",
        pc.width >= 820.0,
        kit::titled_card("asset-identity", &p, "Identity", None, identity).into_any_element(),
        kit::titled_card("asset-cost-card", &p, "Cost and depreciation", None, cost)
            .into_any_element(),
    );
    // The schedule.
    let (lines, schedule_error) = match schedule(b, id) {
        Ok(lines) => (lines, None),
        Err(e) => (Vec::new(), Some(e)),
    };
    let mut notes = Vec::new();
    if let Some(e) = &schedule_error {
        notes.push(notice_box(
            "asset-schedule-error".into(),
            &Notice {
                problem: true,
                text: format!("Its depreciation schedule can't be computed: {e}."),
            },
            &p,
        ));
    }
    let due = unposted(b, id).unwrap_or(Decimal::ZERO);
    if due > Decimal::ZERO {
        notes.push(notice_box(
            "asset-unposted".into(),
            &Notice {
                problem: true,
                text: format!(
                    "{} of depreciation for finished months isn't posted — ask your assistant to run depreciation.",
                    fmt::dollars(due)
                ),
            },
            &p,
        ));
    }
    let posted = lines
        .iter()
        .filter(|(_, s)| matches!(s, MonthStatus::Posted(_)))
        .count();
    let sched_body = if lines.is_empty() {
        text(
            if schedule_error.is_some() {
                "The schedule can't be computed (above)."
            } else {
                "Nothing to depreciate: its salvage value is its cost."
            },
            p.muted,
        )
    } else {
        let narrow = pc.narrow;
        let amt = if narrow { 84.0 } else { 116.0 };
        let mw = if narrow { 72.0 } else { 100.0 };
        let mut head = vec![
            ("Month".to_string(), mw, false, p.muted),
            ("Amount".into(), amt, true, p.muted),
        ];
        if !narrow {
            head.push(("Accumulated".into(), amt, true, p.muted));
            // The schedule's cost less accumulated, never what the books
            // carry (that is above).
            head.push(("Remaining".into(), amt, true, p.muted));
            head.push((String::new(), 16.0, false, p.muted));
        }
        head.push(("In the books".into(), 0.0, false, p.muted));
        // Only a page of months is drawn, or routed: each row keeps its
        // number in the whole schedule.
        let page_no = pc.state.assets.schedule_page.get(&id).copied().unwrap_or(0);
        let shown = page_rows(page_no, lines.len());
        let start = shown.start;
        let view = cx.entity().downgrade();
        let routes: Vec<Option<Route>> = lines[shown.clone()]
            .iter()
            .map(|(_, s)| match s {
                MonthStatus::Posted(e) => Some(Route::Entry(*e)),
                _ => None,
            })
            .collect();
        let pick: kit::OnPick = std::rc::Rc::new(move |i, _, cx| {
            if let Some(Some(r)) = routes.get(i - start).cloned() {
                view.update(cx, |this, cx| this.go(r, cx)).ok();
            }
        });
        let mut body = div()
            .id("asset-schedule")
            .debug_selector(|| "asset-schedule".to_string())
            .role(Role::Table)
            .flex()
            .flex_col()
            .child(cells_row("month", 0, head, None, true, &p, None));
        for (i, (l, s)) in lines.iter().enumerate().take(shown.end).skip(start) {
            let month = NaiveDate::parse_from_str(&format!("{}-01", l.period), "%Y-%m-%d")
                .map(fmt::month)
                .unwrap_or_else(|_| l.period.clone());
            let (status, color) = match s {
                MonthStatus::Posted(e) => (format!("Posted · entry #{e}"), p.positive),
                MonthStatus::Due => ("Not posted".to_string(), p.warning),
                MonthStatus::Covered if l.amount.is_zero() => {
                    ("Rounds to nothing".to_string(), p.muted)
                }
                MonthStatus::Covered if a.status != AssetStatus::Active => {
                    ("Taken by the disposal".to_string(), p.muted)
                }
                MonthStatus::Covered => ("Nothing due".to_string(), p.muted),
                MonthStatus::ThisMonth => ("This month".to_string(), p.muted),
                MonthStatus::Scheduled => ("Scheduled".to_string(), p.faint),
            };
            let tc = if matches!(s, MonthStatus::Scheduled) {
                p.muted
            } else {
                p.text
            };
            let mut cells = vec![
                (month, mw, false, tc),
                (fmt::money(l.amount), amt, true, tc),
            ];
            if !narrow {
                cells.push((fmt::money(l.accumulated), amt, true, tc));
                cells.push((fmt::money(l.book_value), amt, true, tc));
                cells.push((String::new(), 16.0, false, tc));
            }
            cells.push((status, 0.0, false, color));
            let row = cells_row(
                "month",
                i,
                cells,
                None,
                false,
                &p,
                matches!(s, MonthStatus::Posted(_)).then(|| pick.clone()),
            );
            body = body.child(with_menu(
                "month",
                i,
                row,
                vec![
                    ("Copy amount", l.amount.to_string()),
                    ("Copy book value", l.book_value.to_string()),
                ],
                pc,
                cx,
            ));
        }
        if lines.len() > SCHEDULE_PAGE {
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(pager(id, page_no, lines.len(), &p, cx))
                .child(body)
                .into_any_element()
        } else {
            body.into_any_element()
        }
    };
    let sched = kit::titled_card(
        "asset-schedule-card",
        &p,
        "Depreciation schedule",
        Some(
            div()
                .text_size(px(12.0))
                .text_color(p.muted)
                .child(format!(
                    "{} · {posted} posted",
                    fmt::count(lines.len(), "month", "months")
                ))
                .into_any_element(),
        ),
        sched_body,
    );
    // Entries.
    let entries = trail.entries();
    let infos: Vec<_> = entries.iter().filter_map(|e| b.entry(*e)).collect();
    let routes: Vec<Route> = infos.iter().map(|i| Route::Entry(i.id)).collect();
    let pick = go_pick(routes, cx);
    let entries_body = div()
        .flex()
        .flex_col()
        .when(infos.is_empty(), |d| {
            d.child(text("No entry in the books is about it yet.", p.muted))
        })
        .children(infos.iter().enumerate().map(|(i, info)| {
            let role = if Some(info.id) == trail.purchase_entry {
                "Purchase"
            } else if Some(info.id) == trail.disposal_entry {
                "Disposal"
            } else {
                "Depreciation"
            };
            cells_row(
                "asset-entry",
                i,
                vec![
                    (role.to_string(), 96.0, false, p.muted),
                    (
                        format!(
                            "{} · #{} {} · {}",
                            fmt::date(info.date),
                            info.id,
                            info.description,
                            fmt::dollars_or(info.amount)
                        ),
                        0.0,
                        false,
                        p.accent,
                    ),
                ],
                None,
                false,
                &p,
                Some(pick.clone()),
            )
        }))
        .when(trail.purchase_entry.is_some(), |d| {
            d.child(
                div()
                    .pt(px(4.0))
                    .text_size(px(11.5))
                    .text_color(p.faint)
                    .child(if a.acquired_by.is_some() {
                        "The purchase is the entry linked to this asset."
                    } else {
                        "The purchase is matched by its cost account, amount, and date."
                    }),
            )
        });
    let mut subjects = vec![ledger_store::Subject::Asset(id)];
    subjects.extend(entries.iter().map(|e| ledger_store::Subject::Entry(*e)));
    let docs = documents::card(
        pc,
        "asset-documents",
        "Receipts and documents",
        &subjects,
        &[ledger_store::Subject::Asset(id)],
        "None linked to it or its entries (photos, the warranty, the manual; depreciation needs none: the schedule is its evidence).",
        cx,
    );
    // Its own events.
    let events: Vec<_> = trail.events.iter().map(|&i| &b.journal[i]).collect();
    let routes: Vec<Route> = events.iter().map(|l| Route::JournalEvent(l.seq)).collect();
    let pick = go_pick(routes, cx);
    let hist = div()
        .flex()
        .flex_col()
        .children(events.iter().enumerate().map(|(i, line)| {
            let ev = crate::pages::journal::describe_any(b, line);
            cells_row(
                "asset-history",
                i,
                vec![(ev.text.clone(), 0.0, false, p.text)],
                Some((
                    format!("event {} · {}", line.seq, fmt::timestamp(&line.ts)),
                    p.faint,
                )),
                false,
                &p,
                Some(pick.clone()),
            )
        }));
    page.aria_label(a.description.clone())
        .child(crumbs)
        .child(tag)
        .child(
            kit::heading(a.description.clone(), 1, &p)
                .text_size(px(if pc.narrow { 18.0 } else { 22.0 }))
                .font_weight(FontWeight::BOLD),
        )
        .child(pills)
        .child(split)
        .child(tax_card(pc, a, cx))
        .children(notes)
        .child(sched)
        .child(kit::titled_card(
            "asset-entries",
            &p,
            "Entries",
            None,
            entries_body,
        ))
        .child(docs)
        .child(kit::titled_card(
            "asset-history-card",
            &p,
            "History",
            None,
            hist,
        ))
        .into_any_element()
}

/// The asset's federal tax basis beside its book figures.
fn tax_card(pc: &PageCx<'_>, a: &ledger_core::Asset, cx: &mut Context<WbApp>) -> AnyElement {
    let p = pc.p;
    let t = TaxFacts::of(a);
    let right = Some(
        div()
            .text_size(px(12.0))
            .text_color(p.muted)
            .child("Federal")
            .into_any_element(),
    );
    let Some(rule) = t.rule else {
        return kit::titled_card(
            "asset-tax",
            &p,
            "Tax basis",
            right,
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .id("asset-tax-missing")
                        .debug_selector(|| "asset-tax-missing".to_string())
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.warning)
                        .child("Not recorded"),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(p.muted)
                        .child("Ask your assistant to record it: was it bought by the company, contributed by a member from business use, or converted from personal use? For a contribution, book cost is the fair market value at contribution; tax depreciation starts from the depreciable basis — the CPA's."),
                ),
        )
        .into_any_element();
    };
    let mut body = div().flex().flex_col().gap(px(6.0));
    body = body
        .child(fact(
            "Rule",
            text(ledger_import::asset_register::rule_label(rule), p.text),
            &p,
        ))
        .child(fact(
            "Book cost",
            money("tax-book-cost", a.cost.amount, false, pc, cx),
            &p,
        ));
    if let Some(v) = t.fmv_at_contribution {
        let m = money("tax-fmv", v, false, pc, cx);
        body = body.child(fact(
            "Value at contribution",
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(m)
                .when(!t.fmv_recorded, |d| {
                    d.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(p.warning)
                            .child("from book cost, recorded before the value was asked"),
                    )
                })
                .into_any_element(),
            &p,
        ));
    }
    if let Some(c) = t.contributor_adjusted_basis {
        body = body.child(fact(
            "Contributor's adjusted basis",
            money("tax-contributor", c, false, pc, cx),
            &p,
        ));
    }
    if let Some(v) = t.tax_basis_723 {
        body = body.child(fact("§723 basis", money("tax-723", v, false, pc, cx), &p));
    }
    if let Some(v) = t.depreciable_basis {
        body = body.child(fact(
            "Depreciable basis",
            money("tax-depreciable", v, true, pc, cx),
            &p,
        ));
    }
    if let Some(g) = t.built_in_gain_704c {
        let (label, amount) = gain_or_loss(g);
        body = body.child(fact(
            format!("{label} §704(c)"),
            money("tax-704c", amount, false, pc, cx),
            &p,
        ));
    }
    if rule.is_contribution() {
        body = body.child(fact(
            "§704(c) method",
            match t.sec704c_method {
                Some(m) => text(ledger_import::asset_register::method_cited(m), p.text),
                None => text("not chosen", p.warning),
            },
            &p,
        ));
    }
    if let Some(src) = a.basis.as_ref().and_then(|b| b.source.as_ref()) {
        body = body.child(fact(
            "Facts from",
            text(ledger_import::asset_register::source_text(src), p.text),
            &p,
        ));
    }
    let mut why = rule_explained(rule).to_string();
    if t.built_in_gain_704c.is_some_and(|g| g < Decimal::ZERO) {
        why.push_str(" A built-in loss counts only for the contributing member; for the others the basis is treated as the value at contribution (IRC §704(c)(1)(C)).");
    } else if t.built_in_gain_704c.is_some_and(|g| g > Decimal::ZERO) {
        why.push_str(" IRC §704(c) has the company take the built-in gain into account for the contributing member.");
    }
    body = body.child(div().h(px(4.0)));
    for line in [why, book_vs_tax(Some(rule)).to_string()] {
        body = body.child(div().text_size(px(12.5)).text_color(p.muted).child(line));
    }
    kit::titled_card("asset-tax", &p, "Tax basis", right, body).into_any_element()
}
