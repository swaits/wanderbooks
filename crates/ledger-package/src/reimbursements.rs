//! Reimbursement report exports as CSV and spreadsheet (`Statement` for XLSX)
//! (WB-ledger-15).
//!
//! Read-only: built purely from [`ledger_core::Ledger::reimbursements_report`].
//! Legacy ID-only links display `"unknown"` (CSV) or blank cells (XLSX) for
//! paid/open/excess and never invent a full payment.

use chrono::NaiveDate;
use ledger_core::{Ledger, ReimbursementExpensePayment, ReimbursementStatus};

use crate::text::{csv_escape, money};

/// The CSV header for `books.export` (`report: "reimbursements"`, `format: "csv"`).
pub const REIMBURSEMENTS_CSV_HEADER: &str = "expense_id,date,description,account_code,account_name,payer,payer_status,expense_amount,paid,open,excess,status,payments";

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
    let mut out = String::from(REIMBURSEMENTS_CSV_HEADER);
    out.push('\n');
    for r in &report.expenses {
        let paid = r.paid.map(money).unwrap_or_else(|| "unknown".to_string());
        let open = r.open.map(money).unwrap_or_else(|| "unknown".to_string());
        let excess = r.excess.map(money).unwrap_or_else(|| "unknown".to_string());
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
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
        "TOTAL,,,,,,,{},{},{},{},{},\n",
        money(report.total_expenses),
        money(report.known_paid),
        money(report.known_open),
        money(report.known_excess),
        csv_escape(&legacy_note),
    ));
    Ok(out)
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

    let columns: Vec<String> = ["Expense", "Paid", "Open", "Excess"]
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
                    "#{} {} · {} [{} · {}]",
                    e.expense_id,
                    e.date,
                    e.description,
                    e.payer.display(),
                    status_tag
                ),
                amounts: vec![Some(e.expense_amount), e.paid, e.open, e.excess],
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
            amounts: vec![None, None, Some(acct.ledger_balance), None],
            currency: false,
            rule_above: false,
        });
        if !acct.unknown_legacy_expense_total.is_zero() {
            rows.push(Row {
                kind: RowKind::Line,
                label: "Legacy-linked expenses (paid amount unknown)".into(),
                amounts: vec![Some(acct.unknown_legacy_expense_total), None, None, None],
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
        ],
        currency: true,
        rule_above: true,
    });
    if !report.unknown_legacy_expense_total.is_zero() {
        rows.push(Row {
            kind: RowKind::Line,
            label: "Total legacy-linked expenses (paid unknown)".into(),
            amounts: vec![Some(report.unknown_legacy_expense_total), None, None, None],
            currency: true,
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
