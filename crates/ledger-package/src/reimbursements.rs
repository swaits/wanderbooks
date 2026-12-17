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
pub const REIMBURSEMENTS_CSV_HEADER: &str = "expense_id,date,description,account_code,account_name,payer,payer_status,expense_amount,paid,net_open,excess,status,payments,known_paid,outstanding,review_credits,review_reason,unallocated_payment,ledger_balance";

const CHECK_PAYMENTS: &str = "Check unmatched payments before paying again.";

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
    let mut row = |cells: [&str; 19]| {
        out.push_str(&cells.map(csv_escape).join(","));
        out.push('\n');
    };
    let amount = |v: Option<Decimal>| v.map(money).unwrap_or_else(|| "unknown".into());
    let unmatched: std::collections::BTreeSet<_> = report
        .accounts
        .iter()
        .filter(|a| a.unallocated_payments > Decimal::ZERO)
        .map(|a| a.account_id)
        .collect();
    for r in &report.expenses {
        // Each credit contributes to exactly one of the two column totals.
        let credit = money(r.expense_amount);
        let (expense, review) = if r.review_reason.is_some() {
            ("", credit.as_str())
        } else {
            (credit.as_str(), "")
        };
        let warning =
            if r.open.is_some_and(|o| o > Decimal::ZERO) && unmatched.contains(&r.account_id) {
                CHECK_PAYMENTS
            } else {
                r.review_reason.as_deref().unwrap_or("")
            };
        row([
            &r.expense_id.to_string(),
            &r.date.to_string(),
            &r.description,
            &r.account_code,
            &r.account_name,
            &r.payer.display(),
            r.payer.status_str(),
            expense,
            &amount(r.paid),
            &amount(r.open),
            &amount(r.excess),
            r.status.as_str(),
            &format_payments(&r.payments),
            &money(r.known_paid),
            &amount(r.open.map(|o| o.max(Decimal::ZERO))),
            review,
            warning,
            "",
            "",
        ]);
    }
    for p in &report.payments {
        if let Some(v) = p.unallocated.filter(|u| *u > Decimal::ZERO) {
            row([
                "PAYMENT",
                &p.date.to_string(),
                &p.description,
                &p.account_code,
                &p.account_name,
                &p.payer.display(),
                p.payer.status_str(),
                "",
                "",
                "",
                "",
                "unallocated_payment",
                &format!("#{}", p.payment_id),
                "",
                "",
                "",
                CHECK_PAYMENTS,
                &money(v),
                "",
            ]);
        }
    }
    for a in &report.accounts {
        row([
            "ACCOUNT",
            &report.as_of.to_string(),
            "",
            &a.account_code,
            &a.account_name,
            "",
            "",
            "",
            "",
            "",
            "",
            "ledger_balance",
            "",
            "",
            "",
            "",
            "",
            "",
            &money(a.ledger_balance),
        ]);
    }
    let legacy_note = if report.unknown_legacy_expense_total.is_zero() {
        String::new()
    } else {
        format!(
            "legacy_unknown_expenses {}",
            money(report.unknown_legacy_expense_total)
        )
    };
    row([
        "TOTAL",
        "",
        "",
        "",
        "",
        "",
        "",
        &money(report.total_expenses),
        &money(report.known_paid),
        &money(report.known_open),
        &money(report.known_excess),
        &legacy_note,
        "",
        &money(report.known_paid),
        &money(report.outstanding),
        &money(report.review_credits),
        "",
        &money(report.unallocated_payments),
        "",
    ]);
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

    let columns: Vec<String> = [
        "Expense",
        "Known paid",
        "Net open",
        "Excess",
        "Gross open",
        "Unmatched",
        "GL balance",
    ]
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
                    None,
                    None,
                ],
                currency: false,
                rule_above: false,
            });
        }
        if acct.unallocated_payments > Decimal::ZERO {
            rows.push(Row {
                kind: RowKind::Subheading,
                label: CHECK_PAYMENTS.into(),
                amounts: vec![],
                currency: false,
                rule_above: false,
            });
            for p in report
                .payments
                .iter()
                .filter(|p| p.account_id == acct.account_id)
            {
                if let Some(v) = p.unallocated.filter(|u| *u > Decimal::ZERO) {
                    rows.push(Row {
                        kind: RowKind::Line,
                        label: format!(
                            "Payment #{} {} · {} · {}",
                            p.payment_id,
                            p.date,
                            p.payer.display(),
                            p.description
                        ),
                        amounts: vec![None, None, None, None, None, Some(v), None],
                        currency: false,
                        rule_above: false,
                    });
                }
            }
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
                Some(acct.unallocated_payments),
                Some(acct.ledger_balance),
            ],
            currency: false,
            rule_above: true,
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
            Some(report.unallocated_payments),
            None,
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
                None,
                None,
            ],
            currency: true,
            rule_above: false,
        });
    }

    if report.review_count > 0 {
        rows.push(Row {
            kind: RowKind::Subheading,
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
