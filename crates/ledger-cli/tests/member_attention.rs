//! Real MCP JSON wire tests for grouped member-paid Needs attention and
//! `books.search_entries { account_id, unlinked_member_expenses: true }`.

mod common;

use common::{Books, answer_of};
use serde_json::{Value, json};
use std::collections::BTreeSet;

const SETTINGS: &str = "[company]\nname = \"Member Group Co\"\nfiscal_year_start = \"01-01\"\n\
[books]\ncash_accounts = [\"1000\"]\nreceipt_threshold = \"10000.00\"\n";

fn add_account(w: &mut common::Wire, code: &str, name: &str, ty: &str) -> u64 {
    answer_of(&w.call(
        "books.add_account",
        json!({"code": code, "name": name, "account_type": ty}),
    ))
    .unwrap()["account_id"]
        .as_u64()
        .unwrap()
}

fn post_entry(w: &mut common::Wire, date: &str, desc: &str, lines: &[(&str, &str, &str)]) -> u64 {
    let id = answer_of(&w.call(
        "books.draft_entry",
        json!({"date": date, "description": desc}),
    ))
    .unwrap()["entry_id"]
        .as_u64()
        .unwrap();
    for (account, side, amount) in lines {
        answer_of(&w.call(
            "books.add_line",
            json!({"entry_id": id, "account": account, "side": side, "amount": amount}),
        ))
        .unwrap();
    }
    let preview =
        answer_of(&w.call("books.post_entry", json!({"entry_id": id}))).unwrap()["preview"]
            .as_str()
            .unwrap()
            .to_string();
    answer_of(&w.call(
        "books.post_entry",
        json!({"entry_id": id, "confirmed": true, "preview": preview}),
    ))
    .unwrap();
    id
}

fn entry_ids(resp: &Value) -> Vec<u64> {
    resp["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["entry_id"].as_u64().unwrap())
        .collect()
}

#[test]
fn member_review_tracks_reversals_without_hiding_history_over_wire() {
    const DAY: &str = "2025-04-01";
    fn reverse(w: &mut common::Wire, id: u64) -> u64 {
        let mut args = json!({"entry_id": id, "date": DAY, "description": "Reverse"});
        let preview = answer_of(&w.call("books.reverse_entry", args.clone())).unwrap();
        args["preview"] = preview["preview"].clone();
        args["confirmed"] = json!(true);
        answer_of(&w.call("books.reverse_entry", args)).unwrap()["reversal_id"]
            .as_u64()
            .unwrap()
    }
    let books = Books::with("member-reversal", "USD", Some(SETTINGS));
    let mut w = books.session("member");
    add_account(&mut w, "1000", "Checking", "asset");
    let due = add_account(&mut w, "2100", "Due to members", "liability");
    add_account(&mut w, "6100", "Supplies", "expense");
    let purchase = [("6100", "debit", "10.00"), ("2100", "credit", "10.00")];
    let pay = [("2100", "debit", "10.00"), ("1000", "credit", "10.00")];
    let original = post_entry(&mut w, DAY, "Printer ink", &purchase);
    let corrected = post_entry(&mut w, DAY, "Replacement ink entry", &purchase);
    let undo = reverse(&mut w, original);
    let repayment = post_entry(&mut w, DAY, "First payment", &pay);
    answer_of(&w.call(
        "books.set_entry_settles",
        json!({"entry_id": repayment, "settles": [corrected]}),
    ))
    .unwrap();
    let live = post_entry(&mut w, DAY, "Paper", &purchase);
    let check = |w: &mut common::Wire, expected: &[u64]| {
        let before = books.journal_raw();
        let read = |w: &mut common::Wire, args| {
            entry_ids(&answer_of(&w.call("books.search_entries", args)).unwrap())
        };
        assert_eq!(read(w, json!({"unlinked_member_expenses": true})), expected);
        for offset in 0..=expected.len() {
            let page = read(
                w,
                json!({
                    "account_id": due, "unlinked_member_expenses": true,
                    "limit": 1, "offset": offset
                }),
            );
            assert_eq!(page, &expected[offset..(offset + 1).min(expected.len())]);
        }
        let start = answer_of(&w.call("books.start", json!({}))).unwrap();
        let queue = &start["needs_attention"];
        assert_eq!(
            queue["counts"]["member_paid"].as_u64().unwrap_or(0),
            u64::from(!expected.is_empty())
        );
        assert!(queue["counts"].get("due_to_owners").is_none(), "{queue}");
        assert!(
            books.journal_raw() == before,
            "reading the review wrote journal entries"
        );
    };
    check(&mut w, &[live]);
    let second = post_entry(&mut w, DAY, "Second payment", &pay);
    check(&mut w, &[live]); // A zero balance is not a settlement link.
    answer_of(&w.call(
        "books.set_entry_settles",
        json!({"entry_id": second, "settles": [live]}),
    ))
    .unwrap();
    check(&mut w, &[]);
    let refund = reverse(&mut w, second);
    check(&mut w, &[live]);
    let restored = reverse(&mut w, undo);
    check(&mut w, &[live, original]);
    let restored_payment = reverse(&mut w, refund);
    check(&mut w, &[original]);
    let cancelled = reverse(&mut w, restored);
    check(&mut w, &[]);
    let all = answer_of(&w.call("books.search_entries", json!({"account_id": due}))).unwrap();
    assert_eq!(
        entry_ids(&all),
        [
            cancelled,
            restored_payment,
            restored,
            refund,
            second,
            live,
            repayment,
            undo,
            corrected,
            original
        ]
    );
    assert_eq!(all["entries"][0]["reversal_of"], restored);
    for (payment, expense) in [(repayment, corrected), (second, live)] {
        let record = answer_of(&w.call("books.get_entry", json!({"entry_id": payment}))).unwrap();
        assert_eq!(record["settles"], json!([expense]));
    }
}

#[test]
fn twenty_six_unlinked_expenses_group_in_start_and_drill_down_over_wire() {
    let books = Books::with("member-group-26", "USD", Some(SETTINGS));
    let mut w = books.session("member");
    let _cash = add_account(&mut w, "1000", "Checking", "asset");
    let due = add_account(&mut w, "2100", "Due to Alice", "liability");
    let _supplies = add_account(&mut w, "6100", "Supplies", "expense");

    // Seed a cash loan (excluded) and 26 unlinked expenses (included), with one receipt.
    let loan_id = post_entry(
        &mut w,
        "2026-01-05",
        "Owner cash loan",
        &[("1000", "debit", "500.00"), ("2100", "credit", "500.00")],
    );
    let mut expected_ids = Vec::new();
    for i in 1..=26u32 {
        let id = post_entry(
            &mut w,
            &format!("2026-02-{:02}", (i % 28).max(1)),
            &format!("Supply #{i}"),
            &[("6100", "debit", "10.00"), ("2100", "credit", "10.00")],
        );
        expected_ids.push(id);
    }
    let upload = w.upload(b"receipt text", "r1.txt", "text/plain", "receipt");
    answer_of(&w.call(
        "books.attach_receipt",
        json!({"entry_id": expected_ids[0], "upload_id": upload}),
    ))
    .unwrap();

    let head_before = books.journal_raw();
    let raw = w.call("books.start", json!({}));
    let bytes = raw["result"]["content"][0]["text"].as_str().unwrap().len();
    assert!(
        bytes <= 8 * 1024,
        "books.start must stay <= 8 KiB, got {bytes}"
    );
    let start = answer_of(&raw).unwrap();
    let counts = &start["needs_attention"]["counts"];
    assert_eq!(counts["member_paid"], 1, "start counts: {counts}");
    assert!(
        counts.get("due_to_owners").is_none(),
        "no duplicate due_to_owners reminder: {counts}"
    );
    let items = start["needs_attention"]["items"].as_array().unwrap();
    let grouped: Vec<_> = items
        .iter()
        .filter(|i| i["kind"] == "member_paid")
        .collect();
    assert_eq!(grouped.len(), 1, "{items:?}");
    let item = grouped[0];
    assert_eq!(item["id"], format!("member_paid:account:{due}"));
    let title = item["title"].as_str().unwrap();
    assert!(title.contains("Due to Alice"), "{title}");
    assert!(title.contains("26"), "{title}");
    assert!(title.contains("$760.00"), "{title}");
    assert_eq!(item["tool"], "books.search_entries");
    assert_eq!(
        item["args"],
        json!({"account_id": due, "unlinked_member_expenses": true})
    );

    // Count parity between books.start and books.digest nudge.
    let total_start: u64 = counts
        .as_object()
        .unwrap()
        .values()
        .map(|v| v.as_u64().unwrap())
        .sum();
    let digest = answer_of(&w.call("books.digest", json!({"since": "2026-01-01"}))).unwrap();
    let nudge = digest["next_steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["tool"] == "books.start")
        .unwrap();
    let digest_count: u64 = nudge["why"]
        .as_str()
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(digest_count, total_start, "digest vs start count parity");

    // Read-only drilldown returns exact 26 IDs, preserves receipt_count and EntrySummary shape.
    let search = answer_of(&w.call("books.search_entries", item["args"].clone())).unwrap();
    let rows = search["entries"].as_array().unwrap();
    assert_eq!(rows.len(), 26);
    for row in rows {
        let keys: BTreeSet<&str> = row
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            keys,
            BTreeSet::from([
                "date",
                "description",
                "entry_id",
                "receipt_count",
                "reversal_of",
                "total",
            ]),
            "exposed EntrySummary fields must stay unchanged"
        );
    }
    let with_receipt = rows
        .iter()
        .find(|r| r["entry_id"] == expected_ids[0])
        .unwrap();
    assert_eq!(with_receipt["receipt_count"], 1);
    let mut found_ids = entry_ids(&search);
    found_ids.sort_unstable();
    assert_eq!(found_ids, expected_ids, "loan {loan_id} must be excluded");

    // Default search (no unlinked_member_expenses / false) is unchanged and includes the loan.
    let default_search =
        answer_of(&w.call("books.search_entries", json!({"account_id": due}))).unwrap();
    assert_eq!(default_search["entries"].as_array().unwrap().len(), 27);
    assert!(entry_ids(&default_search).contains(&loan_id));
    let false_search = answer_of(&w.call(
        "books.search_entries",
        json!({"account_id": due, "unlinked_member_expenses": false}),
    ))
    .unwrap();
    assert_eq!(entry_ids(&false_search), entry_ids(&default_search));

    // Read-only steps never change ledger data.
    assert_eq!(books.journal_raw(), head_before);
}

#[test]
fn reach_paging_multi_account_zero_net_filters_settle_and_clear_over_wire() {
    let books = Books::with("member-group-reach", "USD", Some(SETTINGS));
    let mut w = books.session("reach");
    let _cash = add_account(&mut w, "1000", "Checking", "asset");
    let alice = add_account(&mut w, "2100", "Due to Alice", "liability");
    let bob = add_account(&mut w, "2110", "Owed to Bob", "liability");
    let carol = add_account(&mut w, "2120", "Due to Carol", "liability");
    let _supplies = add_account(&mut w, "6100", "Supplies", "expense");

    // Carol has a pure loan ($400) -> keeps informative due_to_owners, 0 member_paid.
    let _carol_loan = post_entry(
        &mut w,
        "2026-01-02",
        "Carol loan",
        &[("1000", "debit", "400.00"), ("2120", "credit", "400.00")],
    );

    // Bob has 2 unlinked expenses ($50 each = $100) AND an unlinked $100 reimbursement -> 0 net!
    let b1 = post_entry(
        &mut w,
        "2026-01-10",
        "Bob coffee supplies",
        &[("6100", "debit", "50.00"), ("2110", "credit", "50.00")],
    );
    let b2 = post_entry(
        &mut w,
        "2026-01-12",
        "Bob printer paper",
        &[("6100", "debit", "50.00"), ("2110", "credit", "50.00")],
    );
    let bob_reimb = post_entry(
        &mut w,
        "2026-01-15",
        "Reimburse Bob",
        &[("2110", "debit", "100.00"), ("1000", "credit", "100.00")],
    );

    // Alice has 51 unlinked expenses interleaved with 4 cash loans on the SAME account
    // to prove limit/offset apply AFTER filtering across 2 pages (50 + 1).
    let mut alice_expected = Vec::new();
    for i in 1..=51u32 {
        let month = if i <= 28 { 2 } else { 3 };
        let day = if i <= 28 { i } else { i - 28 };
        let id = post_entry(
            &mut w,
            &format!("2026-{month:02}-{day:02}"),
            &format!("Alice expense #{i:02}"),
            &[("6100", "debit", "10.00"), ("2100", "credit", "10.00")],
        );
        alice_expected.push(id);
        if i % 15 == 0 {
            post_entry(
                &mut w,
                &format!("2026-{month:02}-{day:02}"),
                &format!("Alice loan #{i}"),
                &[("1000", "debit", "100.00"), ("2100", "credit", "100.00")],
            );
        }
    }

    // books.start stays <= 8 KiB with 2 member_paid items (Alice & Bob) + 1 due_to_owners (Carol).
    let raw = w.call("books.start", json!({}));
    let bytes = raw["result"]["content"][0]["text"].as_str().unwrap().len();
    assert!(bytes <= 8 * 1024, "books.start {bytes} bytes");
    let start = answer_of(&raw).unwrap();
    let counts = &start["needs_attention"]["counts"];
    assert_eq!(counts["member_paid"], 2, "{counts}");
    assert_eq!(counts["due_to_owners"], 1, "{counts}");
    let items = start["needs_attention"]["items"].as_array().unwrap();
    let carol_item = items
        .iter()
        .find(|i| i["id"] == format!("due_to_owners:account:{carol}"))
        .expect("Carol informative due_to_owners item preserved");
    assert_eq!(carol_item["severity"], "info");
    assert!(
        carol_item["title"].as_str().unwrap().contains("$400.00"),
        "{carol_item}"
    );
    let bob_item = items
        .iter()
        .find(|i| i["id"] == format!("member_paid:account:{bob}"))
        .expect("Bob grouped item");
    let bob_title = bob_item["title"].as_str().unwrap();
    assert!(bob_title.contains("Owed to Bob"), "{bob_title}");
    assert!(bob_title.contains("2 member-paid expenses"), "{bob_title}");
    assert!(bob_title.contains("$0.00"), "{bob_title}");

    let alice_item = items
        .iter()
        .find(|i| i["id"] == format!("member_paid:account:{alice}"))
        .expect("Alice grouped item");
    let alice_title = alice_item["title"].as_str().unwrap();
    assert!(alice_title.contains("Due to Alice"), "{alice_title}");
    assert!(
        alice_title.contains("51 member-paid expenses"),
        "{alice_title}"
    );
    assert!(alice_title.contains("$810.00"), "{alice_title}");

    // 2-page drilldown on Alice (default limit=50, then offset=50): exact 51 IDs, no dupes.
    let page1 = answer_of(&w.call(
        "books.search_entries",
        json!({"account_id": alice, "unlinked_member_expenses": true}),
    ))
    .unwrap();
    let page2 = answer_of(&w.call(
        "books.search_entries",
        json!({"account_id": alice, "unlinked_member_expenses": true, "limit": 50, "offset": 50}),
    ))
    .unwrap();
    let p1 = entry_ids(&page1);
    let p2 = entry_ids(&page2);
    assert_eq!(
        p1.len(),
        50,
        "page 1 must hold 50 unlinked IDs after filtering"
    );
    assert_eq!(p2.len(), 1, "page 2 must hold remaining 1 unlinked ID");
    let mut combined: Vec<u64> = p1.into_iter().chain(p2).collect();
    let unique: BTreeSet<u64> = combined.iter().copied().collect();
    assert_eq!(unique.len(), 51, "no duplicate IDs across pages");
    combined.sort_unstable();
    assert_eq!(combined, alice_expected);

    // Existing filters (date_from, date_to, text) combine cleanly with unlinked_member_expenses.
    let filtered = answer_of(&w.call(
        "books.search_entries",
        json!({
            "account_id": bob,
            "unlinked_member_expenses": true,
            "date_from": "2026-01-11",
            "date_to": "2026-01-13",
            "text": "PRINTER"
        }),
    ))
    .unwrap();
    assert_eq!(entry_ids(&filtered), vec![b2]);
    // The ordinary search uses SQLite LIKE for text, including its wildcards.
    let pattern = answer_of(&w.call(
        "books.search_entries",
        json!({"account_id": bob, "unlinked_member_expenses": true, "text": "PR%TER"}),
    ))
    .unwrap();
    assert_eq!(entry_ids(&pattern), vec![b2]);

    // Without account_id, unlinked_member_expenses returns across all owner liability accounts.
    let all_unlinked = answer_of(&w.call(
        "books.search_entries",
        json!({"unlinked_member_expenses": true, "limit": 100}),
    ))
    .unwrap();
    let all_ids: BTreeSet<u64> = entry_ids(&all_unlinked).into_iter().collect();
    let mut want_all: BTreeSet<u64> = alice_expected.iter().copied().collect();
    want_all.extend([b1, b2]);
    assert_eq!(all_ids, want_all);

    // One confirmed settlement linking multiple expenses on Bob clears Bob's item completely.
    answer_of(&w.call(
        "books.set_entry_settles",
        json!({"entry_id": bob_reimb, "settles": [b1, b2]}),
    ))
    .unwrap();
    let bob_after = answer_of(&w.call(
        "books.search_entries",
        json!({"account_id": bob, "unlinked_member_expenses": true}),
    ))
    .unwrap();
    assert!(entry_ids(&bob_after).is_empty());
    let start_after = answer_of(&w.call("books.start", json!({}))).unwrap();
    assert_eq!(start_after["needs_attention"]["counts"]["member_paid"], 1);
    assert!(
        !start_after["needs_attention"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["id"] == format!("member_paid:account:{bob}"))
    );

    // Clearing the link restores both Bob expenses immediately.
    answer_of(&w.call(
        "books.set_entry_settles",
        json!({"entry_id": bob_reimb, "allocations": [], "replace": true}),
    ))
    .unwrap();
    let bob_restored = answer_of(&w.call(
        "books.search_entries",
        json!({"account_id": bob, "unlinked_member_expenses": true}),
    ))
    .unwrap();
    let mut restored_ids = entry_ids(&bob_restored);
    restored_ids.sort_unstable();
    assert_eq!(restored_ids, vec![b1, b2]);
    let start_restored = answer_of(&w.call("books.start", json!({}))).unwrap();
    assert_eq!(
        start_restored["needs_attention"]["counts"]["member_paid"],
        2
    );
}
