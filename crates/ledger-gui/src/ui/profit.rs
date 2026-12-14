//! Profit, drawn natively: this year's income, spending and margin; by
//! month (each month opens its profit and loss); spending by category
//! against the last three months (each opens its account for those
//! dates); invoiced income by customer; net income by project. Every
//! number comes from the egui page's model (pages/profit.rs).

use super::app::WbApp;
use super::cash::split;
use super::charts::{self, MonthBar};
use super::kit::{self, OnPick};
use super::page::PageCx;
use super::theme::Palette;
use crate::fmt;
use crate::nav::{ReportKind, Route};
use crate::pages::accounts::RegisterRange;
use crate::pages::profit::{self as model, SpendRow, pct};
use crate::pages::reports::Range;
use chrono::Months;
use egui_phosphor::regular as icon;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, div, px,
};
use rust_decimal::Decimal;
use std::rc::Rc;

/// The Profit page.
pub fn render(pc: &PageCx<'_>, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let side = pc.width >= super::cash::SPLIT_MIN;
    div()
        .id("profit")
        .debug_selector(|| "profit".to_string())
        .role(Role::Region)
        .aria_label("Profit")
        .w_full()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(kit::page_lead(model::headline(b), pc.narrow, &p))
        .child(by_month(pc, cx))
        .child(spending(pc, cx))
        .child(split(
            "profit-split",
            side,
            by_customer(pc),
            by_class(pc, cx),
        ))
        .into_any_element()
}

/// Open the profit and loss for one month (the range handed to Reports).
fn open_month(
    this: &mut WbApp,
    s: chrono::NaiveDate,
    e: chrono::NaiveDate,
    cx: &mut Context<WbApp>,
) {
    if let Some(t) = this.tab_mut() {
        t.pages.report_range = Range::Custom(s, e);
    }
    this.go(Route::Reports(ReportKind::ProfitAndLoss), cx);
}

fn by_month(pc: &PageCx<'_>, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let months = model::months(b);
    if months.is_empty() {
        return kit::titled_card(
            "by-month-card",
            &p,
            "By month",
            None,
            kit::empty(icon::CHART_BAR, "No months yet", "", &p),
        )
        .into_any_element();
    }
    let groups: Vec<MonthBar> = months
        .iter()
        .map(|m| MonthBar {
            label: m.start.format("%b").to_string(),
            full_label: m.start.format("%B %Y").to_string(),
            revenue: m.revenue,
            expenses: m.expenses,
            net: m.net(),
        })
        .collect();
    let spans: Vec<(chrono::NaiveDate, chrono::NaiveDate)> =
        months.iter().map(|m| (m.start, m.end)).collect();
    let view = cx.entity().downgrade();
    let pick: OnPick = Rc::new({
        let spans = spans.clone();
        let view = view.clone();
        move |i, _, cx| {
            if let Some((s, e)) = spans.get(i).copied() {
                view.update(cx, |this, cx| open_month(this, s, e, cx)).ok();
            }
        }
    });
    // The same numbers as a table, newest first, with the margin.
    let rev: Vec<usize> = (0..months.len()).rev().collect();
    let row_pick: OnPick = Rc::new({
        let rev = rev.clone();
        move |k, _, cx| {
            if let Some((s, e)) = rev.get(k).and_then(|i| spans.get(*i)).copied() {
                view.update(cx, |this, cx| open_month(this, s, e, cx)).ok();
            }
        }
    });
    let header = ["Month", "Income", "Spending", "Net", "Margin"];
    let rows: Vec<Vec<(String, Hsla)>> = rev
        .iter()
        .map(|i| {
            let m = &months[*i];
            vec![
                (fmt::month(m.start), p.text),
                (fmt::money(m.revenue), p.text),
                (fmt::money(m.expenses), p.text),
                (
                    fmt::accounting(m.net()),
                    if m.net() < Decimal::ZERO {
                        p.negative
                    } else {
                        p.text
                    },
                ),
                (
                    pct(m.net(), m.revenue)
                        .map(|x| format!("{x}%"))
                        .unwrap_or_else(|| "—".into()),
                    p.text,
                ),
            ]
        })
        .collect();
    kit::titled_card(
        "by-month-card",
        &p,
        "By month",
        None,
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(charts::grouped_bars(&groups, p, pc.width, pick))
            .child(money_table(
                "month-row",
                &header,
                rows,
                pc.narrow,
                &p,
                Some(row_pick),
            )),
    )
    .into_any_element()
}

/// A table whose first column grows and clips and whose others are
/// exact amounts, right-aligned; narrow, it scrolls sideways rather than
/// squeezing the figures. Rows are buttons (selector `{id}-{i}`) when
/// `on_pick` is given.
pub fn money_table(
    id: &'static str,
    header: &[&str],
    rows: Vec<Vec<(String, Hsla)>>,
    narrow: bool,
    p: &Palette,
    on_pick: Option<OnPick>,
) -> impl IntoElement {
    let cols = header.len().saturating_sub(1);
    let cw = if narrow { 96.0 } else { 120.0 };
    let min_w = 150.0 + cw * cols as f32;
    let hover = p.hover;
    let line = |cells: Vec<(String, Hsla)>, weight: FontWeight| {
        div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .children(cells.into_iter().enumerate().map(move |(i, (c, color))| {
                div()
                    .when(i == 0, |d| {
                        d.flex_1()
                            .min_w(px(0.0))
                            .overflow_x_hidden()
                            .text_ellipsis()
                    })
                    .when(i > 0, |d| d.w(px(cw)).flex_shrink_0().text_right())
                    .whitespace_nowrap()
                    .text_size(px(13.0))
                    .font_weight(weight)
                    .text_color(color)
                    .child(c)
            }))
    };
    let head: Vec<(String, Hsla)> = header.iter().map(|h| (h.to_string(), p.muted)).collect();
    div()
        .id(SharedString::from(format!("{id}-table")))
        .debug_selector(move || format!("{id}-table"))
        .role(Role::Table)
        .w_full()
        .overflow_x_scroll()
        .child(
            div()
                .min_w(px(min_w))
                .w_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .py(px(5.0))
                        .px(px(4.0))
                        .border_b_1()
                        .border_color(p.border)
                        .child(line(head, FontWeight::SEMIBOLD)),
                )
                .children(rows.into_iter().enumerate().map(|(i, r)| {
                    let aria: SharedString = r
                        .iter()
                        .map(|c| c.0.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                        .into();
                    let row = div()
                        .id((id, i))
                        .debug_selector(move || format!("{id}-{i}"))
                        .role(if on_pick.is_some() {
                            Role::Button
                        } else {
                            Role::Row
                        })
                        .aria_label(aria)
                        .px(px(4.0))
                        .py(px(5.0))
                        .rounded(px(4.0))
                        .child(line(r, FontWeight::NORMAL));
                    match &on_pick {
                        Some(f) => {
                            let f = f.clone();
                            row.cursor_pointer()
                                .hover(move |s| s.bg(hover))
                                .on_click(move |_, w, cx| f(i, w, cx))
                        }
                        None => row,
                    }
                })),
        )
}

fn spending(pc: &PageCx<'_>, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let rows = model::spending_rows(b);
    let right = div()
        .text_size(px(12.0))
        .text_color(p.muted)
        .child("this month so far vs. the last three months")
        .into_any_element();
    if rows.is_empty() {
        return kit::titled_card(
            "spending-card",
            &p,
            "Spending by category",
            Some(right),
            kit::empty(icon::RECEIPT, "No spending yet", "", &p),
        )
        .into_any_element();
    }
    let ms = b.month_start();
    let since = ms - Months::new(3);
    let today = b.today;
    let ids: Vec<Option<u64>> = rows
        .iter()
        .map(|r| b.ledger.chart().find_by_code(&r.code).map(|a| a.id))
        .collect();
    let view = cx.entity().downgrade();
    let pick: OnPick = Rc::new(move |i, _, cx| {
        if let Some(id) = ids.get(i).copied().flatten() {
            view.update(cx, |this, cx| {
                if let Some(t) = this.tab_mut() {
                    t.pages.account_range = RegisterRange::Dates(since, today);
                }
                this.go(Route::Account(id), cx);
            })
            .ok();
        }
    });
    let table: Vec<Vec<(String, Hsla)>> = rows
        .iter()
        .map(
            |SpendRow {
                 code,
                 name,
                 now,
                 last,
                 avg,
                 hot,
             }| {
                vec![
                    (format!("{code} {name}"), p.text),
                    (
                        format!(
                            "{}{}",
                            if *hot { "▲ " } else { "" },
                            fmt::money(fmt::round_display(*now, 2))
                        ),
                        if *hot { p.warning } else { p.text },
                    ),
                    (fmt::money(fmt::round_display(*last, 2)), p.text),
                    (fmt::money(fmt::round_display(*avg, 2)), p.text),
                ]
            },
        )
        .collect();
    kit::titled_card(
        "spending-card",
        &p,
        "Spending by category",
        Some(right),
        money_table(
            "spending-row",
            &["Account", "This month", "Last month", "3-month avg"],
            table,
            pc.narrow,
            &p,
            Some(pick),
        ),
    )
    .into_any_element()
}

/// Ranked bars, negative amounts in `neg`; buttons (selector `{id}-{i}`)
/// when `on_pick` is given.
fn ranked(
    id: &'static str,
    rows: &[(String, Decimal)],
    color: Hsla,
    neg: Hsla,
    p: &Palette,
    on_pick: Option<OnPick>,
) -> impl IntoElement {
    let max = rows.iter().map(|r| r.1.abs()).max().unwrap_or_default();
    let hover = p.hover;
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .children(rows.iter().enumerate().map(|(i, (name, amount))| {
            let share = charts::position(amount.abs(), Decimal::ZERO, max);
            let shown = fmt::dollars(*amount);
            let negative = amount.is_sign_negative();
            let row = div()
                .id((id, i))
                .debug_selector(move || format!("{id}-{i}"))
                .role(if on_pick.is_some() {
                    Role::Button
                } else {
                    Role::ListItem
                })
                .aria_label(format!("{name}: {shown}"))
                .w_full()
                .min_h(px(30.0))
                .px(px(6.0))
                .rounded(px(6.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .w(px(124.0))
                        .flex_shrink_0()
                        .overflow_x_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(13.0))
                        .text_color(p.text)
                        .child(name.clone()),
                )
                .child(
                    div().flex_1().min_w(px(24.0)).h(px(12.0)).child(
                        div()
                            .h(px(12.0))
                            .w(gpui::relative(share))
                            .min_w(px(3.0))
                            .rounded(px(3.0))
                            .bg(if negative { neg } else { color }),
                    ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_right()
                        .text_size(px(13.0))
                        .text_color(if negative { p.negative } else { p.text })
                        .child(shown),
                );
            match &on_pick {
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

fn by_customer(pc: &PageCx<'_>) -> AnyElement {
    let p = pc.p;
    let body = match model::by_customer_rows(pc.books) {
        Err(why) => kit::empty(icon::USERS, "Can't be computed", &why, &p).into_any_element(),
        Ok((rows, _)) if rows.is_empty() => kit::empty(
            icon::USERS,
            "No invoices this year",
            "Income recorded without invoices doesn't show a customer.",
            &p,
        )
        .into_any_element(),
        Ok((rows, total)) => div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .children(rows.first().map(|(top, v)| {
                div().text_size(px(12.5)).text_color(p.muted).child(format!(
                    "{top} is {}% of invoiced income.",
                    pct(*v, total).unwrap_or_default()
                ))
            }))
            .child(ranked("customer", &rows, p.series[1], p.negative, &p, None))
            .into_any_element(),
    };
    kit::titled_card(
        "by-customer-card",
        &p,
        "Invoiced by customer, this year",
        None,
        body,
    )
    .into_any_element()
}

fn by_class(pc: &PageCx<'_>, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let body = if b.ledger.list_classes().is_empty() {
        kit::empty(
            icon::BRIEFCASE,
            "No projects",
            "Tag lines with a project to see profit by each.",
            &p,
        )
        .into_any_element()
    } else {
        let rows = model::by_class_rows(b);
        if rows.is_empty() {
            kit::empty(
                icon::BRIEFCASE,
                "No project income or spending this year",
                "",
                &p,
            )
            .into_any_element()
        } else {
            let ids: Vec<ledger_core::ClassId> = rows.iter().map(|r| r.0).collect();
            let bars: Vec<(String, Decimal)> = rows.into_iter().map(|r| (r.1, r.2)).collect();
            let view = cx.entity().downgrade();
            let pick: OnPick = Rc::new(move |i, _, cx| {
                if let Some(id) = ids.get(i).copied() {
                    view.update(cx, |this, cx| this.go(Route::Project(id), cx))
                        .ok();
                }
            });
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(ranked(
                    "project",
                    &bars,
                    p.series[0],
                    p.negative,
                    &p,
                    Some(pick),
                ))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(p.faint)
                        .child("Only lines tagged with a project count here."),
                )
                .into_any_element()
        }
    };
    kit::titled_card(
        "by-project-card",
        &p,
        "Net income by project, this year",
        None,
        body,
    )
    .into_any_element()
}
