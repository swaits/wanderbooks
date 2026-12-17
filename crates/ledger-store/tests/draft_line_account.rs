//! Store tests for in-place draft line recategorization (`entry.line_account_set`
//! under journal feature `draft_line_account`): rehearse-before-journal, feature
//! gate, replay, restart, Snapshot parity, SQLite projection, and preservation.

use chrono::NaiveDate;
use ledger_core::{AccountType, Currency, DraftState, Money, Side};
use ledger_store::format::{DRAFT_LINE_ACCOUNT, EVENT_TYPES, KNOWN_FEATURES};
use ledger_store::{DiskCheck, JOURNAL_FILE, JournalFormat, Snapshot, Store, StoreError};
use rust_decimal::Decimal;
use std::path::PathBuf;

struct TestDir(PathBuf);
impl std::ops::Deref for TestDir {
    type Target = std::path::Path;
    fn deref(&self) -> &std::path::Path {
        &self.0
    }
}
impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn test_dir(name: &str) -> TestDir {
    let dir = std::env::temp_dir().join(format!(
        "wanderbooks-store-recat-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    TestDir(dir)
}

fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

fn usd(cents: i64) -> Money {
    Money::new(Decimal::new(cents, 2), Currency::USD)
}

#[test]
fn draft_line_account_waits_for_feature_upgrade_and_journals_nothing_on_refusal() {
    assert!(EVENT_TYPES.contains(&"entry.line_account_set"));
    assert!(KNOWN_FEATURES.contains(&DRAFT_LINE_ACCOUNT));

    let dir = test_dir("feature-gate");
    let mut s = Store::create_in_format(&dir, Currency::USD, &JournalFormat::default()).unwrap();
    let cash = s
        .add_account("1000", "Cash", AccountType::Asset, None, false)
        .unwrap();
    let uncat = s
        .add_account("6999", "Uncategorized", AccountType::Expense, None, false)
        .unwrap();
    let software = s
        .add_account("6200", "Software", AccountType::Expense, None, false)
        .unwrap();
    let e = s.create_entry(d(2026, 4, 10), "Linear").unwrap();
    s.add_line(e, uncat, Side::Debit, usd(2500)).unwrap();
    s.add_line(e, cash, Side::Credit, usd(2500)).unwrap();

    let lines_before = std::fs::read_to_string(dir.join(JOURNAL_FILE))
        .unwrap()
        .lines()
        .count();
    match s.set_draft_line_account(e, 0, uncat, software) {
        Err(StoreError::FormatUpgradePending { need, .. }) => {
            assert_eq!(need, "the journal feature draft_line_account");
        }
        other => panic!("expected FormatUpgradePending, got {other:?}"),
    }
    let lines_after = std::fs::read_to_string(dir.join(JOURNAL_FILE))
        .unwrap()
        .lines()
        .count();
    assert_eq!(lines_before, lines_after, "refusal must journal nothing");

    // Upgrade format, then recategorize succeeds.
    s.upgrade_format().unwrap();
    s.set_draft_line_account(e, 0, uncat, software).unwrap();
    assert_eq!(
        s.ledger().get_entry(e).unwrap().lines()[0].account,
        software
    );
    s.verify().unwrap();
}

#[test]
fn recategorize_replays_restarts_and_matches_snapshot_and_sqlite_projection() {
    let dir = test_dir("replay-snap-sqlite");
    let mut s = Store::create(&dir, Currency::USD).unwrap();
    let cash = s
        .add_account("1000", "Cash", AccountType::Asset, None, false)
        .unwrap();
    let uncat = s
        .add_account("6999", "Uncategorized", AccountType::Expense, None, false)
        .unwrap();
    let software = s
        .add_account("6200", "Software", AccountType::Expense, None, false)
        .unwrap();
    let travel = s
        .add_account("6300", "Travel", AccountType::Expense, None, false)
        .unwrap();
    let class = s.add_class("Core").unwrap();
    let vendor = s.add_vendor("Acme").unwrap();
    let party = s.ledger().party_of_vendor(vendor).unwrap();

    let e = s.create_entry(d(2026, 4, 12), "Acme SaaS").unwrap();
    s.add_line_fx(
        e,
        uncat,
        Side::Debit,
        Currency::EUR,
        Decimal::new(5000, 2),
        Decimal::new(110, 2),
    )
    .unwrap();
    s.add_line(e, cash, Side::Credit, usd(5500)).unwrap();
    s.set_line_class(e, 0, Some(class)).unwrap();
    s.set_entry_party(e, Some(party)).unwrap();
    s.set_draft_state(
        e,
        DraftState::AwaitingEvidence {
            note: "invoice arriving".into(),
        },
    )
    .unwrap();
    let (att_id, _, _) = s
        .attach_receipt(
            Some(e),
            "acme.pdf",
            "application/pdf",
            b"%PDF-1.4 acme",
            None,
        )
        .unwrap();

    // Failed recategorization (stale expected account) journals nothing.
    let lines_before_fail = std::fs::read_to_string(dir.join(JOURNAL_FILE))
        .unwrap()
        .lines()
        .count();
    assert!(s.set_draft_line_account(e, 0, travel, software).is_err());
    let lines_after_fail = std::fs::read_to_string(dir.join(JOURNAL_FILE))
        .unwrap()
        .lines()
        .count();
    assert_eq!(lines_before_fail, lines_after_fail);

    // Real recategorization in place: uncat -> software, then software -> travel -> software.
    s.set_draft_line_account(e, 0, uncat, software).unwrap();
    s.set_draft_line_account(e, 0, software, travel).unwrap();
    s.set_draft_line_account(e, 0, travel, software).unwrap();

    // Check snapshot before posting (while still a draft) matches Store and SQLite disk!
    let mut snap = Snapshot::load(&dir).unwrap();
    assert_eq!(snap.ledger(), s.ledger());
    assert_eq!(snap.check_disk(), DiskCheck::Matches);
    s.verify().unwrap();

    // Reopen Store (restart) while still draft: everything preserved.
    drop(s);
    let mut s = Store::open(&dir).unwrap();
    let draft = s.ledger().get_entry(e).unwrap();
    assert_eq!(draft.lines()[0].account, software);
    assert_eq!(draft.lines()[0].class_id, Some(class));
    assert_eq!(draft.lines()[0].foreign_currency, Some(Currency::EUR));
    assert_eq!(draft.lines()[0].foreign_amount, Some(Decimal::new(5000, 2)));
    assert_eq!(s.ledger().entry_party(e), Some(party));
    assert_eq!(s.list_attachments(Some(e)).unwrap()[0].id, att_id);
    assert_eq!(
        draft.draft_state(),
        &DraftState::AwaitingEvidence {
            note: "invoice arriving".into()
        }
    );

    // Post the recategorized draft and verify Store, Snapshot::refresh, and SQLite projection!
    s.post_entry(e).unwrap();
    s.verify().unwrap();
    let refreshed = snap.refresh().unwrap();
    assert!(refreshed > 0);
    assert_eq!(snap.ledger(), s.ledger());
    assert_eq!(snap.check_disk(), DiskCheck::Matches);
    assert_eq!(
        s.ledger().account_balance(software),
        Ok(Decimal::new(5500, 2))
    );
    assert_eq!(s.ledger().account_balance(uncat), Ok(Decimal::ZERO));

    // Confirm SQLite projection query (`search_entries_in`) finds the posted entry under `software`, not `uncat`!
    let under_software = s
        .search_entries_in(Some(software), (None, None), None, None, 10, 0)
        .unwrap();
    assert_eq!(under_software.len(), 1);
    assert_eq!(under_software[0].id, e);
    let under_uncat = s
        .search_entries_in(Some(uncat), (None, None), None, None, 10, 0)
        .unwrap();
    assert!(under_uncat.is_empty());

    // Final restart after posting verifies identical ledger & SQLite projection.
    drop(s);
    let reopened = Store::open(&dir).unwrap();
    reopened.verify().unwrap();
    let fresh_snap = Snapshot::load(&dir).unwrap();
    assert_eq!(fresh_snap.ledger(), reopened.ledger());
    assert_eq!(fresh_snap.check_disk(), DiskCheck::Matches);
}
