//! Focused tests for `ledger_package::unlinked_member_entries` and grouped
//! `member_paid` Needs attention (WB-ledger-15, IZ-18).

use chrono::NaiveDate;
use ledger_core::settings::Company;
use ledger_core::{AccountId, AccountType, Currency, EntryId, Money, Side};
use ledger_package::{Settings, Severity, Target, find, unlinked_member_entries};
use ledger_store::{Snapshot, Store};
use rust_decimal::Decimal;
use std::collections::BTreeMap;
use std::str::FromStr;

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

fn usd(s: &str) -> Money {
    Money::new(Decimal::from_str(s).unwrap(), Currency::USD)
}

fn post(s: &mut Store, date: &str, desc: &str, lines: &[(AccountId, Side, &str)]) -> EntryId {
    let e = s.create_entry(d(date), desc).unwrap();
    for (acct, side, a) in lines {
        s.add_line(e, *acct, *side, usd(a)).unwrap();
    }
    s.post_entry(e).unwrap();
    e
}

fn make_settings<'a>(company: &'a Company, cash: &'a [String]) -> Settings<'a> {
    Settings {
        company,
        cash_accounts: cash,
        financing_accounts: &[],
        investing_accounts: &[],
    }
}

#[test]
fn member_review_follows_both_reversal_chains_as_of_the_review_day() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("books-data");
    let mut s = Store::create(&data, Currency::USD).unwrap();
    let cash = s
        .add_account("1000", "Cash", AccountType::Asset, None, false)
        .unwrap();
    let due = s
        .add_account(
            "2100",
            "Due to members",
            AccountType::Liability,
            None,
            false,
        )
        .unwrap();
    let expense = s
        .add_account("6100", "Supplies", AccountType::Expense, None, false)
        .unwrap();
    let purchase = [(expense, Side::Debit, "7.00"), (due, Side::Credit, "7.00")];
    let repayment = [(due, Side::Debit, "7.00"), (cash, Side::Credit, "7.00")];
    let original = post(&mut s, "2025-04-01", "Paper", &purchase);
    let corrected = post(&mut s, "2025-04-02", "Paper replacement", &purchase);
    let undo = s
        .reverse_entry(original, d("2025-04-02"), "Replace original")
        .unwrap();
    let paid = post(&mut s, "2025-04-02", "Reimburse paper", &repayment);
    s.set_entry_settles(paid, &[corrected]).unwrap();
    let live = post(&mut s, "2025-04-03", "Envelopes", &purchase);
    let draft = s.create_entry(d("2025-04-03"), "Proposed payment").unwrap();
    s.set_entry_settles(draft, &[live]).unwrap();
    let payment = post(&mut s, "2025-04-04", "Reimburse envelopes", &repayment);
    s.set_entry_settles(payment, &[live]).unwrap();
    let refund = s
        .reverse_entry(payment, d("2025-04-05"), "Cancelled payment")
        .unwrap();
    s.reverse_entry(refund, d("2025-04-06"), "Restore payment")
        .unwrap();
    let restored = s
        .reverse_entry(undo, d("2025-04-07"), "Restore original")
        .unwrap();
    s.reverse_entry(restored, d("2025-04-08"), "Cancel original again")
        .unwrap();

    let company = Company::default();
    let codes = ["1000".to_owned()];
    let settings = make_settings(&company, &codes);
    let snap = Snapshot::load(&data).unwrap();
    for (day, expected) in [
        ("2025-03-31", vec![]),
        ("2025-04-01", vec![original]),
        ("2025-04-02", vec![]),
        ("2025-04-03", vec![live]),
        ("2025-04-04", vec![]),
        ("2025-04-05", vec![live]),
        ("2025-04-06", vec![]),
        ("2025-04-07", vec![original]),
        ("2025-04-08", vec![]),
    ] {
        let integrity = ledger_package::Integrity::default();
        for (items, groups) in [
            ledger_package::find_with_entries(&s, d(day), &settings, &integrity),
            ledger_package::find_with_entries(&snap, d(day), &settings, &integrity),
        ] {
            assert_eq!(
                groups.get(&due).map_or(&[][..], Vec::as_slice),
                expected,
                "{day}"
            );
            assert_eq!(groups.len(), usize::from(!expected.is_empty()), "{day}");
            let titles: Vec<_> = items
                .iter()
                .filter(|i| matches!(i.kind, "member_paid" | "due_to_owners"))
                .map(|i| &i.title)
                .collect();
            assert_eq!(titles.len(), groups.len(), "{day}");
            if let Some(title) = titles.first() {
                assert!(
                    title.contains("$7.00 balance · 1 member-paid expense to match"),
                    "{day}: {title}"
                );
            }
        }
    }
    assert_eq!(snap.ledger().entry_settles(payment), &[live]);
    assert_eq!(snap.ledger().entry_settles(draft), &[live]);
}

#[test]
fn twenty_six_unlinked_member_expenses_produce_one_grouped_item_without_duplicate_balance() {
    let dir = tempfile::Builder::new()
        .prefix("wb-member-attn-26-")
        .tempdir()
        .unwrap();
    let data = dir.path().join("books-data");
    let mut s = Store::create(&data, Currency::USD).unwrap();
    let _cash = s
        .add_account("1000", "Checking", AccountType::Asset, None, false)
        .unwrap();
    let due = s
        .add_account("2100", "Due to Alice", AccountType::Liability, None, false)
        .unwrap();
    let supplies = s
        .add_account("6100", "Supplies", AccountType::Expense, None, false)
        .unwrap();
    let mut expected = Vec::new();
    for i in 1..=26u32 {
        expected.push(post(
            &mut s,
            &format!("2026-02-{:02}", (i % 28).max(1)),
            &format!("Supply run #{i}"),
            &[
                (supplies, Side::Debit, "10.00"),
                (due, Side::Credit, "10.00"),
            ],
        ));
    }
    let company = Company::default();
    let cash_codes = vec!["1000".to_string()];
    let settings = make_settings(&company, &cash_codes);

    assert_eq!(
        unlinked_member_entries(s.ledger(), &cash_codes, d("2026-03-15")),
        BTreeMap::from([(due, expected.clone())])
    );

    let items = find(&s, d("2026-03-15"), &settings);
    let member: Vec<_> = items.iter().filter(|a| a.kind == "member_paid").collect();
    assert_eq!(
        member.len(),
        1,
        "26 unlinked expenses must produce ONE member_paid item, got {}",
        member.len()
    );
    let item = member[0];
    assert_eq!(item.severity, Severity::Todo);
    assert_eq!(item.target, Target::Account(due));
    assert!(item.title.contains("Due to Alice"), "{}", item.title);
    assert!(
        item.title.contains("26 member-paid expenses to match"),
        "{}",
        item.title
    );
    assert!(item.title.contains("$260.00"), "{}", item.title);
    assert!(item.title.len() <= 160, "{}", item.title);
    assert!(
        !item.title.to_lowercase().contains("unpaid"),
        "{}",
        item.title
    );
    assert!(
        item.prompt.starts_with("In wanderbooks,"),
        "{}",
        item.prompt
    );
    assert!(
        item.prompt.contains("books.search_entries"),
        "{}",
        item.prompt
    );
    assert!(
        item.prompt.contains("unlinked_member_expenses"),
        "{}",
        item.prompt
    );
    assert!(
        item.prompt.contains("books.set_entry_settles"),
        "{}",
        item.prompt
    );
    assert!(
        !item.prompt.contains("#1,") && item.prompt.len() < 700,
        "prompt must stay bounded without embedding long entry lists: {}",
        item.prompt
    );
    assert!(
        !items.iter().any(|a| a.kind == "due_to_owners"),
        "no duplicate due_to_owners balance reminder when unlinked items exist"
    );
    let (tool, args) = item.tool.as_ref().expect("read-only drilldown tool");
    assert_eq!(tool, "books.search_entries");
    assert_eq!(
        args,
        &serde_json::json!({ "account_id": due, "unlinked_member_expenses": true })
    );

    // Store and Snapshot views produce identical items.
    let snap = Snapshot::load(&data).unwrap();
    let snap_items = find(&snap, d("2026-03-15"), &settings);
    let snap_member: Vec<_> = snap_items
        .iter()
        .filter(|a| a.kind == "member_paid")
        .collect();
    assert_eq!(snap_member.len(), 1);
    assert_eq!(snap_member[0].title, item.title);
    assert_eq!(snap_member[0].detail, item.detail);
    assert_eq!(snap_member[0].prompt, item.prompt);
    assert_eq!(snap_member[0].target, item.target);
    assert_eq!(snap_member[0].tool, item.tool);
}

#[test]
fn zero_one_fifty_one_zero_net_loans_and_settlement_lifecycle() {
    let dir = tempfile::Builder::new()
        .prefix("wb-member-attn-reach-")
        .tempdir()
        .unwrap();
    let mut s = Store::create(&dir.path().join("books-data"), Currency::USD).unwrap();
    let cash = s
        .add_account("1000", "Checking", AccountType::Asset, None, false)
        .unwrap();
    let equip = s
        .add_account("1500", "Equipment", AccountType::Asset, None, false)
        .unwrap();
    let alice = s
        .add_account("2100", "Due to Alice", AccountType::Liability, None, false)
        .unwrap();
    let bob = s
        .add_account("2110", "Owed to Bob", AccountType::Liability, None, false)
        .unwrap();
    let carol = s
        .add_account("2120", "Due to Carol", AccountType::Liability, None, false)
        .unwrap();
    let supplies = s
        .add_account("6100", "Supplies", AccountType::Expense, None, false)
        .unwrap();
    let company = Company::default();
    let cash_codes = vec!["1000".to_string()];
    let settings = make_settings(&company, &cash_codes);
    let today = d("2026-06-01");

    // 0 expenses and 0 balance: no member_paid, no due_to_owners.
    assert!(unlinked_member_entries(s.ledger(), &cash_codes, today).is_empty());
    let items = find(&s, today, &settings);
    assert!(
        items
            .iter()
            .all(|a| a.kind != "member_paid" && a.kind != "due_to_owners")
    );

    // Proper cash loan to Carol (Dr Checking / Cr Due to Carol): NOT a member expense,
    // so informative due_to_owners balance IS preserved for Carol.
    let _loan = post(
        &mut s,
        "2026-01-05",
        "Carol working capital loan",
        &[
            (cash, Side::Debit, "500.00"),
            (carol, Side::Credit, "500.00"),
        ],
    );
    assert!(unlinked_member_entries(s.ledger(), &cash_codes, today).is_empty());
    let items = find(&s, today, &settings);
    assert!(items.iter().all(|a| a.kind != "member_paid"));
    let carol_due: Vec<_> = items.iter().filter(|a| a.kind == "due_to_owners").collect();
    assert_eq!(carol_due.len(), 1);
    assert_eq!(carol_due[0].target, Target::Account(carol));
    assert_eq!(carol_due[0].severity, Severity::Info);
    assert!(
        carol_due[0].title.contains("$500.00"),
        "{}",
        carol_due[0].title
    );

    // 1 expense for Alice (including a loan on Alice too -> balance is $1,050.00, count is 1).
    let _alice_loan = post(
        &mut s,
        "2026-01-06",
        "Alice cash loan",
        &[
            (cash, Side::Debit, "1000.00"),
            (alice, Side::Credit, "1000.00"),
        ],
    );
    let a1 = post(
        &mut s,
        "2026-01-10",
        "Alice buys laptop",
        &[
            (equip, Side::Debit, "50.00"),
            (alice, Side::Credit, "50.00"),
        ],
    );
    // With configured cash=["1000"], Equipment (1500) is non-cash -> a1 IS included.
    assert_eq!(
        unlinked_member_entries(s.ledger(), &cash_codes, today),
        BTreeMap::from([(alice, vec![a1])])
    );
    // Missing cash settings must not make the equipment purchase disappear.
    // It is a review candidate, never an inferred amount to pay.
    assert_eq!(
        unlinked_member_entries(s.ledger(), &[], today),
        BTreeMap::from([(alice, vec![a1])])
    );
    let report = s.ledger().reimbursements_report(today, &[]).unwrap();
    assert_eq!(report.review_count, 1);
    assert_eq!(report.expenses[0].open, None);

    let items = find(&s, today, &settings);
    let member: Vec<_> = items.iter().filter(|a| a.kind == "member_paid").collect();
    assert_eq!(member.len(), 1);
    // Even for 1 entry, target MUST be Target::Account(alice).
    assert_eq!(member[0].target, Target::Account(alice));
    assert!(
        member[0].title.contains("1 member-paid expense to match"),
        "{}",
        member[0].title
    );
    assert!(member[0].title.contains("$1,050.00"), "{}", member[0].title);
    // Alice has no duplicate due_to_owners; Carol still keeps hers.
    let due_owners: Vec<_> = items.iter().filter(|a| a.kind == "due_to_owners").collect();
    assert_eq!(due_owners.len(), 1);
    assert_eq!(due_owners[0].target, Target::Account(carol));

    // Duplicate credit lines to the same account in one entry AND a split entry crediting
    // both Alice and Bob -> deduplicated per account, stable ascending EntryId order.
    let split_and_dup = post(
        &mut s,
        "2026-01-08",
        "Shared office order",
        &[
            (supplies, Side::Debit, "60.00"),
            (alice, Side::Credit, "20.00"),
            (alice, Side::Credit, "15.00"),
            (bob, Side::Credit, "25.00"),
        ],
    );
    let map = unlinked_member_entries(s.ledger(), &cash_codes, today);
    assert_eq!(map.get(&alice), Some(&vec![a1, split_and_dup]));
    assert_eq!(map.get(&bob), Some(&vec![split_and_dup]));
    // Empty cash_codes still sees the Expense-debited entry on both accounts.
    let fallback_map = unlinked_member_entries(s.ledger(), &[], today);
    assert_eq!(fallback_map.get(&alice), Some(&vec![a1, split_and_dup]));
    assert_eq!(fallback_map.get(&bob), Some(&vec![split_and_dup]));

    // 0 net balance with unlinked items: reimburse Bob $25.00 WITHOUT entry.settles.
    let bob_pay = post(
        &mut s,
        "2026-01-20",
        "Reimburse Bob",
        &[(bob, Side::Debit, "25.00"), (cash, Side::Credit, "25.00")],
    );
    let items = find(&s, today, &settings);
    let bob_item = items
        .iter()
        .find(|a| a.kind == "member_paid" && a.target == Target::Account(bob))
        .expect("Bob still needs a settlement link even at $0.00 balance");
    assert!(bob_item.title.contains("Owed to Bob"), "{}", bob_item.title);
    assert!(
        bob_item.title.contains("1 member-paid expense"),
        "{}",
        bob_item.title
    );
    assert!(bob_item.title.contains("$0.00"), "{}", bob_item.title);

    // One confirmed settlement linking multiple expenses on Alice (and Bob's expense):
    let alice_pay = post(
        &mut s,
        "2026-02-01",
        "Reimburse Alice",
        &[(alice, Side::Debit, "85.00"), (cash, Side::Credit, "85.00")],
    );
    s.set_entry_settles(alice_pay, &[a1, split_and_dup])
        .unwrap();
    // Alice now has 0 unlinked expenses (and $1,000 loan balance remains -> due_to_owners returns).
    // Alice's payment never clears Bob's part of the shared expense.
    assert_eq!(
        unlinked_member_entries(s.ledger(), &cash_codes, today),
        BTreeMap::from([(bob, vec![split_and_dup])])
    );
    s.set_entry_settles(bob_pay, &[split_and_dup]).unwrap();
    assert!(unlinked_member_entries(s.ledger(), &cash_codes, today).is_empty());
    let items = find(&s, today, &settings);
    assert!(items.iter().all(|a| a.kind != "member_paid"));
    let due_targets: Vec<_> = items
        .iter()
        .filter(|a| a.kind == "due_to_owners")
        .map(|a| a.target)
        .collect();
    assert!(
        due_targets.contains(&Target::Account(alice)),
        "{due_targets:?}"
    );
    assert!(
        due_targets.contains(&Target::Account(carol)),
        "{due_targets:?}"
    );
    assert!(
        !due_targets.contains(&Target::Account(bob)),
        "{due_targets:?}"
    );

    // Clearing the link on purpose restores Alice's and Bob's unlinked items immediately.
    let clear = ledger_core::AllocationReplaceOptions {
        replace: true,
        ..Default::default()
    };
    for pay in [bob_pay, alice_pay] {
        assert!(s.set_entry_settles(pay, &[]).is_err());
        s.set_entry_reimbursement_allocations(pay, &[], today, &clear)
            .unwrap();
    }
    let restored = unlinked_member_entries(s.ledger(), &cash_codes, today);
    assert_eq!(restored.get(&alice), Some(&vec![a1, split_and_dup]));
    assert_eq!(restored.get(&bob), Some(&vec![split_and_dup]));

    // 51 expenses on a liability with a very long multi-byte name still produce 1 bounded title
    // preserving exact count and exact balance inside 160 bytes.
    let long_name = format!("Due to {}", "長名前📕".repeat(20));
    let long_acct = s
        .add_account("2130", &long_name, AccountType::Liability, None, false)
        .unwrap();
    let mut fifty_one = Vec::new();
    for i in 1..=51u32 {
        fifty_one.push(post(
            &mut s,
            &format!("2026-03-{:02}", ((i - 1) % 28) + 1),
            &format!("Item #{i}"),
            &[
                (supplies, Side::Debit, "10.00"),
                (long_acct, Side::Credit, "10.00"),
            ],
        ));
    }
    assert_eq!(
        unlinked_member_entries(s.ledger(), &cash_codes, today).get(&long_acct),
        Some(&fifty_one)
    );
    let items = find(&s, today, &settings);
    let long_item = items
        .iter()
        .find(|a| a.kind == "member_paid" && a.target == Target::Account(long_acct))
        .expect("51 unlinked expenses group into one item");
    assert!(long_item.title.len() <= 160, "{}", long_item.title);
    assert!(
        long_item.title.contains("51 member-paid expenses"),
        "{}",
        long_item.title
    );
    assert!(long_item.title.contains("$510.00"), "{}", long_item.title);
}
