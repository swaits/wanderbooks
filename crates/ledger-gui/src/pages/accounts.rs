//! The chart of accounts with balances, and one account's register: every
//! posting with a running balance and the balance over time, its bank or
//! card statements, its reconciliation history, and its documents.

use crate::books::Books;
use chrono::NaiveDate;
use ledger_core::AccountType;
use rust_decimal::Decimal;

/// Which dates an account's register shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RegisterRange {
    /// What a register opens on when nobody chose dates: the fiscal year
    /// to date (BS-period-3, `Books::default_period`), its opening
    /// balance carried in.
    #[default]
    Default,
    /// Every date: the books' first entry through the later of today
    /// and the last ("Show all dates", `Books::all_dates`).
    All,
    /// These dates: a drill-down's, or a `books.show` target's.
    Dates(NaiveDate, NaiveDate),
}

impl RegisterRange {
    /// The first and last day shown.
    pub fn dates(self, b: &Books) -> (NaiveDate, NaiveDate) {
        match self {
            RegisterRange::Default => b.default_period(),
            RegisterRange::All => b.all_dates(),
            RegisterRange::Dates(s, e) => (s, e),
        }
    }
}

/// One account in the chart's list: today's balance and its tags (cash,
/// tax category, header).
pub struct ChartRow {
    pub id: u64,
    pub code: String,
    pub name: String,
    pub balance: Decimal,
    pub tags: String,
}

/// The chart by type, in the chart's order (by code, as every report
/// lists them): accounts with activity, or every account when
/// `show_empty`. Types with no account shown are left out.
pub fn chart_groups(b: &Books, show_empty: bool) -> Vec<(&'static str, Vec<ChartRow>)> {
    let used: std::collections::HashSet<u64> = b
        .entries
        .iter()
        .flat_map(|e| e.accounts.iter().copied())
        .collect();
    let mut out = Vec::new();
    for (t, title) in [
        (AccountType::Asset, "Assets"),
        (AccountType::Liability, "Liabilities"),
        (AccountType::Equity, "Equity"),
        (AccountType::Revenue, "Income"),
        (AccountType::Expense, "Expenses"),
    ] {
        let mut accounts: Vec<_> = b
            .ledger
            .chart()
            .all()
            .filter(|a| a.account_type == t && (show_empty || used.contains(&a.id)))
            .collect();
        accounts.sort_by(|x, y| x.code.cmp(&y.code));
        if accounts.is_empty() {
            continue;
        }
        let rows = accounts
            .into_iter()
            .map(|a| {
                let mut tags = Vec::new();
                if b.cash_accounts.contains(&a.id) {
                    tags.push("cash".to_string());
                }
                if let Some(c) = &a.tax_category {
                    let pct = a
                        .deductible_percent
                        .map(|p| format!(" {}%", p.normalize()))
                        .unwrap_or_default();
                    tags.push(format!("tax: {}{pct}", c.replace('_', " ")));
                } else if matches!(t, AccountType::Revenue | AccountType::Expense) {
                    tags.push("no tax category".into());
                }
                if a.placeholder {
                    tags.push("header".into());
                }
                ChartRow {
                    id: a.id,
                    code: a.code.clone(),
                    name: a.name.clone(),
                    balance: b.balance_on(a.id, b.today),
                    tags: tags.join(" · "),
                }
            })
            .collect();
        out.push((title, rows));
    }
    out
}
