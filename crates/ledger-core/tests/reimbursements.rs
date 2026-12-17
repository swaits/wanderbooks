//! Exact reimbursement accounting tests (WB-ledger-15).
//!
//! Covers partial settlement, later payoff, account/payer/capacity/expense
//! refusals, reversal reopening, reinstatement overpayment without clamping,
//! splits, stale link replacement guards, legacy ID-only preservation,
//! payer resolution without guessing, and replay/balance invariance.

use chrono::NaiveDate;
use ledger_core::{
    AccountId, AccountType, AllocationReplaceOptions, Currency, EntryId, Ledger, LedgerError,
    Money, PayerResolution, ReimbursementAllocation, ReimbursementStatus, Role, Side,
    reports::snapshot,
};
use rust_decimal::Decimal;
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

fn post(
    l: &mut Ledger,
    date: NaiveDate,
    desc: &str,
    lines: &[(AccountId, Side, Money)],
) -> EntryId {
    let e = l.create_entry(date, desc);
    for (acct, side, amt) in lines {
        l.add_line(e, *acct, *side, *amt).unwrap();
    }
    l.post_entry(e).unwrap();
    e
}

fn alloc(expense_id: EntryId, account_id: AccountId, amount: &str) -> ReimbursementAllocation {
    ReimbursementAllocation {
        expense_id,
        account_id,
        amount: dec(amount),
    }
}

struct Fixture {
    l: Ledger,
    cash: AccountId,
    due_alice: AccountId,
    due_bob: AccountId,
    due_joint: AccountId,
    supplies: AccountId,
    software: AccountId,
    visa: AccountId,
}

fn fixture() -> Fixture {
    let mut l = Ledger::new(Currency::USD);
    let cash = l
        .add_account("1000", "Checking", AccountType::Asset, None, false)
        .unwrap();
    let due_alice = l
        .add_account("2100", "Due to Alice", AccountType::Liability, None, false)
        .unwrap();
    let due_bob = l
        .add_account("2160", "Due to Bob", AccountType::Liability, None, false)
        .unwrap();
    let due_joint = l
        .add_account(
            "2170",
            "Due to Members",
            AccountType::Liability,
            None,
            false,
        )
        .unwrap();
    let supplies = l
        .add_account("6100", "Supplies", AccountType::Expense, None, false)
        .unwrap();
    let software = l
        .add_account("6200", "Software", AccountType::Expense, None, false)
        .unwrap();
    let visa = l
        .add_account("2050", "Visa Card", AccountType::Liability, None, false)
        .unwrap();
    Fixture {
        l,
        cash,
        due_alice,
        due_bob,
        due_joint,
        supplies,
        software,
        visa,
    }
}

#[test]
fn partial_reimbursement_leaves_exact_open_then_later_payoff_closes_it() {
    let mut f = named_fixture();
    let exp = post(
        &mut f.l,
        d(2026, 1, 10),
        "Hosting",
        &[
            (f.supplies, Side::Debit, usd("100.00")),
            (f.due_alice, Side::Credit, usd("100.00")),
        ],
    );
    let p1 = post(
        &mut f.l,
        d(2026, 1, 15),
        "Partial reimburse",
        &[
            (f.due_alice, Side::Debit, usd("40.00")),
            (f.cash, Side::Credit, usd("40.00")),
        ],
    );
    let snap_before_p1 = snapshot(&f.l).unwrap();

    // Unpaid before linking.
    let r0 =
        f.l.reimbursements_report(d(2026, 1, 15), &["1000".into()])
            .unwrap();
    assert_eq!(r0.expenses.len(), 1);
    assert_eq!(r0.expenses[0].status, ReimbursementStatus::Unpaid);
    assert_eq!(r0.expenses[0].paid, Some(dec("0")));
    assert_eq!(r0.expenses[0].open, Some(dec("100.00")));

    // Partial $40 on $100 leaves $60 open.
    f.l.set_entry_reimbursement_allocations(
        p1,
        vec![alloc(exp, f.due_alice, "40.00")],
        d(2026, 1, 15),
        AllocationReplaceOptions::default(),
    )
    .unwrap();
    assert_eq!(snapshot(&f.l).unwrap(), snap_before_p1);
    let r1 =
        f.l.reimbursements_report(d(2026, 1, 15), &["1000".into()])
            .unwrap();
    let row = &r1.expenses[0];
    assert_eq!(row.expense_amount, dec("100.00"));
    assert_eq!(row.paid, Some(dec("40.00")));
    assert_eq!(row.open, Some(dec("60.00")));
    assert_eq!(row.excess, Some(dec("0")));
    assert_eq!(row.status, ReimbursementStatus::Partial);
    assert_eq!(f.l.entry_settles(p1), &[exp]);
    assert_eq!(
        f.l.entry_reimbursement_allocations(p1),
        Some(&[alloc(exp, f.due_alice, "40.00")][..])
    );

    // Partially repaid expense still appears in unlinked/partial review.
    let need =
        f.l.unlinked_or_partial_member_expenses(d(2026, 1, 15), &["1000".into()])
            .unwrap();
    assert_eq!(need.get(&f.due_alice).map(Vec::as_slice), Some(&[exp][..]));

    // Later payoff of $60 closes the expense completely.
    let p2 = post(
        &mut f.l,
        d(2026, 1, 20),
        "Final reimburse",
        &[
            (f.due_alice, Side::Debit, usd("60.00")),
            (f.cash, Side::Credit, usd("60.00")),
        ],
    );
    let snap_before_p2 = snapshot(&f.l).unwrap();
    f.l.set_entry_reimbursement_allocations(
        p2,
        vec![alloc(exp, f.due_alice, "60.00")],
        d(2026, 1, 20),
        AllocationReplaceOptions::default(),
    )
    .unwrap();
    let r2 =
        f.l.reimbursements_report(d(2026, 1, 20), &["1000".into()])
            .unwrap();
    let row = &r2.expenses[0];
    assert_eq!(row.paid, Some(dec("100.00")));
    assert_eq!(row.open, Some(dec("0.00")));
    assert_eq!(row.excess, Some(dec("0")));
    assert_eq!(row.status, ReimbursementStatus::Paid);
    assert_eq!(row.payments.len(), 2);
    assert!(
        f.l.unlinked_or_partial_member_expenses(d(2026, 1, 20), &["1000".into()])
            .unwrap()
            .is_empty()
    );
    // Allocations are metadata (record step): no balance moves.
    assert_eq!(snapshot(&f.l).unwrap(), snap_before_p2);
}

#[test]
fn reversing_payment_reopens_and_reinstating_creates_unclamped_excess() {
    let mut f = named_fixture();
    let exp = post(
        &mut f.l,
        d(2026, 1, 10),
        "Travel",
        &[
            (f.supplies, Side::Debit, usd("100.00")),
            (f.due_alice, Side::Credit, usd("100.00")),
        ],
    );
    let p1 = post(
        &mut f.l,
        d(2026, 1, 15),
        "Pay 40",
        &[
            (f.due_alice, Side::Debit, usd("40.00")),
            (f.cash, Side::Credit, usd("40.00")),
        ],
    );
    let p2 = post(
        &mut f.l,
        d(2026, 1, 20),
        "Pay 60",
        &[
            (f.due_alice, Side::Debit, usd("60.00")),
            (f.cash, Side::Credit, usd("60.00")),
        ],
    );
    f.l.set_entry_reimbursement_allocations(
        p1,
        vec![alloc(exp, f.due_alice, "40.00")],
        d(2026, 1, 20),
        AllocationReplaceOptions::default(),
    )
    .unwrap();
    f.l.set_entry_reimbursement_allocations(
        p2,
        vec![alloc(exp, f.due_alice, "60.00")],
        d(2026, 1, 20),
        AllocationReplaceOptions::default(),
    )
    .unwrap();

    // Reverse p1 on Jan 25 -> reopens $40.
    let rev_p1 =
        f.l.reverse_entry(p1, d(2026, 1, 25), "Bank bounced p1")
            .unwrap();
    let r_before =
        f.l.reimbursements_report(d(2026, 1, 24), &["1000".into()])
            .unwrap();
    assert_eq!(r_before.expenses[0].status, ReimbursementStatus::Paid);
    assert_eq!(r_before.expenses[0].open, Some(dec("0.00")));

    let r_reopened =
        f.l.reimbursements_report(d(2026, 1, 25), &["1000".into()])
            .unwrap();
    assert_eq!(r_reopened.expenses[0].status, ReimbursementStatus::Partial);
    assert_eq!(r_reopened.expenses[0].paid, Some(dec("60.00")));
    assert_eq!(r_reopened.expenses[0].open, Some(dec("40.00")));

    // Replacement payment p3 covers the reopened $40 on Jan 26.
    let p3 = post(
        &mut f.l,
        d(2026, 1, 26),
        "Replacement 40",
        &[
            (f.due_alice, Side::Debit, usd("40.00")),
            (f.cash, Side::Credit, usd("40.00")),
        ],
    );
    f.l.set_entry_reimbursement_allocations(
        p3,
        vec![alloc(exp, f.due_alice, "40.00")],
        d(2026, 1, 26),
        AllocationReplaceOptions::default(),
    )
    .unwrap();
    let r_covered =
        f.l.reimbursements_report(d(2026, 1, 26), &["1000".into()])
            .unwrap();
    assert_eq!(r_covered.expenses[0].status, ReimbursementStatus::Paid);
    assert_eq!(r_covered.expenses[0].paid, Some(dec("100.00")));
    assert_eq!(r_covered.expenses[0].open, Some(dec("0.00")));

    // Reinstate p1 on Jan 28 -> p1 + p2 + p3 = 140 on a 100 expense: Overpaid, open = -40 (no clamping!), excess = 40.
    f.l.reverse_entry(rev_p1, d(2026, 1, 28), "Bank cleared p1")
        .unwrap();
    let r_over =
        f.l.reimbursements_report(d(2026, 1, 28), &["1000".into()])
            .unwrap();
    let row = &r_over.expenses[0];
    assert_eq!(row.status, ReimbursementStatus::Overpaid);
    assert_eq!(row.paid, Some(dec("140.00")));
    assert_eq!(row.open, Some(dec("-40.00")));
    assert_eq!(row.excess, Some(dec("40.00")));
    assert_eq!(r_over.known_paid, dec("140.00"));
    assert_eq!(r_over.known_open, dec("-40.00"));
    assert_eq!(r_over.known_excess, dec("40.00"));
    // Conservation holds even on overpayment: paid + open == total_expenses.
    assert_eq!(
        ledger_core::money::add_exact(r_over.known_paid, r_over.known_open, "sum").unwrap(),
        r_over.total_expenses
    );
}

#[test]
fn wrong_account_non_owner_liability_and_mismatched_accounts_refused() {
    let mut f = named_fixture();
    let exp_alice = post(
        &mut f.l,
        d(2026, 1, 10),
        "Alice expense",
        &[
            (f.supplies, Side::Debit, usd("50.00")),
            (f.due_alice, Side::Credit, usd("50.00")),
        ],
    );
    let pay_bob = post(
        &mut f.l,
        d(2026, 1, 15),
        "Pay Bob",
        &[
            (f.due_bob, Side::Debit, usd("50.00")),
            (f.cash, Side::Credit, usd("50.00")),
        ],
    );
    let pay_visa = post(
        &mut f.l,
        d(2026, 1, 15),
        "Pay Visa",
        &[
            (f.visa, Side::Debit, usd("50.00")),
            (f.cash, Side::Credit, usd("50.00")),
        ],
    );
    let exp_visa = post(
        &mut f.l,
        d(2026, 1, 10),
        "Visa purchase",
        &[
            (f.supplies, Side::Debit, usd("50.00")),
            (f.visa, Side::Credit, usd("50.00")),
        ],
    );
    let day = d(2026, 1, 20);
    // Payment debits Bob, expense credits Alice -> refused under either account.
    assert!(
        f.l.set_entry_reimbursement_allocations(
            pay_bob,
            vec![alloc(exp_alice, f.due_alice, "50.00")],
            day,
            AllocationReplaceOptions::default(),
        )
        .is_err()
    );
    assert!(
        f.l.set_entry_reimbursement_allocations(
            pay_bob,
            vec![alloc(exp_alice, f.due_bob, "50.00")],
            day,
            AllocationReplaceOptions::default(),
        )
        .is_err()
    );
    // Non-owner liability (Visa Card) refused.
    assert!(
        f.l.set_entry_reimbursement_allocations(
            pay_visa,
            vec![alloc(exp_visa, f.visa, "50.00")],
            day,
            AllocationReplaceOptions::default(),
        )
        .is_err()
    );
    // Expense account (Supplies) refused.
    assert!(
        f.l.set_entry_reimbursement_allocations(
            pay_bob,
            vec![alloc(exp_alice, f.supplies, "50.00")],
            day,
            AllocationReplaceOptions::default(),
        )
        .is_err()
    );
}

#[test]
fn splits_across_expenses_and_accounts_work_and_conserve_capacity() {
    let mut f = named_fixture();
    // Single expense split across two expense categories and two owner liabilities!
    let split_exp = post(
        &mut f.l,
        d(2026, 2, 1),
        "Shared retreat",
        &[
            (f.supplies, Side::Debit, usd("60.00")),
            (f.software, Side::Debit, usd("40.00")),
            (f.due_alice, Side::Credit, usd("60.00")),
            (f.due_bob, Side::Credit, usd("40.00")),
        ],
    );
    let exp_alice2 = post(
        &mut f.l,
        d(2026, 2, 2),
        "Alice cables",
        &[
            (f.supplies, Side::Debit, usd("30.00")),
            (f.due_alice, Side::Credit, usd("30.00")),
        ],
    );
    // Single joint payment covering Alice $90 (60 + 30) and Bob $40.
    let joint_pay = post(
        &mut f.l,
        d(2026, 2, 5),
        "Joint reimbursement",
        &[
            (f.due_alice, Side::Debit, usd("90.00")),
            (f.due_bob, Side::Debit, usd("40.00")),
            (f.cash, Side::Credit, usd("130.00")),
        ],
    );
    f.l.set_entry_reimbursement_allocations(
        joint_pay,
        vec![
            alloc(split_exp, f.due_alice, "60.00"),
            alloc(exp_alice2, f.due_alice, "30.00"),
            alloc(split_exp, f.due_bob, "40.00"),
        ],
        d(2026, 2, 10),
        AllocationReplaceOptions::default(),
    )
    .unwrap();
    let rep =
        f.l.reimbursements_report(d(2026, 2, 10), &["1000".into()])
            .unwrap();
    assert_eq!(rep.expenses.len(), 3);
    assert!(
        rep.expenses
            .iter()
            .all(|r| r.status == ReimbursementStatus::Paid)
    );
    assert_eq!(rep.total_expenses, dec("130.00"));
    assert_eq!(rep.known_paid, dec("130.00"));
    assert_eq!(rep.known_open, dec("0.00"));
    assert_eq!(f.l.entry_settles(joint_pay), &[split_exp, exp_alice2]);
}

#[test]
fn duplicate_overpayment_minor_unit_and_non_standing_refusals() {
    let mut f = named_fixture();
    let exp = post(
        &mut f.l,
        d(2026, 3, 1),
        "Domain",
        &[
            (f.software, Side::Debit, usd("50.00")),
            (f.due_alice, Side::Credit, usd("50.00")),
        ],
    );
    let pay1 = post(
        &mut f.l,
        d(2026, 3, 2),
        "Pay 30",
        &[
            (f.due_alice, Side::Debit, usd("30.00")),
            (f.cash, Side::Credit, usd("30.00")),
        ],
    );
    let pay2 = post(
        &mut f.l,
        d(2026, 3, 3),
        "Pay 40",
        &[
            (f.due_alice, Side::Debit, usd("40.00")),
            (f.cash, Side::Credit, usd("40.00")),
        ],
    );
    let day = d(2026, 3, 10);

    // Zero / negative / finer-than-minor-unit refused.
    assert!(
        f.l.set_entry_reimbursement_allocations(
            pay1,
            vec![alloc(exp, f.due_alice, "0.00")],
            day,
            AllocationReplaceOptions::default(),
        )
        .is_err()
    );
    assert!(
        f.l.set_entry_reimbursement_allocations(
            pay1,
            vec![alloc(exp, f.due_alice, "-5.00")],
            day,
            AllocationReplaceOptions::default(),
        )
        .is_err()
    );
    assert!(matches!(
        f.l.set_entry_reimbursement_allocations(
            pay1,
            vec![alloc(exp, f.due_alice, "10.005")],
            day,
            AllocationReplaceOptions::default(),
        ),
        Err(LedgerError::FinerThanMinorUnit { .. })
    ));

    // Duplicate (expense_id, account_id) refused.
    assert!(
        f.l.set_entry_reimbursement_allocations(
            pay1,
            vec![
                alloc(exp, f.due_alice, "10.00"),
                alloc(exp, f.due_alice, "10.00"),
            ],
            day,
            AllocationReplaceOptions::default(),
        )
        .is_err()
    );

    // Over-allocating payment capacity refused (pay1 only has 30.00).
    assert!(
        f.l.set_entry_reimbursement_allocations(
            pay1,
            vec![alloc(exp, f.due_alice, "35.00")],
            day,
            AllocationReplaceOptions::default(),
        )
        .is_err()
    );

    // Allocate 30.00 from pay1, then try 25.00 from pay2 (30 + 25 = 55 > 50) -> refused!
    f.l.set_entry_reimbursement_allocations(
        pay1,
        vec![alloc(exp, f.due_alice, "30.00")],
        day,
        AllocationReplaceOptions::default(),
    )
    .unwrap();
    assert!(
        f.l.set_entry_reimbursement_allocations(
            pay2,
            vec![alloc(exp, f.due_alice, "25.00")],
            day,
            AllocationReplaceOptions::default(),
        )
        .is_err()
    );

    // Draft entry refused.
    let draft_pay = f.l.create_entry(d(2026, 3, 4), "Draft pay");
    f.l.add_line(draft_pay, f.due_alice, Side::Debit, usd("10.00"))
        .unwrap();
    f.l.add_line(draft_pay, f.cash, Side::Credit, usd("10.00"))
        .unwrap();
    assert!(
        f.l.set_entry_reimbursement_allocations(
            draft_pay,
            vec![alloc(exp, f.due_alice, "10.00")],
            day,
            AllocationReplaceOptions::default(),
        )
        .is_err()
    );

    // Reversal entry as payment refused.
    let rev = f.l.reverse_entry(pay2, d(2026, 3, 5), "Reverse").unwrap();
    assert!(
        f.l.set_entry_reimbursement_allocations(
            rev,
            vec![alloc(exp, f.due_alice, "10.00")],
            day,
            AllocationReplaceOptions::default(),
        )
        .is_err()
    );
    // Reversed payment refused on day >= reversal date.
    assert!(
        f.l.set_entry_reimbursement_allocations(
            pay2,
            vec![alloc(exp, f.due_alice, "10.00")],
            day,
            AllocationReplaceOptions::default(),
        )
        .is_err()
    );

    // Pure cash loan refused as reimbursable expense.
    let loan = post(
        &mut f.l,
        d(2026, 3, 1),
        "Cash loan",
        &[
            (f.cash, Side::Debit, usd("100.00")),
            (f.due_alice, Side::Credit, usd("100.00")),
        ],
    );
    let pay3 = post(
        &mut f.l,
        d(2026, 3, 6),
        "Repay loan",
        &[
            (f.due_alice, Side::Debit, usd("50.00")),
            (f.cash, Side::Credit, usd("50.00")),
        ],
    );
    assert!(
        f.l.set_entry_reimbursement_allocations(
            pay3,
            vec![alloc(loan, f.due_alice, "50.00")],
            day,
            AllocationReplaceOptions::default(),
        )
        .is_err()
    );
}

#[test]
fn stale_link_replacement_guarded_and_expected_allocations_checked() {
    let mut f = named_fixture();
    let e1 = post(
        &mut f.l,
        d(2026, 4, 1),
        "E1",
        &[
            (f.supplies, Side::Debit, usd("40.00")),
            (f.due_alice, Side::Credit, usd("40.00")),
        ],
    );
    let e2 = post(
        &mut f.l,
        d(2026, 4, 2),
        "E2",
        &[
            (f.supplies, Side::Debit, usd("60.00")),
            (f.due_alice, Side::Credit, usd("60.00")),
        ],
    );
    let pay = post(
        &mut f.l,
        d(2026, 4, 3),
        "Pay 100",
        &[
            (f.due_alice, Side::Debit, usd("100.00")),
            (f.cash, Side::Credit, usd("100.00")),
        ],
    );
    let day = d(2026, 4, 10);

    // Initial allocation to E1.
    f.l.set_entry_reimbursement_allocations(
        pay,
        vec![alloc(e1, f.due_alice, "40.00")],
        day,
        AllocationReplaceOptions::default(),
    )
    .unwrap();

    // Dropping E1 without replace=true or expected_allocations -> refused!
    assert!(
        f.l.set_entry_reimbursement_allocations(
            pay,
            vec![alloc(e2, f.due_alice, "60.00")],
            day,
            AllocationReplaceOptions::default(),
        )
        .is_err()
    );

    // Additive update preserving E1 -> succeeds!
    f.l.set_entry_reimbursement_allocations(
        pay,
        vec![
            alloc(e1, f.due_alice, "40.00"),
            alloc(e2, f.due_alice, "60.00"),
        ],
        day,
        AllocationReplaceOptions::default(),
    )
    .unwrap();

    // Stale expected_allocations -> refused!
    assert!(
        f.l.set_entry_reimbursement_allocations(
            pay,
            vec![alloc(e2, f.due_alice, "60.00")],
            day,
            AllocationReplaceOptions {
                expected_allocations: Some(vec![alloc(e1, f.due_alice, "40.00")]),
                replace: false,
            },
        )
        .is_err()
    );

    // Exact expected_allocations -> succeeds!
    f.l.set_entry_reimbursement_allocations(
        pay,
        vec![alloc(e2, f.due_alice, "60.00")],
        day,
        AllocationReplaceOptions {
            expected_allocations: Some(vec![
                alloc(e1, f.due_alice, "40.00"),
                alloc(e2, f.due_alice, "60.00"),
            ]),
            replace: false,
        },
    )
    .unwrap();
    assert_eq!(f.l.entry_settles(pay), &[e2]);

    // Downgrading explicit allocation to legacy ID-only settles -> refused!
    assert!(f.l.set_entry_settles(pay, vec![e2]).is_err());

    // Explicit replace=true clears it cleanly.
    f.l.set_entry_reimbursement_allocations(
        pay,
        vec![],
        day,
        AllocationReplaceOptions {
            expected_allocations: None,
            replace: true,
        },
    )
    .unwrap();
    assert!(f.l.entry_settles(pay).is_empty());
    assert!(f.l.entry_reimbursement_allocations(pay).is_none());
}

#[test]
fn legacy_id_only_link_shows_unknown_paid_and_blocks_cross_payment_double_count() {
    let mut f = named_fixture();
    let exp = post(
        &mut f.l,
        d(2026, 5, 1),
        "Legacy exp",
        &[
            (f.supplies, Side::Debit, usd("80.00")),
            (f.due_alice, Side::Credit, usd("80.00")),
        ],
    );
    let legacy_pay = post(
        &mut f.l,
        d(2026, 5, 2),
        "Legacy pay",
        &[
            (f.due_alice, Side::Debit, usd("80.00")),
            (f.cash, Side::Credit, usd("80.00")),
        ],
    );
    let other_pay = post(
        &mut f.l,
        d(2026, 5, 3),
        "Other pay",
        &[
            (f.due_alice, Side::Debit, usd("40.00")),
            (f.cash, Side::Credit, usd("40.00")),
        ],
    );
    // Legacy ID-only link.
    f.l.set_entry_settles(legacy_pay, vec![exp]).unwrap();

    let rep =
        f.l.reimbursements_report(d(2026, 5, 10), &["1000".into()])
            .unwrap();
    assert_eq!(rep.expenses.len(), 1);
    let row = &rep.expenses[0];
    assert_eq!(row.status, ReimbursementStatus::LegacyLinked);
    assert_eq!(row.paid, None, "must never invent a full payment");
    assert_eq!(row.open, None, "open is unknown for legacy ID-only link");
    assert_eq!(row.excess, None);
    assert_eq!(row.payments.len(), 1);
    assert!(row.payments[0].legacy);
    assert_eq!(row.payments[0].amount, None);
    assert_eq!(rep.unknown_legacy_expense_total, dec("80.00"));
    assert_eq!(rep.known_paid, dec("0"));
    assert_eq!(rep.known_open, dec("0"));

    // Another payment trying to explicitly allocate to the legacy-linked expense is refused.
    assert!(
        f.l.set_entry_reimbursement_allocations(
            other_pay,
            vec![alloc(exp, f.due_alice, "40.00")],
            d(2026, 5, 10),
            AllocationReplaceOptions::default(),
        )
        .is_err()
    );

    // Upgrading the SAME payment from legacy ID-only to explicit allocation succeeds!
    f.l.set_entry_reimbursement_allocations(
        legacy_pay,
        vec![alloc(exp, f.due_alice, "80.00")],
        d(2026, 5, 10),
        AllocationReplaceOptions::default(),
    )
    .unwrap();
    let rep2 =
        f.l.reimbursements_report(d(2026, 5, 10), &["1000".into()])
            .unwrap();
    assert_eq!(rep2.expenses[0].status, ReimbursementStatus::Paid);
    assert_eq!(rep2.expenses[0].paid, Some(dec("80.00")));
    assert_eq!(rep2.unknown_legacy_expense_total, dec("0"));
}

#[test]
fn payer_resolution_uses_party_creditor_accounting_without_guessing() {
    let mut f = fixture();
    let alice = f.l.add_party("Alice", &[Role::Member]).unwrap();
    let bob = f.l.add_party("Bob", &[Role::Member]).unwrap();
    let vendor = f.l.add_party("Acme Host", &[Role::Contractor]).unwrap();
    f.l.set_party_creditor(alice, f.due_alice, true).unwrap();
    f.l.set_party_creditor(alice, f.due_joint, true).unwrap();
    f.l.set_party_creditor(bob, f.due_joint, true).unwrap();

    // 1. Sole member creditor (Due to Alice) with vendor tagged -> Known(Alice).
    let e_alice = post(
        &mut f.l,
        d(2026, 6, 1),
        "Alice hosting",
        &[
            (f.supplies, Side::Debit, usd("20.00")),
            (f.due_alice, Side::Credit, usd("20.00")),
        ],
    );
    f.l.set_entry_party(e_alice, Some(vendor)).unwrap();

    // 2. Joint account (Alice & Bob creditors) with vendor tagged -> Ambiguous([Alice, Bob]).
    let e_ambig = post(
        &mut f.l,
        d(2026, 6, 2),
        "Joint untagged",
        &[
            (f.supplies, Side::Debit, usd("30.00")),
            (f.due_joint, Side::Credit, usd("30.00")),
        ],
    );
    f.l.set_entry_party(e_ambig, Some(vendor)).unwrap();

    // 3. Joint account with Bob explicitly tagged -> Known(Bob).
    let e_joint_bob = post(
        &mut f.l,
        d(2026, 6, 3),
        "Joint Bob",
        &[
            (f.supplies, Side::Debit, usd("40.00")),
            (f.due_joint, Side::Credit, usd("40.00")),
        ],
    );
    f.l.set_entry_party(e_joint_bob, Some(bob)).unwrap();

    // 4. Account with NO creditor_of configured (Due to Bob) -> Unknown (never guessed from name!).
    let e_unknown = post(
        &mut f.l,
        d(2026, 6, 4),
        "No creditor configured",
        &[
            (f.supplies, Side::Debit, usd("50.00")),
            (f.due_bob, Side::Credit, usd("50.00")),
        ],
    );

    let rep =
        f.l.reimbursements_report(d(2026, 6, 10), &["1000".into()])
            .unwrap();
    let by_id = |id: EntryId| {
        rep.expenses
            .iter()
            .find(|r| r.expense_id == id)
            .unwrap()
            .payer
            .clone()
    };
    assert_eq!(
        by_id(e_alice),
        PayerResolution::Known {
            party_id: alice,
            name: "Alice".into()
        }
    );
    assert!(matches!(
        by_id(e_ambig),
        PayerResolution::Ambiguous { candidates } if candidates.len() == 2
    ));
    assert_eq!(
        by_id(e_joint_bob),
        PayerResolution::Known {
            party_id: bob,
            name: "Bob".into()
        }
    );
    assert_eq!(by_id(e_unknown), PayerResolution::Unknown);

    // Payment on joint account tagged Alice cannot settle joint expense known to be Bob's!
    let pay_alice_joint = post(
        &mut f.l,
        d(2026, 6, 5),
        "Reimburse Alice",
        &[
            (f.due_joint, Side::Debit, usd("40.00")),
            (f.cash, Side::Credit, usd("40.00")),
        ],
    );
    f.l.set_entry_party(pay_alice_joint, Some(alice)).unwrap();
    assert!(
        f.l.set_entry_reimbursement_allocations(
            pay_alice_joint,
            vec![alloc(e_joint_bob, f.due_joint, "40.00")],
            d(2026, 6, 10),
            AllocationReplaceOptions::default(),
        )
        .is_err()
    );
}

#[test]
fn reversing_expense_removes_it_and_lets_payment_reallocate_cleanly() {
    let mut f = named_fixture();
    let e1 = post(
        &mut f.l,
        d(2026, 7, 1),
        "Mistaken purchase",
        &[
            (f.supplies, Side::Debit, usd("40.00")),
            (f.due_alice, Side::Credit, usd("40.00")),
        ],
    );
    let p1 = post(
        &mut f.l,
        d(2026, 7, 2),
        "Pay 40",
        &[
            (f.due_alice, Side::Debit, usd("40.00")),
            (f.cash, Side::Credit, usd("40.00")),
        ],
    );
    f.l.set_entry_reimbursement_allocations(
        p1,
        vec![alloc(e1, f.due_alice, "40.00")],
        d(2026, 7, 2),
        AllocationReplaceOptions::default(),
    )
    .unwrap();

    // Reverse e1 on Jul 5 and post replacement e2.
    f.l.reverse_entry(e1, d(2026, 7, 5), "Reverse mistake")
        .unwrap();
    let e2 = post(
        &mut f.l,
        d(2026, 7, 5),
        "Corrected purchase",
        &[
            (f.supplies, Side::Debit, usd("40.00")),
            (f.due_alice, Side::Credit, usd("40.00")),
        ],
    );
    let rep =
        f.l.reimbursements_report(d(2026, 7, 5), &["1000".into()])
            .unwrap();
    assert_eq!(rep.expenses.len(), 1);
    assert_eq!(rep.expenses[0].expense_id, e2);
    assert_eq!(rep.expenses[0].status, ReimbursementStatus::Unpaid);
    // Payment row flags the non-standing allocation to reversed e1.
    let prow = rep.payments.iter().find(|p| p.payment_id == p1).unwrap();
    assert_eq!(prow.allocated, Some(dec("0")));
    assert_eq!(prow.non_standing_allocated, dec("40.00"));
    assert!(!prow.allocations[0].expense_stands);

    // A reversed expense still has recorded history. Confirm its removal.
    let replacement = vec![alloc(e2, f.due_alice, "40.00")];
    assert!(
        f.l.set_entry_reimbursement_allocations(
            p1,
            replacement.clone(),
            d(2026, 7, 5),
            Default::default()
        )
        .is_err()
    );
    f.l.set_entry_reimbursement_allocations(
        p1,
        replacement,
        d(2026, 7, 5),
        AllocationReplaceOptions {
            replace: true,
            ..Default::default()
        },
    )
    .unwrap();
    let rep2 =
        f.l.reimbursements_report(d(2026, 7, 5), &["1000".into()])
            .unwrap();
    assert_eq!(rep2.expenses[0].status, ReimbursementStatus::Paid);
}

#[test]
fn member_creditor_account_without_due_to_name_and_jpy_minor_units() {
    let mut l = Ledger::new(Currency::JPY);
    let cash = l
        .add_account("1000", "Cash", AccountType::Asset, None, false)
        .unwrap();
    let adv = l
        .add_account(
            "2180",
            "Member Advances",
            AccountType::Liability,
            None,
            false,
        )
        .unwrap();
    let bank_note = l
        .add_account(
            "2200",
            "Note Owed to Bank",
            AccountType::Liability,
            None,
            false,
        )
        .unwrap();
    let exp_acct = l
        .add_account("6100", "Supplies", AccountType::Expense, None, false)
        .unwrap();
    let alice = l.add_party("Alice", &[Role::Member]).unwrap();
    let bank = l.add_party("Harbor Bank", &[]).unwrap();
    l.set_party_creditor(alice, adv, true).unwrap();
    l.set_party_creditor(bank, bank_note, true).unwrap();

    // Member creditor account is an owner liability; lender-only account is not (even with "owed to").
    assert!(l.is_owner_liability_account(adv));
    assert!(!l.is_owner_liability_account(bank_note));

    let jpy = |s: &str| Money::new(dec(s), Currency::JPY);
    let exp = post(
        &mut l,
        d(2026, 8, 1),
        "Train ticket",
        &[
            (exp_acct, Side::Debit, jpy("1000")),
            (adv, Side::Credit, jpy("1000")),
        ],
    );
    let pay = post(
        &mut l,
        d(2026, 8, 2),
        "Reimburse train",
        &[
            (adv, Side::Debit, jpy("1000")),
            (cash, Side::Credit, jpy("1000")),
        ],
    );
    // Fractional yen refused!
    assert!(matches!(
        l.set_entry_reimbursement_allocations(
            pay,
            vec![alloc(exp, adv, "500.5")],
            d(2026, 8, 5),
            AllocationReplaceOptions::default(),
        ),
        Err(LedgerError::FinerThanMinorUnit { .. })
    ));
    // Whole yen succeeds!
    l.set_entry_reimbursement_allocations(
        pay,
        vec![alloc(exp, adv, "1000")],
        d(2026, 8, 5),
        AllocationReplaceOptions::default(),
    )
    .unwrap();
    let rep = l
        .reimbursements_report(d(2026, 8, 5), &["1000".into()])
        .unwrap();
    assert_eq!(rep.expenses.len(), 1);
    assert_eq!(rep.expenses[0].status, ReimbursementStatus::Paid);
    assert_eq!(
        rep.expenses[0].payer,
        PayerResolution::Known {
            party_id: alice,
            name: "Alice".into()
        }
    );
}

#[test]
fn future_dated_self_settlement_and_replay_rewind_safety() {
    let mut f = named_fixture();
    let exp = post(
        &mut f.l,
        d(2026, 9, 10),
        "Conference",
        &[
            (f.supplies, Side::Debit, usd("100.00")),
            (f.due_alice, Side::Credit, usd("100.00")),
        ],
    );
    let pay = post(
        &mut f.l,
        d(2026, 9, 15),
        "Pay conference",
        &[
            (f.due_alice, Side::Debit, usd("100.00")),
            (f.cash, Side::Credit, usd("100.00")),
        ],
    );
    // Self-settlement refused.
    assert!(
        f.l.set_entry_reimbursement_allocations(
            pay,
            vec![alloc(pay, f.due_alice, "100.00")],
            d(2026, 9, 20),
            AllocationReplaceOptions::default(),
        )
        .is_err()
    );
    // Future-dated relative to as_of refused.
    assert!(
        f.l.set_entry_reimbursement_allocations(
            pay,
            vec![alloc(exp, f.due_alice, "100.00")],
            d(2026, 9, 12),
            AllocationReplaceOptions::default(),
        )
        .is_err()
    );
    // Replay door accepts valid journaled allocations regardless of date,
    // and clearing via replay restores clean empty state.
    f.l.replay_set_entry_reimbursement_allocations(pay, vec![alloc(exp, f.due_alice, "40.00")])
        .unwrap();
    assert_eq!(f.l.entry_settles(pay), &[exp]);
    // Rewind as_of to Sep 12 (before payment date Sep 15): exp is unpaid!
    let r_early =
        f.l.reimbursements_report(d(2026, 9, 12), &["1000".into()])
            .unwrap();
    assert_eq!(r_early.expenses[0].status, ReimbursementStatus::Unpaid);
    assert_eq!(r_early.expenses[0].paid, Some(dec("0")));
    // Advance as_of to Sep 15: exp is partial ($40 paid, $60 open).
    let r_on =
        f.l.reimbursements_report(d(2026, 9, 15), &["1000".into()])
            .unwrap();
    assert_eq!(r_on.expenses[0].status, ReimbursementStatus::Partial);
    assert_eq!(r_on.expenses[0].open, Some(dec("60.00")));
    // Replay clear removes record cleanly.
    f.l.replay_set_entry_reimbursement_allocations(pay, vec![])
        .unwrap();
    assert!(f.l.entry_settles(pay).is_empty());
    assert!(f.l.entry_reimbursement_allocations(pay).is_none());
}

#[test]
fn net_credit_and_net_debit_handle_multiple_and_offsetting_lines() {
    let mut f = named_fixture();
    // Expense with two credits (70 + 50) and one debit offset (20) on Due to Alice => net credit 100.00.
    let exp = post(
        &mut f.l,
        d(2026, 10, 1),
        "Offsetting member expense",
        &[
            (f.supplies, Side::Debit, usd("100.00")),
            (f.due_alice, Side::Debit, usd("20.00")),
            (f.due_alice, Side::Credit, usd("70.00")),
            (f.due_alice, Side::Credit, usd("50.00")),
        ],
    );
    // Payment with debit 80 and credit offset 20 on Due to Alice => net debit capacity 60.00.
    let pay = post(
        &mut f.l,
        d(2026, 10, 2),
        "Offsetting payment",
        &[
            (f.due_alice, Side::Debit, usd("80.00")),
            (f.due_alice, Side::Credit, usd("20.00")),
            (f.cash, Side::Credit, usd("60.00")),
        ],
    );
    // Allocating 61.00 exceeds net debit capacity 60.00 -> refused!
    assert!(
        f.l.set_entry_reimbursement_allocations(
            pay,
            vec![alloc(exp, f.due_alice, "61.00")],
            d(2026, 10, 5),
            AllocationReplaceOptions::default(),
        )
        .is_err()
    );
    // Allocating 60.00 succeeds and leaves 40.00 open on the 100.00 net credit.
    f.l.set_entry_reimbursement_allocations(
        pay,
        vec![alloc(exp, f.due_alice, "60.00")],
        d(2026, 10, 5),
        AllocationReplaceOptions::default(),
    )
    .unwrap();
    let rep =
        f.l.reimbursements_report(d(2026, 10, 5), &["1000".into()])
            .unwrap();
    assert_eq!(rep.expenses[0].expense_amount, dec("100.00"));
    assert_eq!(rep.expenses[0].paid, Some(dec("60.00")));
    assert_eq!(rep.expenses[0].open, Some(dec("40.00")));
    assert_eq!(rep.payments[0].capacity, dec("60.00"));
    assert_eq!(rep.payments[0].unallocated, Some(dec("0.00")));
}

#[test]
fn single_payment_split_across_three_expenses_tracks_exact_unallocated_capacity() {
    let mut f = named_fixture();
    let e1 = post(
        &mut f.l,
        d(2026, 10, 10),
        "E1",
        &[
            (f.supplies, Side::Debit, usd("25.00")),
            (f.due_alice, Side::Credit, usd("25.00")),
        ],
    );
    let e2 = post(
        &mut f.l,
        d(2026, 10, 11),
        "E2",
        &[
            (f.supplies, Side::Debit, usd("35.00")),
            (f.due_alice, Side::Credit, usd("35.00")),
        ],
    );
    let e3 = post(
        &mut f.l,
        d(2026, 10, 12),
        "E3",
        &[
            (f.supplies, Side::Debit, usd("30.00")),
            (f.due_alice, Side::Credit, usd("30.00")),
        ],
    );
    let pay = post(
        &mut f.l,
        d(2026, 10, 15),
        "Batch pay 100",
        &[
            (f.due_alice, Side::Debit, usd("100.00")),
            (f.cash, Side::Credit, usd("100.00")),
        ],
    );
    f.l.set_entry_reimbursement_allocations(
        pay,
        vec![
            alloc(e1, f.due_alice, "25.00"),
            alloc(e2, f.due_alice, "35.00"),
            alloc(e3, f.due_alice, "15.00"),
        ],
        d(2026, 10, 15),
        AllocationReplaceOptions::default(),
    )
    .unwrap();
    let rep =
        f.l.reimbursements_report(d(2026, 10, 15), &["1000".into()])
            .unwrap();
    assert_eq!(rep.payments[0].capacity, dec("100.00"));
    assert_eq!(rep.payments[0].allocated, Some(dec("75.00")));
    assert_eq!(rep.payments[0].unallocated, Some(dec("25.00")));
    assert_eq!(rep.known_paid, dec("75.00"));
    assert_eq!(rep.known_open, dec("15.00"));
}

#[test]
fn conflicting_member_tag_on_sole_creditor_account_reports_ambiguous_never_guesses() {
    let mut f = fixture();
    let alice = f.l.add_party("Alice", &[Role::Member]).unwrap();
    let bob = f.l.add_party("Bob", &[Role::Member]).unwrap();
    f.l.set_party_creditor(alice, f.due_alice, true).unwrap();

    let exp = post(
        &mut f.l,
        d(2026, 10, 20),
        "Conflicting tag",
        &[
            (f.supplies, Side::Debit, usd("15.00")),
            (f.due_alice, Side::Credit, usd("15.00")),
        ],
    );
    // Entry tags Bob on Alice's sole-creditor account -> Ambiguous([Alice, Bob]).
    f.l.set_entry_party(exp, Some(bob)).unwrap();
    let rep =
        f.l.reimbursements_report(d(2026, 10, 20), &["1000".into()])
            .unwrap();
    assert!(matches!(
        &rep.expenses[0].payer,
        PayerResolution::Ambiguous { candidates } if candidates.len() == 2
    ));
}

// Posted facts can affect dates outside the question the caller asked.
impl Fixture {
    fn record(&mut self, month: u32, debit: AccountId, credit: AccountId, amount: &str) -> EntryId {
        post(
            &mut self.l,
            d(2026, month, 1),
            "Example",
            &[
                (debit, Side::Debit, usd(amount)),
                (credit, Side::Credit, usd(amount)),
            ],
        )
    }
    fn link(
        &mut self,
        payment: EntryId,
        expense: EntryId,
        account: AccountId,
        amount: &str,
        month: u32,
    ) -> Result<(), LedgerError> {
        self.l.set_entry_reimbursement_allocations(
            payment,
            vec![alloc(expense, account, amount)],
            d(2026, month, 15),
            Default::default(),
        )
    }
}
fn named_fixture() -> Fixture {
    let mut f = fixture();
    for (label, account) in [("Alice", f.due_alice), ("Bob", f.due_bob)] {
        let m = f.l.add_party(label, &[Role::Member]).unwrap();
        f.l.set_party_creditor(m, account, true).unwrap();
        f.l.set_party_creditor(m, f.due_joint, true).unwrap();
    }
    f
}

#[test]
fn as_of_never_hides_an_overlapping_later_payment_even_if_it_has_since_reversed() {
    for reverse in [false, true] {
        let mut f = named_fixture();
        let exp = f.record(1, f.supplies, f.due_alice, "100");
        let later = f.record(3, f.due_alice, f.cash, "100");
        f.link(later, exp, f.due_alice, "100", 3).unwrap();
        if reverse {
            f.l.reverse_entry(later, d(2026, 4, 1), "returned").unwrap();
        }
        let prior = f.record(2, f.due_alice, f.cash, "100");
        assert!(f.link(prior, exp, f.due_alice, "100", 2).is_err());
        assert!(f.l.entry_reimbursement_allocations(prior).is_none());
        let r = f.l.reimbursements_report(d(2026, 3, 15), &[]).unwrap();
        assert_eq!(r.known_paid, dec("100"));
        assert_eq!(r.known_open, dec("0"));
    }
}

#[test]
fn a_reinstatement_already_on_file_is_considered_when_a_payment_is_linked() {
    let mut f = named_fixture();
    let exp = f.record(1, f.supplies, f.due_alice, "100");
    let first = f.record(1, f.due_alice, f.cash, "100");
    f.link(first, exp, f.due_alice, "100", 1).unwrap();
    let reversal = f.l.reverse_entry(first, d(2026, 2, 1), "returned").unwrap();
    f.l.reverse_entry(reversal, d(2026, 4, 1), "restored")
        .unwrap();
    let next = f.record(3, f.due_alice, f.cash, "100");
    assert!(f.link(next, exp, f.due_alice, "100", 3).is_err());
    // The same two payments are legitimate if their effective intervals do not overlap.
    f.l.reverse_entry(next, d(2026, 4, 1), "unneeded").unwrap();
    f.link(next, exp, f.due_alice, "100", 3).unwrap();
    for month in [1, 3, 4] {
        assert_eq!(
            f.l.reimbursements_report(d(2026, month, 15), &[])
                .unwrap()
                .known_paid,
            dec("100")
        );
    }
}

#[test]
fn a_report_date_before_the_expense_does_not_authorize_dropping_any_stored_link() {
    for legacy in [false, true] {
        let mut f = named_fixture();
        let exp = f.record(2, f.supplies, f.due_alice, "100");
        let pay = f.record(3, f.due_alice, f.cash, "40");
        if legacy {
            f.l.set_entry_settles(pay, vec![exp]).unwrap();
        } else {
            f.link(pay, exp, f.due_alice, "40", 3).unwrap();
        }
        assert!(
            f.l.set_entry_reimbursement_allocations(pay, vec![], d(2026, 1, 1), Default::default())
                .is_err()
        );
        assert_eq!(f.l.entry_settles(pay), &[exp]);
    }
}

#[test]
fn a_new_unknown_link_cannot_hide_a_known_amount() {
    let mut f = named_fixture();
    let exp = f.record(1, f.supplies, f.due_alice, "100");
    let first = f.record(2, f.due_alice, f.cash, "40");
    f.link(first, exp, f.due_alice, "40", 2).unwrap();
    for account in [f.supplies, f.due_alice] {
        let second = f.record(3, account, f.cash, "5");
        assert!(f.l.set_entry_settles(second, vec![exp]).is_err());
        assert!(f.l.entry_settles(second).is_empty());
    }
    assert_eq!(
        f.l.reimbursements_report(d(2026, 3, 3), &[])
            .unwrap()
            .known_open,
        dec("60")
    );
}

#[test]
fn legacy_payments_can_be_confirmed_in_turn_without_discarding_evidence() {
    let mut f = named_fixture();
    let exp = f.record(1, f.supplies, f.due_alice, "100");
    let a = f.record(2, f.due_alice, f.cash, "40");
    let b = f.record(3, f.due_alice, f.cash, "60");
    for p in [a, b] {
        f.l.set_entry_settles(p, vec![exp]).unwrap();
    }
    f.link(a, exp, f.due_alice, "40", 3).unwrap();
    let r = f.l.reimbursements_report(d(2026, 3, 15), &[]).unwrap();
    assert_eq!(r.expenses[0].payments.len(), 2);
    assert_eq!(r.expenses[0].open, None);
    assert_eq!(r.known_paid, dec("40"));
    assert_eq!(f.l.entry_settles(b), &[exp]);
    f.link(b, exp, f.due_alice, "60", 3).unwrap();
    let r = f.l.reimbursements_report(d(2026, 3, 15), &[]).unwrap();
    assert_eq!(r.expenses[0].open, Some(dec("0")));
    assert_eq!(r.known_paid, dec("100"));
}

#[test]
fn legacy_link_identifies_only_a_liability_that_the_payment_debits() {
    let mut f = named_fixture();
    let exp = post(
        &mut f.l,
        d(2026, 1, 1),
        "shared",
        &[
            (f.supplies, Side::Debit, usd("200")),
            (f.due_alice, Side::Credit, usd("100")),
            (f.due_bob, Side::Credit, usd("100")),
        ],
    );
    let alice = f.record(2, f.due_alice, f.cash, "100");
    f.l.set_entry_settles(alice, vec![exp]).unwrap();
    let r = f.l.reimbursements_report(d(2026, 2, 15), &[]).unwrap();
    assert_eq!(r.expenses[0].status, ReimbursementStatus::LegacyLinked);
    assert_eq!(r.expenses[1].open, Some(dec("100")));
    let bob = f.record(3, f.due_bob, f.cash, "100");
    f.link(bob, exp, f.due_bob, "100", 3).unwrap();
    let r = f.l.reimbursements_report(d(2026, 3, 15), &[]).unwrap();
    assert_eq!(r.expenses[1].status, ReimbursementStatus::Paid);
}

#[test]
fn distribution_and_cash_loan_do_not_become_reimbursable_expenses() {
    let mut f = named_fixture();
    let dist =
        f.l.add_account("3100", "Distributions", AccountType::Equity, None, false)
            .unwrap();
    let state =
        f.l.add_account(
            "2200",
            "Sales Tax Due to State",
            AccountType::Liability,
            None,
            false,
        )
        .unwrap();
    let pure = f.record(1, dist, f.due_alice, "500");
    let transfer = f.record(1, f.due_bob, f.due_alice, "500");
    let tax = f.record(1, f.supplies, state, "75");
    let mixed = post(
        &mut f.l,
        d(2026, 1, 5),
        "loan and fee",
        &[
            (f.cash, Side::Debit, usd("900")),
            (f.supplies, Side::Debit, usd("100")),
            (f.due_alice, Side::Credit, usd("1000")),
        ],
    );
    let pay = f.record(2, f.due_alice, f.cash, "1000");
    for e in [pure, transfer, mixed] {
        assert!(f.link(pay, e, f.due_alice, "500", 2).is_err(), "entry {e}");
    }
    let r =
        f.l.reimbursements_report(d(2026, 2, 15), &["1000".into()])
            .unwrap();
    assert!(
        r.expenses
            .iter()
            .all(|r| ![pure, transfer, tax].contains(&r.expense_id))
    );
    assert_eq!(
        r.expenses
            .iter()
            .find(|r| r.expense_id == mixed)
            .unwrap()
            .open,
        None
    );
    assert_eq!(r.known_open, dec("0"));
    assert_eq!(r.total_expenses, dec("0"));
}

#[test]
fn an_ambiguous_or_unregistered_creditor_cannot_be_paid_by_guessing() {
    let mut f = named_fixture();
    let vendor = f.l.add_party("Store", &[Role::Contractor]).unwrap();
    let bob = f.l.creditors_of(f.due_bob)[0];
    let e = f.record(1, f.supplies, f.due_joint, "100");
    let p = f.record(2, f.due_joint, f.cash, "100");
    f.l.set_entry_party(e, Some(vendor)).unwrap();
    f.l.set_entry_party(p, Some(bob)).unwrap();
    assert!(f.link(p, e, f.due_joint, "100", 2).is_err());
    f.l.set_entry_party(e, Some(bob)).unwrap();
    f.link(p, e, f.due_joint, "100", 2).unwrap();
    let mut f = fixture();
    let exp = f.record(1, f.software, f.due_bob, "50");
    let pay = f.record(2, f.due_bob, f.cash, "50");
    assert!(f.link(pay, exp, f.due_bob, "50", 2).is_err());
    let r = f.l.reimbursements_report(d(2026, 2, 15), &[]).unwrap();
    assert_eq!(r.known_open, dec("0"));
    assert_eq!(r.expenses[0].open, None);
}

#[test]
fn an_overpayment_to_one_member_never_conceals_money_owed_to_another() {
    let mut f = named_fixture();
    let exp = f.record(1, f.supplies, f.due_alice, "100");
    f.record(1, f.supplies, f.due_bob, "100");
    let first = f.record(2, f.due_alice, f.cash, "100");
    f.link(first, exp, f.due_alice, "100", 2).unwrap();
    let reversal = f.l.reverse_entry(first, d(2026, 3, 1), "returned").unwrap();
    let replacement = f.record(4, f.due_alice, f.cash, "100");
    f.link(replacement, exp, f.due_alice, "100", 4).unwrap();
    f.l.reverse_entry(reversal, d(2026, 5, 1), "restored")
        .unwrap();
    let mut r = f.l.reimbursements_report(d(2026, 5, 2), &[]).unwrap();
    assert_eq!(r.known_open, dec("0"));
    assert_eq!(r.known_excess, dec("100"));
    assert_eq!(r.outstanding, dec("100"));
    assert_eq!(r.accounts[0].outstanding, dec("0"));
    assert_eq!(r.accounts[1].outstanding, dec("100"));
    r.expenses
        .retain(|e| e.status == ReimbursementStatus::Overpaid);
    r.refresh_totals().unwrap();
    assert_eq!(r.accounts[1].expense_count, 0);
    assert_eq!(r.known_open, dec("-100"));
    assert_eq!(r.outstanding, dec("0"));
}

/// A comparison with the executable pinned law, including the derivation of
/// the open amount and unused capacity from the posted lines and their dates.
#[test]
#[ignore = "just lean-model runs this against the built Bookspec package"]
fn allocations_agree_with_bookspec() {
    let run = std::process::Command::new("lake")
        .current_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../verify/lean"))
        .args(["env", "lean", "--run", "CheckAllocations.lean"])
        .output()
        .expect("lake required");
    let cases = String::from_utf8(run.stdout).unwrap();
    assert!(
        run.status.success(),
        "{cases}{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let mut accepted = 0;
    let mut refused = 0;
    let cents = |n| Decimal::new(n, 2);
    for case in cases.lines() {
        let [prior, used, debit, reversed, next, owed, free]: [i64; 7] = case
            .split_whitespace()
            .map(|s| s.parse().unwrap())
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        let mut f = named_fixture();
        let due = f.due_alice;
        let one = f.record(1, f.supplies, due, "100");
        let two = f.record(1, f.software, due, "100");
        let earlier = f.record(2, due, f.cash, &cents(prior).to_string());
        f.link(earlier, one, due, &cents(prior).to_string(), 2)
            .unwrap();
        if reversed == 1 {
            f.l.reverse_entry(earlier, d(2026, 3, 1), "returned")
                .unwrap();
        }
        let later = f.record(4, due, f.cash, &cents(debit).to_string());
        let assigned = alloc(two, due, &cents(used).to_string());
        let day = d(2026, 4, 2);
        f.l.set_entry_reimbursement_allocations(
            later,
            vec![assigned.clone()],
            day,
            Default::default(),
        )
        .unwrap();
        let before = f.l.reimbursements_report(day, &[]).unwrap();
        let got = f.l.set_entry_reimbursement_allocations(
            later,
            vec![assigned, alloc(one, due, &cents(next).to_string())],
            day,
            Default::default(),
        );
        let after = f.l.reimbursements_report(day, &[]).unwrap();
        if owed < 0 {
            refused += 1;
            assert!(got.is_err(), "accepted {case}");
            assert_eq!(before, after, "refusal changed {case}");
        } else {
            accepted += 1;
            got.unwrap_or_else(|e| panic!("{case}: {e}"));
            assert_eq!(
                after
                    .expenses
                    .iter()
                    .find(|e| e.expense_id == one)
                    .unwrap()
                    .open,
                Some(cents(owed)),
                "{case}"
            );
            assert_eq!(
                after
                    .payments
                    .iter()
                    .find(|p| p.payment_id == later)
                    .unwrap()
                    .unallocated,
                Some(cents(free)),
                "{case}"
            );
        }
    }
    assert_eq!(accepted + refused, 64 * 2 * 7);
    assert!(accepted > 0 && refused > 0);
    println!(
        "Bookspec reimbursement decisions and both balances agreed on {accepted} accepted cases and {refused} refusals"
    );
}

#[test]
fn uncertain_owner_financing_must_be_reviewed_even_without_cash_settings() {
    let mut f = named_fixture();
    let savings =
        f.l.add_account("1010", "Savings", AccountType::Asset, None, false)
            .unwrap();
    let equipment =
        f.l.add_account("1500", "Equipment", AccountType::Asset, None, false)
            .unwrap();
    let loan = f.record(1, savings, f.due_alice, "900");
    let equipment_entry = f.record(1, equipment, f.due_bob, "1500");
    let card = f.record(1, f.visa, f.due_alice, "500");
    let pay = f.record(2, f.due_alice, f.cash, "900");
    let pay_bob = f.record(2, f.due_bob, f.cash, "1500");
    let report =
        |f: &Fixture, codes: &[String]| f.l.reimbursements_report(d(2026, 2, 15), codes).unwrap();
    let partial = report(&f, &["1000".into()]);
    assert_eq!(partial.outstanding, Decimal::ZERO);
    assert_eq!(partial.review_credits, dec("2900"));
    for (codes, id) in [
        (&[][..], equipment_entry),
        (&[], card),
        (&["1000".into()][..], loan),
    ] {
        let r = report(&f, codes);
        let row = r
            .expenses
            .iter()
            .find(|r| r.expense_id == id)
            .expect("review this advance");
        assert_eq!(row.status, ReimbursementStatus::NeedsReview);
        assert!(row.review_reason.is_some());
        assert_eq!(row.open, None);
    }
    for (p, e, account) in [
        (pay, loan, f.due_alice),
        (pay, card, f.due_alice),
        (pay_bob, equipment_entry, f.due_bob),
    ] {
        assert!(f.link(p, e, account, "100", 2).is_err());
    }
}

#[test]
fn changing_the_directory_cannot_resolve_an_untagged_shared_expense() {
    let mut f = named_fixture();
    let e = f.record(1, f.supplies, f.due_joint, "100");
    let [alice, bob] = f.l.creditors_of(f.due_joint)[..] else {
        panic!()
    };
    f.l.set_party_creditor(alice, f.due_joint, false).unwrap();
    let r = f.l.reimbursements_report(d(2026, 1, 2), &[]).unwrap();
    assert_eq!(r.review_credits, dec("100"));
    assert_eq!(r.expenses[0].payer.known_party_id(), None);
    // An explicit tag supplies independent evidence for this purchase.
    f.l.set_entry_party(e, Some(bob)).unwrap();
    let r = f.l.reimbursements_report(d(2026, 1, 2), &[]).unwrap();
    assert_eq!(r.outstanding, dec("100"));
    assert_eq!(r.expenses[0].payer.known_party_id(), Some(bob));
}

#[test]
fn naming_a_card_does_not_hide_another_possible_card_payment() {
    let mut f = named_fixture();
    let other =
        f.l.add_account(
            "2060",
            "Chase Ink Card",
            AccountType::Liability,
            None,
            false,
        )
        .unwrap();
    let gift =
        f.l.add_account("2070", "Gift Cards", AccountType::Liability, None, false)
            .unwrap();
    f.record(1, f.visa, f.due_alice, "500");
    f.record(1, other, f.due_alice, "300");
    f.record(1, gift, f.due_alice, "75");
    let report = |f: &Fixture| f.l.reimbursements_report(d(2026, 2, 1), &[]).unwrap();
    assert_eq!(report(&f).review_credits, dec("800"));
    f.l.add_instrument(
        ledger_core::InstrumentKind::BusinessCard,
        "Visa",
        Some("0042"),
        None,
        f.visa,
    )
    .unwrap();
    assert_eq!(report(&f).review_credits, dec("800"));
    assert_eq!(report(&f).outstanding, Decimal::ZERO);
    assert_eq!(
        ledger_core::parties::card_accounts(&f.l),
        [f.visa],
        "a review hint is not a confirmed card"
    );
}

#[test]
fn retagging_both_entries_cannot_reassign_a_recorded_payment() {
    let mut f = named_fixture();
    let due = f.due_joint;
    let [alice, bob] = f.l.creditors_of(due)[..] else {
        panic!()
    };
    let expense = f.record(1, f.supplies, due, "100");
    let payment = f.record(2, due, f.cash, "40");
    let next = f.record(3, due, f.cash, "60");
    for e in [expense, payment] {
        f.l.set_entry_party(e, Some(alice)).unwrap();
    }
    f.link(payment, expense, due, "40", 2).unwrap();
    let report = |f: &Fixture| f.l.reimbursements_report(d(2026, 3, 31), &[]).unwrap();
    assert_eq!(report(&f).outstanding, dec("60"));
    for e in [expense, payment, next] {
        f.l.set_entry_party(e, Some(bob)).unwrap();
    }
    let r = report(&f);
    assert_eq!(r.known_paid, dec("40"));
    assert_eq!(r.expenses[0].open, None);
    assert_eq!(r.review_credits, dec("100"));
    assert_eq!(r.outstanding, Decimal::ZERO);
    assert_eq!(
        r.payments
            .iter()
            .find(|row| row.payment_id == payment)
            .unwrap()
            .payer
            .known_party_id(),
        None
    );
    assert!(f.link(next, expense, due, "60", 3).is_err());
    for e in [expense, payment, next] {
        f.l.set_entry_party(e, Some(alice)).unwrap();
    }
    assert_eq!(report(&f).outstanding, dec("60"));
    f.link(next, expense, due, "60", 3).unwrap();
    assert_eq!(report(&f).expenses[0].status, ReimbursementStatus::Paid);
}

#[test]
fn directory_changes_cannot_transfer_a_claim_without_a_new_tag() {
    use ledger_core::{PartyShare, resolve_payer};
    let mut checked = 0;
    for tags in 0..4_u8 {
        let mut f = named_fixture();
        let account = f.due_joint;
        let parties = f.l.creditors_of(account);
        assert_eq!(parties.len(), 2);
        let entry = f.record(1, f.supplies, account, "100");
        let shares: Vec<_> = parties
            .iter()
            .enumerate()
            .filter(|(i, _)| tags & (1 << i) != 0)
            .map(|(_, id)| PartyShare::whole(*id))
            .collect();
        f.l.set_entry_parties(entry, &shares).unwrap();
        // Each edit toggles either member role or either creditor link.
        // Six edits cover both exit orders, a return and a second exit.
        for edits in 0..4_u32.pow(6) {
            let mut l = f.l.clone();
            let expected = if tags.count_ones() == 1 {
                Some(parties[tags.trailing_zeros() as usize])
            } else {
                None
            };
            for i in 0..6 {
                let edit = (edits >> (2 * i)) & 3;
                let id = parties[(edit & 1) as usize];
                let p = l.get_party(id).unwrap();
                if edit < 2 {
                    l.set_party_creditor(id, account, !p.creditor_of.contains(&account))
                        .unwrap();
                } else {
                    l.set_party_role(id, Role::Member, !p.roles.contains(&Role::Member))
                        .unwrap();
                }
                let actual = resolve_payer(&l, entry, account).known_party_id();
                if let Some(person) = actual {
                    assert_eq!(
                        Some(person),
                        expected,
                        "tags={tags}, edits={edits}, step={i}"
                    );
                    let current = l.get_party(person).unwrap();
                    assert!(
                        current.roles.contains(&Role::Member)
                            && current.creditor_of.contains(&account)
                    );
                }
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 98_304);
}

#[test]
fn sharing_a_previously_dedicated_account_preserves_the_established_payer() {
    let mut f = named_fixture();
    let due = f.due_alice;
    let alice = f.l.creditors_of(due)[0];
    let bob = f.l.creditors_of(f.due_bob)[0];
    let exp = f.record(1, f.supplies, due, "100");
    let first = f.record(2, due, f.cash, "40");
    f.link(first, exp, due, "40", 2).unwrap();
    f.l.set_party_creditor(bob, due, true).unwrap();
    let report = f.l.reimbursements_report(d(2026, 3, 1), &[]).unwrap();
    assert_eq!(report.outstanding, dec("60"));
    assert_eq!(report.expenses[0].payer.known_party_id(), Some(alice));
    assert_eq!(report.payments[0].payer.known_party_id(), Some(alice));
    let next = f.record(3, due, f.cash, "60");
    f.l.set_entry_party(next, Some(alice)).unwrap();
    f.link(next, exp, due, "60", 3).unwrap();
}

#[test]
fn a_vendor_alongside_the_only_member_does_not_displace_the_sole_creditor() {
    use ledger_core::{PartyShare, resolve_payer};
    let mut f = named_fixture();
    let vendor = f.l.add_party("Shop", &[]).unwrap();
    let alice = f.l.creditors_of(f.due_alice)[0];
    let e = f.record(1, f.supplies, f.due_alice, "100");
    f.l.set_entry_parties(e, &[PartyShare::whole(vendor), PartyShare::whole(alice)])
        .unwrap();
    assert_eq!(
        resolve_payer(&f.l, e, f.due_alice).known_party_id(),
        Some(alice)
    );
}

#[test]
fn exact_member_splits_belong_to_their_own_accounts_only() {
    use ledger_core::{PartyShare, Share, resolve_payer};
    let mut f = named_fixture();
    let alice = f.l.creditors_of(f.due_alice)[0];
    let bob = f.l.creditors_of(f.due_bob)[0];
    let e = post(
        &mut f.l,
        d(2026, 1, 1),
        "Two owners",
        &[
            (f.supplies, Side::Debit, usd("100")),
            (f.due_alice, Side::Credit, usd("60")),
            (f.due_bob, Side::Credit, usd("40")),
        ],
    );
    for (x, y, valid) in [("60", "40", true), ("40", "60", false), ("60", "39", false)] {
        f.l.set_entry_parties(
            e,
            &[
                PartyShare {
                    party: alice,
                    share: Share::Amount(dec(x)),
                },
                PartyShare {
                    party: bob,
                    share: Share::Amount(dec(y)),
                },
            ],
        )
        .unwrap();
        for (acct, owner) in [(f.due_alice, alice), (f.due_bob, bob)] {
            assert_eq!(
                resolve_payer(&f.l, e, acct).known_party_id(),
                valid.then_some(owner)
            );
        }
    }
}

#[test]
fn a_partial_share_cannot_claim_the_whole_payment() {
    use ledger_core::{PartyShare, Share};
    let mut f = named_fixture();
    let due = f.due_joint;
    let bob = f.l.creditors_of(due)[1];
    let exp = f.record(1, f.supplies, due, "100");
    let pay = f.record(2, due, f.cash, "100");
    f.l.set_entry_party(exp, Some(bob)).unwrap();
    f.l.set_entry_parties(
        pay,
        &[PartyShare {
            party: bob,
            share: Share::Amount(dec("40")),
        }],
    )
    .unwrap();
    assert!(f.link(pay, exp, due, "100", 2).is_err());
}

/// Independent policy check. With no explicit member tag, only an
/// originally sole creditor (or the only creditor ever added to an
/// empty account) is eligible. Sharing an account later cannot undo
/// that history, regardless of the order of edits.
#[test]
fn untagged_claims_follow_the_original_directory_in_every_setup_order() {
    use ledger_core::resolve_payer;
    for initial in 0..4u8 {
        let mut f = fixture();
        let due = f.due_joint;
        let owners = ["Alice", "Bob"].map(|name| f.l.add_party(name, &[Role::Member]).unwrap());
        for (i, id) in owners.iter().enumerate() {
            if initial & (1 << i) != 0 {
                f.l.set_party_creditor(*id, due, true).unwrap();
            }
        }
        let entry = f.record(1, f.supplies, due, "100");
        for edits in 0..4u32.pow(6) {
            let mut l = f.l.clone();
            let mut active = initial;
            let mut members = 3u8;
            let mut ever = initial;
            for i in 0..6 {
                let edit = (edits >> (2 * i)) & 3;
                let bit = 1u8 << (edit & 1);
                let id = owners[(edit & 1) as usize];
                if edit < 2 {
                    active ^= bit;
                    ever |= active;
                    l.set_party_creditor(id, due, active & bit != 0).unwrap();
                } else {
                    members ^= bit;
                    l.set_party_role(id, Role::Member, members & bit != 0)
                        .unwrap();
                }
                let evidence = if initial == 0 { ever } else { initial };
                let expected = (evidence.count_ones() == 1 && evidence & active & members != 0)
                    .then(|| owners[evidence.trailing_zeros() as usize]);
                let actual = resolve_payer(&l, entry, due).known_party_id();
                assert_eq!(
                    actual, expected,
                    "initial={initial}, edits={edits}, step={i}"
                );
            }
        }
    }
}

/// Exercise repeated metadata calls on an initially dedicated account.
/// Once Bob is named, his membership or creditor status may make him
/// ineligible, but that can never designate Alice by elimination.
#[test]
fn a_former_member_is_not_a_shop_when_the_same_tag_is_sent_again() {
    use ledger_core::{PartyShare, Role, resolve_payer};
    let mut f = named_fixture();
    let due = f.due_alice;
    let alice = f.l.creditors_of(due)[0];
    let bob = f.l.creditors_of(f.due_bob)[0];
    let buy = f.record(1, f.supplies, due, "100");
    let pay = f.record(2, due, f.cash, "100");
    let mut checked = 0;
    for edits in 0..4_u32.pow(6) {
        let mut l = f.l.clone();
        let (mut member, mut creditor, mut tagged, mut joint) = (true, false, false, false);
        for pos in 0..6 {
            let edit = (edits >> (2 * pos)) & 3;
            match edit {
                0 => {
                    member = !member;
                    l.set_party_role(bob, Role::Member, member).unwrap();
                }
                1 => {
                    creditor = !creditor;
                    l.set_party_creditor(bob, due, creditor).unwrap();
                }
                _ => {
                    tagged = true;
                    joint = edit == 3;
                    let both = [PartyShare::whole(bob), PartyShare::whole(alice)];
                    for entry in [buy, pay] {
                        l.set_entry_parties(entry, if joint { &both } else { &both[..1] })
                            .unwrap();
                    }
                }
            }
            for entry in [buy, pay] {
                let actual = resolve_payer(&l, entry, due).known_party_id();
                if !tagged {
                    assert_eq!(actual, Some(alice));
                } else if joint || !member || !creditor {
                    assert_eq!(actual, None, "edits={edits} at {pos}");
                } else if edit == 2 || actual.is_some() {
                    assert_eq!(actual, Some(bob));
                }
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 49_152);
}
