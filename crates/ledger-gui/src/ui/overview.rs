//! Overview, drawn natively: the state of the business in one sentence,
//! the numbers behind it, what needs doing, cash over time, income and
//! spending by month, where the money went, and what just happened. The
//! same books and the same functions as the egui page (pages/overview.rs);
//! every number comes from `Books` and ledger-core.

use super::app::WbApp;
use super::charts::{self, MonthBar, OnPick};
use super::kit::{self, Kpi, Tone};
use super::page::PageCx;
use super::theme::Palette;
use crate::books::{Books, Severity};
use crate::fmt;
use crate::icons as icon;
use crate::nav::{ReportKind, Route};
use crate::pages::reports::Range;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, Role,
    StatefulInteractiveElement, Styled, div, px,
};
use ledger_core::analysis::{Interval, balance_series, interval_start, intervals, pnl_by_interval};
use ledger_core::kernel::Amount;
use ledger_core::reports::profit_and_loss_for_period;
use rust_decimal::Decimal;
use std::rc::Rc;
use std::sync::Arc;

/// How many attention items show before "Show N more".
pub const ATTENTION_FIRST: usize = 6;
/// How many recent journal events show.
pub const RECENT: usize = 12;

/// The Overview's state, per tab.
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct State {
    /// "Needs attention" shows every item.
    pub attention_expanded: bool,
    /// The prompt last copied (index into `Books::attention`), which says
    /// "Copied".
    pub copied: Option<usize>,
    /// The grouped member-paid item whose entries are listed, by its
    /// account (stable while the list changes under it).
    pub reviewing: Option<ledger_core::AccountId>,
    /// The practice guide's step whose prompt was last copied.
    pub practice_copied: Option<crate::practice::Step>,
}

/// The Overview page.
pub fn render(pc: &PageCx<'_>, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let state = &pc.state.overview;
    let side_by_side = pc.width >= 980.0;
    let col_w = if side_by_side {
        (pc.width - 16.0) / 2.0
    } else {
        pc.width
    };
    let split = div()
        .id("charts-split")
        .debug_selector(|| "charts-split".to_string())
        .w_full()
        .flex()
        .gap(px(16.0))
        .map(|d| {
            if side_by_side {
                d.flex_row().items_start()
            } else {
                d.flex_col()
            }
        })
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .child(income_vs_spending(b, p, col_w, cx)),
        )
        .child(div().flex_1().min_w(px(0.0)).child(where_it_went(b, p, cx)));
    div()
        .id("overview")
        .debug_selector(|| "overview".to_string())
        .role(Role::Region)
        .aria_label("Overview")
        .w_full()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(kit::page_lead(
            crate::pages::overview::headline(b),
            pc.narrow,
            &p,
        ))
        .when(pc.practice, |d| d.child(super::practice::card(pc, cx)))
        .child(kpis(b, p, pc.width, cx))
        .child(attention(pc, state, cx))
        .child(kit::titled_card(
            "cash-chart-card",
            &p,
            "Cash over time",
            Some(
                kit::link(
                    "cash-details-link",
                    "Cash details",
                    &p,
                    cx.listener(|this, _, _, cx| this.go(Route::Cash, cx)),
                )
                .into_any_element(),
            ),
            charts::balance_line(
                Arc::new(b.cash_history()),
                b.today,
                p,
                if pc.narrow { 180.0 } else { 230.0 },
            ),
        ))
        .child(split)
        .child(recent(b, p, cx))
        .into_any_element()
}

/// A change against an earlier number, in words and a tone (egui's
/// `change`): muted under half a percent, else good or bad.
fn change(
    now: Decimal,
    prev: Decimal,
    up_is_good: bool,
    what: &str,
    p: &Palette,
) -> Option<(String, Hsla)> {
    let pct = fmt::pct_change(prev, now)?;
    let good = (pct >= Decimal::ZERO) == up_is_good;
    let arrow = if pct >= Decimal::ZERO { "▲" } else { "▼" };
    Some((
        format!("{arrow} {}% vs {what}", fmt::round_display(pct.abs(), 0)),
        if pct.abs() < Decimal::new(5, 1) {
            p.muted
        } else if good {
            p.positive
        } else {
            p.negative
        },
    ))
}

/// The tiles, each opening where its number comes from.
fn kpis(b: &Books, p: Palette, width: f32, cx: &mut Context<WbApp>) -> AnyElement {
    let k = &b.kpis;
    let (start, end) = b.trailing_months(12);
    let start = k
        .first_entry
        .map_or(start, |f| start.max(interval_start(f, Interval::Month)));
    let month_ends: Vec<chrono::NaiveDate> = intervals(start, end, Interval::Month)
        .into_iter()
        .map(|(_, e)| e)
        .collect();
    let spark = balance_series(&b.ledger, &b.cash_accounts, &month_ends);
    let runway = match k.monthly_burn {
        Some(burn) if burn > Decimal::ZERO && k.cash > Decimal::ZERO => (
            Amount::checked_div(k.cash, burn).map_or_else(
                || "—".to_string(),
                |m| format!("{} mo", fmt::round_display(m, 1)),
            ),
            Some((format!("burning {}/mo", fmt::compact(burn)), p.warning)),
        ),
        _ if k.first_entry.is_none() => ("—".to_string(), None),
        _ if k.first_entry.is_some_and(|f| f >= b.month_start()) => (
            "Too early".to_string(),
            Some(("needs a full month of books".to_string(), p.muted)),
        ),
        _ => (
            "Not burning".to_string(),
            Some(("earning ≥ spending".to_string(), p.positive)),
        ),
    };
    let ytd = b.fiscal_ytd();
    let mut tiles: Vec<(Kpi, Route)> = vec![
        (
            Kpi {
                id: "kpi-cash",
                label: "Cash on hand",
                value: fmt::dollars(k.cash),
                sub: change(k.cash, k.cash_30d_ago, true, "30 days ago", &p),
                spark: Some(charts::sparkline(spark, p.accent).into_any_element()),
                how: "The balance of every cash account (bank, savings, cash on hand) at the end of today.",
            },
            Route::Cash,
        ),
        (
            Kpi {
                id: "kpi-owed",
                label: "Owed by the business",
                value: fmt::dollars(k.liabilities),
                sub: Some(("bills, cards, owners, taxes".into(), p.muted)),
                spark: None,
                how: "Total liabilities on today's balance sheet.",
            },
            Route::Reports(ReportKind::BalanceSheet),
        ),
        (
            Kpi {
                id: "kpi-spending",
                label: "Spending this month",
                value: fmt::dollars(k.expenses_mtd),
                sub: change(
                    k.expenses_mtd,
                    k.expenses_prev_month,
                    false,
                    "same days last month",
                    &p,
                ),
                spark: None,
                how: "Expenses dated this month (accrual basis: when incurred, not when paid).",
            },
            Route::Profit,
        ),
        (
            Kpi {
                id: "kpi-revenue",
                label: "Revenue this month",
                value: fmt::dollars(k.revenue_mtd),
                sub: change(
                    k.revenue_mtd,
                    k.revenue_prev_month,
                    true,
                    "same days last month",
                    &p,
                ),
                spark: None,
                how: "Revenue dated this month.",
            },
            Route::Profit,
        ),
        (
            Kpi {
                id: "kpi-net",
                label: "Net income, year to date",
                value: fmt::dollars(k.net_ytd),
                sub: Some((format!("since {}", fmt::date_short(ytd.0)), p.muted)),
                spark: None,
                how: "Revenue minus expenses for the fiscal year so far.",
            },
            Route::Reports(ReportKind::ProfitAndLoss),
        ),
        (
            Kpi {
                id: "kpi-runway",
                label: "Runway",
                value: runway.0,
                sub: runway.1,
                spark: None,
                how: "Cash on hand divided by the average monthly net loss over the last three full months the books cover.",
            },
            Route::Cash,
        ),
    ];
    if let Some((owed, late, _)) = crate::pages::invoices::summary(b, false) {
        tiles.push((
            Kpi {
                id: "kpi-receivable",
                label: "Owed to you",
                value: fmt::dollars(owed),
                sub: Some(if late > 0 {
                    (
                        fmt::count(late, "invoice overdue", "invoices overdue"),
                        p.warning,
                    )
                } else {
                    ("none overdue".into(), p.muted)
                }),
                spark: None,
                how: "What customers' open invoices still owe, read from the ledger.",
            },
            Route::Receivables,
        ));
    }
    if let Some((owed, late, soon)) = crate::pages::invoices::summary(b, true) {
        tiles.push((
            Kpi {
                id: "kpi-payable",
                label: "You owe on bills",
                value: fmt::dollars(owed),
                sub: Some(if late > 0 {
                    (fmt::count(late, "bill overdue", "bills overdue"), p.warning)
                } else {
                    (format!("{soon} due this week"), p.muted)
                }),
                spark: None,
                how: "What vendors' open bills still owe, read from the ledger.",
            },
            Route::Payables,
        ));
    }
    let value_size = if width < 420.0 { 18.0 } else { 22.0 };
    let items = tiles
        .into_iter()
        .map(|(k, route)| {
            kit::kpi_tile(
                k,
                value_size,
                &p,
                cx.listener(move |this, _, _, cx| this.go(route.clone(), cx)),
            )
            .into_any_element()
        })
        .collect();
    kit::grid("kpi-grid", width, 150.0, 6, items)
        .role(Role::Region)
        .aria_label("Key numbers")
        .into_any_element()
}

/// "Needs attention", full width.
fn attention(pc: &PageCx<'_>, state: &State, cx: &mut Context<WbApp>) -> impl IntoElement {
    let (b, p, width) = (pc.books, pc.p, pc.width);
    let count = |s: Severity| b.attention.iter().filter(|a| a.severity == s).count();
    let pills = [
        (
            Severity::Problem,
            "problem",
            "problems",
            p.negative,
            p.negative_soft,
        ),
        (Severity::Todo, "to do", "to do", p.warning, p.warning_soft),
        (Severity::Info, "note", "notes", p.muted, p.hover),
    ]
    .into_iter()
    .filter_map(|(s, one, many, fg, bg)| {
        let n = count(s);
        (n > 0).then(|| kit::pill(fmt::count(n, one, many), fg, bg))
    });
    let right = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(6.0))
        .children(pills);
    let wide = width >= 720.0;
    let shown = if state.attention_expanded {
        b.attention.len()
    } else {
        b.attention.len().min(ATTENTION_FIRST)
    };
    let hidden = b.attention.len() - shown;
    let body = div().flex().flex_col().w_full();
    let body = if b.attention.is_empty() {
        // A company with nothing recorded has nothing to be clear about.
        let fresh = b.entries.is_empty();
        let msg = if fresh {
            "Nothing to check yet"
        } else {
            "All clear: nothing is missing or overdue."
        };
        body.child(
            div()
                .id("attention-empty")
                .role(Role::Status)
                .aria_label(msg)
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(if fresh {
                    kit::icon(icon::INFO, 18.0, p.muted)
                } else {
                    kit::icon(icon::CHECK_CIRCLE, 18.0, p.positive)
                })
                .child(
                    div()
                        .min_w(px(0.0))
                        .flex_1()
                        .text_size(px(13.5))
                        .text_color(p.muted)
                        .child(msg),
                ),
        )
    } else {
        body.children(b.attention.iter().take(shown).enumerate().map(|(i, a)| {
            let (glyph, color, word) = match a.severity {
                Severity::Problem => (icon::WARNING_CIRCLE, p.negative, "Problem"),
                Severity::Todo => (icon::CIRCLE_DASHED, p.warning, "To do"),
                Severity::Info => (icon::INFO, p.muted, "Note"),
            };
            let target = a.target.clone();
            let has_target = target.is_some();
            let title = div()
                .id(("attention-item", i))
                .debug_selector(move || format!("attention-item-{i}"))
                .role(if has_target {
                    Role::Link
                } else {
                    Role::Heading
                })
                .aria_label(format!("{word}: {}", a.title))
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .when(has_target, |d| {
                    let accent = p.accent;
                    d.cursor_pointer()
                        .hover(move |s| s.text_color(accent))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(r) = &target {
                                this.go(r.clone(), cx);
                            }
                        }))
                })
                .child(a.title.clone());
            let mut action = Some(kit::prompt_button(
                format!("copy-prompt-{i}"),
                "Ask assistant",
                &a.title,
                a.prompt.clone(),
                pc,
                state.copied == Some(i),
                move |this| {
                    if let Some(t) = this.tab_mut() {
                        t.pages.overview.copied = Some(i);
                    }
                },
                cx,
            ));
            let review = review_entries(pc, i, a, cx);
            let text = div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(title)
                .child(
                    div()
                        .id(gpui::SharedString::from(format!("attention-detail-{i}")))
                        .debug_selector(move || format!("attention-detail-{i}"))
                        .role(Role::Note)
                        .aria_label(a.detail.clone())
                        .text_size(px(12.5))
                        .text_color(p.muted)
                        .child(a.detail.clone()),
                )
                .when(!wide, |d| {
                    d.child(div().pt(px(4.0)).flex().children(action.take()))
                })
                .children(review);
            div()
                .w_full()
                .py(px(8.0))
                .when(i > 0, |d| d.border_t_1().border_color(p.border))
                .flex()
                .flex_row()
                .items_start()
                .gap(px(10.0))
                .child(kit::icon(glyph, 18.0, color))
                .child(text)
                .when(wide, |d| d.children(action))
        }))
    };
    let toggle = (hidden > 0 || state.attention_expanded && b.attention.len() > ATTENTION_FIRST)
        .then(|| {
            let label = if hidden > 0 {
                format!("Show {hidden} more")
            } else {
                "Show fewer".to_string()
            };
            kit::button(
                "attention-toggle",
                label,
                Tone::Bare,
                &p,
                cx.listener(|this, _, _, cx| {
                    if let Some(t) = this.tab_mut() {
                        t.pages.overview.attention_expanded ^= true;
                    }
                    cx.notify();
                }),
            )
            .aria_expanded(state.attention_expanded)
            .mt(px(6.0))
        });
    kit::titled_card(
        "attention-card",
        &p,
        "Needs attention",
        Some(right.into_any_element()),
        body.children(toggle),
    )
}

/// A grouped item's "Review N entries": a quiet expander, then one row per
/// still-unlinked entry (date, description, amount) opening that entry.
fn review_entries(
    pc: &PageCx<'_>,
    i: usize,
    a: &crate::books::Attention,
    cx: &mut Context<WbApp>,
) -> Option<AnyElement> {
    let (b, p) = (pc.books, pc.p);
    let Some(Route::Account(account)) = a.target else {
        return None;
    };
    if a.entries.is_empty() {
        return None;
    }
    let open = pc.state.overview.reviewing == Some(account);
    let n = a.entries.len();
    let label = if open {
        format!("Hide {}", fmt::count(n, "entry", "entries"))
    } else {
        format!("Review {}", fmt::count(n, "entry", "entries"))
    };
    let toggle = kit::button(
        format!("review-toggle-{i}"),
        label,
        Tone::Bare,
        &p,
        cx.listener(move |this, _, _, cx| {
            if let Some(t) = this.tab_mut() {
                let r = &mut t.pages.overview.reviewing;
                *r = if *r == Some(account) {
                    None
                } else {
                    Some(account)
                };
            }
            cx.notify();
        }),
    )
    .aria_expanded(open)
    .mt(px(4.0));
    let rows = open.then(|| {
        div().w_full().flex().flex_col().children(
            a.entries
                .iter()
                .enumerate()
                .filter_map(|(j, id)| b.entry(*id).map(|e| (j, e)))
                .map(|(j, e)| {
                    let (id, hover) = (e.id, p.hover);
                    // An entry can be split between members. This figure
                    // is for the entire entry, never an amount to pay.
                    let meta = format!(
                        "{} · {} entry total",
                        fmt::date_short(e.date),
                        fmt::dollars_or(e.amount)
                    );
                    div()
                        .id(gpui::SharedString::from(format!("review-entry-{i}-{j}")))
                        .debug_selector(move || format!("review-entry-{i}-{j}"))
                        .role(Role::Link)
                        .aria_label(format!("{}, {meta}", e.description))
                        .w_full()
                        .px(px(8.0))
                        .py(px(5.0))
                        .rounded(px(6.0))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_click(cx.listener(move |this, _, _, cx| this.go(Route::Entry(id), cx)))
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(13.0))
                                .text_color(p.text)
                                .child(e.description.clone()),
                        )
                        .child(div().text_size(px(12.0)).text_color(p.muted).child(meta))
                }),
        )
    });
    Some(
        div()
            .w_full()
            .flex()
            .flex_col()
            .items_start()
            .child(toggle)
            .children(rows)
            .into_any_element(),
    )
}

fn income_vs_spending(b: &Books, p: Palette, width: f32, cx: &mut Context<WbApp>) -> AnyElement {
    let (start, end) = b.trailing_months(12);
    let start = b
        .kpis
        .first_entry
        .map_or(start, |f| start.max(interval_start(f, Interval::Month)));
    let months = pnl_by_interval(&b.ledger, start, end, Interval::Month).unwrap_or_default();
    let body = if months.is_empty() {
        kit::empty(icon::CHART_BAR, "No months yet", "", &p).into_any_element()
    } else {
        let bars: Vec<MonthBar> = months
            .iter()
            .map(|m| MonthBar {
                label: m.start.format("%b").to_string(),
                full_label: fmt::month(m.start),
                revenue: m.revenue,
                expenses: m.expenses,
                net: m.net(),
            })
            .collect();
        let spans: Vec<_> = months.iter().map(|m| (m.start, m.end)).collect();
        let app = cx.entity().downgrade();
        let pick: OnPick = Rc::new(move |i, _, cx| {
            let Some(&(s, e)) = spans.get(i) else { return };
            let _ = app.update(cx, |this, cx| {
                if let Some(t) = this.tab_mut() {
                    t.pages.report_range = Range::Custom(s, e);
                }
                this.go(Route::Reports(ReportKind::ProfitAndLoss), cx);
            });
        });
        charts::grouped_bars(&bars, p, width, pick).into_any_element()
    };
    kit::titled_card(
        "chart-income",
        &p,
        "Income and spending by month",
        None,
        body,
    )
    .into_any_element()
}

fn where_it_went(b: &Books, p: Palette, cx: &mut Context<WbApp>) -> AnyElement {
    let (start, end) = b.fiscal_ytd();
    let range = div().text_size(px(12.0)).text_color(p.muted).child(format!(
        "{} – {}",
        fmt::date_short(start),
        fmt::date_short(end)
    ));
    let mut rows: Vec<(String, Decimal, String)> =
        profit_and_loss_for_period(&b.ledger, start, end, None)
            .map(|pl| {
                pl.expenses
                    .iter()
                    .map(|l| (l.name.clone(), l.amount, l.code.clone()))
                    .collect()
            })
            .unwrap_or_default();
    rows.sort_by_key(|r| std::cmp::Reverse(r.1));
    rows.truncate(8);
    let body = if rows.is_empty() {
        kit::empty(icon::CHART_BAR_HORIZONTAL, "No spending yet", "", &p).into_any_element()
    } else {
        let accounts: Vec<_> = rows
            .iter()
            .map(|r| b.ledger.chart().find_by_code(&r.2).map(|a| a.id))
            .collect();
        let bars: Vec<(String, Decimal)> = rows.into_iter().map(|r| (r.0, r.1)).collect();
        let app = cx.entity().downgrade();
        let pick: OnPick = Rc::new(move |i, _, cx| {
            if let Some(Some(a)) = accounts.get(i).copied() {
                let _ = app.update(cx, |this, cx| this.go(Route::Account(a), cx));
            }
        });
        charts::hbars(&bars, p.series[2], p, pick).into_any_element()
    };
    kit::titled_card(
        "chart-spending",
        &p,
        "Where the money went, this year",
        Some(range.into_any_element()),
        body,
    )
    .into_any_element()
}

/// The latest journal events, newest first, each opening what it is about.
fn recent(b: &Books, p: Palette, cx: &mut Context<WbApp>) -> AnyElement {
    let events: Vec<_> = b
        .journal
        .iter()
        .rev()
        .filter_map(|line| crate::pages::journal::describe(b, line).map(|ev| (line, ev)))
        .take(RECENT)
        .collect();
    let body = div().w_full().flex().flex_col();
    let body = if events.is_empty() {
        body.child(kit::empty(icon::CLOCK, "Nothing yet", "", &p))
    } else {
        body.children(events.into_iter().enumerate().map(|(i, (line, ev))| {
            let to = ev.route.clone().unwrap_or(Route::JournalEvent(line.seq));
            let fresh = line.seq > b.fresh_from_seq;
            let hover = p.hover;
            let ts = fmt::timestamp(&line.ts);
            div()
                .id(("recent-row", i))
                .debug_selector(move || format!("recent-row-{i}"))
                .role(Role::Link)
                .aria_label(format!("{}, {ts}", ev.text))
                .w_full()
                .h(px(30.0))
                .px(px(8.0))
                .rounded(px(6.0))
                .when(fresh, |d| d.bg(p.new_highlight))
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(cx.listener(move |this, _, _, cx| this.go(to.clone(), cx)))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(kit::icon(ev.icon, 15.0, p.muted))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .overflow_x_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(13.0))
                        .text_color(p.text)
                        .child(ev.text),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(11.5))
                        .text_color(p.faint)
                        .child(ts),
                )
        }))
    };
    kit::titled_card(
        "recent-card",
        &p,
        "Recent activity",
        Some(
            kit::link(
                "full-journal-link",
                "Full journal",
                &p,
                cx.listener(|this, _, _, cx| this.go(Route::Journal, cx)),
            )
            .into_any_element(),
        ),
        body,
    )
    .into_any_element()
}
