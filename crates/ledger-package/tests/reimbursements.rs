//! Package-level tests for Needs attention partial/overpaid reimbursements
//! and CSV / spreadsheet exports (WB-ledger-15).

use chrono::NaiveDate;
use ledger_core::settings::Company;
use ledger_core::{
    AccountId, AccountType, AllocationReplaceOptions, Currency, EntryId, Money,
    ReimbursementAllocation, Role, Side,
};
use ledger_package::{
    REIMBURSEMENTS_CSV_HEADER, Settings, Severity, Target, find, reimbursements_csv,
    reimbursements_statement, unlinked_member_entries,
};
use ledger_store::Store;
use rust_decimal::Decimal;
use std::str::FromStr;

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

fn dec(s: &str) -> Decimal {
    Decimal::from_str(s).unwrap()
}

fn usd(s: &str) -> Money {
    Money::new(dec(s), Currency::USD)
}

fn post(s: &mut Store, date: &str, desc: &str, lines: &[(AccountId, Side, &str)]) -> EntryId {
    let e = s.create_entry(d(date), desc).unwrap();
    for (acct, side, a) in lines {
        s.add_line(e, *acct, *side, usd(a)).unwrap();
    }
    s.post_entry(e).unwrap();
    e
}

fn alloc(expense_id: EntryId, account_id: AccountId, amount: &str) -> ReimbursementAllocation {
    ReimbursementAllocation {
        expense_id,
        account_id,
        amount: dec(amount),
    }
}

#[test]
fn needs_attention_keeps_partial_clears_paid_and_flags_reinstated_overpayment() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Store::create(&dir.path().join("books"), Currency::USD).unwrap();
    let cash = s
        .add_account("1000", "Checking", AccountType::Asset, None, false)
        .unwrap();
    let due = s
        .add_account("2100", "Due to Alice", AccountType::Liability, None, false)
        .unwrap();
    let member = s.add_party("Alice", &[ledger_core::Role::Member]).unwrap();
    s.set_party_creditor(member, due, true).unwrap();
    let exp_acct = s
        .add_account("6100", "Supplies", AccountType::Expense, None, false)
        .unwrap();
    let exp = post(
        &mut s,
        "2026-01-10",
        "Desk lamp",
        &[
            (exp_acct, Side::Debit, "100.00"),
            (due, Side::Credit, "100.00"),
        ],
    );
    let p1 = post(
        &mut s,
        "2026-01-15",
        "Partial 40",
        &[(due, Side::Debit, "40.00"), (cash, Side::Credit, "40.00")],
    );
    s.set_entry_reimbursement_allocations(
        p1,
        &[alloc(exp, due, "40.00")],
        d("2026-01-15"),
        &AllocationReplaceOptions::default(),
    )
    .unwrap();

    let company = Company::default();
    let codes = ["1000".to_string()];
    let settings = Settings {
        company: &company,
        cash_accounts: &codes,
        financing_accounts: &[],
        investing_accounts: &[],
    };

    // Partial $40 on $100 still appears in unlinked_member_entries and Needs attention.
    assert_eq!(
        unlinked_member_entries(s.ledger(), &codes, d("2026-01-15"))
            .get(&due)
            .map(Vec::as_slice),
        Some(&[exp][..])
    );
    let items = find(&s, d("2026-01-15"), &settings);
    assert!(
        items
            .iter()
            .any(|i| i.kind == "member_paid" && i.target == Target::Account(due))
    );

    // Final payoff clears member_paid Needs attention.
    let p2 = post(
        &mut s,
        "2026-01-20",
        "Final 60",
        &[(due, Side::Debit, "60.00"), (cash, Side::Credit, "60.00")],
    );
    s.set_entry_reimbursement_allocations(
        p2,
        &[alloc(exp, due, "60.00")],
        d("2026-01-20"),
        &AllocationReplaceOptions::default(),
    )
    .unwrap();
    assert!(unlinked_member_entries(s.ledger(), &codes, d("2026-01-20")).is_empty());
    let items_paid = find(&s, d("2026-01-20"), &settings);
    assert!(items_paid.iter().all(|i| i.kind != "member_paid"));

    // Reverse p1, cover with p3, then reinstate p1 -> overpayment Problem item raised!
    let rev = s.reverse_entry(p1, d("2026-01-22"), "Reverse p1").unwrap();
    let p3 = post(
        &mut s,
        "2026-01-23",
        "Replacement 40",
        &[(due, Side::Debit, "40.00"), (cash, Side::Credit, "40.00")],
    );
    s.set_entry_reimbursement_allocations(
        p3,
        &[alloc(exp, due, "40.00")],
        d("2026-01-23"),
        &AllocationReplaceOptions::default(),
    )
    .unwrap();
    s.reverse_entry(rev, d("2026-01-25"), "Reinstate p1")
        .unwrap();
    let items_over = find(&s, d("2026-01-25"), &settings);
    let over = items_over
        .iter()
        .find(|i| i.kind == "reimbursement_overpaid")
        .expect("expected reimbursement_overpaid Problem item");
    assert_eq!(over.severity, Severity::Problem);
    assert!(over.title.contains("$40.00 excess"), "{}", over.title);
}

#[test]
fn csv_and_statement_exports_show_exact_amounts_unknown_legacy_and_no_clamping() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Store::create(&dir.path().join("books"), Currency::USD).unwrap();
    let cash = s
        .add_account("1000", "Checking", AccountType::Asset, None, false)
        .unwrap();
    let due = s
        .add_account("2100", "Due to Alice", AccountType::Liability, None, false)
        .unwrap();
    let exp_acct = s
        .add_account("6100", "Supplies", AccountType::Expense, None, false)
        .unwrap();
    let alice = s.add_party("Alice", &[Role::Member]).unwrap();
    s.set_party_creditor(alice, due, true).unwrap();

    // Expense 1: $100 partially paid $40 -> $60 open.
    let e1 = post(
        &mut s,
        "2026-02-01",
        "Partial item",
        &[
            (exp_acct, Side::Debit, "100.00"),
            (due, Side::Credit, "100.00"),
        ],
    );
    let p1 = post(
        &mut s,
        "2026-02-02",
        "Pay 40",
        &[(due, Side::Debit, "40.00"), (cash, Side::Credit, "40.00")],
    );
    s.set_entry_reimbursement_allocations(
        p1,
        &[alloc(e1, due, "40.00")],
        d("2026-02-05"),
        &AllocationReplaceOptions::default(),
    )
    .unwrap();

    // Expense 2: $75 with legacy ID-only link -> paid/open must show "unknown".
    let e2 = post(
        &mut s,
        "2026-02-03",
        "Legacy item",
        &[
            (exp_acct, Side::Debit, "75.00"),
            (due, Side::Credit, "75.00"),
        ],
    );
    let p_leg = post(
        &mut s,
        "2026-02-04",
        "Legacy pay",
        &[(due, Side::Debit, "75.00"), (cash, Side::Credit, "75.00")],
    );
    s.set_entry_settles(p_leg, &[e2]).unwrap();
    // Posted $60 debit may already cover the remainder. No inferred link.
    let pending = post(
        &mut s,
        "2026-02-05",
        "Bank transfer",
        &[(due, Side::Debit, "60.00"), (cash, Side::Credit, "60.00")],
    );

    let codes = ["1000".to_string()];
    let csv = reimbursements_csv(s.ledger(), d("2026-02-10"), &codes).unwrap();
    let company = Company::default();
    let settings = Settings {
        company: &company,
        cash_accounts: &codes,
        financing_accounts: &[],
        investing_accounts: &[],
    };
    let items = find(&s, d("2026-02-10"), &settings);
    assert!(
        items
            .iter()
            .any(|item| item.kind == "reimbursement_amount_missing"
                && item.target == Target::Account(due))
    );
    let package = ledger_package::build_package(
        &s,
        &settings,
        &ledger_package::PackageRequest {
            as_of: d("2026-02-10"),
            prepared_on: d("2026-03-01"),
            cash_accounts: &[],
            financing_accounts: &[],
            investing_accounts: &[],
            include_receipts: false,
            tins: None,
        },
    )
    .unwrap();
    assert_eq!(
        package
            .files
            .iter()
            .find(|(name, _)| name == "reimbursements.csv")
            .unwrap()
            .1,
        csv.as_bytes()
    );
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(lines[0], REIMBURSEMENTS_CSV_HEADER);
    assert!(
        lines[1]
            .contains("Partial item,2100,Due to Alice,Alice,known,100.00,40.00,60.00,0.00,partial"),
        "{}",
        lines[1]
    );
    assert!(
        lines[2].contains(
            "Legacy item,2100,Due to Alice,Alice,known,75.00,unknown,unknown,unknown,legacy_linked"
        ),
        "{}",
        lines[2]
    );
    assert!(
        lines[2].contains("(legacy: unknown amount)"),
        "{}",
        lines[2]
    );
    assert!(lines[1].contains("Check unmatched payments before paying again."));
    assert!(lines[3].contains(&format!("unallocated_payment,#{pending},")));
    assert!(lines[3].ends_with(",60.00,"));
    assert!(lines[4].starts_with("ACCOUNT,2026-02-10,,2100,Due to Alice,"));
    assert!(lines[4].ends_with(",0.00"));
    assert!(
        lines[5].starts_with("TOTAL,,,,,,,175.00,40.00,60.00,0.00,legacy_unknown_expenses 75.00,")
    );
    assert!(lines[5].ends_with(",40.00,60.00,0.00,,60.00,"));
    // Statement for XLSX route preserves None cells for legacy paid/open/excess.
    let stmt = reimbursements_statement(s.ledger(), d("2026-02-10"), &codes).unwrap();
    assert_eq!(stmt.title, "Reimbursements");
    let leg_row = stmt
        .rows
        .iter()
        .find(|r| r.label.contains("Legacy item"))
        .unwrap();
    assert_eq!(
        leg_row.amounts,
        vec![Some(dec("75.00")), None, None, None, None, None, None]
    );
    assert_eq!(stmt.columns[5..], ["Unmatched", "GL balance"]);
    assert!(
        stmt.rows
            .iter()
            .all(|r| r.amounts.is_empty() || r.amounts.len() == stmt.columns.len())
    );
    let debit = stmt
        .rows
        .iter()
        .find(|r| r.label.contains(&format!("Payment #{pending} ")))
        .unwrap();
    assert_eq!(debit.amounts[5], Some(dec("60.00")));
    let subtotal = stmt
        .rows
        .iter()
        .find(|r| r.label.contains("Subtotal"))
        .unwrap();
    assert_eq!(
        subtotal.amounts[4..],
        [Some(dec("60.00")), Some(dec("60.00")), Some(dec("0.00"))]
    );
    // Render through ledger-import XLSX writer to confirm valid spreadsheet bytes!
    let company = Company::default();
    let meta = ledger_package::report_meta(&company, d("2026-02-10"), s.head().0);
    let xlsx =
        ledger_import::report_to_xlsx(&ledger_import::XlsxReport::Statement(&stmt), &meta).unwrap();
    assert!(xlsx.starts_with(b"PK\x03\x04"), "valid xlsx zip header");
}

#[test]
fn csv_keeps_unconfirmed_credits_out_of_the_expense_column() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Store::create(&dir.path().join("books"), Currency::USD).unwrap();
    let due = s
        .add_account("2100", "Due to Alice", AccountType::Liability, None, false)
        .unwrap();
    let expense = s
        .add_account("6100", "Supplies", AccountType::Expense, None, false)
        .unwrap();
    post(
        &mut s,
        "2026-01-05",
        "Unconfirmed",
        &[(expense, Side::Debit, "100"), (due, Side::Credit, "100")],
    );
    let csv = reimbursements_csv(s.ledger(), d("2026-01-31"), &[]).unwrap();
    let row: Vec<_> = csv.lines().nth(1).unwrap().split(',').collect();
    assert_eq!(row[7], "", "{csv}");
    assert_eq!(row[15], "100.00");
    let total: Vec<_> = csv.lines().last().unwrap().split(',').collect();
    assert_eq!(total[7], "0.00");
    assert_eq!(total[15], "100.00");
}
