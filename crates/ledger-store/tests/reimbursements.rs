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
    let member = s.add_party("Alice", &[ledger_core::Role::Member]).unwrap();
    s.set_party_creditor(member, due, true).unwrap();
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
    assert!(String::from_utf8_lossy(&head).contains(r#""as_of":"2026-01-15""#));
    assert!(
        s.set_entry_reimbursement_allocations(p1, &[], d(2026, 1, 1), &Default::default())
            .is_err()
    );
    assert_eq!(journal_bytes(&book), head);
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
    let member = s.add_party("Alice", &[ledger_core::Role::Member]).unwrap();
    s.set_party_creditor(member, due, true).unwrap();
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
    let member = s.add_party("Alice", &[ledger_core::Role::Member]).unwrap();
    s.set_party_creditor(member, due, true).unwrap();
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

#[test]
fn a_changed_creditor_cannot_erase_or_inherit_an_old_allocation() {
    let dir = tempfile::tempdir().unwrap();
    let book = dir.path().join("member-history");
    let mut s = Store::create(&book, Currency::USD).unwrap();
    let cash = s
        .add_account("1000", "Cash", AccountType::Asset, None, false)
        .unwrap();
    let due = s
        .add_account("2180", "Advances", AccountType::Liability, None, false)
        .unwrap();
    let expense = s
        .add_account("6100", "Supplies", AccountType::Expense, None, false)
        .unwrap();
    let alice = s.add_party("Alice", &[ledger_core::Role::Member]).unwrap();
    let bob = s.add_party("Bob", &[ledger_core::Role::Member]).unwrap();
    s.set_party_creditor(alice, due, true).unwrap();
    let day = d(2026, 1, 5);
    let purchase = post(
        &mut s,
        day,
        "Monitor",
        &[(expense, Side::Debit, "100"), (due, Side::Credit, "100")],
    );
    let payment = post(
        &mut s,
        day,
        "Part payment",
        &[(due, Side::Debit, "40"), (cash, Side::Credit, "40")],
    );
    s.set_entry_reimbursement_allocations(
        payment,
        &[alloc(purchase, due, "40")],
        day,
        &Default::default(),
    )
    .unwrap();
    let report = |s: &Store| {
        s.ledger()
            .reimbursements_report(day, &["1000".into()])
            .unwrap()
    };
    let before = report(&s);
    assert_eq!(before.outstanding, dec("60"));
    s.set_party_creditor(alice, due, false).unwrap();
    let unresolved = |s: &Store| {
        let r = report(s);
        assert_eq!(r.known_paid, dec("40"));
        assert_eq!(r.review_credits, dec("100"));
        assert_eq!(r.expenses[0].status, ReimbursementStatus::NeedsReview);
        assert_eq!(r.expenses[0].open, None);
        assert_eq!(r.expenses[0].payer.known_party_id(), None);
        assert_eq!(r.payments[0].payer.known_party_id(), None);
    };
    unresolved(&s);
    s.set_party_creditor(bob, due, true).unwrap();
    unresolved(&s);
    drop(s);
    let mut s = Store::open(&book).unwrap();
    unresolved(&s);
    s.set_party_creditor(bob, due, false).unwrap();
    s.set_party_creditor(alice, due, true).unwrap();
    assert_eq!(report(&s), before);
    s.verify().unwrap();
}

#[test]
fn changing_the_creditor_cannot_move_an_unpaid_purchase_or_a_payment() {
    let dir = tempfile::tempdir().unwrap();
    let book = dir.path().join("owner-history");
    let mut s = Store::create(&book, Currency::USD).unwrap();
    let cash = s
        .add_account("1000", "Cash", AccountType::Asset, None, false)
        .unwrap();
    let due = s
        .add_account("2180", "Advances", AccountType::Liability, None, false)
        .unwrap();
    let expense = s
        .add_account("6100", "Supplies", AccountType::Expense, None, false)
        .unwrap();
    let alice = s.add_party("Alice", &[ledger_core::Role::Member]).unwrap();
    let bob = s.add_party("Bob", &[ledger_core::Role::Member]).unwrap();
    s.set_party_creditor(alice, due, true).unwrap();
    let day = d(2026, 1, 5);
    let original = post(
        &mut s,
        day,
        "Monitor",
        &[(expense, Side::Debit, "100"), (due, Side::Credit, "100")],
    );
    let to_alice = post(
        &mut s,
        day,
        "Alice",
        &[(due, Side::Debit, "20"), (cash, Side::Credit, "20")],
    );
    let report = |s: &Store| s.ledger().reimbursements_report(day, &[]).unwrap();
    assert_eq!(report(&s).outstanding, dec("100"));
    s.set_party_creditor(alice, due, false).unwrap();
    assert_eq!(
        report(&s).review_credits,
        dec("100"),
        "keep an account even if its last creditor is removed"
    );
    s.set_party_creditor(bob, due, true).unwrap();
    let later = post(
        &mut s,
        day,
        "Desk",
        &[(expense, Side::Debit, "80"), (due, Side::Credit, "80")],
    );
    let to_bob = post(
        &mut s,
        day,
        "Bob",
        &[(due, Side::Debit, "100"), (cash, Side::Credit, "100")],
    );
    let check = |s: &mut Store| {
        let r = report(s);
        assert_eq!(r.review_count, 1);
        assert_eq!(r.review_credits, dec("100"));
        assert_eq!(r.outstanding, dec("80"));
        assert_eq!(r.expenses[0].payer.known_party_id(), None);
        assert_eq!(r.expenses[0].open, None);
        assert_eq!(r.expenses[1].payer.known_party_id(), Some(bob));
        assert_eq!(r.payments[0].payer.known_party_id(), None);
        let before = journal_bytes(&book);
        for (p, e, amount) in [(to_bob, original, "100"), (to_alice, later, "20")] {
            assert!(
                s.set_entry_reimbursement_allocations(
                    p,
                    &[alloc(e, due, amount)],
                    day,
                    &Default::default()
                )
                .is_err()
            );
        }
        assert_eq!(before, journal_bytes(&book));
    };
    check(&mut s);
    drop(s);
    let mut s = Store::open(&book).unwrap();
    check(&mut s);
    s.set_entry_reimbursement_allocations(
        to_bob,
        &[alloc(later, due, "80")],
        day,
        &Default::default(),
    )
    .unwrap();
    assert_eq!(report(&s).known_paid, dec("80"));
    s.verify().unwrap();
}

#[test]
fn naming_the_first_creditor_after_posting_does_not_transfer_a_purchase_later() {
    check_late_member(false);
}

#[test]
fn leaving_the_company_does_not_transfer_a_purchase_tagged_after_posting() {
    check_late_member(true);
}

fn check_late_member(shared: bool) {
    use ledger_core::{PayerResolution, Role};
    let dir = tempfile::tempdir().unwrap();
    let book = dir.path().join("late-member");
    let mut s = Store::create(&book, Currency::USD).unwrap();
    let day = d(2026, 1, 5);
    let cash = s
        .add_account("1000", "Cash", AccountType::Asset, None, false)
        .unwrap();
    let due = s
        .add_account("2180", "Advances", AccountType::Liability, None, false)
        .unwrap();
    let expense = s
        .add_account("6100", "Supplies", AccountType::Expense, None, false)
        .unwrap();
    let alice = s.add_party("Alice", &[Role::Member]).unwrap();
    let bob = s.add_party("Bob", &[Role::Member]).unwrap();
    if shared {
        s.set_party_creditor(alice, due, true).unwrap();
        s.set_party_creditor(bob, due, true).unwrap();
    }
    let purchase = post(
        &mut s,
        day,
        "Monitor",
        &[(expense, Side::Debit, "100"), (due, Side::Credit, "100")],
    );
    let original_payment = post(
        &mut s,
        day,
        "Unlinked",
        &[(due, Side::Debit, "15"), (cash, Side::Credit, "15")],
    );
    if shared {
        s.set_entry_party(purchase, Some(alice)).unwrap();
        s.set_entry_party(original_payment, Some(alice)).unwrap();
    } else {
        s.set_party_creditor(alice, due, true).unwrap();
    }
    let report = |s: &Store| s.ledger().reimbursements_report(day, &[]).unwrap();
    let before = report(&s);
    assert_eq!(before.outstanding, dec("100"));
    assert_eq!(before.expenses[0].payer.known_party_id(), Some(alice));
    assert_eq!(before.payments[0].payer.known_party_id(), Some(alice));
    drop(s);
    let mut s = Store::open(&book).unwrap();
    assert_eq!(report(&s), before);
    s.set_party_creditor(alice, due, false).unwrap();
    if shared {
        s.set_party_role(alice, Role::Member, false).unwrap();
    } else {
        s.set_party_creditor(bob, due, true).unwrap();
    }
    let payment = post(
        &mut s,
        day,
        "To Bob",
        &[(due, Side::Debit, "100"), (cash, Side::Credit, "100")],
    );
    let check = |s: &mut Store| {
        let r = report(s);
        assert_eq!(r.outstanding, Decimal::ZERO);
        assert_eq!(r.review_credits, dec("100"));
        assert_eq!(r.expenses[0].status, ReimbursementStatus::NeedsReview);
        for payer in [&r.expenses[0].payer, &r.payments[0].payer] {
            let PayerResolution::Ambiguous { candidates } = payer else {
                panic!("old payer was lost: {payer:?}")
            };
            assert_eq!(
                candidates.iter().map(|c| c.party_id).collect::<Vec<_>>(),
                [alice, bob]
            );
        }
        assert_eq!(r.payments[1].payer.known_party_id(), Some(bob));
        let bytes = journal_bytes(&book);
        assert!(
            s.set_entry_reimbursement_allocations(
                payment,
                &[alloc(purchase, due, "100")],
                day,
                &Default::default()
            )
            .is_err()
        );
        assert_eq!(bytes, journal_bytes(&book));
    };
    check(&mut s);
    drop(s);
    let mut s = Store::open(&book).unwrap();
    check(&mut s);
    s.verify().unwrap();
}

mod payer_history {
    use super::*;
    use ledger_core::{PartyId, PartyShare, Role, Share};
    enum Creditors {
        NoneYet,
        Alice,
        AliceWithoutMemberRole,
        Shared,
    }

    // Every case starts from the same $100 purchase and independently
    // checks the report, the write decision and journal replay.
    fn check(
        initial: Creditors,
        change: impl FnOnce(&mut Store, EntryId, AccountId, PartyId, PartyId),
        confirmed: bool,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let book = dir.path().join("payer");
        let mut s = Store::create(&book, Currency::USD).unwrap();
        let day = d(2026, 2, 1);
        let due = s
            .add_account("2180", "Advances", AccountType::Liability, None, false)
            .unwrap();
        let expense = s
            .add_account("6100", "Supplies", AccountType::Expense, None, false)
            .unwrap();
        let cash = s
            .add_account("1000", "Checking", AccountType::Asset, None, false)
            .unwrap();
        let alice = s.add_party("Alice", &[Role::Member]).unwrap();
        let bob = s.add_party("Bob", &[Role::Member]).unwrap();
        if matches!(initial, Creditors::AliceWithoutMemberRole) {
            s.set_party_role(alice, Role::Member, false).unwrap();
        }
        if !matches!(initial, Creditors::NoneYet) {
            s.set_party_creditor(alice, due, true).unwrap();
        }
        if matches!(initial, Creditors::Shared) {
            s.set_party_creditor(bob, due, true).unwrap();
        }
        let purchase = post(
            &mut s,
            day,
            "Books",
            &[(expense, Side::Debit, "100"), (due, Side::Credit, "100")],
        );
        change(&mut s, purchase, due, alice, bob);
        let payment = post(
            &mut s,
            day,
            "Paid Bob",
            &[(due, Side::Debit, "100"), (cash, Side::Credit, "100")],
        );
        s.set_entry_party(payment, Some(bob)).unwrap();
        let report = |s: &Store| s.ledger().reimbursements_report(day, &[]).unwrap();
        let expected = report(&s);
        assert_eq!(
            expected.outstanding,
            if confirmed { dec("100") } else { Decimal::ZERO }
        );
        assert_eq!(
            expected.review_credits,
            if confirmed { Decimal::ZERO } else { dec("100") }
        );
        assert_eq!(
            expected.expenses[0].payer.known_party_id(),
            confirmed.then_some(bob)
        );
        assert_eq!(expected.payments[0].payer.known_party_id(), Some(bob));
        let link = |s: &mut Store| {
            s.set_entry_reimbursement_allocations(
                payment,
                &[alloc(purchase, due, "100")],
                day,
                &Default::default(),
            )
        };
        let bytes = journal_bytes(&book);
        if !confirmed {
            assert!(link(&mut s).is_err());
        }
        drop(s);
        let mut s = Store::open(&book).unwrap();
        assert_eq!(report(&s), expected);
        let snapshot = Snapshot::load(&book).unwrap();
        assert_eq!(
            snapshot.ledger().reimbursements_report(day, &[]).unwrap(),
            expected
        );
        if confirmed {
            link(&mut s).unwrap();
            let paid = report(&s);
            assert_eq!(paid.known_paid, dec("100"));
            assert_eq!(paid.outstanding, Decimal::ZERO);
            drop(s);
            s = Store::open(&book).unwrap();
            assert_eq!(report(&s), paid);
        } else {
            assert!(link(&mut s).is_err());
            assert_eq!(journal_bytes(&book), bytes);
        }
        s.verify().unwrap();
    }

    #[test]
    fn two_tags_do_not_become_one_when_a_member_leaves() {
        check(
            Creditors::Shared,
            |s, e, a, x, y| {
                s.set_entry_parties(e, &[PartyShare::whole(x), PartyShare::whole(y)])
                    .unwrap();
                s.set_party_role(x, Role::Member, false).unwrap();
                s.set_party_creditor(x, a, false).unwrap();
            },
            false,
        );
    }

    #[test]
    fn removing_a_role_cannot_turn_a_forty_dollar_share_into_one_hundred() {
        check(
            Creditors::Shared,
            |s, e, _, x, y| {
                s.set_entry_parties(
                    e,
                    &[
                        PartyShare {
                            party: x,
                            share: Share::Amount(dec("60")),
                        },
                        PartyShare {
                            party: y,
                            share: Share::Amount(dec("40")),
                        },
                    ],
                )
                .unwrap();
                s.set_party_role(x, Role::Member, false).unwrap();
            },
            false,
        );
    }

    #[test]
    fn tagged_before_the_first_creditor_then_the_member_exits() {
        check(
            Creditors::NoneYet,
            |s, e, a, x, y| {
                s.set_entry_party(e, Some(x)).unwrap();
                s.set_party_role(x, Role::Member, false).unwrap();
                s.set_party_creditor(y, a, true).unwrap();
            },
            false,
        );
    }

    #[test]
    fn a_creditor_without_a_member_role_is_still_evidence() {
        check(
            Creditors::AliceWithoutMemberRole,
            |s, _, a, x, y| {
                s.set_party_creditor(x, a, false).unwrap();
                s.set_party_creditor(y, a, true).unwrap();
            },
            false,
        );
    }

    #[test]
    fn adding_creditors_one_at_a_time_does_not_override_the_named_payer() {
        check(
            Creditors::NoneYet,
            |s, e, a, x, y| {
                s.set_party_creditor(x, a, true).unwrap();
                s.set_party_creditor(y, a, true).unwrap();
                s.set_entry_party(e, Some(y)).unwrap();
            },
            true,
        );
    }

    #[test]
    fn the_corrected_explicit_tag_identifies_the_payer() {
        check(
            Creditors::Shared,
            |s, e, _, x, y| {
                s.set_entry_party(e, Some(x)).unwrap();
                s.set_entry_party(e, Some(y)).unwrap();
            },
            true,
        );
    }

    #[test]
    fn a_cleared_tag_does_not_decide_a_shared_purchase() {
        check(
            Creditors::Shared,
            |s, e, a, x, y| {
                s.set_entry_party(e, Some(y)).unwrap();
                s.set_entry_party(e, None).unwrap();
                s.set_party_creditor(x, a, false).unwrap();
            },
            false,
        );
    }

    #[test]
    fn a_former_vendor_tag_cannot_transfer_an_old_purchase_on_promotion() {
        check(
            Creditors::Alice,
            |s, e, a, x, y| {
                s.set_party_role(y, Role::Member, false).unwrap();
                s.set_entry_party(e, Some(y)).unwrap();
                s.set_party_creditor(x, a, false).unwrap();
                s.set_party_creditor(y, a, true).unwrap();
                s.set_party_role(y, Role::Member, true).unwrap();
            },
            false,
        );
    }

    #[test]
    fn a_late_shared_account_never_reverts_to_its_first_temporary_creditor() {
        for first_bob in [false, true] {
            for clear in [false, true] {
                check(
                    Creditors::NoneYet,
                    |s, e, due, alice, bob| {
                        let people = if first_bob {
                            [bob, alice]
                        } else {
                            [alice, bob]
                        };
                        for id in people {
                            s.set_party_creditor(id, due, true).unwrap();
                        }
                        if clear {
                            s.set_entry_party(e, Some(alice)).unwrap();
                            s.set_entry_party(e, None).unwrap();
                        }
                        s.set_party_creditor(alice, due, false).unwrap();
                    },
                    false,
                );
            }
        }
    }

    #[test]
    fn a_single_explicit_share_must_cover_the_liability() {
        for (amount, accepted) in [("40", false), ("99.99", false), ("100", true)] {
            check(
                Creditors::Shared,
                |s, e, _, _, bob| {
                    s.set_entry_parties(
                        e,
                        &[PartyShare {
                            party: bob,
                            share: Share::Amount(dec(amount)),
                        }],
                    )
                    .unwrap();
                },
                accepted,
            );
        }
    }

    #[test]
    fn naming_an_existing_creditor_before_granting_member_status_works() {
        check(
            Creditors::Shared,
            |s, e, _, _, bob| {
                s.set_party_role(bob, Role::Member, false).unwrap();
                s.set_entry_party(e, Some(bob)).unwrap();
                s.set_party_role(bob, Role::Member, true).unwrap();
            },
            true,
        );
    }

    #[test]
    fn a_conflicting_tag_needs_confirmation_after_the_account_changes_hands() {
        for confirm in [false, true] {
            check(
                Creditors::Alice,
                |s, e, due, alice, bob| {
                    s.set_entry_party(e, Some(bob)).unwrap();
                    s.set_party_creditor(alice, due, false).unwrap();
                    s.set_party_creditor(bob, due, true).unwrap();
                    if confirm {
                        s.set_entry_party(e, Some(bob)).unwrap();
                    }
                },
                confirm,
            );
        }
    }

    #[test]
    fn retagging_a_paid_purchase_cannot_reassign_it_on_either_side_of_a_return() {
        use ledger_core::{Ledger, PayerResolution, resolve_payer};
        for retag_payment in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let book = dir.path().join("retag");
            let mut s = Store::create(&book, Currency::USD).unwrap();
            let due = s
                .add_account("2180", "Advances", AccountType::Liability, None, false)
                .unwrap();
            let expense = s
                .add_account("6100", "Supplies", AccountType::Expense, None, false)
                .unwrap();
            let cash = s
                .add_account("1000", "Checking", AccountType::Asset, None, false)
                .unwrap();
            let alice = s.add_party("Alice", &[Role::Member]).unwrap();
            let bob = s.add_party("Bob", &[Role::Member]).unwrap();
            for id in [alice, bob] {
                s.set_party_creditor(id, due, true).unwrap();
            }
            let day = |n| d(2026, 3, n);
            let purchase = post(
                &mut s,
                day(1),
                "Books",
                &[(expense, Side::Debit, "100"), (due, Side::Credit, "100")],
            );
            let payment = post(
                &mut s,
                day(2),
                "Repay Alice",
                &[(due, Side::Debit, "40"), (cash, Side::Credit, "40")],
            );
            for id in [purchase, payment] {
                s.set_entry_party(id, Some(alice)).unwrap();
            }
            s.set_entry_reimbursement_allocations(
                payment,
                &[alloc(purchase, due, "40")],
                day(2),
                &Default::default(),
            )
            .unwrap();
            s.set_entry_party(purchase, Some(bob)).unwrap();
            if retag_payment {
                s.set_entry_party(payment, Some(bob)).unwrap();
            }
            s.reverse_entry(payment, day(5), "Returned").unwrap();
            let next = post(
                &mut s,
                day(6),
                "Pay Bob",
                &[(due, Side::Debit, "100"), (cash, Side::Credit, "100")],
            );
            s.set_entry_party(next, Some(bob)).unwrap();
            let verify = |l: &Ledger| {
                let payer = resolve_payer(l, purchase, due);
                let PayerResolution::Ambiguous { candidates } = &payer else {
                    panic!("reassigned to {payer:?}")
                };
                assert_eq!(
                    candidates.iter().map(|c| c.party_id).collect::<Vec<_>>(),
                    vec![alice, bob]
                );
                for (date, paid) in [(1, "0"), (3, "40"), (6, "0")] {
                    let r = l.reimbursements_report(day(date), &[]).unwrap();
                    assert_eq!(r.expenses[0].payer, payer);
                    assert_eq!(r.expenses[0].open, None);
                    assert_eq!(r.outstanding, Decimal::ZERO);
                    assert_eq!(r.review_credits, dec("100"));
                    assert_eq!(r.known_paid, dec(paid));
                }
            };
            verify(s.ledger());
            let bytes = journal_bytes(&book);
            drop(s);
            let mut s = Store::open(&book).unwrap();
            verify(s.ledger());
            verify(Snapshot::load(&book).unwrap().ledger());
            assert!(
                s.set_entry_reimbursement_allocations(
                    next,
                    &[alloc(purchase, due, "100")],
                    day(6),
                    &Default::default()
                )
                .is_err()
            );
            assert_eq!(journal_bytes(&book), bytes);
            s.verify().unwrap();
        }
    }
}

#[test]
fn resending_a_past_members_name_cannot_pay_another_or_drop_a_joint_claim() {
    use ledger_core::{Ledger, PartyShare, Role, resolve_payer};
    for (creditor, member, early_tag, joint, payment_tag) in [
        (true, true, true, false, false),
        (false, true, true, false, false),
        (false, true, false, false, false),
        (true, true, true, true, false),
        (true, false, false, false, false),
        (false, true, false, false, true),
        (false, false, false, false, true), // A payment to a merchant.
        (true, true, true, true, true),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let book = dir.path().join("member-exit");
        let mut s = Store::create(&book, Currency::USD).unwrap();
        let due = s
            .add_account("2180", "Advances", AccountType::Liability, None, false)
            .unwrap();
        let expense = s
            .add_account("6100", "Supplies", AccountType::Expense, None, false)
            .unwrap();
        let bank = s
            .add_account("1000", "Checking", AccountType::Asset, None, false)
            .unwrap();
        let alice = s.add_party("Alice", &[Role::Member]).unwrap();
        let bob = s
            .add_party("Other payee", if member { &[Role::Member] } else { &[] })
            .unwrap();
        s.set_party_creditor(alice, due, true).unwrap();
        let day = d(2026, 4, 9);
        let purchase = post(
            &mut s,
            day,
            "Supplies",
            &[(expense, Side::Debit, "100"), (due, Side::Credit, "100")],
        );
        let payment = post(
            &mut s,
            day,
            "Payee",
            &[(due, Side::Debit, "100"), (bank, Side::Credit, "100")],
        );
        let tagged = if payment_tag { payment } else { purchase };
        let tag = |s: &mut Store| {
            if joint {
                s.set_entry_parties(tagged, &[PartyShare::whole(alice), PartyShare::whole(bob)])
                    .unwrap();
            } else {
                s.set_entry_party(tagged, Some(bob)).unwrap();
            }
        };
        if creditor {
            s.set_party_creditor(bob, due, true).unwrap();
        }
        if early_tag {
            tag(&mut s);
        }
        if creditor {
            s.set_party_creditor(bob, due, false).unwrap();
        }
        if member {
            s.set_party_role(bob, Role::Member, false).unwrap();
        }
        tag(&mut s);
        let verify = |l: &Ledger| {
            assert_eq!(
                resolve_payer(l, tagged, due).known_party_id(),
                None,
                "creditor={creditor} member={member} early={early_tag} joint={joint} payment={payment_tag}"
            );
            let r = l.reimbursements_report(day, &[]).unwrap();
            assert_eq!(r.known_paid, Decimal::ZERO);
            assert_eq!(
                r.outstanding,
                if payment_tag {
                    dec("100")
                } else {
                    Decimal::ZERO
                }
            );
            assert_eq!(
                r.review_credits,
                if payment_tag {
                    Decimal::ZERO
                } else {
                    dec("100")
                }
            );
            assert_eq!(r.unallocated_payments, dec("100"));
        };
        let link = |s: &mut Store| {
            s.set_entry_reimbursement_allocations(
                payment,
                &[alloc(purchase, due, "100")],
                day,
                &Default::default(),
            )
        };
        let before = journal_bytes(&book);
        verify(s.ledger());
        assert!(link(&mut s).is_err());
        drop(s);
        let mut s = Store::open(&book).unwrap();
        verify(s.ledger());
        verify(Snapshot::load(&book).unwrap().ledger());
        assert!(link(&mut s).is_err());
        assert_eq!(journal_bytes(&book), before);
        s.verify().unwrap();
        // Correcting the tag to the member, with evidence, is still possible.
        s.set_entry_party(tagged, Some(alice)).unwrap();
        link(&mut s).unwrap();
        assert_eq!(
            s.ledger()
                .reimbursements_report(day, &[])
                .unwrap()
                .known_paid,
            dec("100")
        );
    }
}
