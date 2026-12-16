//! Resolve the destination offered by `books.show` without navigating.
//! The person chooses View to open it in the requesting company's tab.

use crate::books::Books;
use crate::nav::Route;
use crate::pages::accounts::RegisterRange;
use crate::pages::reports::{Columns, Compare, Range};

/// Where a target goes, and the page state it sets with it.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    /// The page.
    pub route: Route,
    /// An account's register range (an account target).
    pub account_range: Option<RegisterRange>,
    /// A report's columns, comparison and range (a report target).
    pub report: Option<(Columns, Compare, Range)>,
    /// The search text (a search target; the filters are cleared).
    pub search: Option<String>,
}

/// Resolve an assistant's suggestion against the current books.
///
/// ```text
/// GOAL: View opens the destination the assistant offered.
/// SOURCE: BS-period-3 (one default period; a start after the end is
///         refused, never swapped); WB-app-7 (opening a suggestion).
/// INVARIANTS:
///   1. A target's dates are taken as the server resolved them, an
///      omitted one (an earlier writer's) by the same rule
///      (Books::periods), never swapped, clamped or guessed.
///   2. A target the viewer can't honour (an unknown page, report,
///      split or comparison; text that isn't a date; a start after
///      the end; a record missing from the books) is
///      ignored whole: the page, range and split stay as they were.
/// ```
pub fn resolve(b: &Books, target: ledger_store::ops::ViewerTarget) -> Option<Shown> {
    let mut out = Shown {
        route: Route::Overview,
        account_range: None,
        report: None,
        search: None,
    };
    use crate::nav::ReportKind;
    use ledger_store::ops::ViewerTarget as T;
    // Some(None): omitted; None: text that isn't a date.
    let date = |s: &Option<String>| match s.as_deref() {
        None => Some(None),
        Some(d) => d.parse::<chrono::NaiveDate>().ok().map(Some),
    };
    let dates = |start: &Option<String>, end: &Option<String>| {
        b.periods().statement(date(start)?, date(end)?).ok()
    };
    let route = match target {
        T::Page { page } => match page.as_str() {
            "overview" => Route::Overview,
            "cash" => Route::Cash,
            "profit" => Route::Profit,
            "transactions" => Route::Transactions,
            "reports" => Route::Reports(ReportKind::ProfitAndLoss),
            "accounts" => Route::Accounts,
            "assets" => Route::Assets,
            "parties" => Route::Parties,
            "projects" => Route::Projects,
            "documents" => Route::Documents,
            "company" => Route::Company,
            "journal" => Route::Journal,
            _ => return None,
        },
        T::Entry { entry_id } => {
            b.entry(entry_id)?;
            Route::Entry(entry_id)
        }
        T::Account { code, start, end } => {
            let a = b.ledger.chart().find_by_code(&code)?;
            let (s, e) = dates(&start, &end)?;
            out.account_range = Some(if start.is_none() && end.is_none() {
                RegisterRange::Default
            } else {
                RegisterRange::Dates(s, e)
            });
            Route::Account(a.id)
        }
        T::Report {
            report,
            start,
            end,
            columns,
            compare,
        } => {
            let columns = match columns.as_deref() {
                None | Some("total") => Columns::Total,
                Some("month") => Columns::Month,
                Some("quarter") => Columns::Quarter,
                Some("year") => Columns::Year,
                Some(_) => return None,
            };
            let compare = match compare.as_deref() {
                None => Compare::None,
                Some("prior_period") => Compare::PriorPeriod,
                Some("prior_year") => Compare::PriorYear,
                Some(_) => return None,
            };
            let (s, e) = dates(&start, &end)?;
            let kind = match report.as_str() {
                "profit_and_loss" => ReportKind::ProfitAndLoss,
                "balance_sheet" => ReportKind::BalanceSheet,
                "cash_flow" => ReportKind::CashFlow,
                "members_equity" => ReportKind::MembersEquity,
                "trial_balance" => ReportKind::TrialBalance,
                "general_ledger" => ReportKind::GeneralLedger,
                "tax_summary" => ReportKind::TaxSummary,
                "vendor_1099" => ReportKind::Vendor1099,
                "ar_aging" => ReportKind::ArAging,
                "ap_aging" => ReportKind::ApAging,
                "fixed_asset_register" => ReportKind::FixedAssetRegister,
                _ => return None,
            };

            // The dates as sent, by a preset's name when they are one
            // (the default first: "Year to date"), else Custom.
            let range = std::iter::once(Range::default())
                .chain(Range::PRESETS)
                .find(|r| r.dates(b) == (s, e))
                .unwrap_or(Range::Custom(s, e));
            out.report = Some((columns, compare, range));
            Route::Reports(kind)
        }
        T::Document { attachment_id } => {
            b.attachment(attachment_id)?;
            Route::Document(attachment_id)
        }
        T::Asset { asset_id } => {
            b.ledger.get_asset(asset_id)?;
            Route::Asset(asset_id)
        }
        T::Party { party_id } => {
            b.ledger.get_party(party_id)?;
            Route::Party(party_id)
        }
        T::Project { class_id } => {
            b.ledger.get_class(class_id)?;
            Route::Project(class_id)
        }
        T::Reconciliation { id } => {
            // Its own page: statement, balance, the lines it cleared.
            b.reconciliation(id)?;
            Route::Reconciliation(id)
        }
        T::Search { query } => {
            out.search = Some(query);
            Route::Transactions
        }
    };
    out.route = route;
    Some(out)
}
