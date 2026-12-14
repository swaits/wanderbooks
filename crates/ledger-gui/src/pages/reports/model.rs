//! The reports' model, shared by both viewers and free of either's
//! types: the ranges, splits and comparisons a report can be set to, the
//! table every statement lays out through, the builders that fill it from
//! `ledger-core`, and [`build`], which turns a report kind and a
//! [`Setup`] into what the page draws (or why it can't). No arithmetic
//! of its own beyond the kernel's: every sum comes from ledger-core.

use crate::books::Books;
use crate::fmt;
use crate::nav::ReportKind;
use chrono::{Datelike, Days, Months, NaiveDate};
use egui_phosphor::regular as icon;
use ledger_core::analysis::{Interval, intervals};
use ledger_core::kernel::Amount;
use ledger_core::money::{add_in_range, neg, sub_in_range};
use ledger_core::reports::{
    balance_sheet_as_of, general_ledger, members_equity, profit_and_loss_for_period,
    trial_balance_as_of,
};
use ledger_core::{AccountId, AccountType, MemberCapital, tax_summary};
use rust_decimal::Decimal;
use std::collections::BTreeMap;

/// The range a report covers. The default (a report nobody chose dates
/// for) is the fiscal year to date: what an omitted date means
/// everywhere (BS-period-3, `Books::default_period`; a test pins that
/// they agree).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Range {
    ThisMonth,
    LastMonth,
    ThisQuarter,
    #[default]
    YearToDate,
    LastYear,
    Last12Months,
    AllTime,
    Custom(NaiveDate, NaiveDate),
}

impl Range {
    pub fn dates(self, b: &Books) -> (NaiveDate, NaiveDate) {
        let t = b.today;
        let ms = b.month_start();
        match self {
            Range::ThisMonth => (ms, t),
            Range::LastMonth => (ms - Months::new(1), ms - Days::new(1)),
            Range::ThisQuarter => (
                ledger_core::analysis::interval_start(t, Interval::Quarter),
                t,
            ),
            Range::YearToDate => b.fiscal_ytd(),
            Range::LastYear => {
                let (s, _) = b.fiscal_ytd();
                (s - Months::new(12), s - Days::new(1))
            }
            Range::Last12Months => (ms - Months::new(11), t),
            Range::AllTime => b.all_dates(),
            Range::Custom(s, e) => (s, e),
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Range::ThisMonth => "This month",
            Range::LastMonth => "Last month",
            Range::ThisQuarter => "This quarter",
            Range::YearToDate => "Year to date",
            Range::LastYear => "Last year",
            Range::Last12Months => "Last 12 months",
            Range::AllTime => "All time",
            Range::Custom(..) => "Custom",
        }
    }

    /// The ranges the picker offers by name.
    pub const PRESETS: [Range; 7] = [
        Range::ThisMonth,
        Range::LastMonth,
        Range::ThisQuarter,
        Range::YearToDate,
        Range::LastYear,
        Range::Last12Months,
        Range::AllTime,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Columns {
    #[default]
    Total,
    Month,
    Quarter,
    Year,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Compare {
    #[default]
    None,
    PriorPeriod,
    PriorYear,
}

/// What a report is set to show: its range, its split, its comparison.
/// Both viewers keep one and build the report from it with [`build`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Setup {
    pub range: Range,
    pub columns: Columns,
    pub compare: Compare,
}

/// What a PDF of the report on screen needs besides the table.
#[derive(Clone)]
pub(crate) struct PdfInfo {
    pub(crate) title: String,
    pub(crate) period: String,
    pub(crate) meta: ledger_import::ReportMeta,
}

impl PdfInfo {
    pub(crate) fn new(b: &Books, title: &str, period: &str) -> Self {
        PdfInfo {
            title: title.to_string(),
            period: period.to_string(),
            meta: ledger_import::ReportMeta {
                company: b.company_name().to_string(),
                basis: b.settings.company.basis.clone(),
                prepared_on: b.today,
                journal_seq: b.seq(),
            },
        }
    }
}

// ----------------------------------------------------------------------
// The table model every statement renders through.

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Section,
    Line,
    /// A transaction under the line above it (a cash flow kind): part of
    /// that line's amount, set further in and quieter.
    Detail,
    Subtotal,
    Grand,
    Note,
}

#[derive(Clone, Copy)]
pub(crate) struct Drill {
    pub(crate) account: AccountId,
    pub(crate) start: NaiveDate,
    pub(crate) end: NaiveDate,
}

#[derive(Clone)]
pub(crate) struct Cell {
    pub(crate) value: Option<Decimal>,
    pub(crate) drill: Option<Drill>,
}

impl Cell {
    pub(crate) fn none() -> Self {
        Cell {
            value: None,
            drill: None,
        }
    }
    pub(crate) fn of(v: Decimal) -> Self {
        Cell {
            value: Some(v),
            drill: None,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Row {
    pub(crate) kind: Kind,
    pub(crate) label: String,
    pub(crate) detail: String,
    pub(crate) cells: Vec<Cell>,
}

#[derive(Clone)]
pub(crate) struct Table {
    pub(crate) columns: Vec<String>,
    pub(crate) rows: Vec<Row>,
    /// Format cells as percentages from this column index on.
    pub(crate) pct_from: Option<usize>,
}

impl Table {
    pub(crate) fn new(columns: Vec<String>) -> Self {
        Table {
            columns,
            rows: Vec::new(),
            pct_from: None,
        }
    }
    pub(crate) fn section(&mut self, label: &str) {
        self.rows.push(Row {
            kind: Kind::Section,
            label: label.into(),
            detail: String::new(),
            cells: Vec::new(),
        });
    }
    pub(crate) fn row(&mut self, kind: Kind, label: impl Into<String>, cells: Vec<Cell>) {
        self.rows.push(Row {
            kind,
            label: label.into(),
            detail: String::new(),
            cells,
        });
    }
    pub(crate) fn note(&mut self, text: impl Into<String>) {
        self.rows.push(Row {
            kind: Kind::Note,
            label: text.into(),
            detail: String::new(),
            cells: Vec::new(),
        });
    }

    /// Add "Change" and "%" columns comparing column 0 to column 1.
    pub(crate) fn add_change(&mut self) {
        self.columns.push("Change".into());
        self.columns.push("%".into());
        self.pct_from = Some(self.columns.len() - 1);
        for r in &mut self.rows {
            if r.cells.len() < 2 {
                continue;
            }
            let (a, b) = (r.cells[0].value, r.cells[1].value);
            let diff = match (a, b) {
                (Some(a), Some(b)) => Some(sub_in_range(a, b)),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(neg(b)),
                _ => None,
            };
            // No percent of a zero or negative base: it would mislead.
            let pct = match (diff, b) {
                (Some(d), Some(b)) => ledger_core::kernel::percent_of(
                    d,
                    b,
                    Decimal::new(1, 1),
                    ledger_core::kernel::Rounding::HalfToEven,
                ),
                _ => None,
            };
            r.cells.push(Cell {
                value: diff,
                drill: None,
            });
            r.cells.push(Cell {
                value: pct,
                drill: None,
            });
        }
    }

    /// Add a "% of income" column: each line as a share of total income.
    pub(crate) fn add_share_of_income(&mut self) {
        let income = self
            .rows
            .iter()
            .find(|r| r.kind == Kind::Subtotal && r.label == "Total income")
            .and_then(|r| r.cells.first())
            .and_then(|c| c.value)
            .unwrap_or_default();
        if income <= Decimal::ZERO {
            return;
        }
        self.columns.push("% of income".into());
        self.pct_from = Some(self.columns.len() - 1);
        for r in &mut self.rows {
            if let Some(v) = r.cells.first().and_then(|c| c.value) {
                let p = ledger_core::kernel::percent_of(
                    v,
                    income,
                    Decimal::new(1, 1),
                    ledger_core::kernel::Rounding::HalfToEven,
                );
                r.cells.push(p.map_or_else(Cell::none, Cell::of));
            }
        }
    }

    /// The table as a statement for the PDF typesetter: sections spaced
    /// apart, sums ruled and signed, notes as italic subheadings. Detail
    /// lines (the accounts under a tax line) don't carry over.
    pub(crate) fn statement(&self, title: &str, period: &str) -> ledger_import::Statement {
        use ledger_import::{Row as PdfRow, RowKind};
        let mut rows = Vec::new();
        for r in &self.rows {
            let kind = match r.kind {
                Kind::Section => RowKind::Section,
                Kind::Line => RowKind::Line,
                Kind::Detail => RowKind::Detail,
                Kind::Subtotal => RowKind::Subtotal,
                Kind::Grand => RowKind::Total,
                Kind::Note => RowKind::Subheading,
            };
            if matches!(kind, RowKind::Section | RowKind::Subheading) && !rows.is_empty() {
                rows.push(PdfRow {
                    kind: RowKind::Spacer,
                    label: String::new(),
                    amounts: Vec::new(),
                    currency: false,
                    rule_above: false,
                });
            }
            // Icon glyphs (private use) aren't in the PDF's font.
            let label: String = r
                .label
                .chars()
                .filter(|c| !('\u{E000}'..='\u{F8FF}').contains(c))
                .collect();
            rows.push(PdfRow {
                kind,
                label: label.trim().to_string(),
                amounts: r.cells.iter().map(|c| c.value).collect(),
                currency: false,
                rule_above: false,
            });
        }
        let columns: Vec<&str> = self.columns.iter().map(String::as_str).collect();
        let mut st = ledger_import::report::statement(title, period.to_string(), &columns, rows);
        st.percent_from = self.pct_from;
        st
    }

    pub(crate) fn tsv(&self) -> String {
        let mut out = String::from("\t");
        out.push_str(&self.columns.join("\t"));
        out.push('\n');
        for r in &self.rows {
            out.push_str(&r.label);
            for c in &r.cells {
                out.push('\t');
                if let Some(v) = c.value {
                    out.push_str(&crate::fmt::round_display(v, 2).to_string());
                }
            }
            out.push('\n');
        }
        out
    }
}

pub(crate) fn col_title(s: NaiveDate, e: NaiveDate, columns: Columns) -> String {
    match columns {
        Columns::Month => s.format("%b %Y").to_string(),
        Columns::Quarter => format!("Q{} {}", (s.month() - 1) / 3 + 1, s.year()),
        Columns::Year => s.year().to_string(),
        Columns::Total => {
            if s.year() == e.year() {
                format!("{} – {}", fmt::date_short(s), fmt::date_short(e))
            } else {
                format!("{} – {}", fmt::month(s), fmt::month(e))
            }
        }
    }
}

/// The most columns a split report shows.
pub(crate) const MAX_COLUMNS: i64 = ledger_store::ops::MAX_REPORT_COLUMNS;

/// How many columns splitting `s..=e` by `columns` makes, when that is
/// more than [`MAX_COLUMNS`]; counted from the months, before building
/// any (a range across chrono's calendar is millions of months).
pub(crate) fn too_many_columns(s: NaiveDate, e: NaiveDate, columns: Columns) -> Option<i64> {
    let per = match columns {
        Columns::Total => return None,
        Columns::Month => 1,
        Columns::Quarter => 3,
        Columns::Year => 12,
    };
    // The count books.show refuses past, so the two never disagree.
    let n = ledger_store::ops::report_columns(s, e, per);
    (n > MAX_COLUMNS).then_some(n)
}

/// The column ranges for a range and split (with the prior period second
/// when comparing a single column).
pub(crate) fn column_ranges(st: &Setup, b: &Books) -> Vec<(NaiveDate, NaiveDate, String)> {
    let (s, e) = st.range.dates(b);
    let split = match st.columns {
        Columns::Total => None,
        Columns::Month => Some(Interval::Month),
        Columns::Quarter => Some(Interval::Quarter),
        Columns::Year => Some(Interval::Year),
    };
    match split {
        None => {
            let mut v = vec![(s, e, col_title(s, e, Columns::Total))];
            if let Some((ps, pe)) = prior(st, s, e) {
                v.push((ps, pe, col_title(ps, pe, Columns::Total)));
                // Same days a year apart read the same: say which year.
                if v[0].2 == v[1].2 {
                    v[0].2 = format!("{}, {}", v[0].2, e.year());
                    v[1].2 = format!("{}, {}", v[1].2, pe.year());
                }
            }
            v
        }
        Some(i) => intervals(s, e, i)
            .into_iter()
            .map(|(a, z)| (a, z, col_title(a, z, st.columns)))
            .collect(),
    }
}

/// The period compared against, if any: None too when it falls before
/// chrono's first day (a range from the books' first entry, which an
/// earlier version may have dated there: BS-entry-4).
pub(crate) fn prior(st: &Setup, s: NaiveDate, e: NaiveDate) -> Option<(NaiveDate, NaiveDate)> {
    match st.compare {
        Compare::None => None,
        Compare::PriorYear => Some((
            s.checked_sub_months(Months::new(12))?,
            e.checked_sub_months(Months::new(12))?,
        )),
        Compare::PriorPeriod => {
            let days = (e - s).num_days() + 1;
            let pe = s.checked_sub_days(Days::new(1))?;
            Some((pe.checked_sub_days(Days::new(days as u64 - 1))?, pe))
        }
    }
}

pub(crate) type Cols = [(NaiveDate, NaiveDate, String)];

// ----------------------------------------------------------------------
// Builders.

pub(crate) fn pnl(b: &Books, cols: &Cols, total: bool) -> Table {
    let mut cols = cols.to_vec();
    if total && cols.len() > 1 {
        cols.push((cols[0].0, cols[cols.len() - 1].1, "Total".into()));
    }
    let stmts: Vec<_> = cols
        .iter()
        .map(|(s, e, _)| profit_and_loss_for_period(&b.ledger, *s, *e, None).ok())
        .collect();
    let mut t = Table::new(cols.iter().map(|c| c.2.clone()).collect());
    let section = |t: &mut Table,
                   title: &str,
                   pick: &dyn Fn(
        &ledger_core::ProfitAndLossStatement,
    ) -> &Vec<ledger_core::StatementLine>,
                   total_label: &str| {
        let mut accounts: BTreeMap<String, String> = BTreeMap::new();
        for s in stmts.iter().flatten() {
            for l in pick(s) {
                accounts.insert(l.code.clone(), l.name.clone());
            }
        }
        t.section(title);
        let mut totals = vec![Decimal::ZERO; cols.len()];
        for (code, name) in &accounts {
            let id = b.ledger.chart().find_by_code(code).map(|a| a.id);
            let cells = cols
                .iter()
                .zip(&stmts)
                .enumerate()
                .map(|(i, ((s, e, _), st))| {
                    let v = st
                        .as_ref()
                        .and_then(|st| pick(st).iter().find(|l| &l.code == code))
                        .map(|l| l.amount)
                        .unwrap_or_default();
                    totals[i] = add_in_range(totals[i], v);
                    Cell {
                        value: Some(v),
                        drill: id.map(|account| Drill {
                            account,
                            start: *s,
                            end: *e,
                        }),
                    }
                })
                .collect();
            t.row(Kind::Line, format!("{code} {name}"), cells);
        }
        t.row(
            Kind::Subtotal,
            total_label,
            totals.iter().map(|v| Cell::of(*v)).collect(),
        );
        totals
    };
    let rev = section(&mut t, "Income", &|s| &s.revenue, "Total income");
    let exp = section(&mut t, "Expenses", &|s| &s.expenses, "Total expenses");
    t.row(
        Kind::Grand,
        "Net income",
        rev.iter()
            .zip(&exp)
            .map(|(r, e)| Cell::of(sub_in_range(*r, *e)))
            .collect(),
    );
    t
}

pub(crate) fn balance_sheet(b: &Books, dates: &[(NaiveDate, String)]) -> Table {
    let stmts: Vec<_> = dates
        .iter()
        .map(|(d, _)| balance_sheet_as_of(&b.ledger, *d).ok())
        .collect();
    let start = b.kpis.first_entry.unwrap_or(b.today);
    let mut t = Table::new(dates.iter().map(|d| d.1.clone()).collect());
    let section = |t: &mut Table,
                   title: &str,
                   pick: &dyn Fn(
        &ledger_core::BalanceSheetStatement,
    ) -> &Vec<ledger_core::StatementLine>| {
        let mut accounts: BTreeMap<String, String> = BTreeMap::new();
        for s in stmts.iter().flatten() {
            for l in pick(s) {
                accounts.insert(l.code.clone(), l.name.clone());
            }
        }
        t.section(title);
        for (code, name) in &accounts {
            let id = b.ledger.chart().find_by_code(code).map(|a| a.id);
            let cells = dates
                .iter()
                .zip(&stmts)
                .map(|((d, _), st)| Cell {
                    value: Some(
                        st.as_ref()
                            .and_then(|st| pick(st).iter().find(|l| &l.code == code))
                            .map(|l| l.amount)
                            .unwrap_or_default(),
                    ),
                    drill: id.map(|account| Drill {
                        account,
                        start: start.min(*d),
                        end: *d,
                    }),
                })
                .collect();
            t.row(Kind::Line, format!("{code} {name}"), cells);
        }
    };
    let total = |f: &dyn Fn(&ledger_core::BalanceSheetStatement) -> Decimal| -> Vec<Cell> {
        stmts
            .iter()
            .map(|s| Cell {
                value: s.as_ref().map(f),
                drill: None,
            })
            .collect()
    };
    section(&mut t, "Assets", &|s| &s.assets);
    t.row(Kind::Subtotal, "Total assets", total(&|s| s.total_assets));
    section(&mut t, "Liabilities", &|s| &s.liabilities);
    t.row(
        Kind::Subtotal,
        "Total liabilities",
        total(&|s| s.total_liabilities),
    );
    section(&mut t, "Equity", &|s| &s.equity);
    t.row(
        Kind::Line,
        "Net income not yet closed",
        total(&|s| s.current_earnings),
    );
    t.row(Kind::Subtotal, "Total equity", total(&|s| s.total_equity));
    t.row(
        Kind::Grand,
        "Total liabilities and equity",
        total(&|s| add_in_range(s.total_liabilities, s.total_equity)),
    );
    if stmts
        .iter()
        .flatten()
        .all(|s| s.total_assets == add_in_range(s.total_liabilities, s.total_equity))
    {
        t.note(format!(
            "{} Assets equal liabilities plus equity in every column.",
            icon::CHECK
        ));
    }
    t
}

/// One row of the cash flow table, keyed across its columns: (key, label,
/// amount, the account it drills to).
type KeyedRow = (String, String, Decimal, Option<String>);

/// The statement of cash flows, one column per range: the server's own
/// statement (ledger_package::cash_flow_for, the roles and members from
/// the books' settings, refused alike), laid out as printed (D-35):
/// operating by ASC 230-10-45-25 class; investing and financing by kind,
/// each transaction listed under its kind; then net income reconciled to
/// operating cash and the noncash investing and financing activities.
pub(crate) fn cash_flow_table(b: &Books, cols: &Cols, total: bool) -> Table {
    use ledger_core::{CashFlowSection, ReconcilingKind};
    let mut cols = cols.to_vec();
    if total && cols.len() > 1 {
        cols.push((cols[0].0, cols[cols.len() - 1].1, "Total".into()));
    }
    let settings = ledger_package::Settings {
        company: &b.settings.company,
        cash_accounts: &b.settings.cash_accounts,
        financing_accounts: &b.settings.financing_accounts,
        investing_accounts: &b.settings.investing_accounts,
    };
    let stmts: Vec<Result<ledger_core::CashFlowStatement, String>> = cols
        .iter()
        .map(|(s, e, _)| {
            ledger_package::cash_flow_for(
                &b.ledger,
                &settings,
                Some(&s.to_string()),
                Some(&e.to_string()),
                &[],
                &[],
                &[],
                b.today,
            )
        })
        .collect();
    let mut t = Table::new(cols.iter().map(|c| c.2.clone()).collect());
    // A cell per column; blank where the statement was refused.
    let val = |f: &dyn Fn(&ledger_core::CashFlowStatement) -> Decimal| -> Vec<Cell> {
        stmts
            .iter()
            .map(|s| Cell {
                value: s.as_ref().ok().map(f),
                drill: None,
            })
            .collect()
    };
    // Rows keyed across the columns, in first-seen order.
    let keyed = |t: &mut Table,
                 kind: Kind,
                 rows: &dyn Fn(&ledger_core::CashFlowStatement) -> Vec<KeyedRow>| {
        let mut order: Vec<(String, String, Option<String>)> = Vec::new();
        for s in stmts.iter().flatten() {
            for (key, label, _, account) in rows(s) {
                if !order.iter().any(|(k, _, _)| *k == key) {
                    order.push((key, label, account));
                }
            }
        }
        for (key, label, account) in order {
            let id = account
                .as_deref()
                .and_then(|c| b.ledger.chart().find_by_code(c))
                .map(|a| a.id);
            let cells = cols
                .iter()
                .zip(&stmts)
                .map(|((s, e, _), st)| Cell {
                    // Blank where the statement was refused, or the sum can't be
                    // computed exactly.
                    value: st.as_ref().ok().and_then(|st| {
                        ledger_core::kernel::total_of(
                            rows(st).into_iter().filter(|r| r.0 == key),
                            |r| r.2,
                        )
                    }),
                    drill: id.map(|account| Drill {
                        account,
                        start: *s,
                        end: *e,
                    }),
                })
                .collect();
            t.row(kind, label, cells);
        }
    };
    // The account a line drills to: its one account, if it has one.
    let one = |accounts: &[String]| match accounts {
        [a] => Some(a.clone()),
        _ => None,
    };

    t.section("Operating activities");
    keyed(&mut t, Kind::Line, &|s| {
        s.operating_by_class()
            .into_iter()
            .map(|(c, a)| (c.label().to_string(), c.label().to_string(), a, None))
            .collect()
    });
    t.row(
        Kind::Subtotal,
        "Net cash from operating activities",
        val(&|s| s.cash_from_operations),
    );
    for (sec, title, subtotal) in [
        (
            CashFlowSection::Investing,
            "Investing activities",
            "Net cash from investing activities",
        ),
        (
            CashFlowSection::Financing,
            "Financing activities",
            "Net cash from financing activities",
        ),
    ] {
        t.section(title);
        // Each kind with its total (D-35), then its transactions listed
        // under it.
        let mut kinds: Vec<String> = Vec::new();
        for st in stmts.iter().flatten() {
            for k in st.kinds(sec) {
                if !kinds.contains(&k.kind) {
                    kinds.push(k.kind);
                }
            }
        }
        for kind in kinds {
            keyed(&mut t, Kind::Line, &|s| {
                s.kinds(sec)
                    .into_iter()
                    .filter(|k| k.kind == kind)
                    .map(|k| (k.kind.clone(), k.kind, k.amount, None))
                    .collect()
            });
            keyed(&mut t, Kind::Detail, &|s| {
                s.lines(sec)
                    .iter()
                    .filter(|l| l.kind == kind)
                    .map(|l| (l.label.clone(), l.label.clone(), l.amount, one(&l.accounts)))
                    .collect()
            });
        }
        t.row(Kind::Subtotal, subtotal, val(&|s| s.total(sec)));
    }
    t.row(
        Kind::Grand,
        "Net change in cash",
        val(&|s| s.net_change_in_cash),
    );
    t.row(Kind::Line, "Cash at beginning", val(&|s| s.cash_beginning));
    t.row(Kind::Line, "Cash at end", val(&|s| s.cash_ending));

    t.section("Reconciliation of net income to operating cash");
    t.row(
        Kind::Line,
        "Net income (loss)",
        val(&|s| s.operating_reconciliation.net_income),
    );
    // A balance's change is keyed by its account (review item 17): one
    // row across the columns, whichever way it moved in each.
    keyed(&mut t, Kind::Line, &|s| {
        s.operating_reconciliation
            .lines
            .iter()
            .map(|l| match (&l.kind, &l.account) {
                (ReconcilingKind::OperatingBalanceChange, Some(code)) => {
                    let liability = b
                        .ledger
                        .chart()
                        .find_by_code(code)
                        .is_some_and(|a| a.account_type != AccountType::Asset);
                    let name = b
                        .ledger
                        .chart()
                        .find_by_code(code)
                        .map_or(code.clone(), |a| format!("{} {}", a.code, a.name));
                    let label = if liability {
                        format!("Increase (decrease) in {name}")
                    } else {
                        format!("(Increase) decrease in {name}")
                    };
                    (
                        format!("change {code}"),
                        label,
                        l.amount,
                        Some(code.clone()),
                    )
                }
                _ => (
                    l.label.clone(),
                    l.label.clone(),
                    l.amount,
                    l.account.clone(),
                ),
            })
            .collect()
    });
    t.row(
        Kind::Subtotal,
        "Net cash from operating activities",
        val(&|s| s.operating_reconciliation.net_cash_from_operating),
    );

    t.section("Noncash investing and financing activities");
    let any = stmts
        .iter()
        .flatten()
        .any(|s| !s.noncash_disclosures.is_empty());
    if any {
        keyed(&mut t, Kind::Line, &|s| {
            s.noncash_disclosures
                .iter()
                .map(|n| (n.label.clone(), n.label.clone(), n.amount, None))
                .collect()
        });
    } else {
        t.note("None");
    }

    let mut notes: Vec<String> = Vec::new();
    for st in &stmts {
        let note = match st {
            Err(why) => format!("This statement can't be shown: {why}."),
            Ok(s) => {
                for w in &s.warnings {
                    let n = format!("Note: {}", w.message);
                    if !notes.contains(&n) {
                        notes.push(n);
                    }
                }
                continue;
            }
        };
        if !notes.contains(&note) {
            notes.push(note);
        }
    }
    for n in notes {
        t.note(n);
    }
    if cols.len() > 1 {
        t.note(
            "An entry and its reversal in the same column drop out of it; in different columns each shows, and the Total nets them.",
        );
    }
    let names: Vec<String> = b
        .settings
        .cash_accounts
        .iter()
        .map(|code| {
            b.ledger
                .chart()
                .find_by_code(code)
                .map_or(code.clone(), |a| format!("{} {}", a.code, a.name))
        })
        .collect();
    if !names.is_empty() {
        t.note(format!("Cash accounts: {}.", names.join(", ")));
    }
    t
}

pub(crate) fn trial_balance(b: &Books, as_of: NaiveDate) -> Table {
    let tb = trial_balance_as_of(&b.ledger, as_of);
    let start = b.kpis.first_entry.unwrap_or(as_of).min(as_of);
    let mut t = Table::new(vec!["Debit".into(), "Credit".into()]);
    for l in &tb.lines {
        let id = b.ledger.chart().find_by_code(&l.code).map(|a| a.id);
        let d = id.map(|account| Drill {
            account,
            start,
            end: as_of,
        });
        let cell = |v: Decimal| Cell {
            value: (!v.is_zero()).then_some(v),
            drill: d,
        };
        t.row(
            Kind::Line,
            format!("{} {}", l.code, l.name),
            vec![cell(l.debit), cell(l.credit)],
        );
    }
    t.row(
        Kind::Grand,
        "Total",
        vec![Cell::of(tb.total_debits), Cell::of(tb.total_credits)],
    );
    if tb.total_debits == tb.total_credits {
        t.note(format!("{} Debits equal credits.", icon::CHECK));
    }
    t
}

pub(crate) fn owners_equity(b: &Books, s: NaiveDate, e: NaiveDate) -> Table {
    let company = &b.settings.company;
    let members: Vec<MemberCapital> = company
        .members
        .iter()
        .filter_map(|m| {
            Some(MemberCapital {
                name: m.name.clone(),
                capital_account: b.ledger.chart().find_by_code(&m.capital_account)?.id,
                distribution_account: m
                    .distribution_account
                    .as_deref()
                    .and_then(|c| b.ledger.chart().find_by_code(c))
                    .map(|a| a.id),
                share: m.share,
            })
        })
        .collect();
    if !members.is_empty()
        && let Ok(me) = members_equity(&b.ledger, s, e, &members)
    {
        let mut cols: Vec<String> = me.members.iter().map(|m| m.name.clone()).collect();
        cols.push("Total".into());
        let mut t = Table::new(cols);
        let all: Vec<&ledger_core::MemberEquityColumn> = me
            .members
            .iter()
            .chain(std::iter::once(&me.total))
            .collect();
        let row = |t: &mut Table,
                   kind,
                   label: &str,
                   f: &dyn Fn(&ledger_core::MemberEquityColumn) -> Decimal| {
            t.row(kind, label, all.iter().map(|m| Cell::of(f(m))).collect());
        };
        row(
            &mut t,
            Kind::Line,
            &match s.pred_opt() {
                Some(day_before) => format!("Balance, {}", fmt::date(day_before)),
                // Nothing is dated before chrono's first day.
                None => "Opening balance".into(),
            },
            &|m| m.beginning,
        );
        row(&mut t, Kind::Line, "Contributions", &|m| m.contributions);
        row(&mut t, Kind::Line, "Share of net income", &|m| m.net_income);
        row(&mut t, Kind::Line, "Distributions", &|m| {
            neg(m.distributions)
        });
        row(&mut t, Kind::Line, "Other", &|m| m.other);
        row(
            &mut t,
            Kind::Grand,
            &format!("Balance, {}", fmt::date(e)),
            &|m| m.ending,
        );
        let shares: Vec<String> = members
            .iter()
            .map(|m| {
                format!(
                    "{} {}%",
                    m.name,
                    Amount::checked_mul_rounded(m.share, Decimal::from(100))
                        .expect("a member's share is at most one, so a hundred times it fits")
                        .normalize()
                )
            })
            .collect();
        t.note(format!("Ownership: {}.", shares.join(", ")));
        return t;
    }
    // Single owner or a corporation: every equity account's movement.
    let mut t = Table::new(vec!["Beginning".into(), "Change".into(), "Ending".into()]);
    let eq: Vec<AccountId> =
        ledger_core::analysis::accounts_of_type(&b.ledger, &[AccountType::Equity]);
    let (mut tb, mut te) = (Decimal::ZERO, Decimal::ZERO);
    for a in eq {
        // Nothing is dated before chrono's first day: nothing to begin with.
        let begin = s.pred_opt().map_or(Decimal::ZERO, |d| b.balance_on(a, d));
        let end = b.balance_on(a, e);
        tb = add_in_range(tb, begin);
        te = add_in_range(te, end);
        let d = Some(Drill {
            account: a,
            start: s,
            end: e,
        });
        t.row(
            Kind::Line,
            b.account_label(a),
            vec![
                Cell::of(begin),
                Cell {
                    value: Some(sub_in_range(end, begin)),
                    drill: d,
                },
                Cell::of(end),
            ],
        );
    }
    let ni_begin = s
        .pred_opt()
        .and_then(|d| balance_sheet_as_of(&b.ledger, d).ok())
        .map(|bs| bs.current_earnings)
        .unwrap_or_default();
    let ni_end = balance_sheet_as_of(&b.ledger, e)
        .map(|bs| bs.current_earnings)
        .unwrap_or_default();
    t.row(
        Kind::Line,
        "Net income not yet closed",
        vec![
            Cell::of(ni_begin),
            Cell::of(sub_in_range(ni_end, ni_begin)),
            Cell::of(ni_end),
        ],
    );
    t.row(
        Kind::Grand,
        "Total equity",
        vec![
            Cell::of(add_in_range(tb, ni_begin)),
            Cell::of(sub_in_range(
                sub_in_range(add_in_range(te, ni_end), tb),
                ni_begin,
            )),
            Cell::of(add_in_range(te, ni_end)),
        ],
    );
    t
}

pub(crate) fn tax(b: &Books, s: NaiveDate, e: NaiveDate) -> Table {
    let mut t = Table::new(vec!["Book".into(), "Tax".into()]);
    let Ok(ts) = tax_summary(&b.ledger, s, e, b.settings.company.tax_form) else {
        return t;
    };
    let sec = |t: &mut Table, title: &str, lines: &[ledger_core::TaxSummaryLine]| {
        if lines.is_empty() {
            return;
        }
        t.section(title);
        for l in lines {
            t.rows.push(Row {
                kind: Kind::Line,
                label: l.label.clone(),
                detail: l.accounts.join(", "),
                cells: vec![Cell::of(l.book), Cell::of(l.tax)],
            });
        }
    };
    sec(&mut t, "Income", &ts.income);
    sec(&mut t, "Cost of goods sold", &ts.cost_of_goods);
    sec(&mut t, "Deductions", &ts.deductions);
    let net = if ts.uncategorized.is_empty() {
        "Net"
    } else {
        "Net of categorized accounts"
    };
    t.row(
        Kind::Grand,
        net,
        vec![Cell::of(ts.book_net()), Cell::of(ts.tax_net())],
    );
    if !ts.separately_stated.is_empty() {
        sec(
            &mut t,
            "Separately stated to owners (Schedule K)",
            &ts.separately_stated,
        );
    }
    // Book amounts only: Form 4797 figures the tax gain from the tax
    // basis, and its split decides the line (ledger_core::tax).
    if !ts.form_4797.is_empty() {
        t.section("Gains and losses on business property (Form 4797)");
        for l in &ts.form_4797 {
            t.rows.push(Row {
                kind: Kind::Line,
                label: l.label.clone(),
                detail: l.accounts.join(", "),
                cells: vec![Cell::of(l.book), Cell::none()],
            });
        }
    }
    if !ts.uncategorized.is_empty() {
        t.section("Not categorized");
        for u in &ts.uncategorized {
            let id = u
                .account
                .split_whitespace()
                .next()
                .and_then(|c| b.ledger.chart().find_by_code(c))
                .map(|a| a.id);
            t.row(
                Kind::Line,
                &u.account,
                vec![
                    Cell {
                        value: Some(u.book),
                        drill: id.map(|account| Drill {
                            account,
                            start: s,
                            end: e,
                        }),
                    },
                    Cell::none(),
                ],
            );
        }
    }
    let form = ts.form.map(fmt::tax_form).unwrap_or("not set");
    t.note(format!("Return: {form}. Deductible percentages applied (meals 50%, penalties 0%). A worksheet for the CPA, not a filing."));
    if !ts.form_4797.is_empty() {
        t.note("Gains and losses on business property are book amounts, in no total: the CPA figures them on Form 4797.");
    }
    t
}

/// A report the books can't compute (BS-entry-4: books an earlier
/// version wrote may hold amounts past exact arithmetic): no figures, and a
/// note saying why, never a guess.
pub(crate) fn cant_compute(mut t: Table, why: &ledger_core::LedgerError) -> Table {
    t.note(format!(
        "This report can't be computed: {why}. Ask your assistant to find the record behind it."
    ));
    t
}

pub(crate) fn aging(
    rows: Result<Vec<ledger_core::AgingRow>, ledger_core::LedgerError>,
    as_of: NaiveDate,
) -> Table {
    let mut t = Table::new(vec![
        "Current".into(),
        "1–30".into(),
        "31–60".into(),
        "61–90".into(),
        "Over 90".into(),
        "Total".into(),
    ]);
    let rows = match rows {
        Ok(rows) => rows,
        Err(e) => return cant_compute(t, &e),
    };
    let too_large = || ledger_core::LedgerError::TooLargeToCompute("the aging's totals".into());
    let mut tot = [Decimal::ZERO; 6];
    for r in &rows {
        let total = match r.total() {
            Ok(total) => total,
            Err(e) => return cant_compute(t, &e),
        };
        let v = [
            r.current,
            r.days_30,
            r.days_60,
            r.days_90,
            r.days_90_plus,
            total,
        ];
        for (i, x) in v.iter().enumerate() {
            match Amount::checked_add(tot[i], *x) {
                Some(sum) => tot[i] = sum,
                None => return cant_compute(t, &too_large()),
            }
        }
        t.row(
            Kind::Line,
            &r.name,
            v.iter()
                .map(|x| Cell {
                    value: (!x.is_zero()).then_some(*x),
                    drill: None,
                })
                .collect(),
        );
    }
    t.row(
        Kind::Grand,
        "Total",
        tot.iter().map(|x| Cell::of(*x)).collect(),
    );
    t.note(format!("Days past due as of {}.", fmt::date(as_of)));
    t
}

/// The fixed asset register on `as_of`: ledger-core's
/// `fixed_asset_register`, laid out, with its reconciliation to the
/// general ledger and what that says (the Assets page's notices). The
/// book figures in the Assets page's order (cost, posted, book value =
/// cost less posted, then the schedule's figure); beside them each
/// asset's tax figures at contribution, the register row's own: §723
/// basis, depreciable basis and §704(c) built-in gain (loss), with its
/// rule (and citation), value at contribution, method and, for a built-in
/// loss, the IRC §704(c)(1)(C) note in the detail; the totals are the
/// register's.
pub(crate) fn asset_register(b: &Books, as_of: NaiveDate) -> Table {
    let mut t = Table::new(vec![
        "Cost".into(),
        "Posted".into(),
        "Book value".into(),
        "Scheduled".into(),
        // Short enough for the columns: the note says what each is.
        "§723 basis".into(),
        "Depr. basis".into(),
        "Built-in gain".into(),
    ]);
    let r = match b.asset_register(as_of) {
        Ok(r) => r,
        Err(e) => return cant_compute(t, &e),
    };
    if r.rows.is_empty() {
        t.note(format!(
            "No fixed asset was acquired by {}.",
            fmt::date(as_of)
        ));
        return t;
    }
    t.section("Assets");
    for x in &r.rows {
        let label = match &x.tag {
            Some(tag) => format!("{tag} · {}", x.description),
            None => format!("{} (no tag)", x.description),
        };
        let mut detail = Vec::new();
        if let Some(s) = &x.serial {
            detail.push(format!("serial {s}"));
        }
        if x.acquired_date != x.in_service_date {
            detail.push(format!("acquired {}", fmt::date(x.acquired_date)));
        }
        detail.push(format!("in service {}", fmt::date(x.in_service_date)));
        detail.push(fmt::count(x.useful_life_months as usize, "month", "months"));
        if !x.salvage.is_zero() {
            detail.push(format!("salvage {}", fmt::dollars(x.salvage)));
        }
        let tax = crate::pages::assets::TaxFacts::of_row(x);
        detail.push(match tax.rule {
            Some(rule) => format!(
                "tax basis: {}",
                ledger_import::asset_register::rule_cited(rule)
            ),
            None => "tax basis not recorded".into(),
        });
        if let Some(v) = tax.fmv_at_contribution {
            detail.push(if tax.fmv_recorded {
                format!("value at contribution {}", fmt::dollars(v))
            } else {
                format!(
                    "value at contribution {} (the book cost: not recorded)",
                    fmt::dollars(v)
                )
            });
        }
        if let Some(m) = tax.sec704c_method {
            detail.push(format!(
                "§704(c) method: {}",
                ledger_import::asset_register::method_cited(m)
            ));
        }
        if tax.built_in_gain_704c.is_some_and(|g| g < Decimal::ZERO) {
            detail.push(
                "a built-in loss counts only for the contributing member (IRC §704(c)(1)(C))"
                    .into(),
            );
        }
        let opt = |v: Option<Decimal>| Cell {
            value: v,
            drill: None,
        };
        let cells = match x.disposed {
            Some(_) => {
                detail.push(format!(
                    "{}; cost {}",
                    crate::pages::assets::status_text(x.disposed),
                    fmt::dollars(x.cost)
                ));
                vec![Cell::none(); 7]
            }
            None => vec![
                Cell::of(x.cost),
                Cell::of(x.accumulated_posted),
                Cell::of(x.book_value),
                Cell::of(x.accumulated_scheduled),
                opt(tax.tax_basis_723),
                opt(tax.depreciable_basis),
                opt(tax.built_in_gain_704c),
            ],
        };
        t.rows.push(Row {
            kind: Kind::Line,
            label,
            detail: detail.join(" · "),
            cells,
        });
    }
    t.row(
        Kind::Grand,
        "Total held",
        vec![
            Cell::of(r.total_cost),
            Cell::of(r.total_accumulated_posted),
            Cell::of(r.total_book_value),
            Cell::of(r.total_accumulated_scheduled),
            Cell::of(r.total_tax_basis_723),
            Cell::of(r.total_depreciable_basis),
            Cell::none(),
        ],
    );
    t.section("Reconciliation to the books");
    let start = b.kpis.first_entry.unwrap_or(as_of).min(as_of);
    let held: Vec<_> = r
        .rows
        .iter()
        .filter_map(|x| b.ledger.get_asset(x.asset_id))
        .collect();
    // One account behind a figure drills down to it.
    let only = |ids: Vec<AccountId>| -> Option<Drill> {
        let mut ids = ids;
        ids.sort_unstable();
        ids.dedup();
        (ids.len() == 1).then(|| Drill {
            account: ids[0],
            start,
            end: as_of,
        })
    };
    let cost_drill = only(held.iter().map(|a| a.cost_account).collect());
    let accum_drill = only(held.iter().map(|a| a.accum_depr_account).collect());
    t.row(
        Kind::Line,
        "In the books",
        vec![
            Cell {
                value: Some(r.ledger_cost),
                drill: cost_drill,
            },
            Cell {
                value: Some(r.ledger_accumulated),
                drill: accum_drill,
            },
            Cell::of(sub_in_range(r.ledger_cost, r.ledger_accumulated)),
            Cell {
                value: Some(r.ledger_accumulated),
                drill: accum_drill,
            },
            Cell::none(),
            Cell::none(),
            Cell::none(),
        ],
    );
    t.row(
        Kind::Subtotal,
        "Register less books",
        vec![
            Cell::of(neg(r.unregistered_cost())),
            Cell::of(neg(r.unattributed_accumulated())),
            Cell::of(sub_in_range(
                r.total_book_value,
                sub_in_range(r.ledger_cost, r.ledger_accumulated),
            )),
            Cell::of(r.unposted_depreciation()),
            Cell::none(),
            Cell::none(),
            Cell::none(),
        ],
    );
    for n in crate::pages::assets::notices(b, &r) {
        t.note(n.text);
    }
    t.note(
        "Book value is cost less the depreciation posted (what the books carry); scheduled is what the schedule says is due by the date. Cost is what the company paid or, for a member's contribution, its fair market value then; the tax figures follow its rule and can differ: the §723 basis is the member's adjusted basis (IRC §723), the depreciable basis (Depr. basis) what tax depreciation starts from, and the built-in gain, a loss in parentheses, the value less the §723 basis (IRC §704(c)). The tax figures are at contribution or purchase; tax depreciation is the CPA's.",
    );
    t
}

/// The general ledger as a table for the PDF: each account a section, a
/// line per posting (date, entry, description, the other side), its
/// beginning balance, and totals with the ending balance.
pub(crate) fn gl_table(g: &ledger_core::reports::GeneralLedger) -> Table {
    let mut t = Table::new(vec!["Debit".into(), "Credit".into(), "Balance".into()]);
    let amt = |v: Decimal| {
        if v.is_zero() {
            Cell::none()
        } else {
            Cell::of(v)
        }
    };
    for a in g
        .accounts
        .iter()
        .filter(|a| !a.postings.is_empty() || !a.beginning_balance.is_zero())
    {
        t.section(&format!("{} {}", a.code, a.name));
        t.row(
            Kind::Line,
            "Beginning balance",
            vec![Cell::none(), Cell::none(), Cell::of(a.beginning_balance)],
        );
        for post in &a.postings {
            t.row(
                Kind::Line,
                format!(
                    "{} · #{} · {} · {}",
                    fmt::date_short(post.date),
                    post.entry_id,
                    post.description,
                    post.split
                ),
                vec![amt(post.debit), amt(post.credit), Cell::of(post.balance)],
            );
        }
        t.row(
            Kind::Subtotal,
            "Totals and ending balance",
            vec![
                Cell::of(a.total_debits),
                Cell::of(a.total_credits),
                Cell::of(a.ending_balance),
            ],
        );
    }
    t
}

/// A 1099 decision in the viewer's words: "1099-NEC", "Not reportable: a
/// corporation (by name)", "Undecided".
pub fn decision_text(d: &ledger_core::Decision1099) -> String {
    match d {
        ledger_core::Decision1099::Undetermined => "Undecided".into(),
        ledger_core::Decision1099::Files(f) => f.label().into(),
        ledger_core::Decision1099::NotReportable { kind, reason } => {
            format!("Not reportable: {} ({reason})", kind.label())
        }
    }
}

/// A worksheet line's 1099 decisions in words, each change with its date.
pub(crate) fn decisions_text(l: &ledger_package::Vendor1099WorksheetLine) -> String {
    if l.decisions.is_empty() {
        return decision_text(&ledger_core::Decision1099::Undetermined);
    }
    l.decisions
        .iter()
        .enumerate()
        .map(|(i, d)| match d.effective {
            Some(e) if i > 0 => format!("from {}: {}", fmt::date(e), decision_text(&d.decision)),
            _ => decision_text(&d.decision),
        })
        .collect::<Vec<_>>()
        .join(" → ")
}

/// The reports, grouped as the side list shows them.
pub const GROUPS: [(&str, &[ReportKind]); 3] = [
    (
        "Statements",
        &[
            ReportKind::ProfitAndLoss,
            ReportKind::BalanceSheet,
            ReportKind::CashFlow,
            ReportKind::MembersEquity,
        ],
    ),
    (
        "Ledgers",
        &[
            ReportKind::TrialBalance,
            ReportKind::GeneralLedger,
            ReportKind::FixedAssetRegister,
        ],
    ),
    (
        "Tax and aging",
        &[
            ReportKind::TaxSummary,
            ReportKind::Vendor1099,
            ReportKind::ArAging,
            ReportKind::ApAging,
        ],
    ),
];

/// Which controls a report takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Controls {
    /// Split into months, quarters or years.
    pub splittable: bool,
    /// The comparison picker shows (a comparable report, not split).
    pub comparable: bool,
    /// A balance as of the range's last day, not a period.
    pub point_in_time: bool,
}

/// The controls `kind` takes, set as `setup` is.
pub fn controls(kind: ReportKind, setup: &Setup) -> Controls {
    let splittable = matches!(
        kind,
        ReportKind::ProfitAndLoss | ReportKind::BalanceSheet | ReportKind::CashFlow
    );
    let comparable = matches!(
        kind,
        ReportKind::ProfitAndLoss
            | ReportKind::BalanceSheet
            | ReportKind::CashFlow
            | ReportKind::TaxSummary
    ) && (setup.columns == Columns::Total || !splittable);
    let point_in_time = matches!(
        kind,
        ReportKind::TrialBalance
            | ReportKind::ArAging
            | ReportKind::ApAging
            | ReportKind::FixedAssetRegister
    ) || (kind == ReportKind::BalanceSheet && setup.columns == Columns::Total);
    Controls {
        splittable,
        comparable,
        point_in_time,
    }
}

/// What a report's body is.
pub(crate) enum Body {
    /// A statement table.
    Table(Table),
    /// The general ledger, by account (its PDF is [`gl_table`]).
    Ledger(ledger_core::reports::GeneralLedger),
    /// The 1099 worksheet: its lead, the table, its notes.
    Vendor1099 {
        lead: String,
        table: Table,
        notes: Vec<String>,
    },
    /// No report, and why, in the engine's words.
    Refused(String),
}

/// A report as the page draws it.
pub(crate) struct Built {
    pub(crate) title: &'static str,
    /// "As of …" or "start – end".
    pub(crate) subtitle: String,
    pub(crate) start: NaiveDate,
    pub(crate) end: NaiveDate,
    pub(crate) body: Body,
    pub(crate) pdf: PdfInfo,
}

impl Built {
    /// The table its PDF and spreadsheet copy are made from (the GPUI
    /// page's; egui's draws each body itself).
    #[cfg_attr(not(feature = "gpui-ui"), allow(dead_code))]
    pub(crate) fn table(&self) -> Option<Table> {
        match &self.body {
            Body::Table(t) | Body::Vendor1099 { table: t, .. } => Some(t.clone()),
            Body::Ledger(g) => Some(gl_table(g)),
            Body::Refused(_) => None,
        }
    }
}

/// Build `kind` as `setup` asks, from the books (egui's report body, now
/// shared): the split is dropped past [`MAX_COLUMNS`] with a note, the
/// comparison where the report takes none.
pub(crate) fn build(b: &Books, kind: ReportKind, setup: &Setup) -> Built {
    let c = controls(kind, setup);
    let (s, e) = setup.range.dates(b);
    let split_note = c
        .splittable
        .then(|| too_many_columns(s, e, setup.columns))
        .flatten()
        .map(|n| {
            format!(
                "Split {} ways ({n} columns); more than {MAX_COLUMNS} can't be shown, so this is the total. Choose a shorter range to split it.",
                fmt::words(&format!("{:?}", setup.columns)).to_lowercase()
            )
        });
    let state = Setup {
        range: setup.range,
        columns: if c.splittable && split_note.is_none() {
            setup.columns
        } else {
            Columns::Total
        },
        compare: if c.comparable {
            setup.compare
        } else {
            Compare::None
        },
    };
    let cols = column_ranges(&state, b);
    let compare = state.compare != Compare::None;
    let subtitle = if c.point_in_time {
        format!("As of {}", fmt::date(e))
    } else {
        format!("{} – {}", fmt::date(s), fmt::date(e))
    };
    let mut pdf = PdfInfo::new(b, kind.title(), &subtitle);
    let body = match kind {
        ReportKind::ProfitAndLoss => {
            let mut t = pnl(b, &cols, state.columns != Columns::Total);
            if compare {
                t.add_change();
            } else if cols.len() == 1 {
                t.add_share_of_income();
            }
            Body::Table(t)
        }
        ReportKind::BalanceSheet => {
            let dates: Vec<(NaiveDate, String)> = if state.columns == Columns::Total {
                cols.iter()
                    .map(|(_, e, _)| (*e, format!("As of {}", fmt::date_short(*e))))
                    .collect()
            } else {
                cols.iter()
                    .map(|(_, e, title)| (*e, title.clone()))
                    .collect()
            };
            let mut t = balance_sheet(b, &dates);
            if compare {
                t.add_change();
            }
            Body::Table(t)
        }
        ReportKind::CashFlow => {
            let mut t = cash_flow_table(b, &cols, state.columns != Columns::Total);
            if compare {
                t.add_change();
            }
            Body::Table(t)
        }
        ReportKind::TrialBalance => Body::Table(trial_balance(b, e)),
        ReportKind::FixedAssetRegister => Body::Table(asset_register(b, e)),
        ReportKind::MembersEquity => Body::Table(owners_equity(b, s, e)),
        ReportKind::TaxSummary => {
            let mut t = tax(b, s, e);
            if compare && let Some((ps, pe)) = prior(&state, s, e) {
                t = tax_compared(&t, &tax(b, ps, pe), &cols);
            }
            Body::Table(t)
        }
        ReportKind::ArAging => Body::Table(aging(b.ledger.ar_aging(e), e)),
        ReportKind::ApAging => Body::Table(aging(b.ledger.ap_aging(e), e)),
        ReportKind::Vendor1099 => {
            pdf = PdfInfo::new(b, kind.title(), &format!("Calendar year {}", e.year()));
            vendor_1099(b, e.year())
        }
        ReportKind::GeneralLedger => match general_ledger(&b.ledger, s, e) {
            Ok(g) => Body::Ledger(g),
            Err(why) => Body::Refused(why.to_string()),
        },
    };
    let body = match (body, split_note) {
        (Body::Table(mut t), Some(n)) => {
            t.note(n);
            Body::Table(t)
        }
        (body, _) => body,
    };
    Built {
        title: kind.title(),
        subtitle,
        start: s,
        end: e,
        body,
        pdf,
    }
}

/// The tax summary now and in the prior period, side by side: the tax
/// column of each, then the change.
fn tax_compared(now: &Table, prev: &Table, cols: &Cols) -> Table {
    let mut m = Table::new(vec![
        cols[0].2.clone(),
        cols.get(1).map(|c| c.2.clone()).unwrap_or_default(),
    ]);
    for r in &now.rows {
        let other = prev
            .rows
            .iter()
            .find(|x| x.label == r.label && x.kind == r.kind)
            .and_then(|x| x.cells.get(1))
            .cloned()
            .unwrap_or(Cell::none());
        let cells = if r.cells.is_empty() {
            Vec::new()
        } else {
            vec![r.cells.get(1).cloned().unwrap_or(Cell::none()), other]
        };
        m.rows.push(Row {
            kind: r.kind,
            label: r.label.clone(),
            detail: r.detail.clone(),
            cells,
        });
    }
    m.add_change();
    m
}

/// The 1099 worksheet for calendar `year` (BS-1099-1): never a guessed
/// threshold or cash account, the engine's reason instead.
fn vendor_1099(b: &Books, year: i32) -> Body {
    let w = match b.vendor_1099_worksheet(year) {
        Ok(w) => w,
        Err(e) => return Body::Refused(e),
    };
    let lead = format!(
        "Calendar {year}. Threshold {} ($600 through 2025; $2,000 from 2026, indexed after). Counts what each vendor was paid by check, ACH, transfer or cash on entries tagged with it, under the 1099 decision in force on each payment's date. Card and payment-network payments are reported by the processor on Form 1099-K and don't count; what a member paid with no payment method recorded is undetermined until it is.",
        fmt::dollars(w.threshold)
    );
    let mut t = Table::new(vec![
        "Counts".into(),
        "Card or network".into(),
        "Undetermined".into(),
    ]);
    for v in &w.lines {
        let w9 = if v.tin_on_file {
            "W-9 on file"
        } else {
            "no W-9"
        };
        let status = match v.status {
            ledger_core::Status1099::Reportable if v.tin_on_file => "File a 1099",
            ledger_core::Status1099::Reportable => "File a 1099 · get a W-9 first",
            ledger_core::Status1099::UnderThreshold => "Under the threshold",
            ledger_core::Status1099::NotReportable => "No 1099",
            ledger_core::Status1099::Undetermined if v.decision_needed => {
                "Decide whether it gets a 1099"
            }
            ledger_core::Status1099::Undetermined => "Record how it was paid",
        };
        let mut detail = format!("{} · {w9} · {status}", decisions_text(v));
        if !v.not_reportable.is_zero() {
            detail.push_str(&format!(
                " · {} paid while not reportable",
                fmt::dollars(v.not_reportable)
            ));
        }
        t.rows.push(Row {
            kind: Kind::Line,
            label: v.name.clone(),
            detail,
            cells: vec![
                Cell::of(v.paid),
                Cell::of(v.excluded_card),
                Cell::of(v.undetermined),
            ],
        });
    }
    if w.lines.is_empty() {
        t.note("No vendors decided for a 1099 and none paid this year.");
    }
    Body::Vendor1099 {
        lead,
        table: t,
        notes: w.notes.clone(),
    }
}
