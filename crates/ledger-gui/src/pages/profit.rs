//! Profit: are we making money, how is it trending, and what moved.
//! Spending by category this month against the recent average, income by
//! customer and by class.

use super::{columns, page};
use crate::app::Shell;
use crate::books::Books;
use crate::charts::{self, BarGroup};
use crate::fmt;
use crate::nav::{ReportKind, Route};
use crate::theme::{self, pal};
use crate::widgets;
use chrono::{Days, Months};
use egui::{CornerRadius, RichText, Sense, Ui, vec2};
use egui_phosphor::regular as icon;
use ledger_core::analysis::{Interval, interval_start, pnl_by_interval};
use ledger_core::kernel::Amount;
use ledger_core::money::sub_in_range;
use ledger_core::reports::profit_and_loss_for_period;
use rust_decimal::Decimal;
use std::collections::BTreeMap;

/// `part` as a percent of `whole`, to one place, half to even (the
/// margin rule the books use, `kernel::percent_of`). `None` when
/// `whole` is zero or negative: a percent of no base, or of a negative
/// base, means nothing, and the page shows "—" for it.
pub(crate) fn pct(part: Decimal, whole: Decimal) -> Option<Decimal> {
    let mut x = ledger_core::kernel::percent_of(
        part,
        whole,
        Decimal::new(1, 1),
        ledger_core::kernel::Rounding::HalfToEven,
    )?;
    // One place always, so 100% prints as "100.0", as 64.0 does.
    x = ledger_core::kernel::rescale_exact(x, 1).unwrap_or(x);
    Some(x)
}

/// The page's sentence: this fiscal year's income, spending and margin.
pub fn headline(b: &Books) -> String {
    let (ys, ye) = b.fiscal_ytd();
    let ytd = profit_and_loss_for_period(&b.ledger, ys, ye, None).ok();
    let (rev, exp) = ytd
        .as_ref()
        .map(|p| (p.total_revenue, p.total_expenses))
        .unwrap_or_default();
    let net = sub_in_range(rev, exp);
    let margin = pct(net, rev);
    match margin {
        Some(m) => format!(
            "This year: {} of income, {} of spending, {} {} — a {}% margin.",
            fmt::dollars(rev),
            fmt::dollars(exp),
            fmt::dollars(net.abs()),
            if net >= Decimal::ZERO {
                "profit"
            } else {
                "loss"
            },
            m
        ),
        None if exp.is_zero() => "No income or spending recorded this year yet.".into(),
        None => format!(
            "This year: {} of spending and no income yet.",
            fmt::dollars(exp)
        ),
    }
}

/// Income, spending and net by month, over the last twelve months the
/// books cover.
pub fn months(b: &Books) -> Vec<ledger_core::analysis::IntervalPnl> {
    let first = b.kpis.first_entry.unwrap_or(b.today);
    let (start, end) = b.trailing_months(12);
    let start = start.max(interval_start(first, Interval::Month));
    pnl_by_interval(&b.ledger, start, end, Interval::Month).unwrap_or_default()
}

/// One expense account's spending: this month so far, last month, the
/// three-month average, and whether this month already runs a quarter
/// over that average.
pub struct SpendRow {
    pub code: String,
    pub name: String,
    pub now: Decimal,
    pub last: Decimal,
    pub avg: Decimal,
    pub hot: bool,
}

/// Every expense account with spending in the last three months or this
/// one, the biggest first.
pub fn spending_rows(b: &Books) -> Vec<SpendRow> {
    let ms = b.month_start();
    let prev =
        profit_and_loss_for_period(&b.ledger, ms - Months::new(1), ms - Days::new(1), None).ok();
    let three =
        profit_and_loss_for_period(&b.ledger, ms - Months::new(3), ms - Days::new(1), None).ok();
    let now = profit_and_loss_for_period(&b.ledger, ms, b.today, None).ok();
    let mut rows: BTreeMap<String, (String, Decimal, Decimal, Decimal)> = BTreeMap::new();
    let mut add = |s: &Option<ledger_core::ProfitAndLossStatement>, slot: usize| {
        for l in s.iter().flat_map(|s| &s.expenses) {
            let e = rows.entry(l.code.clone()).or_insert((
                l.name.clone(),
                Decimal::ZERO,
                Decimal::ZERO,
                Decimal::ZERO,
            ));
            match slot {
                0 => e.1 = l.amount,
                1 => e.2 = l.amount,
                _ => {
                    e.3 = Amount::checked_div(l.amount, Decimal::from(3))
                        .expect("a third of a posted amount fits")
                }
            }
        }
    };
    add(&now, 0);
    add(&prev, 1);
    add(&three, 2);
    let mut rows: Vec<_> = rows.into_iter().collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.1.3.max(r.1.1)));
    rows.into_iter()
        .map(|(code, (name, now, last, avg))| {
            // Flag a category already running well above its average.
            let hot = avg > Decimal::ZERO
                && Amount::checked_mul_rounded(avg, Decimal::new(125, 2))
                    .is_some_and(|limit| now > limit);
            SpendRow {
                code,
                name,
                now,
                last,
                avg,
                hot,
            }
        })
        .collect()
}

/// Invoiced income by customer this fiscal year, the biggest first, with
/// the total; Err: why it can't be computed exactly.
pub fn by_customer_rows(b: &Books) -> Result<(Vec<(String, Decimal)>, Decimal), String> {
    let (ys, ye) = b.fiscal_ytd();
    let mut by: BTreeMap<String, Decimal> = BTreeMap::new();
    // An invoice an earlier version journaled may be past exact arithmetic:
    // then the card says so instead of charting a wrong share.
    let mut cant: Option<String> = None;
    for id in 1..b.ledger.next_invoice_id() {
        if let Some(inv) = b.ledger.get_invoice(id)
            && inv.date >= ys
            && inv.date <= ye
        {
            let who = b
                .ledger
                .get_customer(inv.customer_id)
                .map(|c| c.name.clone())
                .unwrap_or_default();
            let sum = by.entry(who).or_default();
            match inv.total().ok().and_then(|t| Amount::checked_add(*sum, t)) {
                Some(t) => *sum = t,
                None => cant = Some(format!("invoice {id}'s total can't be computed exactly")),
            }
        }
    }
    let total = rows_total(&by);
    if let Some(why) = cant {
        return Err(why);
    }
    let Some(total) = total else {
        return Err("the invoices' total can't be computed exactly".into());
    };
    let mut rows: Vec<(String, Decimal)> = by.into_iter().collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.1));
    Ok((rows, total))
}

/// Each project with income or spending this fiscal year, its net, the
/// biggest first.
pub fn by_class_rows(b: &Books) -> Vec<(ledger_core::ClassId, String, Decimal)> {
    let (ys, ye) = b.fiscal_ytd();
    let mut rows: Vec<(ledger_core::ClassId, String, Decimal)> = b
        .ledger
        .list_classes()
        .iter()
        .filter_map(|c| {
            let pl = profit_and_loss_for_period(&b.ledger, ys, ye, Some(c.id)).ok()?;
            let net = sub_in_range(pl.total_revenue, pl.total_expenses);
            (!pl.total_revenue.is_zero() || !pl.total_expenses.is_zero())
                .then(|| (c.id, c.name.clone(), net))
        })
        .collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.2));
    rows
}

pub fn show(ui: &mut Ui, b: &Books, shell: &mut Shell<'_>) {
    let p = pal(ui.ctx());
    page(ui, "profit", |ui| {
        let sentence = headline(b);
        widgets::page_header(ui, "Profit", &sentence);

        let months = months(b);
        widgets::titled_card(
            ui,
            "By month",
            |_| {},
            |ui| {
                if months.is_empty() {
                    widgets::empty(ui, icon::CHART_BAR, "No months yet", "");
                    return;
                }
                let groups: Vec<BarGroup> = months
                    .iter()
                    .map(|m| BarGroup {
                        label: m.start.format("%b").to_string(),
                        values: vec![m.revenue, m.expenses, m.net()],
                        year: None,
                    })
                    .collect();
                if let Some(i) = charts::bar_chart(
                    ui,
                    &groups,
                    &[
                        ("Income", p.series[1]),
                        ("Spending", p.series[2]),
                        ("Net", p.series[0]),
                    ],
                    230.0,
                ) {
                    shell.state.reports.range =
                        crate::pages::reports::Range::Custom(months[i].start, months[i].end);
                    shell.go(Route::Reports(ReportKind::ProfitAndLoss));
                }
                ui.add_space(10.0);
                // The same numbers as a table, with the margin.
                let cw = widgets::amount_col_w(ui.available_width(), 4, 100.0, 130.0);
                let w = ui.available_width().max(100.0 + cw * 4.0);
                widgets::min_width(ui, "by_month_table", w, |ui| {
                    let header = |ui: &mut Ui, cells: [&str; 5]| {
                        let (r, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
                        ui.painter().text(
                            r.left_center() + vec2(4.0, 0.0),
                            egui::Align2::LEFT_CENTER,
                            cells[0],
                            theme::semibold(12.0),
                            p.muted,
                        );
                        for (i, c) in cells[1..].iter().enumerate() {
                            ui.painter().text(
                                egui::pos2(r.right() - cw * (3 - i) as f32 - 4.0, r.center().y),
                                egui::Align2::RIGHT_CENTER,
                                *c,
                                theme::semibold(12.0),
                                p.muted,
                            );
                        }
                    };
                    header(ui, ["Month", "Income", "Spending", "Net", "Margin"]);
                    for m in months.iter().rev() {
                        let (r, resp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click());
                        if resp.hovered() {
                            ui.painter().rect_filled(r, CornerRadius::same(4), p.hover);
                        }
                        ui.painter().text(
                            r.left_center() + vec2(4.0, 0.0),
                            egui::Align2::LEFT_CENTER,
                            fmt::month(m.start),
                            theme::regular(13.0),
                            p.text,
                        );
                        let vals = [
                            fmt::money(m.revenue),
                            fmt::money(m.expenses),
                            fmt::accounting(m.net()),
                            pct(m.net(), m.revenue)
                                .map(|x| format!("{x}%"))
                                .unwrap_or_else(|| "—".into()),
                        ];
                        for (i, v) in vals.iter().enumerate() {
                            let color = if i == 2 && m.net() < Decimal::ZERO {
                                p.negative
                            } else {
                                p.text
                            };
                            ui.painter().text(
                                egui::pos2(r.right() - cw * (3 - i) as f32 - 4.0, r.center().y),
                                egui::Align2::RIGHT_CENTER,
                                v,
                                theme::regular(13.0),
                                color,
                            );
                        }
                        if resp.clicked() {
                            shell.state.reports.range =
                                crate::pages::reports::Range::Custom(m.start, m.end);
                            shell.go(Route::Reports(ReportKind::ProfitAndLoss));
                        }
                    }
                });
            },
        );
        ui.add_space(16.0);
        spending_changes(ui, b, shell);
        let mut go = None;
        columns(ui, 980.0, &[1.0, 1.0], |i, ui| match i {
            0 => by_customer(ui, b),
            _ => by_class(ui, b, &mut go),
        });
        if let Some(r) = go {
            shell.go(r);
        }
    });
}

/// Each expense account: this month so far, last month, the three-month
/// average, and how far this month is running from it.
fn spending_changes(ui: &mut Ui, b: &Books, shell: &mut Shell<'_>) {
    let p = pal(ui.ctx());
    let ms = b.month_start();
    let rows = spending_rows(b);
    let mut go = None;
    widgets::titled_card(
        ui,
        "Spending by category",
        |ui| {
            ui.label(
                RichText::new("this month so far vs. the last three months")
                    .font(theme::regular(12.0))
                    .color(p.muted),
            );
        },
        |ui| {
            if rows.is_empty() {
                widgets::empty(ui, icon::RECEIPT, "No spending yet", "");
                return;
            }
            let label_min = 180.0;
            let cw = widgets::amount_col_w(ui.available_width(), 3, label_min, 130.0);
            let w = ui.available_width().max(label_min + cw * 3.0);
            widgets::min_width(ui, "spending_table", w, |ui| {
                let (r, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
                for (i, c) in ["This month", "Last month", "3-month avg"]
                    .iter()
                    .enumerate()
                {
                    ui.painter().text(
                        egui::pos2(r.right() - cw * (2 - i) as f32 - 4.0, r.center().y),
                        egui::Align2::RIGHT_CENTER,
                        *c,
                        theme::semibold(12.0),
                        p.muted,
                    );
                }
                ui.painter().text(
                    r.left_center() + vec2(4.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    "Account",
                    theme::semibold(12.0),
                    p.muted,
                );
                for SpendRow {
                    code,
                    name,
                    now,
                    last,
                    avg,
                    hot,
                } in &rows
                {
                    let (r, resp) = ui.allocate_exact_size(vec2(w, 28.0), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(r, CornerRadius::same(4), p.hover);
                    }
                    widgets::clipped_text(
                        ui.painter(),
                        r.left_center() + vec2(4.0, 0.0),
                        &format!("{code} {name}"),
                        theme::regular(13.0),
                        p.text,
                        w - cw * 3.0 - 8.0,
                    );
                    let vals = [(*now, *hot), (*last, false), (*avg, false)];
                    for (i, (v, flag)) in vals.iter().enumerate() {
                        let x = r.right() - cw * (2 - i) as f32 - 4.0;
                        ui.painter().text(
                            egui::pos2(x, r.center().y),
                            egui::Align2::RIGHT_CENTER,
                            fmt::money(fmt::round_display(*v, 2)),
                            theme::regular(13.0),
                            if *flag { p.warning } else { p.text },
                        );
                        if *flag {
                            ui.painter().text(
                                egui::pos2(x - 86.0, r.center().y),
                                egui::Align2::RIGHT_CENTER,
                                icon::ARROW_UP_RIGHT,
                                egui::FontId::proportional(13.0),
                                p.warning,
                            );
                        }
                    }
                    if resp.clicked() {
                        go = b.ledger.chart().find_by_code(code).map(|a| a.id);
                    }
                }
            });
        },
    );
    if let Some(id) = go {
        shell.state.accounts.range =
            crate::pages::accounts::RegisterRange::Dates(ms - Months::new(3), b.today);
        shell.go(Route::Account(id));
    }
    ui.add_space(16.0);
}

fn by_customer(ui: &mut Ui, b: &Books) {
    let p = pal(ui.ctx());
    let got = by_customer_rows(b);
    widgets::titled_card(
        ui,
        "Invoiced by customer, this year",
        |_| {},
        |ui| {
            let (rows, total) = match &got {
                Err(why) => {
                    widgets::empty(ui, icon::USERS, "Can't be computed", why);
                    return;
                }
                Ok((rows, total)) => (rows, *total),
            };
            if rows.is_empty() {
                widgets::empty(
                    ui,
                    icon::USERS,
                    "No invoices this year",
                    "Income recorded without invoices doesn't show a customer.",
                );
                return;
            }
            if let Some((top, v)) = rows.first() {
                ui.label(
                    RichText::new(format!(
                        "{top} is {}% of invoiced income.",
                        pct(*v, total).unwrap_or_default()
                    ))
                    .font(theme::regular(12.5))
                    .color(p.muted),
                );
                ui.add_space(4.0);
            }
            charts::hbars(ui, rows, p.series[1]);
        },
    );
}

/// The sum of the customers' totals, None past exact arithmetic.
fn rows_total(by: &BTreeMap<String, Decimal>) -> Option<Decimal> {
    by.values()
        .try_fold(Decimal::ZERO, |t, v| Amount::checked_add(t, *v))
}

/// Each project's net income this year, a bar each; a bar opens its
/// project.
fn by_class(ui: &mut Ui, b: &Books, go: &mut Option<Route>) {
    let p = pal(ui.ctx());
    let classes = b.ledger.list_classes();
    widgets::titled_card(
        ui,
        "Net income by project, this year",
        |_| {},
        |ui| {
            if classes.is_empty() {
                widgets::empty(
                    ui,
                    icon::BRIEFCASE,
                    "No projects",
                    "Tag lines with a project to see profit by each.",
                );
                return;
            }
            let rows = by_class_rows(b);
            if rows.is_empty() {
                widgets::empty(
                    ui,
                    icon::BRIEFCASE,
                    "No project income or spending this year",
                    "",
                );
                return;
            }
            let ids: Vec<ledger_core::ClassId> = rows.iter().map(|r| r.0).collect();
            let bars: Vec<(String, Decimal)> = rows.into_iter().map(|r| (r.1, r.2)).collect();
            if let Some(i) = charts::hbars_signed(ui, &bars, p.series[0], p.negative) {
                *go = Some(Route::Project(ids[i]));
            }
            ui.label(
                RichText::new("Only lines tagged with a project count here.")
                    .font(theme::regular(12.0))
                    .color(p.faint),
            );
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Build, cents, d, find, render};
    use ledger_core::arap::DocumentLine;

    /// pct: part of whole as a percent, to one place; none of nothing.
    #[test]
    fn a_percent_of_a_whole() {
        assert_eq!(pct(cents(2_500), cents(20_000)), Some(Decimal::new(125, 1)));
        assert_eq!(pct(cents(1), cents(3)), Some(Decimal::new(333, 1)));
        assert_eq!(pct(cents(1), Decimal::ZERO), None);
        // One place whatever the value.
        assert_eq!(pct(cents(500), cents(500)).unwrap().to_string(), "100.0");
        assert_eq!(pct(cents(-100), cents(200)).unwrap().to_string(), "-50.0");
        assert_eq!(pct(Decimal::MAX, Decimal::new(1, 2)), None);
        // No percent of a negative base.
        assert_eq!(pct(cents(100), cents(-200)), None);
        assert_eq!(pct(cents(-100), cents(-200)), None);
    }

    /// "Invoiced by customer, this year": this fiscal year's invoices only.
    #[test]
    fn invoiced_by_customer_is_this_years() {
        let mut b = Build::new("profit-customers");
        let line = |c: i64| {
            vec![DocumentLine {
                description: "work".into(),
                amount: cents(c),
                class_id: None,
                account: None,
                quantity: None,
                unit_price: None,
            }]
        };
        let acme = b.s.add_customer("Acme").unwrap();
        let beta = b.s.add_customer("Beta").unwrap();
        b.s.create_invoice(acme, d(2026, 3, 1), d(2026, 3, 31), line(30_000))
            .unwrap();
        b.s.create_invoice(beta, d(2025, 6, 1), d(2025, 6, 30), line(100_000))
            .unwrap();
        let (_dir, books) = b.books();
        let (texts, _) = render(books, Route::Profit, |_| {});
        find(&texts, "Invoiced by customer, this year");
        find(&texts, "Acme is 100.0% of invoiced income.");
    }
}
