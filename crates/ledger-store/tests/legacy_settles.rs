//! Legacy ID-only links on file: a refused update leaves the journal as it
//! was, a drop on purpose survives a restart in every format, and what older
//! versions journaled replays as they recorded it (WB-ledger-15, BS-entry-4).

use chrono::NaiveDate;
use ledger_core::{
    AccountId, AccountType, AllocationReplaceOptions, Currency, EntryId, Money,
    ReimbursementAllocation, Role, Side,
};
use ledger_store::format::{KNOWN_FEATURES, REIMBURSEMENT_ALLOCATIONS};
use ledger_store::{JournalWriter, Snapshot, Store, StoreError};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::str::FromStr;

fn day(n: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 2, n).unwrap()
}

fn alloc(expense_id: EntryId, account_id: AccountId, amount: &str) -> ReimbursementAllocation {
    ReimbursementAllocation {
        expense_id,
        account_id,
        amount: Decimal::from_str(amount).unwrap(),
    }
}

fn replace() -> AllocationReplaceOptions {
    AllocationReplaceOptions {
        replace: true,
        ..Default::default()
    }
}

fn journal(book: &Path) -> Vec<u8> {
    std::fs::read(book.join("journal.jsonl")).unwrap()
}

/// The payload of the journal's last line.
fn last_payload(book: &Path) -> Value {
    let text = String::from_utf8(journal(book)).unwrap();
    let line: Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
    assert_eq!(line["type"], "entry.settles", "{line}");
    line["payload"].clone()
}

struct Books {
    _dir: tempfile::TempDir,
    book: PathBuf,
    s: Store,
    alice: AccountId,
    bob: AccountId,
    /// $100 owed $60 to Alice and $40 to Bob.
    shared: EntryId,
    /// $10 owed to Alice.
    small: EntryId,
    /// Pays Alice $70 and Bob $40, linked by ID to both.
    payment: EntryId,
}

/// Books in the current format, or in the one before exact allocations.
fn books(current: bool) -> Books {
    let dir = tempfile::tempdir().unwrap();
    let book = dir.path().join("book");
    std::fs::create_dir_all(&book).unwrap();
    let features: Vec<&str> = KNOWN_FEATURES
        .iter()
        .copied()
        .filter(|f| current || *f != REIMBURSEMENT_ALLOCATIONS)
        .collect();
    let mut w = JournalWriter::open(&book.join("journal.jsonl")).unwrap();
    w.append("store.created", json!({"base_currency": "USD"}))
        .unwrap();
    w.append(
        "journal.format_set",
        json!({"format": 2, "features": features}),
    )
    .unwrap();
    drop(w);

    let mut s = Store::open(&book).unwrap();
    let mut add = |code, name, ty| s.add_account(code, name, ty, None, false).unwrap();
    let cash = add("1000", "Checking", AccountType::Asset);
    let alice = add("2100", "Due to Alice", AccountType::Liability);
    let bob = add("2160", "Due to Bob", AccountType::Liability);
    let supplies = add("6100", "Supplies", AccountType::Expense);
    for (name, account) in [("Alice", alice), ("Bob", bob)] {
        let member = s.add_party(name, &[Role::Member]).unwrap();
        s.set_party_creditor(member, account, true).unwrap();
    }
    let mut post = |date, lines: &[(AccountId, Side, &str)]| {
        let e = s.create_entry(date, "Example").unwrap();
        for &(account, side, amount) in lines {
            let amount = Money::new(Decimal::from_str(amount).unwrap(), Currency::USD);
            s.add_line(e, account, side, amount).unwrap();
        }
        s.post_entry(e).unwrap();
        e
    };
    let shared = post(
        day(1),
        &[
            (supplies, Side::Debit, "100.00"),
            (alice, Side::Credit, "60.00"),
            (bob, Side::Credit, "40.00"),
        ],
    );
    let small = post(
        day(1),
        &[
            (supplies, Side::Debit, "10.00"),
            (alice, Side::Credit, "10.00"),
        ],
    );
    let payment = post(
        day(2),
        &[
            (alice, Side::Debit, "70.00"),
            (bob, Side::Debit, "40.00"),
            (cash, Side::Credit, "110.00"),
        ],
    );
    s.set_entry_settles(payment, &[shared, small]).unwrap();
    Books {
        _dir: dir,
        book,
        s,
        alice,
        bob,
        shared,
        small,
        payment,
    }
}

#[test]
fn a_refused_drop_writes_nothing_in_either_format() {
    for current in [true, false] {
        let mut b = books(current);
        let head = journal(&b.book);
        for list in [vec![], vec![b.shared], vec![b.small]] {
            assert!(b.s.set_entry_settles(b.payment, &list).is_err());
        }
        let without_bob = [
            alloc(b.shared, b.alice, "60.00"),
            alloc(b.small, b.alice, "10.00"),
        ];
        for list in [&[][..], &without_bob[..1], &without_bob[..]] {
            assert!(
                b.s.set_entry_reimbursement_allocations(
                    b.payment,
                    list,
                    day(5),
                    &Default::default()
                )
                .is_err()
            );
        }
        assert_eq!(journal(&b.book), head);
        b.s.verify().unwrap();
        drop(b.s);
        let s = Store::open(&b.book).unwrap();
        assert!(s.ledger().entry_has_legacy_settles(b.payment));
        assert_eq!(s.ledger().entry_settles(b.payment), [b.shared, b.small]);
    }
}

/// An older format can't hold an amount, but it can hold "no links".
#[test]
fn clearing_on_purpose_survives_a_restart_in_either_format() {
    for current in [true, false] {
        let mut b = books(current);
        b.s.set_entry_reimbursement_allocations(b.payment, &[], day(5), &replace())
            .unwrap();
        let wrote = last_payload(&b.book);
        assert_eq!(wrote["settles"], json!([]));
        assert_eq!(wrote.get("allocations").is_some(), current, "{wrote}");
        assert!(b.s.ledger().entry_settles(b.payment).is_empty());
        // An intentional shorter list: clear, then record it.
        b.s.set_entry_settles(b.payment, &[b.shared]).unwrap();
        b.s.verify().unwrap();

        let head = journal(&b.book);
        let amount = [alloc(b.shared, b.alice, "60.00")];
        let r =
            b.s.set_entry_reimbursement_allocations(b.payment, &amount, day(5), &replace());
        if current {
            r.unwrap();
        } else {
            assert!(
                matches!(r, Err(StoreError::FormatUpgradePending { .. })),
                "{r:?}"
            );
            assert_eq!(journal(&b.book), head);
        }
        drop(b.s);
        let s = Store::open(&b.book).unwrap();
        s.verify().unwrap();
        assert_eq!(s.ledger().entry_settles(b.payment), [b.shared]);
        assert_eq!(s.ledger().entry_has_legacy_settles(b.payment), !current);
    }
}

#[test]
fn a_complete_upgrade_keeps_every_pair_after_a_restart() {
    let mut b = books(false);
    b.s.upgrade_format().unwrap();
    let all = [
        alloc(b.shared, b.alice, "60.00"),
        alloc(b.shared, b.bob, "40.00"),
        alloc(b.small, b.alice, "10.00"),
    ];
    b.s.set_entry_reimbursement_allocations(b.payment, &all, day(5), &Default::default())
        .unwrap();
    // And no ID-only list takes it back.
    let head = journal(&b.book);
    for list in [vec![], vec![b.shared, b.small]] {
        assert!(b.s.set_entry_settles(b.payment, &list).is_err());
    }
    assert_eq!(journal(&b.book), head);
    drop(b.s);
    let s = Store::open(&b.book).unwrap();
    s.verify().unwrap();
    assert_eq!(
        s.ledger().entry_reimbursement_allocations(b.payment),
        Some(&all[..])
    );
}

/// Older versions wrote these without the guard. The books still open, with
/// the links each line left.
#[test]
fn unguarded_replacements_on_file_replay_as_recorded() {
    let b = books(true);
    drop(b.s);
    let id_only = |list: Vec<EntryId>| json!({"entry_id": b.payment, "settles": list});
    let steps = [
        (id_only(vec![b.small]), vec![b.small], true),
        (id_only(vec![]), vec![], false),
        (
            id_only(vec![b.shared, b.small]),
            vec![b.shared, b.small],
            true,
        ),
        (
            json!({
                "entry_id": b.payment, "settles": [b.shared], "as_of": "2026-02-05",
                "allocations": [
                    {"expense_id": b.shared, "account_id": b.alice, "amount": "60.00"}
                ],
            }),
            vec![b.shared],
            false,
        ),
    ];
    for (payload, links, legacy) in steps {
        let mut w = JournalWriter::open(&b.book.join("journal.jsonl")).unwrap();
        w.append("entry.settles", payload).unwrap();
        drop(w);
        let head = journal(&b.book);
        let snap = Snapshot::load(&b.book).unwrap();
        assert_eq!(snap.ledger().entry_settles(b.payment), links);
        let s = Store::open(&b.book).unwrap();
        s.verify().unwrap();
        assert_eq!(s.ledger().entry_settles(b.payment), links);
        assert_eq!(s.ledger().entry_has_legacy_settles(b.payment), legacy);
        assert_eq!(journal(&b.book), head, "opening rewrites nothing");
    }
}
