//! In-place recategorization of a draft line's account (`Ledger::set_draft_line_account`).
//!
//! Tests preservation of draft identity, amounts, sides, class, FX metadata,
//! draft state, and party/vendor/instrument/settles tags, approval fingerprint
//! invalidation, and adversarial rejections.

use chrono::NaiveDate;
use ledger_core::{
    AccountType, Currency, DraftState, EntryStatus, Ledger, LedgerError, Money, PartyShare,
    RECEIVABLES, Share, Side,
};
use rust_decimal::Decimal;

fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

fn usd(cents: i64) -> Money {
    Money::new(Decimal::new(cents, 2), Currency::USD)
}

fn setup() -> (Ledger, u64, u64, u64, u64, u64, u64) {
    let mut l = Ledger::new(Currency::USD);
    let cash = l
        .add_account("1000", "Cash", AccountType::Asset, None, false)
        .unwrap();
    let uncat = l
        .add_account(
            "6999",
            "Uncategorized Expense",
            AccountType::Expense,
            None,
            false,
        )
        .unwrap();
    let software = l
        .add_account("6200", "Software", AccountType::Expense, None, false)
        .unwrap();
    let travel = l
        .add_account("6300", "Travel", AccountType::Expense, None, false)
        .unwrap();
    let header = l
        .add_account("6000", "Expenses", AccountType::Expense, None, true)
        .unwrap();
    let ar = l
        .add_account(
            "1200",
            "Accounts Receivable",
            AccountType::Asset,
            None,
            false,
        )
        .unwrap();
    l.assign_role(RECEIVABLES.key, Some(ar)).unwrap();
    (l, cash, uncat, software, travel, header, ar)
}

#[test]
fn recategorize_preserves_identity_amounts_sides_class_fx_state_and_tags() {
    let (mut l, cash, uncat, software, _travel, _header, _ar) = setup();
    let class = l.add_class("Core").unwrap();
    let vendor = l.add_vendor("Linear").unwrap();
    let party = l.party_of_vendor(vendor).unwrap();
    let inst = l
        .add_instrument(
            ledger_core::InstrumentKind::Bank,
            "Operating Checking",
            Some("1234"),
            None,
            cash,
        )
        .unwrap();

    let e = l
        .try_create_entry(d(2026, 4, 10), "Linear subscription")
        .unwrap();
    l.add_line_fx(
        e,
        uncat,
        Side::Debit,
        Currency::EUR,
        Decimal::new(10000, 2),
        Decimal::new(110, 2),
    )
    .unwrap();
    l.add_line(e, cash, Side::Credit, usd(11000)).unwrap();
    l.set_line_class(e, 0, Some(class)).unwrap();
    l.set_entry_party(e, Some(party)).unwrap();
    l.set_entry_instrument(e, Some(inst)).unwrap();
    l.set_draft_state(
        e,
        DraftState::AwaitingEvidence {
            note: "waiting on PDF".into(),
        },
    )
    .unwrap();

    l.set_draft_line_account(e, 0, uncat, software).unwrap();

    let got = l.get_entry(e).unwrap();
    assert_eq!(got.id(), e);
    assert_eq!(got.date(), d(2026, 4, 10));
    assert_eq!(got.description(), "Linear subscription");
    assert_eq!(got.status(), EntryStatus::Draft);
    assert_eq!(
        got.draft_state(),
        &DraftState::AwaitingEvidence {
            note: "waiting on PDF".into()
        }
    );
    assert_eq!(got.lines().len(), 2);
    assert_eq!(got.lines()[0].account, software);
    assert_eq!(got.lines()[0].side, Side::Debit);
    assert_eq!(got.lines()[0].amount, usd(11000));
    assert_eq!(got.lines()[0].foreign_currency, Some(Currency::EUR));
    assert_eq!(got.lines()[0].foreign_amount, Some(Decimal::new(10000, 2)));
    assert_eq!(got.lines()[0].class_id, Some(class));
    assert_eq!(got.lines()[1].account, cash);
    assert_eq!(got.lines()[1].side, Side::Credit);
    assert_eq!(got.lines()[1].amount, usd(11000));
    assert_eq!(l.entry_party(e), Some(party));
    assert_eq!(l.entry_instrument(e), Some(inst));

    // Posts cleanly after recategorization and moves the new account's balance.
    l.post_entry(e).unwrap();
    assert_eq!(l.account_balance(software), Ok(Decimal::new(11000, 2)));
    assert_eq!(l.account_balance(uncat), Ok(Decimal::ZERO));
    assert_eq!(l.account_balance(cash), Ok(Decimal::new(-11000, 2)));
}

#[test]
fn recategorize_rejects_stale_expected_posted_closed_placeholder_control_noop_and_out_of_range() {
    let (mut l, cash, uncat, software, travel, header, ar) = setup();
    let e = l.try_create_entry(d(2026, 4, 10), "Office").unwrap();
    l.add_line(e, uncat, Side::Debit, usd(5000)).unwrap();
    l.add_line(e, cash, Side::Credit, usd(5000)).unwrap();

    // 1. Unknown entry
    assert_eq!(
        l.set_draft_line_account(9999, 0, uncat, software),
        Err(LedgerError::UnknownEntry(9999))
    );
    // 2. Line index out of range
    assert_eq!(
        l.set_draft_line_account(e, 2, uncat, software),
        Err(LedgerError::LineIndexOutOfRange(2, e))
    );
    // 3. Stale expected account
    assert!(matches!(
        l.set_draft_line_account(e, 0, travel, software),
        Err(LedgerError::DraftLineAccountMismatch { entry, line_index: 0, .. }) if entry == e
    ));
    // 4. Unknown new account
    assert_eq!(
        l.set_draft_line_account(e, 0, uncat, 9999),
        Err(LedgerError::UnknownAccount(9999))
    );
    // 5. Placeholder new account
    assert!(matches!(
        l.set_draft_line_account(e, 0, uncat, header),
        Err(LedgerError::PlaceholderAccount(_))
    ));
    // 6. Control account target
    assert!(matches!(
        l.set_draft_line_account(e, 0, uncat, ar),
        Err(LedgerError::UntaggedControlLine { .. })
    ));
    // 7. No-op (same account)
    assert!(matches!(
        l.set_draft_line_account(e, 0, uncat, uncat),
        Err(LedgerError::InvalidDraft(_))
    ));

    // Entry untouched after all refusals.
    assert_eq!(l.get_entry(e).unwrap().lines()[0].account, uncat);

    // 8. Posted entry immutable
    l.post_entry(e).unwrap();
    assert_eq!(
        l.set_draft_line_account(e, 0, uncat, software),
        Err(LedgerError::PostedEntryImmutable)
    );

    // 9. Closed period (legacy door creates a draft in a closed period)
    let p = l
        .create_period("Jan 2026", d(2026, 1, 1), d(2026, 1, 31))
        .unwrap();
    l.close_period(p).unwrap();
    let closed_draft = l.create_entry(d(2026, 1, 15), "Legacy closed draft");
    l.add_line(closed_draft, uncat, Side::Debit, usd(1000))
        .unwrap();
    l.add_line(closed_draft, cash, Side::Credit, usd(1000))
        .unwrap();
    assert!(matches!(
        l.set_draft_line_account(closed_draft, 0, uncat, software),
        Err(LedgerError::ClosedPeriod(pid, _)) if pid == p
    ));
}

#[test]
fn recategorize_invalidates_prior_approval_fingerprint() {
    let (mut l, cash, uncat, software, _travel, _header, _ar) = setup();
    let src = ledger_core::settings::Source {
        decided_by: "Owner".into(),
        decided_on: d(2026, 4, 1),
        citation: None,
        note: None,
    };
    l.apply_settings(
        &[ledger_core::settings::Change {
            key: "policy.approval_rules".into(),
            value: Some(serde_json::json!("enforce")),
        }],
        &src,
        1,
    )
    .unwrap();
    let rule = ledger_core::conventions::NewConvention {
        id: "over-100".into(),
        kind: ledger_core::conventions::ConventionKind::ApprovalRule,
        title: "Over 100".into(),
        body_md: "Approve over 100".into(),
        structured: Some(serde_json::json!({"approver": "Pat", "amount_over": "100"})),
        source: src.clone(),
    };
    l.apply_convention(rule, 2).unwrap();

    let e = l.try_create_entry(d(2026, 4, 10), "Big purchase").unwrap();
    l.add_line(e, uncat, Side::Debit, usd(25000)).unwrap();
    l.add_line(e, cash, Side::Credit, usd(25000)).unwrap();

    assert_eq!(l.approvals_missing(e).unwrap().len(), 1);
    let approval = l.check_approval(e, "Pat", None, &src).unwrap();
    l.apply_approval(e, approval).unwrap();
    assert!(l.approvals_missing(e).unwrap().is_empty());

    // Recategorizing changes the draft's approval fingerprint -> approval is stale!
    l.set_draft_line_account(e, 0, uncat, software).unwrap();
    assert_eq!(
        l.approvals_missing(e).unwrap(),
        vec![("over-100".to_string(), "Pat".to_string())]
    );
}

#[test]
fn recategorize_rejects_inconsistent_party_shares_when_settings_configured() {
    let (mut l, cash, uncat, software, _travel, _header, _ar) = setup();
    let src = ledger_core::settings::Source {
        decided_by: "Owner".into(),
        decided_on: d(2026, 4, 1),
        citation: None,
        note: None,
    };
    l.apply_settings(
        &[ledger_core::settings::Change {
            key: "books.cash_accounts".into(),
            value: Some(serde_json::json!(["1000"])),
        }],
        &src,
        1,
    )
    .unwrap();
    let v1 = l.add_vendor("Alice").unwrap();
    let p1 = l.party_of_vendor(v1).unwrap();
    let p2 = l.add_party("Bob", &[]).unwrap();

    // Split purchase: Dr Uncat 60, Dr Software 40 / Cr Cash 100.
    // Net cash moved is 100, matching Amount(60) + Amount(40).
    let e = l.try_create_entry(d(2026, 4, 10), "Split expense").unwrap();
    l.add_line(e, uncat, Side::Debit, usd(6000)).unwrap();
    l.add_line(e, software, Side::Debit, usd(4000)).unwrap();
    l.add_line(e, cash, Side::Credit, usd(10000)).unwrap();
    l.set_entry_parties(
        e,
        &[
            PartyShare {
                party: p1,
                share: Share::Amount(Decimal::new(6000, 2)),
            },
            PartyShare {
                party: p2,
                share: Share::Amount(Decimal::new(4000, 2)),
            },
        ],
    )
    .unwrap();

    // Moving the $40 Software debit onto Cash reduces net cash moved to $60,
    // making the existing 60 + 40 = 100 party amounts inconsistent!
    let err = l.set_draft_line_account(e, 1, software, cash).unwrap_err();
    assert!(matches!(err, LedgerError::InvalidParty(_)), "got {err:?}");
    assert_eq!(l.get_entry(e).unwrap().lines()[1].account, software);
}

#[test]
fn recategorize_rejects_inconsistent_multi_member_derived_capital_shares() {
    let (mut l, cash, _uncat, _software, _travel, _header, _ar) = setup();
    let cap_a = l
        .add_account("3000", "Alice Capital", AccountType::Equity, None, false)
        .unwrap();
    let cap_b = l
        .add_account("3001", "Bob Capital", AccountType::Equity, None, false)
        .unwrap();
    let other_eq = l
        .add_account("3099", "Other Equity", AccountType::Equity, None, false)
        .unwrap();
    let ma = l.add_party("Alice", &[ledger_core::Role::Member]).unwrap();
    let mb = l.add_party("Bob", &[ledger_core::Role::Member]).unwrap();
    let src = ledger_core::settings::Source {
        decided_by: "Owner".into(),
        decided_on: d(2026, 4, 1),
        citation: None,
        note: None,
    };
    l.apply_settings(
        &[
            ledger_core::settings::Change {
                key: "books.cash_accounts".into(),
                value: Some(serde_json::json!(["1000"])),
            },
            ledger_core::settings::Change {
                key: "company.members".into(),
                value: Some(serde_json::json!([
                    {"name": "Alice", "share": "0.5", "capital_account": "3000"},
                    {"name": "Bob", "share": "0.5", "capital_account": "3001"}
                ])),
            },
        ],
        &src,
        1,
    )
    .unwrap();

    let e = l
        .try_create_entry(d(2026, 4, 10), "Joint contribution")
        .unwrap();
    l.add_line(e, cash, Side::Debit, usd(30000)).unwrap();
    l.add_line(e, cap_a, Side::Credit, usd(20000)).unwrap();
    l.add_line(e, cap_b, Side::Credit, usd(10000)).unwrap();
    l.set_entry_parties(e, &[PartyShare::whole(ma), PartyShare::whole(mb)])
        .unwrap();

    // Moving Bob's capital line to Other Equity leaves members' capital lines
    // summing to 200 while total equity moved is 300 -> refused.
    let err = l.set_draft_line_account(e, 2, cap_b, other_eq).unwrap_err();
    assert!(matches!(err, LedgerError::InvalidParty(_)), "got {err:?}");
    assert_eq!(l.get_entry(e).unwrap().lines()[2].account, cap_b);
}

// ---- a recategorization never erases the transaction it recategorizes ----

/// A draft with the given `(account, side, cents)` lines, in that order.
fn draft_of(l: &mut Ledger, lines: &[(u64, Side, i64)]) -> u64 {
    let e = l
        .try_create_entry(d(2026, 4, 11), "Office supplies")
        .unwrap();
    for (account, side, cents) in lines {
        l.add_line(e, *account, *side, usd(*cents)).unwrap();
    }
    e
}

/// The accounts of an entry's lines, in order.
fn accounts_of(l: &Ledger, e: u64) -> Vec<u64> {
    l.get_entry(e)
        .unwrap()
        .lines()
        .iter()
        .map(|line| line.account)
        .collect()
}

/// Dr expense 50 / Cr cash 50, the expense line set to cash: both sides on
/// one account, every account nets to zero, the purchase is gone. Refused
/// from either side, with the draft untouched.
#[test]
fn recategorize_refuses_to_put_both_sides_of_a_two_line_draft_on_one_account() {
    let (mut l, cash, _uncat, software, ..) = setup();
    let e = draft_of(
        &mut l,
        &[(software, Side::Debit, 5000), (cash, Side::Credit, 5000)],
    );
    for (index, from, to) in [(0, software, cash), (1, cash, software)] {
        let err = l.set_draft_line_account(e, index, from, to).unwrap_err();
        assert!(
            matches!(&err, LedgerError::InvalidDraft(m) if m.contains("nets to nothing")),
            "{err:?}"
        );
        assert_eq!(accounts_of(&l, e), vec![software, cash], "draft untouched");
    }
}

/// A split: Dr expense 50 / Cr cash 30 / Cr cash 20 collapses the same way,
/// though no line is alone on its account.
#[test]
fn recategorize_refuses_a_collapse_of_a_split_draft() {
    let (mut l, cash, _uncat, software, ..) = setup();
    let e = draft_of(
        &mut l,
        &[
            (software, Side::Debit, 5000),
            (cash, Side::Credit, 3000),
            (cash, Side::Credit, 2000),
        ],
    );
    let err = l.set_draft_line_account(e, 0, software, cash).unwrap_err();
    assert!(matches!(err, LedgerError::InvalidDraft(_)), "{err:?}");
    // Dr software 30 / Dr travel 20 / Cr travel 20 / Cr cash 30: setting the
    // cash line to software leaves every account at zero.
    let (mut l, cash, _uncat, software, travel, ..) = setup();
    let e = draft_of(
        &mut l,
        &[
            (software, Side::Debit, 3000),
            (travel, Side::Debit, 2000),
            (travel, Side::Credit, 2000),
            (cash, Side::Credit, 3000),
        ],
    );
    let err = l.set_draft_line_account(e, 3, cash, software).unwrap_err();
    assert!(matches!(err, LedgerError::InvalidDraft(_)), "{err:?}");
    assert_eq!(accounts_of(&l, e), vec![software, travel, travel, cash]);
}

/// Ordinary recategorization is untouched: a split that keeps a net
/// movement, a line moved between two other accounts, an unfinished draft
/// with one line or with two lines on the same side.
#[test]
fn recategorize_still_allows_what_keeps_a_net_movement() {
    let (mut l, cash, uncat, software, travel, ..) = setup();
    // Dr software 30 / Dr travel 20 / Cr cash 50: software -> cash leaves
    // cash at Cr 20 and travel at Dr 20.
    let e = draft_of(
        &mut l,
        &[
            (software, Side::Debit, 3000),
            (travel, Side::Debit, 2000),
            (cash, Side::Credit, 5000),
        ],
    );
    l.set_draft_line_account(e, 0, software, cash).unwrap();
    assert_eq!(accounts_of(&l, e), vec![cash, travel, cash]);
    // The ordinary retag.
    let e = draft_of(
        &mut l,
        &[(uncat, Side::Debit, 5000), (cash, Side::Credit, 5000)],
    );
    l.set_draft_line_account(e, 0, uncat, software).unwrap();
    assert_eq!(accounts_of(&l, e), vec![software, cash]);
    // One unfinished line.
    let e = draft_of(&mut l, &[(uncat, Side::Debit, 5000)]);
    l.set_draft_line_account(e, 0, uncat, cash).unwrap();
    assert_eq!(accounts_of(&l, e), vec![cash]);
    // Two unfinished debits: both on one account is a debit of 100, not nothing.
    let e = draft_of(
        &mut l,
        &[(software, Side::Debit, 3000), (travel, Side::Debit, 2000)],
    );
    l.set_draft_line_account(e, 1, travel, software).unwrap();
    assert_eq!(accounts_of(&l, e), vec![software, software]);
}

/// A draft that already nets to nothing can still be recategorized: the
/// refusal is for causing the collapse, not for a draft already in it.
#[test]
fn recategorize_allows_a_draft_that_already_nets_to_nothing() {
    let (mut l, cash, _uncat, software, ..) = setup();
    let e = draft_of(
        &mut l,
        &[
            (software, Side::Debit, 5000),
            (software, Side::Credit, 5000),
        ],
    );
    l.set_draft_line_account(e, 1, software, cash).unwrap();
    assert_eq!(accounts_of(&l, e), vec![software, cash]);
}

/// Every refusal this command already had still wins where a collapse is
/// also in play: a stale expectation, a posted entry, a no-op.
#[test]
fn recategorize_keeps_its_earlier_refusals_ahead_of_the_collapse_check() {
    let (mut l, cash, _uncat, software, travel, ..) = setup();
    let e = draft_of(
        &mut l,
        &[(software, Side::Debit, 5000), (cash, Side::Credit, 5000)],
    );
    assert!(matches!(
        l.set_draft_line_account(e, 0, travel, cash).unwrap_err(),
        LedgerError::DraftLineAccountMismatch { .. }
    ));
    assert!(matches!(
        l.set_draft_line_account(e, 9, software, cash).unwrap_err(),
        LedgerError::LineIndexOutOfRange(9, _)
    ));
    let err = l
        .set_draft_line_account(e, 0, software, software)
        .unwrap_err();
    assert!(
        matches!(&err, LedgerError::InvalidDraft(m) if m.contains("nothing to recategorize")),
        "{err:?}"
    );
    l.post_entry(e).unwrap();
    assert!(matches!(
        l.set_draft_line_account(e, 0, software, cash).unwrap_err(),
        LedgerError::PostedEntryImmutable
    ));
}

/// Replay takes the journal as written: an old collapsing line still
/// replays, so no history becomes unreadable.
#[test]
fn replaying_an_old_collapsing_recategorization_still_applies() {
    let (mut l, cash, _uncat, software, ..) = setup();
    let e = draft_of(
        &mut l,
        &[(software, Side::Debit, 5000), (cash, Side::Credit, 5000)],
    );
    l.replay_set_draft_line_account(e, 0, software, cash)
        .unwrap();
    assert_eq!(accounts_of(&l, e), vec![cash, cash]);
}
