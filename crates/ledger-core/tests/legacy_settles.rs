//! A legacy ID-only link names no amount, but it is still evidence: which
//! expenses a payment settles, on every account the two share. No update
//! drops one unless the caller says so (WB-ledger-15).

use chrono::NaiveDate;
use ledger_core::{
    AccountId, AccountType, AllocationReplaceOptions, Currency, EntryId, Ledger, LedgerError,
    Money, ReimbursementAllocation, Role, Side,
};
use rust_decimal::Decimal;
use std::str::FromStr;

fn day(m: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, m, 1).unwrap()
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

struct Books {
    l: Ledger,
    cash: AccountId,
    alice: AccountId,
    bob: AccountId,
    card: AccountId,
    supplies: AccountId,
}

impl Books {
    fn new() -> Self {
        let mut l = Ledger::new(Currency::USD);
        let mut add = |code, name, ty| l.add_account(code, name, ty, None, false).unwrap();
        let cash = add("1000", "Checking", AccountType::Asset);
        let alice = add("2100", "Due to Alice", AccountType::Liability);
        let bob = add("2160", "Due to Bob", AccountType::Liability);
        let card = add("2050", "Visa Card", AccountType::Liability);
        let supplies = add("6100", "Supplies", AccountType::Expense);
        for (name, account) in [("Alice", alice), ("Bob", bob)] {
            let member = l.add_party(name, &[Role::Member]).unwrap();
            l.set_party_creditor(member, account, true).unwrap();
        }
        Self {
            l,
            cash,
            alice,
            bob,
            card,
            supplies,
        }
    }

    fn post(&mut self, month: u32, lines: &[(AccountId, Side, &str)]) -> EntryId {
        let e = self.l.create_entry(day(month), "Example");
        for &(account, side, amount) in lines {
            let amount = Money::new(Decimal::from_str(amount).unwrap(), Currency::USD);
            self.l.add_line(e, account, side, amount).unwrap();
        }
        self.l.post_entry(e).unwrap();
        e
    }

    /// Supplies bought by members: each account is credited its amount.
    fn expense(&mut self, total: &str, owed: &[(AccountId, &str)]) -> EntryId {
        let mut lines = vec![(self.supplies, Side::Debit, total)];
        lines.extend(owed.iter().map(|&(a, amount)| (a, Side::Credit, amount)));
        self.post(1, &lines)
    }

    /// Cash paid out: each account is debited its amount.
    fn payment(&mut self, total: &str, paid: &[(AccountId, &str)]) -> EntryId {
        let mut lines = vec![(self.cash, Side::Credit, total)];
        lines.extend(paid.iter().map(|&(a, amount)| (a, Side::Debit, amount)));
        self.post(2, &lines)
    }

    fn allocate(
        &mut self,
        payment: EntryId,
        allocations: Vec<ReimbursementAllocation>,
        options: AllocationReplaceOptions,
    ) -> Result<(), LedgerError> {
        self.l
            .set_entry_reimbursement_allocations(payment, allocations, day(6), options)
    }

    /// The one way a refusal reads, with the link still on file.
    fn kept(&self, result: Result<(), LedgerError>, payment: EntryId, links: &[EntryId]) {
        match result {
            Err(LedgerError::InvalidEvidence(m)) => {
                assert!(m.contains("stale link replacement"), "{m}");
                assert!(m.contains("legacy link"), "{m}");
                assert!(m.contains("replace=true"), "{m}");
            }
            other => panic!("expected the legacy link to be protected, got {other:?}"),
        }
        assert!(self.l.entry_has_legacy_settles(payment));
        assert_eq!(self.l.entry_settles(payment), links);
    }
}

/// The reported split: $60 to Alice and $40 to Bob for one $100 expense.
fn split() -> (Books, EntryId, EntryId) {
    let mut b = Books::new();
    let owed = [(b.alice, "60.00"), (b.bob, "40.00")];
    let expense = b.expense("100.00", &owed);
    let payment = b.payment("100.00", &owed);
    b.l.set_entry_settles(payment, vec![expense]).unwrap();
    (b, expense, payment)
}

#[test]
fn confirming_one_member_of_a_split_never_drops_the_other() {
    let (mut b, expense, payment) = split();
    let (alice, bob) = (b.alice, b.bob);
    for only in [alloc(expense, alice, "60.00"), alloc(expense, bob, "40.00")] {
        let r = b.allocate(payment, vec![only], Default::default());
        b.kept(r, payment, &[expense]);
    }
    // Naming both upgrades the link, no switch needed.
    let both = vec![alloc(expense, alice, "60.00"), alloc(expense, bob, "40.00")];
    b.allocate(payment, both.clone(), Default::default())
        .unwrap();
    assert_eq!(
        b.l.entry_reimbursement_allocations(payment),
        Some(&both[..])
    );
}

#[test]
fn one_member_of_a_split_can_be_confirmed_alone_on_purpose() {
    let (mut b, expense, payment) = split();
    let only = vec![alloc(expense, b.alice, "60.00")];
    b.allocate(payment, only.clone(), replace()).unwrap();
    assert_eq!(
        b.l.entry_reimbursement_allocations(payment),
        Some(&only[..])
    );
}

/// Only an account both entries move in opposite directions is at stake:
/// paying Alice alone says nothing about what Bob is owed.
#[test]
fn an_account_the_payment_never_debited_is_not_demanded() {
    let mut b = Books::new();
    let expense = b.expense("100.00", &[(b.alice, "60.00"), (b.bob, "40.00")]);
    let payment = b.payment("60.00", &[(b.alice, "60.00")]);
    b.l.set_entry_settles(payment, vec![expense]).unwrap();
    b.allocate(
        payment,
        vec![alloc(expense, b.alice, "60.00")],
        Default::default(),
    )
    .unwrap();
}

/// Lines that cancel on an account leave no net amount to protect there.
#[test]
fn offsetting_lines_are_netted_before_an_account_is_demanded() {
    let mut b = Books::new();
    let expense = b.expense("100.00", &[(b.alice, "60.00"), (b.bob, "40.00")]);
    let payment = b.post(
        2,
        &[
            (b.alice, Side::Debit, "60.00"),
            (b.bob, Side::Debit, "40.00"),
            (b.bob, Side::Credit, "40.00"),
            (b.cash, Side::Credit, "60.00"),
        ],
    );
    b.l.set_entry_settles(payment, vec![expense]).unwrap();
    b.allocate(
        payment,
        vec![alloc(expense, b.alice, "60.00")],
        Default::default(),
    )
    .unwrap();
}

/// An allocation can't hold a card's share. Say so rather than drop it.
#[test]
fn a_shared_account_that_cannot_be_allocated_still_needs_the_switch() {
    let mut b = Books::new();
    let owed = [(b.alice, "60.00"), (b.card, "40.00")];
    let expense = b.expense("100.00", &owed);
    let payment = b.payment("100.00", &owed);
    b.l.set_entry_settles(payment, vec![expense]).unwrap();
    let only = vec![alloc(expense, b.alice, "60.00")];
    let r = b.allocate(payment, only.clone(), Default::default());
    b.kept(r, payment, &[expense]);
    b.allocate(payment, only, replace()).unwrap();
}

#[test]
fn a_reversed_expense_or_payment_keeps_its_legacy_link() {
    for reverse_payment in [false, true] {
        let mut b = Books::new();
        let first = b.expense("60.00", &[(b.alice, "60.00")]);
        let second = b.expense("40.00", &[(b.alice, "40.00")]);
        let payment = b.payment("100.00", &[(b.alice, "100.00")]);
        b.l.set_entry_settles(payment, vec![first, second]).unwrap();
        let gone = if reverse_payment { payment } else { first };
        b.l.reverse_entry(gone, day(3), "returned").unwrap();

        let rest = vec![alloc(second, b.alice, "40.00")];
        let r = b.allocate(payment, rest.clone(), Default::default());
        b.kept(r, payment, &[first, second]);
        let r = b.l.set_entry_settles(payment, vec![second]);
        b.kept(r, payment, &[first, second]);
        if !reverse_payment {
            b.allocate(payment, rest, replace()).unwrap();
            assert_eq!(b.l.entry_settles(payment), [second]);
        }
    }
}

#[test]
fn an_id_list_may_grow_or_reorder_but_never_shrink() {
    let mut b = Books::new();
    let ids: Vec<EntryId> = (0..3)
        .map(|_| b.expense("10.00", &[(b.alice, "10.00")]))
        .collect();
    let payment = b.payment("30.00", &[(b.alice, "30.00")]);
    b.l.set_entry_settles(payment, vec![ids[0], ids[1]])
        .unwrap();
    for fewer in [vec![], vec![ids[0]], vec![ids[0], ids[2]]] {
        let r = b.l.set_entry_settles(payment, fewer);
        b.kept(r, payment, &ids[..2]);
    }
    let grown = vec![ids[2], ids[1], ids[0]];
    b.l.set_entry_settles(payment, grown.clone()).unwrap();
    assert_eq!(b.l.entry_settles(payment), grown);
}

#[test]
fn clearing_a_legacy_link_takes_an_explicit_replace() {
    let (mut b, expense, payment) = split();
    let r = b.allocate(payment, vec![], Default::default());
    b.kept(r, payment, &[expense]);
    b.allocate(payment, vec![], replace()).unwrap();
    assert!(b.l.entry_settles(payment).is_empty());
    // A cleared payment takes a new list.
    b.l.set_entry_settles(payment, vec![expense]).unwrap();
}

#[test]
fn an_id_only_list_never_overwrites_an_explicit_allocation() {
    let (mut b, expense, payment) = split();
    let both = vec![
        alloc(expense, b.alice, "60.00"),
        alloc(expense, b.bob, "40.00"),
    ];
    b.allocate(payment, both.clone(), Default::default())
        .unwrap();
    for list in [vec![], vec![expense]] {
        assert!(b.l.set_entry_settles(payment, list).is_err());
        assert_eq!(
            b.l.entry_reimbursement_allocations(payment),
            Some(&both[..])
        );
    }
}

/// A discarded draft no longer exists, so its id can't be named again.
#[test]
fn a_discarded_draft_does_not_hold_the_list() {
    let mut b = Books::new();
    let kept = b.expense("10.00", &[(b.alice, "10.00")]);
    let draft = b.l.create_entry(day(1), "Proposed");
    let payment = b.payment("10.00", &[(b.alice, "10.00")]);
    b.l.set_entry_settles(payment, vec![kept, draft]).unwrap();
    b.l.discard_draft(draft, "not bought").unwrap();
    let r = b.l.set_entry_settles(payment, vec![]);
    b.kept(r, payment, &[kept, draft]);
    b.l.set_entry_settles(payment, vec![kept]).unwrap();
}

/// What older versions journaled reads back exactly, drops included.
#[test]
fn replay_applies_old_replacements_as_recorded() {
    let (mut b, expense, payment) = split();
    let other = b.expense("5.00", &[(b.alice, "5.00")]);
    b.l.replay_set_entry_settles(payment, vec![other]).unwrap();
    assert_eq!(b.l.entry_settles(payment), [other]);
    b.l.replay_set_entry_settles(payment, vec![]).unwrap();
    assert!(b.l.entry_settles(payment).is_empty());
    b.l.replay_set_entry_settles(payment, vec![expense])
        .unwrap();
    let only = vec![alloc(expense, b.alice, "60.00")];
    b.l.replay_set_entry_reimbursement_allocations(payment, only.clone())
        .unwrap();
    assert_eq!(
        b.l.entry_reimbursement_allocations(payment),
        Some(&only[..])
    );
}
