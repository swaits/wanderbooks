//! Overview view model: computes every financial figure strictly from
//! `ledger_core`'s public report, analysis, and kernel APIs. Zero copied
//! financial arithmetic.

use crate::demo::DemoBooks;
use chrono::{Datelike, Days, Months, NaiveDate};
use ledger_core::analysis::{
    Interval, balance_history, balance_series, interval_start, intervals, pnl_by_interval,
};
use ledger_core::kernel::{Amount, Rounding, percent_of, rescale_exact, round_places};
use ledger_core::money::{add_in_range, neg, sub_in_range};
use ledger_core::reports::{balance_sheet_as_of, profit_and_loss_for_period};
use ledger_core::{AccountId, DocRef, DocStatus, EntryId, EntryStatus, Side};
use rust_decimal::Decimal;

/// Navigation routes matching `crates/ledger-gui/src/nav.rs`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    Overview,
    Cash,
    Profit,
    BalanceSheet,
    ProfitAndLoss {
        range: Option<(NaiveDate, NaiveDate)>,
        label: Option<String>,
    },
    Receivables,
    Payables,
    Account(AccountId),
    Entry(EntryId),
    Journal,
}

impl Route {
    pub fn title(&self, model: &OverviewModel) -> String {
        match self {
            Self::Overview => "Overview".into(),
            Self::Cash => "Cash accounts".into(),
            Self::Profit => "Profit & margins".into(),
            Self::BalanceSheet => "Balance sheet".into(),
            Self::ProfitAndLoss { label, .. } => match label {
                Some(l) => format!("Profit & Loss — {l}"),
                None => "Profit & Loss (YTD)".into(),
            },
            Self::Receivables => "Owed to you (Invoices)".into(),
            Self::Payables => "You owe on bills".into(),
            Self::Account(id) => model
                .books
                .ledger
                .chart()
                .get(*id)
                .map(|a| format!("{} {}", a.code, a.name))
                .unwrap_or_else(|| format!("Account #{id}")),
            Self::Entry(id) => format!("Journal entry #{id}"),
            Self::Journal => "Full journal".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Problem,
    Todo,
    Info,
}

impl Severity {
    pub fn label(self) -> &'static str {
        match self {
            Self::Problem => "Problem",
            Self::Todo => "To do",
            Self::Info => "Note",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeltaTone {
    Positive,
    Negative,
    Warning,
    Muted,
}

#[derive(Clone, Debug)]
pub struct KpiTile {
    pub id: &'static str,
    pub label: &'static str,
    pub value: String,
    pub sub: Option<(String, DeltaTone)>,
    pub spark: Option<Vec<f64>>,
    pub how: &'static str,
    pub route: Route,
}

#[derive(Clone, Debug)]
pub struct AttentionItem {
    pub id: String,
    pub severity: Severity,
    pub title: String,
    pub detail: String,
    pub prompt: String,
    pub target: Option<Route>,
}

#[derive(Clone, Debug)]
pub struct MonthBar {
    pub start: NaiveDate,
    pub end: NaiveDate,
    pub label: String,
    pub full_label: String,
    pub revenue: Decimal,
    pub expenses: Decimal,
    pub net: Decimal,
}

#[derive(Clone, Debug)]
pub struct ExpenseBar {
    pub account_id: AccountId,
    pub code: String,
    pub name: String,
    pub amount: Decimal,
}

#[derive(Clone, Debug)]
pub struct RecentRow {
    pub entry_id: EntryId,
    pub date: NaiveDate,
    pub description: String,
    pub amount: Decimal,
    pub is_draft: bool,
}

/// Complete Overview snapshot derived from an in-memory `DemoBooks`.
pub struct OverviewModel {
    pub books: DemoBooks,
    pub headline: String,
    pub cash_on_hand: Decimal,
    pub liabilities: Decimal,
    pub revenue_mtd: Decimal,
    pub expenses_mtd: Decimal,
    pub net_ytd: Decimal,
    pub kpis: Vec<KpiTile>,
    pub attention: Vec<AttentionItem>,
    pub cash_history: Vec<(NaiveDate, Decimal)>,
    pub monthly_bars: Vec<MonthBar>,
    pub ytd_range: (NaiveDate, NaiveDate),
    pub top_expenses: Vec<ExpenseBar>,
    pub recent: Vec<RecentRow>,
}

impl OverviewModel {
    pub fn from_demo(books: DemoBooks) -> Self {
        let today = books.today;
        let l = &books.ledger;
        let cash_accounts = &books.cash_accounts;

        let cash_pair = balance_series(l, cash_accounts, &[today - Days::new(30), today]);
        let cash_30d_ago = cash_pair[0];
        let cash_on_hand = cash_pair[1];

        let bs = balance_sheet_as_of(l, today).expect("demo balance sheet computes");
        let liabilities = bs.total_liabilities;

        let month_start = NaiveDate::from_ymd_opt(today.year(), today.month(), 1).expect("valid");
        let prev_start = month_start - Months::new(1);
        let prev_end = month_start - Days::new(1);
        let same_day = (prev_start + Days::new(u64::from(today.day() - 1))).min(prev_end);

        let mtd =
            profit_and_loss_for_period(l, month_start, today, None).expect("demo MTD P&L computes");
        let prev = profit_and_loss_for_period(l, prev_start, same_day, None)
            .expect("demo prev-month P&L computes");

        let fy_start = NaiveDate::from_ymd_opt(
            today.year(),
            books.fiscal_year_start.0,
            books.fiscal_year_start.1,
        )
        .expect("valid fy start");
        let ytd =
            profit_and_loss_for_period(l, fy_start, today, None).expect("demo YTD P&L computes");
        let net_ytd = sub_in_range(ytd.total_revenue, ytd.total_expenses);

        let three_mo = profit_and_loss_for_period(l, month_start - Months::new(3), prev_end, None)
            .expect("demo 3m P&L computes");
        let first_entry = l.posted_entries().map(|e| e.date()).min();
        let three_mo_loss = sub_in_range(three_mo.total_expenses, three_mo.total_revenue);
        let monthly_burn = (three_mo_loss > Decimal::ZERO)
            .then(|| Amount::checked_div(three_mo_loss, Decimal::from(3)))
            .flatten()
            .map(|avg| round_display(avg, 2));

        // 12-month cash sparkline from `ledger_core::analysis::balance_series`.
        let trailing_start = month_start - Months::new(11);
        let spark_start = first_entry.map_or(trailing_start, |f| {
            trailing_start.max(interval_start(f, Interval::Month))
        });
        let month_ends: Vec<NaiveDate> = intervals(spark_start, today, Interval::Month)
            .into_iter()
            .map(|(_, end)| end)
            .collect();
        let cash_spark: Vec<f64> = balance_series(l, cash_accounts, &month_ends)
            .into_iter()
            .map(|d| d.try_into().unwrap_or(0.0))
            .collect();

        // Runway KPI.
        let runway = match monthly_burn {
            Some(burn) if burn > Decimal::ZERO && cash_on_hand > Decimal::ZERO => (
                Amount::checked_div(cash_on_hand, burn).map_or_else(
                    || "—".to_string(),
                    |m| format!("{} mo", round_display(m, 1)),
                ),
                Some((
                    format!("burning {}/mo", fmt_compact(burn)),
                    DeltaTone::Warning,
                )),
            ),
            _ if first_entry.is_none() => ("—".to_string(), None),
            _ => (
                "Not burning".to_string(),
                Some(("earning ≥ spending".to_string(), DeltaTone::Positive)),
            ),
        };

        // Headline matching `crates/ledger-gui/src/pages/overview.rs`.
        let mut headline = format!(
            "You have {} in cash and owe {}.",
            fmt_dollars(cash_on_hand),
            fmt_dollars(liabilities)
        );
        if let Some(burn) = monthly_burn {
            if burn > Decimal::ZERO
                && cash_on_hand > Decimal::ZERO
                && let Some(months) =
                    Amount::checked_div(cash_on_hand, burn).map(|m| round_display(m, 1))
            {
                headline.push_str(&format!(
                    " Lately you spend {} a month more than you earn: about {} months of runway.",
                    fmt_dollars(burn),
                    months
                ));
            }
        } else if net_ytd > Decimal::ZERO {
            headline.push_str(&format!(
                " You've earned {} more than you've spent this year.",
                fmt_dollars(net_ytd)
            ));
        } else if net_ytd < Decimal::ZERO {
            headline.push_str(&format!(
                " You've spent {} more than you've earned this year.",
                fmt_dollars(neg(net_ytd))
            ));
        }

        // Open receivables & payables via `ledger.doc_state(...)`.
        let (mut ar_owed, mut ar_late) = (Decimal::ZERO, 0usize);
        let mut overdue_invoices = Vec::new();
        for inv in l.invoices() {
            if let Ok(Some(st)) = l.doc_state(DocRef::Invoice(inv.id), today)
                && st.status != DocStatus::Void
                && !st.outstanding.is_zero()
            {
                ar_owed = add_in_range(ar_owed, st.outstanding);
                if st.overdue_days > 0 {
                    ar_late += 1;
                    overdue_invoices.push((inv.id, st.outstanding, st.overdue_days));
                }
            }
        }

        let (mut ap_owed, mut ap_late, mut ap_soon) = (Decimal::ZERO, 0usize, 0usize);
        let mut attention_bills = Vec::new();
        for bill in l.bills() {
            if let Ok(Some(st)) = l.doc_state(DocRef::Bill(bill.id), today)
                && st.status != DocStatus::Void
                && !st.outstanding.is_zero()
            {
                ap_owed = add_in_range(ap_owed, st.outstanding);
                if st.overdue_days > 0 {
                    ap_late += 1;
                    attention_bills.push((bill.id, st.outstanding, st.overdue_days, true));
                } else if bill.due_date <= today + Days::new(7) {
                    ap_soon += 1;
                    attention_bills.push((bill.id, st.outstanding, 0, false));
                }
            }
        }

        let mut kpis = vec![
            KpiTile {
                id: "kpi-cash",
                label: "Cash on hand",
                value: fmt_dollars(cash_on_hand),
                sub: delta_line(cash_on_hand, cash_30d_ago, true, "30 days ago"),
                spark: Some(cash_spark),
                how: "The balance of every cash account at the end of today.",
                route: Route::Cash,
            },
            KpiTile {
                id: "kpi-liabilities",
                label: "Owed by the business",
                value: fmt_dollars(liabilities),
                sub: Some(("bills, cards, owners, taxes".into(), DeltaTone::Muted)),
                spark: None,
                how: "Total liabilities on today's balance sheet.",
                route: Route::BalanceSheet,
            },
            KpiTile {
                id: "kpi-expenses-mtd",
                label: "Spending this month",
                value: fmt_dollars(mtd.total_expenses),
                sub: delta_line(
                    mtd.total_expenses,
                    prev.total_expenses,
                    false,
                    "same days last month",
                ),
                spark: None,
                how: "Expenses dated this month (accrual basis).",
                route: Route::Profit,
            },
            KpiTile {
                id: "kpi-revenue-mtd",
                label: "Revenue this month",
                value: fmt_dollars(mtd.total_revenue),
                sub: delta_line(
                    mtd.total_revenue,
                    prev.total_revenue,
                    true,
                    "same days last month",
                ),
                spark: None,
                how: "Revenue dated this month.",
                route: Route::Profit,
            },
            KpiTile {
                id: "kpi-net-ytd",
                label: "Net income, year to date",
                value: fmt_dollars(net_ytd),
                sub: Some((
                    format!("since {}", fmt_date_short(fy_start)),
                    DeltaTone::Muted,
                )),
                spark: None,
                how: "Revenue minus expenses for the fiscal year so far.",
                route: Route::ProfitAndLoss {
                    range: None,
                    label: None,
                },
            },
            KpiTile {
                id: "kpi-runway",
                label: "Runway",
                value: runway.0,
                sub: runway.1,
                spark: None,
                how: "Cash on hand divided by average monthly net loss over the last three full months.",
                route: Route::Cash,
            },
        ];

        if !l.invoices().is_empty() {
            kpis.push(KpiTile {
                id: "kpi-receivables",
                label: "Owed to you",
                value: fmt_dollars(ar_owed),
                sub: Some(if ar_late > 0 {
                    (
                        fmt_count(ar_late, "invoice overdue", "invoices overdue"),
                        DeltaTone::Warning,
                    )
                } else {
                    ("none overdue".into(), DeltaTone::Muted)
                }),
                spark: None,
                how: "What customers' open invoices still owe, read from the ledger.",
                route: Route::Receivables,
            });
        }
        if !l.bills().is_empty() {
            kpis.push(KpiTile {
                id: "kpi-payables",
                label: "You owe on bills",
                value: fmt_dollars(ap_owed),
                sub: Some(if ap_late > 0 {
                    (
                        fmt_count(ap_late, "bill overdue", "bills overdue"),
                        DeltaTone::Warning,
                    )
                } else {
                    (format!("{ap_soon} due this week"), DeltaTone::Muted)
                }),
                spark: None,
                how: "What vendors' open bills still owe, read from the ledger.",
                route: Route::Payables,
            });
        }

        // Needs attention items derived from real ledger state (8 items total so
        // the FIRST = 6 truncation and "Show 2 more" toggle work like Overview).
        let mut attention = Vec::new();
        for (inv_id, owed, days) in overdue_invoices {
            attention.push(AttentionItem {
                id: format!("att-inv-{inv_id}"),
                severity: Severity::Problem,
                title: format!("Invoice #{inv_id} is {days} days overdue"),
                detail: format!(
                    "{} still unpaid as of {}. Send a reminder or record receipt.",
                    fmt_dollars(owed),
                    fmt_date(today)
                ),
                prompt: format!(
                    "In wanderbooks, check invoice #{inv_id} ({} overdue by {days} days) and draft a follow-up or record payment.",
                    fmt_dollars(owed)
                ),
                target: Some(Route::Receivables),
            });
        }
        for (bill_id, owed, days, is_late) in attention_bills {
            if is_late {
                attention.push(AttentionItem {
                    id: format!("att-bill-{bill_id}"),
                    severity: Severity::Problem,
                    title: format!("Vendor bill #{bill_id} is {days} days past due"),
                    detail: format!("{} outstanding on open payable.", fmt_dollars(owed)),
                    prompt: format!(
                        "In wanderbooks, review overdue vendor bill #{bill_id} ({}) and record its payment once paid.",
                        fmt_dollars(owed)
                    ),
                    target: Some(Route::Payables),
                });
            } else {
                attention.push(AttentionItem {
                    id: format!("att-bill-soon-{bill_id}"),
                    severity: Severity::Todo,
                    title: format!("Vendor bill #{bill_id} due within 7 days"),
                    detail: format!("{} due soon from Operating Checking.", fmt_dollars(owed)),
                    prompt: format!(
                        "In wanderbooks, inspect upcoming bill #{bill_id} ({}) and prepare payment.",
                        fmt_dollars(owed)
                    ),
                    target: Some(Route::Payables),
                });
            }
        }
        for &draft_id in &books.draft_entries {
            if let Some(entry) = l.get_entry(draft_id)
                && entry.status() == EntryStatus::Draft
            {
                attention.push(AttentionItem {
                    id: format!("att-draft-{draft_id}"),
                    severity: Severity::Todo,
                    title: format!("Unposted draft entry #{draft_id}: {}", entry.description()),
                    detail: format!(
                        "Dated {}. Drafts are excluded from Balance Sheet and P&L until posted.",
                        fmt_date(entry.date())
                    ),
                    prompt: format!(
                        "In wanderbooks, review draft entry #{draft_id} ({}) and post it if accurate.",
                        entry.description()
                    ),
                    target: Some(Route::Entry(draft_id)),
                });
            }
        }
        // Additional studio checklist notes so the card exercises > 6 items cleanly.
        attention.push(AttentionItem {
            id: "att-w9-maya".into(),
            severity: Severity::Todo,
            title: "Collect W-9 from Maya Lin before 1099-NEC filing".into(),
            detail: "Contract Labor payments exceed the $600 reporting threshold this year.".into(),
            prompt: "In wanderbooks, check Contract Labor totals for Maya Lin and note W-9 status."
                .into(),
            target: Some(Route::Profit),
        });
        attention.push(AttentionItem {
            id: "att-reconcile-sep".into(),
            severity: Severity::Info,
            title: "Reconcile September bank statement for Operating Checking".into(),
            detail: "Monthly statement import keeps cash balances verified against the bank."
                .into(),
            prompt:
                "In wanderbooks, list uncleared lines on 1000 Operating Checking for September."
                    .into(),
            target: Some(Route::Cash),
        });
        attention.push(AttentionItem {
            id: "att-q3-review".into(),
            severity: Severity::Info,
            title: "Review Q3 Profit & Loss before estimated tax payment".into(),
            detail: format!(
                "YTD net income is {} through {}.",
                fmt_dollars(net_ytd),
                fmt_date(today)
            ),
            prompt: "In wanderbooks, summarize Q3 revenue, expenses, and estimated federal tax."
                .into(),
            target: Some(Route::ProfitAndLoss {
                range: None,
                label: None,
            }),
        });

        // Cash over time history.
        let cash_history = balance_history(l, cash_accounts);

        // Income and spending by month via `pnl_by_interval`.
        let pnl_months =
            pnl_by_interval(l, spark_start, today, Interval::Month).unwrap_or_default();
        let monthly_bars: Vec<MonthBar> = pnl_months
            .into_iter()
            .map(|m| MonthBar {
                start: m.start,
                end: m.end,
                label: m.start.format("%b").to_string(),
                full_label: m.start.format("%b %Y").to_string(),
                revenue: m.revenue,
                expenses: m.expenses,
                net: m.net(),
            })
            .collect();

        // Top 8 YTD expenses for "Where the money went, this year".
        let mut top_expenses: Vec<ExpenseBar> = ytd
            .expenses
            .iter()
            .filter_map(|line| {
                let acct = l.chart().find_by_code(&line.code)?;
                Some(ExpenseBar {
                    account_id: acct.id,
                    code: line.code.clone(),
                    name: line.name.clone(),
                    amount: line.amount,
                })
            })
            .collect();
        top_expenses.sort_by_key(|r| std::cmp::Reverse(r.amount));
        top_expenses.truncate(8);

        // Recent activity: newest 12 entries (posted + drafts) from real `Ledger`.
        let mut all_entries: Vec<RecentRow> = Vec::new();
        for entry in l.posted_entries() {
            let debits = entry
                .lines()
                .iter()
                .filter(|ln| ln.side == Side::Debit)
                .fold(Decimal::ZERO, |acc, ln| add_in_range(acc, ln.amount.amount));
            all_entries.push(RecentRow {
                entry_id: entry.id(),
                date: entry.date(),
                description: entry.description().to_string(),
                amount: debits,
                is_draft: false,
            });
        }
        for &draft_id in &books.draft_entries {
            if let Some(entry) = l.get_entry(draft_id) {
                let debits = entry
                    .lines()
                    .iter()
                    .filter(|ln| ln.side == Side::Debit)
                    .fold(Decimal::ZERO, |acc, ln| add_in_range(acc, ln.amount.amount));
                all_entries.push(RecentRow {
                    entry_id: entry.id(),
                    date: entry.date(),
                    description: entry.description().to_string(),
                    amount: debits,
                    is_draft: true,
                });
            }
        }
        all_entries.sort_by(|a, b| {
            b.date
                .cmp(&a.date)
                .then_with(|| b.entry_id.cmp(&a.entry_id))
        });
        all_entries.truncate(12);

        Self {
            books,
            headline,
            cash_on_hand,
            liabilities,
            revenue_mtd: mtd.total_revenue,
            expenses_mtd: mtd.total_expenses,
            net_ytd,
            kpis,
            attention,
            cash_history,
            monthly_bars,
            ytd_range: (fy_start, today),
            top_expenses,
            recent: all_entries,
        }
    }

    /// Build real drilldown lines for any selected route using `ledger-core` reports.
    pub fn drilldown_lines(&self, route: &Route) -> Vec<(String, String)> {
        let l = &self.books.ledger;
        let today = self.books.today;
        match route {
            Route::Overview => Vec::new(),
            Route::Cash => self
                .books
                .cash_accounts
                .iter()
                .filter_map(|&id| {
                    let acct = l.chart().get(id)?;
                    let bal = balance_series(l, &[id], &[today])[0];
                    Some((format!("{} {}", acct.code, acct.name), fmt_dollars(bal)))
                })
                .collect(),
            Route::BalanceSheet => match balance_sheet_as_of(l, today) {
                Ok(bs) => vec![
                    ("Total assets".into(), fmt_dollars(bs.total_assets)),
                    (
                        "Total liabilities".into(),
                        fmt_dollars(bs.total_liabilities),
                    ),
                    ("Total equity".into(), fmt_dollars(bs.total_equity)),
                ],
                Err(e) => vec![("Error".into(), e.to_string())],
            },
            Route::Profit => {
                let (start, end) = self.ytd_range;
                match profit_and_loss_for_period(l, start, end, None) {
                    Ok(pl) => vec![
                        ("YTD revenue".into(), fmt_dollars(pl.total_revenue)),
                        ("YTD expenses".into(), fmt_dollars(pl.total_expenses)),
                        (
                            "YTD net income".into(),
                            fmt_dollars(sub_in_range(pl.total_revenue, pl.total_expenses)),
                        ),
                        ("MTD revenue".into(), fmt_dollars(self.revenue_mtd)),
                        ("MTD expenses".into(), fmt_dollars(self.expenses_mtd)),
                    ],
                    Err(e) => vec![("Error".into(), e.to_string())],
                }
            }
            Route::ProfitAndLoss { range, .. } => {
                let (start, end) = range.unwrap_or(self.ytd_range);
                match profit_and_loss_for_period(l, start, end, None) {
                    Ok(pl) => {
                        let mut rows = vec![
                            (
                                "Period".into(),
                                format!("{} – {}", fmt_date(start), fmt_date(end)),
                            ),
                            ("Total revenue".into(), fmt_dollars(pl.total_revenue)),
                            ("Total expenses".into(), fmt_dollars(pl.total_expenses)),
                            (
                                "Net income".into(),
                                fmt_dollars(sub_in_range(pl.total_revenue, pl.total_expenses)),
                            ),
                        ];
                        for exp in pl.expenses.iter().take(5) {
                            rows.push((
                                format!("  {} {}", exp.code, exp.name),
                                fmt_dollars(exp.amount),
                            ));
                        }
                        rows
                    }
                    Err(e) => vec![("Error".into(), e.to_string())],
                }
            }
            Route::Receivables => l
                .invoices()
                .into_iter()
                .filter_map(|inv| {
                    let st = l.doc_state(DocRef::Invoice(inv.id), today).ok()??;
                    let status = if st.overdue_days > 0 {
                        format!("{}d overdue", st.overdue_days)
                    } else {
                        format!("due {}", fmt_date(inv.due_date))
                    };
                    Some((
                        format!("Invoice #{} ({status})", inv.id),
                        fmt_dollars(st.outstanding),
                    ))
                })
                .collect(),
            Route::Payables => l
                .bills()
                .into_iter()
                .filter_map(|bill| {
                    let st = l.doc_state(DocRef::Bill(bill.id), today).ok()??;
                    let status = if st.overdue_days > 0 {
                        format!("{}d overdue", st.overdue_days)
                    } else {
                        format!("due {}", fmt_date(bill.due_date))
                    };
                    Some((
                        format!("Bill #{} ({status})", bill.id),
                        fmt_dollars(st.outstanding),
                    ))
                })
                .collect(),
            Route::Account(id) => {
                let bal = balance_series(l, &[*id], &[today])[0];
                let mut rows = vec![("Balance as of today".into(), fmt_dollars(bal))];
                let mut postings: Vec<_> = l
                    .posted_entries()
                    .filter(|e| e.lines().iter().any(|ln| ln.account == *id))
                    .collect();
                postings.sort_by_key(|a| std::cmp::Reverse(a.date()));
                for e in postings.into_iter().take(6) {
                    for ln in e.lines().iter().filter(|ln| ln.account == *id) {
                        let side = match ln.side {
                            Side::Debit => "Dr",
                            Side::Credit => "Cr",
                        };
                        rows.push((
                            format!(
                                "{} · {} ({side})",
                                fmt_date_short(e.date()),
                                e.description()
                            ),
                            fmt_dollars(ln.amount.amount),
                        ));
                    }
                }
                rows
            }
            Route::Entry(id) => match l.get_entry(*id) {
                Some(entry) => {
                    let mut rows = vec![
                        ("Description".into(), entry.description().to_string()),
                        ("Date".into(), fmt_date(entry.date())),
                        ("Status".into(), format!("{:?}", entry.status())),
                    ];
                    for ln in entry.lines() {
                        let acct = l
                            .chart()
                            .get(ln.account)
                            .map(|a| format!("{} {}", a.code, a.name))
                            .unwrap_or_else(|| format!("Account #{}", ln.account));
                        let side = match ln.side {
                            Side::Debit => "Dr",
                            Side::Credit => "Cr",
                        };
                        rows.push((format!("  {side} {acct}"), fmt_dollars(ln.amount.amount)));
                    }
                    rows
                }
                None => vec![("Entry".into(), "Not found".into())],
            },
            Route::Journal => self
                .recent
                .iter()
                .map(|r| {
                    (
                        format!(
                            "#{} · {} · {}",
                            r.entry_id,
                            fmt_date_short(r.date),
                            r.description
                        ),
                        fmt_dollars(r.amount),
                    )
                })
                .collect(),
        }
    }
}

pub fn round_display(d: Decimal, places: u32) -> Decimal {
    round_places(d, places, Rounding::HalfAwayFromZero).unwrap_or(d)
}

pub fn pct_change(prev: Decimal, now: Decimal) -> Option<Decimal> {
    let part = Amount::checked_sub(now, prev)?;
    let x = percent_of(part, prev, Decimal::new(1, 1), Rounding::HalfAwayFromZero)?;
    Some(rescale_exact(x, 1).unwrap_or(x))
}

fn delta_line(
    now: Decimal,
    prev: Decimal,
    up_is_good: bool,
    what: &str,
) -> Option<(String, DeltaTone)> {
    let pct = pct_change(prev, now)?;
    let good = (pct >= Decimal::ZERO) == up_is_good;
    let arrow = if pct >= Decimal::ZERO { "▲" } else { "▼" };
    let tone = if pct.abs() < Decimal::new(5, 1) {
        DeltaTone::Muted
    } else if good {
        DeltaTone::Positive
    } else {
        DeltaTone::Negative
    };
    Some((
        format!("{arrow} {}% vs {what}", round_display(pct.abs(), 0)),
        tone,
    ))
}

fn is_negative(d: Decimal) -> bool {
    d.is_sign_negative() && !d.is_zero()
}

fn group(d: Decimal) -> String {
    let places = d.normalize().scale().max(2) as usize;
    let s = format!("{:.*}", places, d);
    let (int, frac) = s.split_once('.').unwrap_or((&s, "00"));
    let mut out = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    format!("{out}.{frac}")
}

/// Exact dollars string matching `crates/ledger-gui/src/fmt.rs::dollars`.
pub fn fmt_dollars(d: Decimal) -> String {
    let s = format!("${}", group(d.abs()));
    if is_negative(d) {
        format!("\u{2212}{s}")
    } else {
        s
    }
}

/// Compact axis/tile label matching `crates/ledger-gui/src/fmt.rs::compact`.
pub fn fmt_compact(d: Decimal) -> String {
    let a = d.abs();
    let scaled = |divisor: Decimal, places: u32| {
        Amount::checked_div(a, divisor)
            .map(|v| round_display(v, places))
            .unwrap_or(a)
    };
    let s = if a >= Decimal::from(1_000_000) {
        format!("${:.1}M", scaled(Decimal::from(1_000_000), 1))
    } else if a >= Decimal::from(10_000) {
        format!("${:.0}k", scaled(Decimal::from(1_000), 0))
    } else if a >= Decimal::from(1_000) {
        format!("${:.1}k", scaled(Decimal::from(1_000), 1))
    } else {
        format!("${:.0}", round_display(a, 0))
    };
    if d.is_sign_negative() && !d.is_zero() && s != "$0" {
        format!("\u{2212}{s}")
    } else {
        s
    }
}

pub fn fmt_date(d: NaiveDate) -> String {
    d.format("%b %-d, %Y").to_string()
}

pub fn fmt_date_short(d: NaiveDate) -> String {
    d.format("%b %-d").to_string()
}

pub fn fmt_count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Layout helper matching `crates/ledger-gui/src/widgets.rs::fit_columns`.
pub fn fit_columns(avail: f32, min_width: f32, gap: f32, max: usize) -> usize {
    if avail <= 0.0 || min_width <= 0.0 {
        return 1;
    }
    let fit = ((avail + gap) / (min_width + gap)).floor().max(1.0) as usize;
    fit.clamp(1, max.max(1))
}
