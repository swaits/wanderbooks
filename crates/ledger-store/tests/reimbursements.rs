//! Store persistence, versioned feature gate (`reimbursement_allocations`),
//! and rewind-safe replay tests for exact reimbursement allocations (WB-ledger-15).

use chrono::NaiveDate;
use ledger_core::{
    AccountId, AccountType, AllocationReplaceOptions, Currency, EntryId, Money,
    ReimbursementAllocation, ReimbursementStatus, Side,
};
use ledger_store::format::{ATTACHMENT_TEXT, KNOWN_FEATURES, REIMBURSEMENT_ALLOCATIONS};
use ledger_store::{JournalWriter, Snapshot, Store, StoreError};
use rust_decimal::Decimal;
use serde_json::json;
use std::path::Path;
use std::str::FromStr;

fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

fn dec(s: &str) -> Decimal {
    Decimal::from_str(s).unwrap()
}

fn usd(s: &str) -> Money {
    Money::new(dec(s), Currency::USD)
}

fn post(s: &mut Store, date: NaiveDate, desc: &str, lines: &[(AccountId, Side, &str)]) -> EntryId {
    let e = s.create_entry(date, desc).unwrap();
    for (acct, side, amt) in lines {
        s.add_line(e, *acct, *side, usd(amt)).unwrap();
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

fn journal_bytes(dir: &Path) -> Vec<u8> {
    std::fs::read(dir.join("journal.jsonl")).unwrap()
}

#[test]
fn explicit_allocations_persist_across_restart_snapshot_and_verify() {
    let dir = tempfile::tempdir().unwrap();
    let book = dir.path().join("reimb-persist");
    let mut s = Store::create(&book, Currency::USD).unwrap();
    let cash = s
        .add_account("1000", "Checking", AccountType::Asset, None, false)
        .unwrap();
    let due = s
        .add_account("2100", "Due to Alice", AccountType::Liability, None, false)
        .unwrap();
    let exp_acct = s
        .add_account("6100", "Supplies", AccountType::Expense, None, false)
        .unwrap();

    let exp = post(
        &mut s,
        d(2026, 1, 10),
        "Monitor",
        &[
            (exp_acct, Side::Debit, "100.00"),
            (due, Side::Credit, "100.00"),
        ],
    );
    let p1 = post(
        &mut s,
        d(2026, 1, 15),
        "Partial 40",
        &[(due, Side::Debit, "40.00"), (cash, Side::Credit, "40.00")],
    );
    let p2 = post(
        &mut s,
        d(2026, 1, 20),
        "Final 60",
        &[(due, Side::Debit, "60.00"), (cash, Side::Credit, "60.00")],
    );

    s.set_entry_reimbursement_allocations(
        p1,
        &[alloc(exp, due, "40.00")],
        d(2026, 1, 15),
        &AllocationReplaceOptions::default(),
    )
    .unwrap();

    // Refusal writes nothing to the journal.
    let head = journal_bytes(&book);
    assert!(
        s.set_entry_reimbursement_allocations(
            p2,
            &[alloc(exp, due, "61.00")],
            d(2026, 1, 20),
            &AllocationReplaceOptions::default(),
        )
        .is_err()
    );
    assert_eq!(journal_bytes(&book), head);

    s.set_entry_reimbursement_allocations(
        p2,
        &[alloc(exp, due, "60.00")],
        d(2026, 1, 20),
        &AllocationReplaceOptions::default(),
    )
    .unwrap();
    s.verify().unwrap();
    drop(s);

    // Reopen + read-only Snapshot both replay the exact allocations.
    let reopened = Store::open(&book).unwrap();
    reopened.verify().unwrap();
    assert_eq!(
        reopened.ledger().entry_reimbursement_allocations(p1),
        Some(&[alloc(exp, due, "40.00")][..])
    );
    assert_eq!(
        reopened.ledger().entry_reimbursement_allocations(p2),
        Some(&[alloc(exp, due, "60.00")][..])
    );
    let snap = Snapshot::load(&book).unwrap();
    let rep_partial = snap
        .ledger()
        .reimbursements_report(d(2026, 1, 15), &["1000".into()])
        .unwrap();
    assert_eq!(rep_partial.expenses[0].status, ReimbursementStatus::Partial);
    assert_eq!(rep_partial.expenses[0].open, Some(dec("60.00")));
    let rep_paid = snap
        .ledger()
        .reimbursements_report(d(2026, 1, 20), &["1000".into()])
        .unwrap();
    assert_eq!(rep_paid.expenses[0].status, ReimbursementStatus::Paid);
    assert_eq!(rep_paid.expenses[0].open, Some(dec("0.00")));
}

#[test]
fn feature_gate_blocks_explicit_allocations_until_upgrade_while_preserving_legacy() {
    let dir = tempfile::tempdir().unwrap();
    let book = dir.path().join("legacy-book");
    std::fs::create_dir_all(&book).unwrap();

    // Build a book declaring every feature EXCEPT reimbursement_allocations.
    let old_features: Vec<&str> = KNOWN_FEATURES
        .iter()
        .copied()
        .filter(|f| *f != REIMBURSEMENT_ALLOCATIONS)
        .collect();
    assert!(old_features.contains(&ATTACHMENT_TEXT));
    let mut w = JournalWriter::open(&book.join("journal.jsonl")).unwrap();
    w.append("store.created", json!({"base_currency": "USD"}))
        .unwrap();
    w.append(
        "journal.format_set",
        json!({"format": 2, "features": old_features}),
    )
    .unwrap();
    drop(w);

    let mut s = Store::open(&book).unwrap();
    let cash = s
        .add_account("1000", "Checking", AccountType::Asset, None, false)
        .unwrap();
    let due = s
        .add_account("2100", "Due to Alice", AccountType::Liability, None, false)
        .unwrap();
    let exp_acct = s
        .add_account("6100", "Supplies", AccountType::Expense, None, false)
        .unwrap();
    let exp = post(
        &mut s,
        d(2026, 2, 1),
        "Desk",
        &[
            (exp_acct, Side::Debit, "80.00"),
            (due, Side::Credit, "80.00"),
        ],
    );
    let pay = post(
        &mut s,
        d(2026, 2, 2),
        "Reimburse",
        &[(due, Side::Debit, "80.00"), (cash, Side::Credit, "80.00")],
    );

    // Legacy ID-only link works before upgrade.
    s.set_entry_settles(pay, &[exp]).unwrap();
    assert!(s.ledger().entry_has_legacy_settles(pay));

    // Explicit allocation is refused with FormatUpgradePending and journals nothing.
    let head = journal_bytes(&book);
    let err = s
        .set_entry_reimbursement_allocations(
            pay,
            &[alloc(exp, due, "80.00")],
            d(2026, 2, 5),
            &AllocationReplaceOptions::default(),
        )
        .unwrap_err();
    assert!(
        matches!(err, StoreError::FormatUpgradePending { ref need } if need.contains(REIMBURSEMENT_ALLOCATIONS)),
        "got {err:?}"
    );
    assert_eq!(journal_bytes(&book), head);

    // Upgrade format -> explicit allocation now succeeds and replaces legacy cleanly.
    s.upgrade_format().unwrap();
    s.set_entry_reimbursement_allocations(
        pay,
        &[alloc(exp, due, "80.00")],
        d(2026, 2, 5),
        &AllocationReplaceOptions::default(),
    )
    .unwrap();
    assert!(!s.ledger().entry_has_legacy_settles(pay));
    assert_eq!(
        s.ledger().entry_reimbursement_allocations(pay),
        Some(&[alloc(exp, due, "80.00")][..])
    );
    s.verify().unwrap();
}

#[test]
fn rewind_safe_replay_handles_reversal_reinstatement_and_failed_call_frames() {
    let dir = tempfile::tempdir().unwrap();
    let book = dir.path().join("rewind-safe");
    let mut s = Store::create(&book, Currency::USD).unwrap();
    let cash = s
        .add_account("1000", "Checking", AccountType::Asset, None, false)
        .unwrap();
    let due = s
        .add_account("2100", "Due to Alice", AccountType::Liability, None, false)
        .unwrap();
    let exp_acct = s
        .add_account("6100", "Supplies", AccountType::Expense, None, false)
        .unwrap();
    let exp = post(
        &mut s,
        d(2026, 3, 1),
        "Cloud",
        &[
            (exp_acct, Side::Debit, "100.00"),
            (due, Side::Credit, "100.00"),
        ],
    );
    let p1 = post(
        &mut s,
        d(2026, 3, 2),
        "Pay 40",
        &[(due, Side::Debit, "40.00"), (cash, Side::Credit, "40.00")],
    );
    let p2 = post(
        &mut s,
        d(2026, 3, 3),
        "Pay 60",
        &[(due, Side::Debit, "60.00"), (cash, Side::Credit, "60.00")],
    );
    s.set_entry_reimbursement_allocations(
        p1,
        &[alloc(exp, due, "40.00")],
        d(2026, 3, 5),
        &AllocationReplaceOptions::default(),
    )
    .unwrap();
    s.set_entry_reimbursement_allocations(
        p2,
        &[alloc(exp, due, "60.00")],
        d(2026, 3, 5),
        &AllocationReplaceOptions::default(),
    )
    .unwrap();
    let rev = s.reverse_entry(p1, d(2026, 3, 10), "Reverse p1").unwrap();
    let p3 = post(
        &mut s,
        d(2026, 3, 11),
        "Replace 40",
        &[(due, Side::Debit, "40.00"), (cash, Side::Credit, "40.00")],
    );
    s.set_entry_reimbursement_allocations(
        p3,
        &[alloc(exp, due, "40.00")],
        d(2026, 3, 11),
        &AllocationReplaceOptions::default(),
    )
    .unwrap();
    s.reverse_entry(rev, d(2026, 3, 15), "Reinstate p1")
        .unwrap();
    s.verify().unwrap();
    drop(s);

    // Reopen after full history and verify date-rewound reports across every milestone.
    let reopened = Store::open(&book).unwrap();
    reopened.verify().unwrap();
    for (day, want_status, want_paid, want_open) in [
        (d(2026, 3, 1), ReimbursementStatus::Unpaid, "0", "100.00"),
        (
            d(2026, 3, 2),
            ReimbursementStatus::Partial,
            "40.00",
            "60.00",
        ),
        (d(2026, 3, 3), ReimbursementStatus::Paid, "100.00", "0.00"),
        (
            d(2026, 3, 10),
            ReimbursementStatus::Partial,
            "60.00",
            "40.00",
        ),
        (d(2026, 3, 11), ReimbursementStatus::Paid, "100.00", "0.00"),
        (
            d(2026, 3, 15),
            ReimbursementStatus::Overpaid,
            "140.00",
            "-40.00",
        ),
    ] {
        let rep = reopened
            .ledger()
            .reimbursements_report(day, &["1000".into()])
            .unwrap();
        assert_eq!(rep.expenses[0].status, want_status, "{day}");
        assert_eq!(rep.expenses[0].paid, Some(dec(want_paid)), "{day}");
        assert_eq!(rep.expenses[0].open, Some(dec(want_open)), "{day}");
    }
}
