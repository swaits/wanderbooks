//! Accounts, drawn natively: the chart with today's balances (each opens
//! its register), and an account's page: its balance, where it stands on
//! reconciliation (with the agent prompt when one is due), its balance
//! over time, its statements and reconciliations, its documents, and its
//! register for the dates in `PageState::account_range` (a report's
//! drill-down sets them; "Show all dates" and back). Every number comes
//! from `Books`, ledger-core's general ledger, and pages/accounts.rs's
//! `chart_groups`; this module lays them out.

use super::app::WbApp;
use super::charts;
use super::kit::{self, OnPick, Tone};
use super::page::PageCx;
use super::theme::Palette;
use crate::books::Books;
use crate::fmt;
use crate::nav::Route;
use crate::pages::accounts::{RegisterRange, chart_groups};
use crate::pages::reconciliation::{Standing, reconcile_prompt, standing};
use egui_phosphor::regular as icon;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, ClipboardItem, Context, FontWeight, Hsla, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Role, SharedString, StatefulInteractiveElement, Styled, div, px,
};
use ledger_core::analysis::balance_history;
use ledger_core::reports::general_ledger;
use ledger_store::Subject;
use rust_decimal::Decimal;
use std::rc::Rc;
use std::sync::Arc;

/// Narrower than this, a chart row's tags leave their column.
const TAGS_MIN: f32 = 640.0;

/// The accounts pages' state, per tab.
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct State {
    /// The chart shows accounts with no activity too.
    pub show_empty: bool,
    /// What was last copied (a key: "code", "balance", "row-3-debit", a
    /// prompt), which says "Copied".
    pub copied: Option<String>,
    /// The register row whose copy menu is open (right-click).
    pub menu: Option<usize>,
    /// The account "Find in transactions" hands to the Transactions page
    /// (egui: PageState.transactions.account).
    pub find_account: Option<u64>,
}

/// Put `text` on the clipboard and remember `key` as last copied.
fn copy(this: &mut WbApp, key: String, text: String, cx: &mut Context<WbApp>) {
    cx.write_to_clipboard(ClipboardItem::new_string(text));
    if let Some(t) = this.tab_mut() {
        t.pages.accounts.copied = Some(key);
    }
    cx.notify();
}

/// A small button that copies `text`, saying "Copied" once it has.
pub fn copy_chip(
    key: &str,
    label: &str,
    text: String,
    state: &State,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> impl IntoElement {
    let copied = state.copied.as_deref() == Some(key);
    let k = key.to_string();
    kit::button(
        SharedString::from(format!("copy-{key}")),
        if copied {
            "Copied ✓".to_string()
        } else {
            label.to_string()
        },
        if copied { Tone::Done } else { Tone::Plain },
        p,
        cx.listener(move |this, _, _, cx| copy(this, k.clone(), text.clone(), cx)),
    )
}

/// The chart of accounts.
pub fn render_chart(pc: &PageCx<'_>, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let st = &pc.state.accounts;
    let show_empty = st.show_empty;
    let wide_tags = pc.width >= TAGS_MIN;
    let toggle = div()
        .id("show-empty")
        .debug_selector(|| "show-empty".to_string())
        .role(Role::CheckBox)
        .aria_label("Show accounts with no activity")
        .aria_toggled(show_empty.into())
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .min_h(px(32.0))
        .cursor_pointer()
        .on_click(cx.listener(|this, _, _, cx| {
            if let Some(t) = this.tab_mut() {
                t.pages.accounts.show_empty = !t.pages.accounts.show_empty;
            }
            cx.notify();
        }))
        .child(
            div()
                .w(px(16.0))
                .h(px(16.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(if show_empty { p.accent } else { p.border })
                .bg(if show_empty { p.accent } else { p.surface })
                .flex()
                .items_center()
                .justify_center()
                .when(show_empty, |d| {
                    d.child(kit::icon(icon::CHECK, 11.0, p.surface))
                }),
        )
        .child(
            div()
                .text_size(px(13.0))
                .text_color(p.text)
                .child("Show accounts with no activity"),
        );
    let mut page = div()
        .id("accounts")
        .debug_selector(|| "accounts".to_string())
        .role(Role::Region)
        .aria_label("Accounts")
        .w_full()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(kit::page_lead(
            "Every account in the chart with today's balance. Click one for its register.",
            pc.narrow,
            &p,
        ))
        .child(toggle);
    let hover = p.hover;
    for (g, (title, rows)) in chart_groups(b, show_empty).into_iter().enumerate() {
        let ids: Vec<u64> = rows.iter().map(|r| r.id).collect();
        let view = cx.entity().downgrade();
        let pick: OnPick = Rc::new(move |i, _, cx| {
            if let Some(id) = ids.get(i).copied() {
                view.update(cx, |this, cx| {
                    if let Some(t) = this.tab_mut() {
                        t.pages.account_range = RegisterRange::Default;
                    }
                    this.go(Route::Account(id), cx);
                })
                .ok();
            }
        });
        let body = div()
            .flex()
            .flex_col()
            .children(rows.into_iter().enumerate().map(|(i, a)| {
                let pick = pick.clone();
                let sel = format!("account-{}", a.code);
                let aria = if a.tags.is_empty() {
                    format!("{} {}: {}", a.code, a.name, fmt::accounting(a.balance))
                } else {
                    format!(
                        "{} {}: {} · {}",
                        a.code,
                        a.name,
                        fmt::accounting(a.balance),
                        a.tags
                    )
                };
                div()
                    .id(("chart-row", g * 100_000 + i))
                    .debug_selector(move || sel.clone())
                    .role(Role::Button)
                    .aria_label(aria)
                    .w_full()
                    .min_h(px(34.0))
                    .px(px(8.0))
                    .rounded(px(6.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_click(move |_, w, cx| pick(i, w, cx))
                    .child(
                        div()
                            .w(px(50.0))
                            .flex_shrink_0()
                            .text_size(px(13.0))
                            .text_color(p.muted)
                            .child(a.code.clone()),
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
                                    .text_color(p.text)
                                    .child(a.name.clone()),
                            )
                            .when(!wide_tags && !a.tags.is_empty(), |d| {
                                d.child(
                                    div()
                                        .overflow_x_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .text_size(px(11.5))
                                        .text_color(p.faint)
                                        .child(a.tags.clone()),
                                )
                            }),
                    )
                    .when(wide_tags, |d| {
                        d.child(
                            div()
                                .w(px(220.0))
                                .flex_shrink_0()
                                .overflow_x_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(px(12.0))
                                .text_color(p.faint)
                                .child(a.tags.clone()),
                        )
                    })
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_right()
                            .whitespace_nowrap()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(fmt::accounting(a.balance)),
                    )
            }));
        page = page.child(kit::titled_card(
            SharedString::from(format!("chart-{}", title.to_lowercase())),
            &p,
            title,
            None,
            body,
        ));
    }
    page.into_any_element()
}

/// A line of the register: date, description (and its entry and split),
/// debit, credit, balance.
struct RegLine {
    date: String,
    desc: String,
    sub: String,
    debit: Decimal,
    credit: Decimal,
    balance: Decimal,
    strong: bool,
    entry: Option<u64>,
}

/// An account's page.
pub fn render_account(pc: &PageCx<'_>, id: u64, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let st = &pc.state.accounts;
    let page = div()
        .id("account")
        .debug_selector(|| "account".to_string())
        .role(Role::Region)
        .w_full()
        .flex()
        .flex_col()
        .gap(px(14.0));
    let Some(a) = b.ledger.chart().get(id) else {
        return page
            .child(kit::card(&p).child(kit::empty(
                icon::EMPTY,
                "No such account",
                "It isn't in these books' chart.",
                &p,
            )))
            .into_any_element();
    };
    let range = pc.state.account_range;
    let (s, e) = range.dates(b);
    let bal = b.balance_on(id, b.today);
    let head = div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(p.muted)
                        .child(format!("{:?} account · {}", a.account_type, a.code)),
                )
                .child(copy_chip("code", "Copy code", a.code.clone(), st, &p, cx)),
        )
        .child(
            div()
                .id("account-name")
                .role(Role::Heading)
                .aria_level(1)
                .aria_label(a.name.clone())
                .text_size(px(if pc.narrow { 20.0 } else { 26.0 }))
                .font_weight(FontWeight::BOLD)
                .text_color(p.text)
                .child(a.name.clone()),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .id("account-balance")
                        .debug_selector(|| "account-balance".to_string())
                        .text_size(px(15.0))
                        .text_color(p.muted)
                        .child(format!("Balance today {}", fmt::dollars(bal))),
                )
                .child(copy_chip(
                    "balance",
                    "Copy",
                    fmt::plain(&fmt::dollars(bal)).unwrap_or_default(),
                    st,
                    &p,
                    cx,
                )),
        );
    let mut page = page.aria_label(a.name.clone()).child(head);
    if let Some(badge) = reconciled_badge(b, id, st, &p, cx) {
        page = page.child(badge);
    }
    let hist = balance_history(&b.ledger, &[id]);
    if hist.len() > 1 && a.account_type.is_balance_sheet() {
        page = page.child(kit::titled_card(
            "account-balance-card",
            &p,
            "Balance over time",
            None,
            charts::balance_line(Arc::new(hist), b.today, p, 180.0),
        ));
    }
    if let Some(sr) = statements_and_reconciliations(pc, id, cx) {
        page = page.child(sr);
    }
    page = page.child(documents_card(
        b,
        "account-documents",
        &[Subject::Account(id)],
        "No documents linked to this account (statements, the agreement that opened it).",
        &p,
        cx,
    ));
    // The dates, and the way to the others.
    let all = range == RegisterRange::All;
    let dates = div()
        .id("register-dates")
        .debug_selector(|| "register-dates".to_string())
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .child(kit::icon(icon::CALENDAR_BLANK, 14.0, p.muted))
        .child(
            div()
                .id("register-range")
                .debug_selector(|| "register-range".to_string())
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .child(format!("{} – {}", fmt::date(s), fmt::date(e))),
        )
        .child(kit::button(
            "register-range-toggle",
            if all {
                "Fiscal year to date"
            } else {
                "Show all dates"
            },
            Tone::Plain,
            &p,
            cx.listener(move |this, _, _, cx| {
                if let Some(t) = this.tab_mut() {
                    t.pages.account_range = if all {
                        RegisterRange::Default
                    } else {
                        RegisterRange::All
                    };
                }
                cx.notify();
            }),
        ))
        .child(kit::button(
            "find-in-transactions",
            "Find in transactions",
            Tone::Plain,
            &p,
            cx.listener(move |this, _, _, cx| {
                if let Some(t) = this.tab_mut() {
                    t.pages.accounts.find_account = Some(id);
                }
                this.go(Route::Transactions, cx);
            }),
        ));
    page = page.child(dates);
    let gl = match general_ledger(&b.ledger, s, e) {
        Ok(gl) => gl,
        Err(why) => {
            // Never a blank page: say why these dates can't be shown.
            return page
                .child(
                    kit::card(&p)
                        .id("register-error")
                        .debug_selector(|| "register-error".to_string())
                        .role(Role::Alert)
                        .child(kit::empty(
                            icon::WARNING,
                            "These dates can't be shown",
                            &format!("{why}. Choose other dates."),
                            &p,
                        )),
                )
                .into_any_element();
        }
    };
    let Some(acct) = gl.accounts.iter().find(|x| x.code == a.code) else {
        return page
            .child(
                kit::card(&p)
                    .id("register-empty")
                    .debug_selector(|| "register-empty".to_string())
                    .role(Role::Status)
                    .child(kit::empty(
                        icon::EMPTY,
                        "No activity",
                        "Nothing posted to this account in this range.",
                        &p,
                    )),
            )
            .into_any_element();
    };
    let mut lines = vec![RegLine {
        date: fmt::date_short(s),
        desc: "Beginning balance".into(),
        sub: String::new(),
        debit: Decimal::ZERO,
        credit: Decimal::ZERO,
        balance: acct.beginning_balance,
        strong: true,
        entry: None,
    }];
    lines.extend(acct.postings.iter().rev().map(|post| RegLine {
        date: fmt::date_short(post.date),
        desc: post.description.clone(),
        sub: format!("#{} · {}", post.entry_id, post.split),
        debit: post.debit,
        credit: post.credit,
        balance: post.balance,
        strong: false,
        entry: Some(post.entry_id),
    }));
    lines.push(RegLine {
        date: fmt::date_short(e),
        desc: "Ending balance".into(),
        sub: String::new(),
        debit: acct.total_debits,
        credit: acct.total_credits,
        balance: acct.ending_balance,
        strong: true,
        entry: None,
    });
    page.child(register(lines, pc, cx)).into_any_element()
}

fn register(lines: Vec<RegLine>, pc: &PageCx<'_>, cx: &mut Context<WbApp>) -> AnyElement {
    let p = pc.p;
    let st = &pc.state.accounts;
    let amt = if pc.narrow { 96.0 } else { 120.0 };
    let date_w = 64.0;
    let min_w = date_w + 140.0 + amt * 3.0;
    let hover = p.hover;
    let cell = move |t: String, color: Hsla, weight: FontWeight| {
        div()
            .w(px(amt))
            .flex_shrink_0()
            .text_right()
            .whitespace_nowrap()
            .text_size(px(13.0))
            .font_weight(weight)
            .text_color(color)
            .child(t)
    };
    let header = div()
        .w_full()
        .flex()
        .flex_row()
        .gap(px(8.0))
        .py(px(6.0))
        .px(px(4.0))
        .border_b_1()
        .border_color(p.border)
        .child(
            div()
                .w(px(date_w))
                .flex_shrink_0()
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.muted)
                .child("Date"),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.muted)
                .child("Description"),
        )
        .child(cell("Debit".into(), p.muted, FontWeight::SEMIBOLD))
        .child(cell("Credit".into(), p.muted, FontWeight::SEMIBOLD))
        .child(cell("Balance".into(), p.muted, FontWeight::SEMIBOLD));
    let mut rows = div().flex().flex_col();
    let last = lines.len() - 1;
    for (i, l) in lines.into_iter().enumerate() {
        let weight = if l.strong {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        };
        let money = |d: Decimal| {
            if d.is_zero() {
                String::new()
            } else {
                fmt::money(d)
            }
        };
        let aria = format!(
            "{}, {}{}, debit {}, credit {}, balance {}",
            l.date,
            l.desc,
            if l.sub.is_empty() {
                String::new()
            } else {
                format!(" ({})", l.sub)
            },
            fmt::money(l.debit),
            fmt::money(l.credit),
            fmt::accounting(l.balance)
        );
        let entry = l.entry;
        let mut row = div()
            .id(("register-row", i))
            .debug_selector(move || format!("register-row-{i}"))
            .role(if entry.is_some() {
                Role::Button
            } else {
                Role::Row
            })
            .aria_label(aria)
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .px(px(4.0))
            .py(px(5.0))
            .rounded(px(6.0))
            .when(i == last, |d| d.border_t_1().border_color(p.border))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, _, cx| {
                    if let Some(t) = this.tab_mut() {
                        t.pages.accounts.menu = if t.pages.accounts.menu == Some(i) {
                            None
                        } else {
                            Some(i)
                        };
                    }
                    cx.notify();
                }),
            )
            .child(
                div()
                    .w(px(date_w))
                    .flex_shrink_0()
                    .text_size(px(12.5))
                    .text_color(p.muted)
                    .child(l.date.clone()),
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
                            .text_size(px(13.0))
                            .font_weight(weight)
                            .text_color(p.text)
                            .child(l.desc.clone()),
                    )
                    .when(!l.sub.is_empty(), |d| {
                        d.child(
                            div()
                                .overflow_x_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(px(11.5))
                                .text_color(p.faint)
                                .child(l.sub.clone()),
                        )
                    }),
            )
            .child(cell(money(l.debit), p.text, weight))
            .child(cell(money(l.credit), p.text, weight))
            .child(cell(fmt::accounting(l.balance), p.text, weight));
        if let Some(entry) = entry {
            row = row
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(cx.listener(move |this, _, _, cx| this.go(Route::Entry(entry), cx)));
        }
        rows = rows.child(row);
        if st.menu == Some(i) {
            // The row's copy menu: each figure as plain digits.
            let mut menu = div()
                .id(("register-menu", i))
                .debug_selector(move || format!("register-menu-{i}"))
                .role(Role::Menu)
                .aria_label("Copy from this line")
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(6.0))
                .px(px(4.0))
                .py(px(4.0));
            let plain = |d: Decimal| fmt::plain(&fmt::money(d)).unwrap_or_default();
            for (label, key, v) in [
                ("Copy debit", "debit", l.debit),
                ("Copy credit", "credit", l.credit),
            ] {
                if !v.is_zero() {
                    menu = menu.child(copy_chip(
                        &format!("row-{i}-{key}"),
                        label,
                        plain(v),
                        st,
                        &p,
                        cx,
                    ));
                }
            }
            menu = menu.child(copy_chip(
                &format!("row-{i}-balance"),
                "Copy balance",
                plain(l.balance),
                st,
                &p,
                cx,
            ));
            if let Some(e) = entry {
                menu = menu.child(copy_chip(
                    &format!("row-{i}-entry"),
                    "Copy entry number",
                    format!("#{e}"),
                    st,
                    &p,
                    cx,
                ));
            }
            rows = rows.child(menu);
        }
    }
    kit::card(&p)
        .id("register")
        .debug_selector(|| "register".to_string())
        .role(Role::Table)
        .aria_label("Register")
        .child(
            div()
                .id("register-scroll")
                .w_full()
                .overflow_x_scroll()
                .child(
                    div()
                        .min_w(px(min_w))
                        .w_full()
                        .flex()
                        .flex_col()
                        .child(header)
                        .child(rows),
                ),
        )
        .child(
            div()
                .text_size(px(11.5))
                .text_color(p.faint)
                .child("Right-click a line to copy its figures."),
        )
        .into_any_element()
}

/// Where the account stands on reconciliation (egui: reconciled_badge):
/// "Reconciled through <date>" (green when it covers last month, else
/// with what is due and the agent prompt), or "Never reconciled" for an
/// account the books expect to reconcile or one with statements. None
/// for other accounts.
fn reconciled_badge(
    b: &Books,
    id: u64,
    st: &State,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> Option<AnyElement> {
    let expected = b.reconcilable_accounts().contains(&id);
    let through = b.reconciled_through(id);
    if !expected && through.is_none() && b.statements_for(id).is_empty() {
        return None;
    }
    let due = b.reconciliation_due(id);
    let pill = match through {
        Some(d) => {
            let (fg, bg) = if due.is_some() {
                (p.warning, p.warning_soft)
            } else {
                (p.positive, p.positive_soft)
            };
            kit::pill(format!("Reconciled through {}", fmt::date(d)), fg, bg)
        }
        None => kit::pill("Never reconciled", p.warning, p.warning_soft),
    };
    Some(
        div()
            .id("reconciled-badge")
            .debug_selector(|| "reconciled-badge".to_string())
            .role(Role::Status)
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(pill)
            .when_some(due, |d, due| {
                d.child(
                    div()
                        .text_size(px(12.5))
                        .text_color(p.muted)
                        .child(format!(
                            "Due through {}: the monthly close reconciles every bank and card account to its statement.",
                            fmt::date(due)
                        )),
                )
                .child(copy_chip(
                    "reconcile-prompt",
                    "Copy prompt",
                    reconcile_prompt(b, id, due),
                    st,
                    p,
                    cx,
                ))
            })
            .into_any_element(),
    )
}

/// A row of cells: (text, width (0: grows), right-aligned, color), an
/// optional second line, a button (selector `{id}-{i}`) when `on_pick`.
#[allow(clippy::type_complexity)]
pub fn cells_row(
    id: &'static str,
    i: usize,
    cells: Vec<(String, f32, bool, Hsla)>,
    sub: Option<(String, Hsla)>,
    header: bool,
    p: &Palette,
    on_pick: Option<OnPick>,
) -> AnyElement {
    let hover = p.hover;
    let aria: SharedString = cells
        .iter()
        .map(|c| c.0.clone())
        .chain(sub.iter().map(|s| s.0.clone()))
        .collect::<Vec<_>>()
        .join(", ")
        .into();
    let weight = if header {
        FontWeight::SEMIBOLD
    } else {
        FontWeight::NORMAL
    };
    let line = div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .children(cells.into_iter().map(|(t, w, right, c)| {
            div()
                .when(w <= 0.0, |d| {
                    d.flex_1()
                        .min_w(px(0.0))
                        .overflow_x_hidden()
                        .text_ellipsis()
                })
                .when(w > 0.0, |d| d.w(px(w)).flex_shrink_0())
                .when(right, |d| d.text_right())
                .whitespace_nowrap()
                .text_size(px(if header { 12.0 } else { 13.0 }))
                .font_weight(weight)
                .text_color(c)
                .child(t)
        }));
    let row = div()
        .id((id, if header { usize::MAX } else { i }))
        .debug_selector(move || {
            if header {
                format!("{id}-head")
            } else {
                format!("{id}-{i}")
            }
        })
        .role(if on_pick.is_some() {
            Role::Button
        } else {
            Role::Row
        })
        .aria_label(aria)
        .w_full()
        .px(px(4.0))
        .py(px(5.0))
        .rounded(px(6.0))
        .flex()
        .flex_col()
        .when(header, |d| d.border_b_1().border_color(p.border))
        .child(line)
        .when_some(sub, |d, (t, c)| {
            d.child(
                div()
                    .overflow_x_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(11.5))
                    .text_color(c)
                    .child(t),
            )
        });
    match on_pick {
        Some(f) => row
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_click(move |_, w, cx| f(i, w, cx))
            .into_any_element(),
        None => row.into_any_element(),
    }
}

/// A pick that goes to `routes[i]`.
pub fn go_pick(routes: Vec<Route>, cx: &mut Context<WbApp>) -> OnPick {
    let view = cx.entity().downgrade();
    Rc::new(move |i, _, cx| {
        if let Some(r) = routes.get(i).cloned() {
            view.update(cx, |this, cx| this.go(r, cx)).ok();
        }
    })
}

/// The account's statements and reconciliations, side by side when
/// there's room; None when it has neither.
fn statements_and_reconciliations(
    pc: &PageCx<'_>,
    id: u64,
    cx: &mut Context<WbApp>,
) -> Option<AnyElement> {
    let b = pc.books;
    let p = pc.p;
    let statements = b.statements_for(id);
    let recs = b.reconciliations_for(id);
    if statements.is_empty() && recs.is_empty() {
        return None;
    }
    let amt = if pc.narrow { 96.0 } else { 116.0 };
    let st_body = if statements.is_empty() {
        div()
            .text_size(px(13.0))
            .text_color(p.muted)
            .child("No statements recorded.")
            .into_any_element()
    } else {
        let routes: Vec<Route> = statements
            .iter()
            .rev()
            .map(|s| Route::Document(s.attachment_id))
            .collect();
        let pick = go_pick(routes, cx);
        div()
            .flex()
            .flex_col()
            .child(cells_row(
                "statement",
                0,
                vec![
                    ("Period".into(), 0.0, false, p.muted),
                    ("Opening".into(), amt, true, p.muted),
                    ("Closing".into(), amt, true, p.muted),
                ],
                None,
                true,
                &p,
                None,
            ))
            .children(statements.iter().rev().enumerate().map(|(i, st)| {
                let file = b
                    .attachment(st.attachment_id)
                    .map_or_else(String::new, |a| a.file_name.clone());
                cells_row(
                    "statement",
                    i,
                    vec![
                        (
                            format!(
                                "{} – {}",
                                fmt::date_short(st.period_start),
                                fmt::date(st.period_end)
                            ),
                            0.0,
                            false,
                            p.text,
                        ),
                        (fmt::money(st.opening_balance), amt, true, p.muted),
                        (fmt::money(st.closing_balance), amt, true, p.text),
                    ],
                    Some((file, p.faint)),
                    false,
                    &p,
                    Some(pick.clone()),
                )
            }))
            .into_any_element()
    };
    let rec_body = if recs.is_empty() {
        div()
            .text_size(px(13.0))
            .text_color(p.muted)
            .child("Never reconciled.")
            .into_any_element()
    } else {
        let routes: Vec<Route> = recs
            .iter()
            .rev()
            .map(|r| Route::Reconciliation(r.id))
            .collect();
        let pick = go_pick(routes, cx);
        div()
            .flex()
            .flex_col()
            .child(cells_row(
                "reconciliation",
                0,
                vec![
                    ("Through".into(), 0.0, false, p.muted),
                    ("Balance".into(), amt, true, p.muted),
                    ("Lines".into(), 56.0, true, p.muted),
                ],
                None,
                true,
                &p,
                None,
            ))
            .children(recs.iter().rev().enumerate().map(|(i, r)| {
                let (sub, color) = match standing(b, r) {
                    Standing::Current => ("Current".to_string(), p.positive),
                    Standing::Superseded => ("Superseded".to_string(), p.faint),
                    Standing::Voided(why) => (format!("Voided: {why}"), p.warning),
                };
                let text = if r.voided.is_some() { p.muted } else { p.text };
                cells_row(
                    "reconciliation",
                    i,
                    vec![
                        (fmt::date(r.statement_date), 0.0, false, text),
                        (fmt::money(r.statement_balance), amt, true, text),
                        (r.cleared.len().to_string(), 56.0, true, p.muted),
                    ],
                    Some((sub, color)),
                    false,
                    &p,
                    Some(pick.clone()),
                )
            }))
            .into_any_element()
    };
    Some(super::cash::split(
        "statements-split",
        pc.width >= 1100.0,
        kit::titled_card("statements-card", &p, "Statements", None, st_body).into_any_element(),
        kit::titled_card(
            "reconciliations-card",
            &p,
            "Reconciliations",
            None,
            rec_body,
        )
        .into_any_element(),
    ))
}

/// The documents linked to `subjects`, each opening its document (egui:
/// documents::documents_card, in brief: the file and its category).
pub fn documents_card(
    b: &Books,
    id: &'static str,
    subjects: &[Subject],
    empty: &str,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let docs = b.documents_for(subjects);
    let count = (!docs.is_empty())
        .then(|| kit::pill(docs.len().to_string(), p.muted, p.hover).into_any_element());
    let body = if docs.is_empty() {
        div()
            .text_size(px(13.0))
            .text_color(p.muted)
            .child(empty.to_string())
            .into_any_element()
    } else {
        let routes: Vec<Route> = docs.iter().map(|d| Route::Document(d.id)).collect();
        let pick = go_pick(routes, cx);
        div()
            .flex()
            .flex_col()
            .children(docs.iter().enumerate().map(|(i, d)| {
                let what = match b.statement(d.id) {
                    None => fmt::label(&d.category),
                    Some(st) => format!(
                        "Statement {} – {}",
                        fmt::date_short(st.period_start),
                        fmt::date(st.period_end)
                    ),
                };
                cells_row(
                    id,
                    i,
                    vec![(d.file_name.clone(), 0.0, false, p.accent)],
                    Some((what, p.muted)),
                    false,
                    p,
                    Some(pick.clone()),
                )
            }))
            .into_any_element()
    };
    kit::titled_card(id, p, "Documents", count, body).into_any_element()
}
