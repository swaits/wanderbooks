//! Reimbursement report exports as CSV and spreadsheet (`Statement` for XLSX)
//! (WB-ledger-15).
//!
//! Read-only: built purely from [`ledger_core::Ledger::reimbursements_report`].
//! Legacy ID-only links display `"unknown"` (CSV) or blank cells (XLSX) for
//! paid/open/excess and never invent a full payment.

use chrono::NaiveDate;
use ledger_core::{Ledger, ReimbursementExpensePayment, ReimbursementReport, ReimbursementStatus};
use rust_decimal::Decimal;

use crate::text::{csv_escape, money};

/// The CSV header for `books.export` (`report: "reimbursements"`, `format: "csv"`).
pub const REIMBURSEMENTS_CSV_HEADER: &str = "expense_id,date,description,account_code,account_name,payer,payer_status,expense_amount,paid,net_open,excess,status,payments,known_paid,outstanding,review_credits,review_reason";

fn format_payments(payments: &[ReimbursementExpensePayment]) -> String {
    let parts: Vec<String> = payments
        .iter()
        .map(|p| match p.amount {
            Some(amt) => format!("#{} ({})", p.payment_id, money(amt)),
            None => format!("#{} (legacy: unknown amount)", p.payment_id),
        })
        .collect();
    parts.join("; ")
}

/// Export the reimbursement report as readable CSV with exact minor-unit
/// amounts, `"unknown"` for legacy ID-only paid/open/excess, unclamped negative
/// open amounts for overpayments, and a `TOTAL` summary row.
pub fn reimbursements_csv(
    ledger: &Ledger,
    as_of: NaiveDate,
    cash_codes: &[String],
) -> Result<String, String> {
    let report = ledger
        .reimbursements_report(as_of, cash_codes)
        .map_err(|e| e.to_string())?;
    Ok(report_csv(&report))
}

pub(crate) fn report_csv(report: &ReimbursementReport) -> String {
    let mut out = String::from(REIMBURSEMENTS_CSV_HEADER);
    out.push('\n');
    for r in &report.expenses {
        let paid = r.paid.map(money).unwrap_or_else(|| "unknown".to_string());
        let open = r.open.map(money).unwrap_or_else(|| "unknown".to_string());
        let excess = r.excess.map(money).unwrap_or_else(|| "unknown".to_string());
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
            r.expense_id,
            r.date,
            csv_escape(&r.description),
            csv_escape(&r.account_code),
            csv_escape(&r.account_name),
            csv_escape(&r.payer.display()),
            r.payer.status_str(),
            money(r.expense_amount),
            paid,
            open,
            excess,
            r.status.as_str(),
            csv_escape(&format_payments(&r.payments)),
            money(r.known_paid),
            r.open
                .map(|o| money(o.max(Decimal::ZERO)))
                .unwrap_or_else(|| "unknown".into()),
            if r.review_reason.is_some() {
                money(r.expense_amount)
            } else {
                String::new()
            },
            csv_escape(r.review_reason.as_deref().unwrap_or("")),
        ));
    }
    let legacy_note = if report.unknown_legacy_expense_total.is_zero() {
        String::new()
    } else {
        format!(
            "legacy_unknown_expenses {}",
            money(report.unknown_legacy_expense_total)
        )
    };
    out.push_str(&format!(
        "TOTAL,,,,,,,{},{},{},{},{},,{},{},{},\n",
        money(report.total_expenses),
        money(report.known_paid),
        money(report.known_open),
        money(report.known_excess),
        csv_escape(&legacy_note),
        money(report.known_paid),
        money(report.outstanding),
        money(report.review_credits),
    ));
    out
}

/// Lay out the reimbursement report as a [`ledger_import::Statement`] for the
/// existing XLSX/PDF spreadsheet route.
pub fn reimbursements_statement(
    ledger: &Ledger,
    as_of: NaiveDate,
    cash_codes: &[String],
) -> Result<ledger_import::Statement, String> {
    use ledger_import::report::{Row, RowKind, Statement};

    let report = ledger
        .reimbursements_report(as_of, cash_codes)
        .map_err(|e| e.to_string())?;

    let columns: Vec<String> = ["Expense", "Known paid", "Net open", "Excess", "Owed"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let mut rows: Vec<Row> = Vec::new();

    for acct in &report.accounts {
        rows.push(Row {
            kind: RowKind::Section,
            label: format!("{} {}", acct.account_code, acct.account_name),
            amounts: vec![],
            currency: false,
            rule_above: false,
        });
        for e in report
            .expenses
            .iter()
            .filter(|r| r.account_id == acct.account_id)
        {
            let status_tag = if e.status == ReimbursementStatus::LegacyLinked {
                "legacy_linked (paid unknown)"
            } else {
                e.status.as_str()
            };
            rows.push(Row {
                kind: RowKind::Line,
                label: format!(
                    "#{} {} · {} [{} · {}]{}",
                    e.expense_id,
                    e.date,
                    e.description,
                    e.payer.display(),
                    status_tag,
                    e.review_reason
                        .as_deref()
                        .map(|why| format!(" · {why} Credit {}", money(e.expense_amount)))
                        .unwrap_or_default()
                ),
                amounts: vec![
                    e.review_reason.is_none().then_some(e.expense_amount),
                    e.paid
                        .or_else(|| (!e.known_paid.is_zero()).then_some(e.known_paid)),
                    e.open,
                    e.excess,
                    e.open.map(|o| o.max(Decimal::ZERO)),
                ],
                currency: false,
                rule_above: false,
            });
        }
        rows.push(Row {
            kind: RowKind::Total,
            label: format!("Subtotal ({} {})", acct.account_code, acct.account_name),
            amounts: vec![
                Some(acct.total_expenses),
                Some(acct.known_paid),
                Some(acct.known_open),
                Some(acct.known_excess),
                Some(acct.outstanding),
            ],
            currency: false,
            rule_above: true,
        });
        rows.push(Row {
            kind: RowKind::Line,
            label: format!(
                "GL {} {} balance (as of {})",
                acct.account_code, acct.account_name, as_of
            ),
            amounts: vec![None, None, Some(acct.ledger_balance), None, None],
            currency: false,
            rule_above: false,
        });
        if !acct.unknown_legacy_expense_total.is_zero() {
            rows.push(Row {
                kind: RowKind::Line,
                label: "Legacy-linked expenses (paid amount unknown)".into(),
                amounts: vec![
                    Some(acct.unknown_legacy_expense_total),
                    None,
                    None,
                    None,
                    None,
                ],
                currency: false,
                rule_above: false,
            });
        }
        rows.push(Row {
            kind: RowKind::Spacer,
            label: String::new(),
            amounts: vec![],
            currency: false,
            rule_above: false,
        });
    }

    rows.push(Row {
        kind: RowKind::Total,
        label: "Total (known explicit allocations)".into(),
        amounts: vec![
            Some(report.total_expenses),
            Some(report.known_paid),
            Some(report.known_open),
            Some(report.known_excess),
            Some(report.outstanding),
        ],
        currency: true,
        rule_above: true,
    });
    if !report.unknown_legacy_expense_total.is_zero() {
        rows.push(Row {
            kind: RowKind::Line,
            label: "Total legacy-linked expenses (paid unknown)".into(),
            amounts: vec![
                Some(report.unknown_legacy_expense_total),
                None,
                None,
                None,
                None,
            ],
            currency: true,
            rule_above: false,
        });
    }

    if report.review_count > 0 {
        rows.push(Row {
            kind: RowKind::Line,
            label: format!(
                "Excluded pending review · {} credits totaling {}",
                report.review_count,
                money(report.review_credits)
            ),
            amounts: vec![],
            currency: false,
            rule_above: false,
        });
    }
    Ok(Statement {
        title: "Reimbursements".into(),
        period: format!("As of {}", as_of.format("%B %-d, %Y")),
        columns,
        rows,
        percent_from: None,
    })
}
