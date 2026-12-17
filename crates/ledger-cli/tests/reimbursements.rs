//! End-to-end MCP wire tests for exact reimbursement accounting:
//! partial settlement, later payoff, server restart persistence, wrong account
//! and overpayment refusals, stale link replacement, reversal reopening and
//! reinstatement overpayment without clamping, splits, legacy ID-only links,
//! CSV/XLSX/JSON exports, Needs attention, and scopes (WB-ledger-15).

mod common;

use common::{BOOK, Books, Home, Server, Wire, answer_of};
use serde_json::{Value, json};

const SETTINGS: &str = "[company]\nname = \"Reimburse Co\"\nfiscal_year_start = \"01-01\"\n\
[books]\ncash_accounts = [\"1000\"]\nreceipt_threshold = \"10000.00\"\n";

fn ok(w: &mut Wire, tool: &str, args: Value) -> Value {
    answer_of(&w.call(tool, args)).unwrap_or_else(|e| panic!("{tool} failed: {e}"))
}

fn connect(home: &Home, book: &str, token: &str, client: &str) -> Wire {
    let mut w = Wire::with_token(home, book, Some(token.to_string()));
    w.initialize(client);
    w
}

fn add_account(w: &mut Wire, code: &str, name: &str, ty: &str) -> u64 {
    ok(
        w,
        "books.add_account",
        json!({"code": code, "name": name, "account_type": ty}),
    )["account_id"]
        .as_u64()
        .unwrap()
}

fn post_entry(w: &mut Wire, date: &str, desc: &str, lines: &[(&str, &str, &str)]) -> u64 {
    let id = ok(
        w,
        "books.draft_entry",
        json!({"date": date, "description": desc}),
    )["entry_id"]
        .as_u64()
        .unwrap();
    for (account, side, amount) in lines {
        ok(
            w,
            "books.add_line",
            json!({"entry_id": id, "account": account, "side": side, "amount": amount}),
        );
    }
    let preview = ok(w, "books.post_entry", json!({"entry_id": id}))["preview"]
        .as_str()
        .unwrap()
        .to_string();
    ok(
        w,
        "books.post_entry",
        json!({"entry_id": id, "confirmed": true, "preview": preview}),
    );
    id
}

fn reverse_entry(w: &mut Wire, id: u64, date: &str, desc: &str) -> u64 {
    let mut args = json!({"entry_id": id, "date": date, "description": desc});
    let preview = ok(w, "books.reverse_entry", args.clone());
    args["preview"] = preview["preview"].clone();
    args["confirmed"] = json!(true);
    ok(w, "books.reverse_entry", args)["reversal_id"]
        .as_u64()
        .unwrap()
}

#[test]
fn partial_payoff_restart_persistence_and_scopes_over_mcp_wire() {
    let home = Home::new("reimb-restart");
    let server = Server::start(&home);
    home.create(BOOK, "USD");
    let token = home.token(BOOK);
    let mut w = connect(&home, BOOK, &token, "writer");

    add_account(&mut w, "1000", "Checking", "asset");
    let due_alice = add_account(&mut w, "2100", "Due to Alice", "liability");
    let due_bob = add_account(&mut w, "2160", "Due to Bob", "liability");
    add_account(&mut w, "6100", "Supplies", "expense");
    ok(
        &mut w,
        "books.set_setting",
        json!({
            "changes": [
                {"key": "books.cash_accounts", "value": ["1000"]},
                {"key": "policy.evidence.threshold", "value": "10000.00"},
            ],
            "decided_by": "Test Owner",
        }),
    );

    let alice_id = ok(
        &mut w,
        "books.add_party",
        json!({"name": "Alice", "roles": ["member"]}),
    )["party_id"]
        .as_u64()
        .unwrap();
    ok(
        &mut w,
        "books.update_party",
        json!({"party": alice_id.to_string(), "creditor_of": ["2100"]}),
    );

    let exp = post_entry(
        &mut w,
        "2026-01-10",
        "Hardware",
        &[("6100", "debit", "100.00"), ("2100", "credit", "100.00")],
    );
    let p1 = post_entry(
        &mut w,
        "2026-01-15",
        "Partial 40",
        &[("2100", "debit", "40.00"), ("1000", "credit", "40.00")],
    );
    let p2 = post_entry(
        &mut w,
        "2026-01-20",
        "Final 60",
        &[("2100", "debit", "60.00"), ("1000", "credit", "60.00")],
    );
    let wrong_pay = post_entry(
        &mut w,
        "2026-01-16",
        "Pay Bob",
        &[("2160", "debit", "100.00"), ("1000", "credit", "100.00")],
    );

    // Wrong account refused, journals nothing.
    let journal_path = home.book_dir(BOOK).join("journal.jsonl");
    let before = std::fs::read(&journal_path).unwrap();
    assert!(
        answer_of(&w.call(
            "books.set_entry_settles",
            json!({
                "entry_id": wrong_pay,
                "allocations": [{"expense_id": exp, "account_id": due_alice, "amount": "40.00"}],
                "as_of": "2026-01-20"
            })
        ))
        .is_err()
    );
    assert_eq!(std::fs::read(&journal_path).unwrap(), before);

    // Partial $40 on $100 leaves $60 open and keeps expense in Needs attention.
    let set1 = ok(
        &mut w,
        "books.set_entry_settles",
        json!({
            "entry_id": p1,
            "allocations": [{"expense_id": exp, "account_id": due_alice, "amount": "40.00"}],
            "as_of": "2026-01-20"
        }),
    );
    assert_eq!(set1["settlement_kind"], "explicit");
    assert_eq!(set1["settles"], json!([exp]));
    assert_eq!(set1["allocations"][0]["amount"], "40.00");

    let got_p1 = ok(&mut w, "books.get_entry", json!({"entry_id": p1}));
    assert_eq!(got_p1["settlement_kind"], "explicit");
    assert_eq!(got_p1["allocations"][0]["expense_id"], exp);
    assert_eq!(got_p1["allocations"][0]["account_id"], due_alice);
    assert_eq!(got_p1["allocations"][0]["amount"], "40.00");

    let rep1 = ok(
        &mut w,
        "books.reimbursements",
        json!({"as_of": "2026-01-20", "account_id": due_alice}),
    );
    assert_eq!(rep1["expenses"][0]["status"], "partial");
    assert_eq!(rep1["expenses"][0]["paid"], "40.00");
    assert_eq!(rep1["expenses"][0]["open"], "60.00");
    assert_eq!(rep1["expenses"][0]["payer"]["name"], "Alice");

    let still_open = ok(
        &mut w,
        "books.search_entries",
        json!({"account_id": due_alice, "unlinked_member_expenses": true}),
    );
    assert_eq!(still_open["entries"][0]["entry_id"], exp);

    // Over-allocation ($61 > $60 open) refused.
    assert!(
        answer_of(&w.call(
            "books.set_entry_settles",
            json!({
                "entry_id": p2,
                "allocations": [{"expense_id": exp, "account_id": due_alice, "amount": "61.00"}],
                "as_of": "2026-01-20"
            })
        ))
        .is_err()
    );

    // Later payoff $60 closes the expense and clears Needs attention.
    ok(
        &mut w,
        "books.set_entry_settles",
        json!({
            "entry_id": p2,
            "allocations": [{"expense_id": exp, "account_id": due_alice, "amount": "60.00"}],
            "as_of": "2026-01-20"
        }),
    );
    let rep2 = ok(
        &mut w,
        "books.reimbursements",
        json!({"as_of": "2026-01-20"}),
    );
    assert_eq!(rep2["expenses"][0]["status"], "paid");
    assert_eq!(rep2["expenses"][0]["paid"], "100.00");
    assert_eq!(rep2["expenses"][0]["open"], "0.00");
    let after_paid = ok(
        &mut w,
        "books.search_entries",
        json!({"account_id": due_alice, "unlinked_member_expenses": true}),
    );
    assert!(after_paid["entries"].as_array().unwrap().is_empty());

    // Scopes: read-only token reads books.reimbursements and exports, cannot write set_entry_settles.
    let ro_token = home.token_with(BOOK, "reader", &["read"]);
    let mut ro = connect(&home, BOOK, &ro_token, "ro");
    let ro_rep = ok(
        &mut ro,
        "books.reimbursements",
        json!({"as_of": "2026-01-20"}),
    );
    assert_eq!(ro_rep["expenses"][0]["status"], "paid");
    let ro_exp = ok(
        &mut ro,
        "books.export",
        json!({"format": "csv", "report": "reimbursements", "as_of": "2026-01-20"}),
    );
    assert!(
        ro.fetch_text(&ro_exp["file"])
            .contains("100.00,100.00,0.00,0.00,paid")
    );
    assert!(
        answer_of(&ro.call(
            "books.set_entry_settles",
            json!({"entry_id": p1, "allocations": [], "replace": true})
        ))
        .is_err(),
        "read-only scope must not write set_entry_settles"
    );

    // Real server restart: shut down server completely and start fresh server on same home.
    drop(ro);
    drop(w);
    drop(server);
    let _server2 = Server::start(&home);
    let mut w2 = connect(&home, BOOK, &token, "after-restart");
    assert_eq!(ok(&mut w2, "books.verify", json!({}))["status"], "ok");
    let got_after = ok(&mut w2, "books.get_entry", json!({"entry_id": p1}));
    assert_eq!(got_after["allocations"][0]["amount"], "40.00");
    assert_eq!(got_after["settlement_kind"], "explicit");
    let rep_after = ok(
        &mut w2,
        "books.reimbursements",
        json!({"as_of": "2026-01-20"}),
    );
    assert_eq!(rep_after["expenses"][0]["status"], "paid");
    assert_eq!(rep_after["expenses"][0]["paid"], "100.00");
    assert_eq!(rep_after["expenses"][0]["open"], "0.00");
    let _ = due_bob;
}

#[test]
fn reversals_reinstatement_splits_stale_guard_legacy_and_exports_over_wire() {
    let books = Books::with("reimb-full", "USD", Some(SETTINGS));
    let mut w = books.session("reimb");
    add_account(&mut w, "1000", "Checking", "asset");
    let due_alice = add_account(&mut w, "2100", "Due to Alice", "liability");
    let due_bob = add_account(&mut w, "2160", "Due to Bob", "liability");
    add_account(&mut w, "6100", "Supplies", "expense");
    add_account(&mut w, "6200", "Software", "expense");

    for (name, code) in [("Alice", "2100"), ("Bob", "2160")] {
        let id = ok(
            &mut w,
            "books.add_party",
            json!({"name":name,"roles":["member"]}),
        )["party_id"]
            .as_u64()
            .unwrap();
        ok(
            &mut w,
            "books.update_party",
            json!({"party":id.to_string(),"creditor_of":[code]}),
        );
    }
    // 1. Reversal reopens + reinstatement causes unclamped overpayment.
    let e_rev = post_entry(
        &mut w,
        "2026-02-01",
        "Flight",
        &[("6100", "debit", "100.00"), ("2100", "credit", "100.00")],
    );
    let p_a = post_entry(
        &mut w,
        "2026-02-02",
        "Pay A",
        &[("2100", "debit", "40.00"), ("1000", "credit", "40.00")],
    );
    let p_b = post_entry(
        &mut w,
        "2026-02-03",
        "Pay B",
        &[("2100", "debit", "60.00"), ("1000", "credit", "60.00")],
    );
    ok(
        &mut w,
        "books.set_entry_settles",
        json!({
            "entry_id": p_a,
            "allocations": [{"expense_id": e_rev, "account_id": due_alice, "amount": "40.00"}],
            "as_of": "2026-02-05"
        }),
    );
    ok(
        &mut w,
        "books.set_entry_settles",
        json!({
            "entry_id": p_b,
            "allocations": [{"expense_id": e_rev, "account_id": due_alice, "amount": "60.00"}],
            "as_of": "2026-02-05"
        }),
    );
    let rev_a = reverse_entry(&mut w, p_a, "2026-02-06", "Bounce A");
    let reopened = ok(
        &mut w,
        "books.reimbursements",
        json!({"as_of": "2026-02-06", "account_id": due_alice}),
    );
    assert_eq!(reopened["expenses"][0]["status"], "partial");
    assert_eq!(reopened["expenses"][0]["paid"], "60.00");
    assert_eq!(reopened["expenses"][0]["open"], "40.00");

    // Replacement payment covers reopened $40, then p_a is reinstated -> overpaid $140 / open -$40 / excess $40!
    let p_c = post_entry(
        &mut w,
        "2026-02-07",
        "Replace A",
        &[("2100", "debit", "40.00"), ("1000", "credit", "40.00")],
    );
    ok(
        &mut w,
        "books.set_entry_settles",
        json!({
            "entry_id": p_c,
            "allocations": [{"expense_id": e_rev, "account_id": due_alice, "amount": "40.00"}],
            "as_of": "2026-02-07"
        }),
    );
    reverse_entry(&mut w, rev_a, "2026-02-08", "Reinstate A");
    let over = ok(
        &mut w,
        "books.reimbursements",
        json!({"as_of": "2026-02-10", "status": "overpaid"}),
    );
    assert_eq!(over["expenses"].as_array().unwrap().len(), 1);
    assert_eq!(over["expenses"][0]["paid"], "140.00");
    assert_eq!(over["expenses"][0]["open"], "-40.00");
    assert_eq!(over["expenses"][0]["excess"], "40.00");
    let start = ok(&mut w, "books.start", json!({}));
    assert_eq!(
        start["needs_attention"]["counts"]["reimbursement_overpaid"],
        1
    );

    // 2. Splits + stale replacement guard.
    let e_split = post_entry(
        &mut w,
        "2026-02-09",
        "Split lunch",
        &[
            ("6100", "debit", "30.00"),
            ("6200", "debit", "20.00"),
            ("2100", "credit", "30.00"),
            ("2160", "credit", "20.00"),
        ],
    );
    let p_split = post_entry(
        &mut w,
        "2026-02-09",
        "Joint settle",
        &[
            ("2100", "debit", "30.00"),
            ("2160", "debit", "20.00"),
            ("1000", "credit", "50.00"),
        ],
    );
    ok(
        &mut w,
        "books.set_entry_settles",
        json!({
            "entry_id": p_split,
            "allocations": [{"expense_id": e_split, "account_id": due_alice, "amount": "30.00"}],
            "as_of": "2026-02-10"
        }),
    );
    // Dropping Alice's allocation without expected_allocations or replace=true is refused!
    assert!(
        answer_of(&w.call(
            "books.set_entry_settles",
            json!({
                "entry_id": p_split,
                "allocations": [{"expense_id": e_split, "account_id": due_bob, "amount": "20.00"}],
                "as_of": "2026-02-10"
            })
        ))
        .is_err()
    );
    // Additive update keeping Alice's 30 and adding Bob's 20 succeeds!
    ok(
        &mut w,
        "books.set_entry_settles",
        json!({
            "entry_id": p_split,
            "allocations": [
                {"expense_id": e_split, "account_id": due_alice, "amount": "30.00"},
                {"expense_id": e_split, "account_id": due_bob, "amount": "20.00"}
            ],
            "as_of": "2026-02-10"
        }),
    );

    // 3. Legacy ID-only link displays unknown paid/open and never invents full payment.
    let e_leg = post_entry(
        &mut w,
        "2026-02-09",
        "Legacy cab",
        &[("6100", "debit", "25.00"), ("2160", "credit", "25.00")],
    );
    let p_leg = post_entry(
        &mut w,
        "2026-02-09",
        "Legacy cab pay",
        &[("2160", "debit", "25.00"), ("1000", "credit", "25.00")],
    );
    ok(
        &mut w,
        "books.set_entry_settles",
        json!({"entry_id": p_leg, "settles": [e_leg]}),
    );
    let leg_rep = ok(
        &mut w,
        "books.reimbursements",
        json!({"as_of": "2026-02-10", "status": "legacy_linked"}),
    );
    assert_eq!(leg_rep["expenses"].as_array().unwrap().len(), 1);
    assert!(leg_rep["expenses"][0]["paid"].is_null());
    assert!(leg_rep["expenses"][0]["open"].is_null());
    assert_eq!(leg_rep["unknown_legacy_expense_total"], "25.00");

    // 4. Bob's separate $75 must remain owed despite Alice's $40 excess.
    post_entry(
        &mut w,
        "2026-02-10",
        "Unpaid supplies",
        &[("6100", "debit", "75.00"), ("2160", "credit", "75.00")],
    );
    // A debit is not a match. Bob's liability is $75 - $15 = $60.
    // Keep $75 gross open, flag $15 unmatched. Alice's credit balance is -$40.
    post_entry(
        &mut w,
        "2026-02-10",
        "Unmatched payment",
        &[("2160", "debit", "15.00"), ("1000", "credit", "15.00")],
    );
    // Known net = $75 - $40. The $25 cab is unknown and stays out of both.
    let csv_out = ok(
        &mut w,
        "books.export",
        json!({"format": "csv", "report": "reimbursements", "as_of": "2026-02-10"}),
    );
    let csv = w.fetch_text(&csv_out["file"]);
    assert_eq!(csv, include_str!("golden/reimbursements.csv"));
    println!("{csv}");
    let xlsx_out = ok(
        &mut w,
        "books.export",
        json!({"format": "xlsx", "report": "reimbursements", "as_of": "2026-02-10"}),
    );
    let xlsx_bytes = w.fetch(&xlsx_out["file"]);
    let pdf_out = ok(
        &mut w,
        "books.export",
        json!({"format":"pdf","report":"reimbursements","as_of":"2026-02-10"}),
    );
    assert!(w.fetch(&pdf_out["file"]).starts_with(b"%PDF-"));
    assert!(xlsx_bytes.starts_with(b"PK\x03\x04"), "valid XLSX zip");

    let json_out = ok(
        &mut w,
        "books.export",
        json!({"format": "json", "report": "reimbursements", "as_of": "2026-02-10"}),
    );
    let json_parsed: Value = serde_json::from_str(&w.fetch_text(&json_out["file"])).unwrap();
    assert_eq!(json_parsed["total_expenses"], "250.00");
    assert_eq!(json_parsed["known_paid"], "190.00");
    assert_eq!(json_parsed["known_open"], "35.00");
    assert_eq!(json_parsed["known_excess"], "40.00");
    assert_eq!(json_parsed["outstanding"], "75.00");
    assert_eq!(json_parsed["unallocated_payments"], "15.00");
    assert_eq!(json_parsed["accounts"][1]["ledger_balance"], "60.00");
    assert_eq!(json_parsed["unknown_legacy_expense_total"], "25.00");
    assert_eq!(ok(&mut w, "books.verify", json!({}))["status"], "ok");
}

#[test]
fn allocations_and_expected_values_share_the_exact_input_contract() {
    let books = Books::with("reimb-exact", "USD", Some(SETTINGS));
    let mut w = books.session("reimb");
    add_account(&mut w, "1000", "Checking", "asset");
    let due = add_account(&mut w, "2100", "Due to Alice", "liability");
    add_account(&mut w, "6100", "Supplies", "expense");
    let id = ok(
        &mut w,
        "books.add_party",
        json!({"name":"Alice","roles":["member"]}),
    )["party_id"]
        .as_u64()
        .unwrap();
    ok(
        &mut w,
        "books.update_party",
        json!({"party":id.to_string(),"creditor_of":["2100"]}),
    );
    let exp = post_entry(
        &mut w,
        "2026-02-01",
        "Office",
        &[("6100", "debit", "100.00"), ("2100", "credit", "100.00")],
    );
    let pay = post_entry(
        &mut w,
        "2026-03-01",
        "Repay part",
        &[("2100", "debit", "60.00"), ("1000", "credit", "60.00")],
    );
    let allocation = |amount: &str| json!([{"expense_id":exp,"account_id":due,"amount":amount}]);
    for expected in [false, true] {
        if expected {
            ok(
                &mut w,
                "books.set_entry_settles",
                json!({"entry_id":pay,"allocations":allocation("60.00")}),
            );
        }
        let before = books.journal_raw();
        for value in [
            "60.00000000000000000000000000001",
            "6_0.00",
            "6e1",
            "+60.00",
        ] {
            let args = if expected {
                json!({"entry_id":pay,"allocations":[],"expected_allocations":allocation(value)})
            } else {
                json!({"entry_id":pay,"allocations":allocation(value)})
            };
            assert!(
                answer_of(&w.call("books.set_entry_settles", args)).is_err(),
                "{value}, expected={expected}"
            );
            assert_eq!(books.journal_raw(), before);
        }
    }
    let report = ok(
        &mut w,
        "books.reimbursements",
        json!({"as_of":"2026-03-01"}),
    );
    assert_eq!(report["known_paid"], "60.00");
    assert_eq!(report["outstanding"], "40.00");
    // A second, backdated payment may not allocate even one extra cent.
    let earlier = post_entry(
        &mut w,
        "2026-02-10",
        "Earlier",
        &[("2100", "debit", "50.00"), ("1000", "credit", "50.00")],
    );
    let before = books.journal_raw();
    for args in [
        json!({"entry_id":earlier,"allocations":allocation("40.01"),"as_of":"2026-02-10"}),
        json!({"entry_id":pay,"allocations":[],"as_of":"2026-01-01"}),
        json!({"entry_id":earlier,"settles":[exp]}),
    ] {
        assert!(answer_of(&w.call("books.set_entry_settles", args)).is_err());
        assert_eq!(books.journal_raw(), before);
    }
    ok(
        &mut w,
        "books.set_entry_settles",
        json!({"entry_id":earlier,"allocations":allocation("40.00"),"as_of":"2026-02-10"}),
    );
    let report = ok(
        &mut w,
        "books.reimbursements",
        json!({"as_of":"2026-03-01"}),
    );
    assert_eq!(report["known_paid"], "100.00");
    assert_eq!(report["outstanding"], "0.00");
    println!(
        "Expense 100.00, paid 60.00, owed 40.00. Extra 40.01 refused. Additional 40.00 accepted, owed 0.00."
    );
}

#[test]
fn payer_and_status_filters_keep_subtotals_and_disclose_unresolved_credits() {
    let books = Books::with("reimb-filter", "USD", Some(SETTINGS));
    let mut w = books.session("filter");
    add_account(&mut w, "1000", "Checking", "asset");
    add_account(&mut w, "2100", "Due to Alice", "liability");
    add_account(&mut w, "2170", "Due to members", "liability");
    add_account(&mut w, "6100", "Purchases", "expense");
    let alice = ok(
        &mut w,
        "books.add_party",
        json!({"name":"Alice","roles":["member"]}),
    )["party_id"]
        .as_u64()
        .unwrap();
    let bob = ok(
        &mut w,
        "books.add_party",
        json!({"name":"Bob","roles":["member"]}),
    )["party_id"]
        .as_u64()
        .unwrap();
    for (id, codes) in [(alice, vec!["2100", "2170"]), (bob, vec!["2170"])] {
        ok(
            &mut w,
            "books.update_party",
            json!({"party":id.to_string(),"creditor_of":codes}),
        );
    }
    for (description, credit, amount) in [
        ("Paper", "2100", "40.00"),
        ("Unconfirmed purchase", "2170", "100.00"),
    ] {
        post_entry(
            &mut w,
            "2026-01-01",
            description,
            &[("6100", "debit", amount), (credit, "credit", amount)],
        );
    }
    let before = books.journal_raw();
    let filtered = ok(
        &mut w,
        "books.reimbursements",
        json!({"as_of":"2026-01-02","payer":"Alice"}),
    );
    assert_eq!(filtered["outstanding"], "40.00");
    assert_eq!(filtered["accounts"].as_array().unwrap().len(), 1);
    assert_eq!(
        filtered["accounts"][0]["total_expenses"],
        filtered["total_expenses"]
    );
    assert_eq!(filtered["excluded_unresolved_count"], 1);
    assert_eq!(filtered["excluded_unresolved_credits"], "100.00");
    let review = ok(
        &mut w,
        "books.reimbursements",
        json!({"as_of":"2026-01-02","status":"needs_review"}),
    );
    assert_eq!(review["review_count"], 1);
    assert_eq!(review["review_credits"], "100.00");
    assert!(review["expenses"][0]["open"].is_null());
    assert_eq!(review["outstanding"], "0.00");
    assert_eq!(books.journal_raw(), before);
}

#[test]
fn status_filters_disclose_a_shared_balance_even_when_no_open_amount_is_known() {
    let books = Books::with("reimb-shared", "USD", Some(SETTINGS));
    let mut w = books.session("shared");
    add_account(&mut w, "1000", "Checking", "asset");
    let joint = add_account(&mut w, "2170", "Due to members", "liability");
    let separate = add_account(&mut w, "2190", "Due to Alice", "liability");
    add_account(&mut w, "6100", "Supplies", "expense");
    for (name, accounts) in [("Alice", vec!["2170", "2190"]), ("Bob", vec!["2170"])] {
        let id = ok(
            &mut w,
            "books.add_party",
            json!({"name":name,"roles":["member"]}),
        )["party_id"]
            .to_string();
        ok(
            &mut w,
            "books.update_party",
            json!({"party":id,"creditor_of":accounts}),
        );
    }
    let purchase = post_entry(
        &mut w,
        "2026-01-02",
        "Paper",
        &[("6100", "debit", "40.00"), ("2170", "credit", "40.00")],
    );
    post_entry(
        &mut w,
        "2026-01-02",
        "Ink",
        &[("6100", "debit", "100.00"), ("2170", "credit", "100.00")],
    );
    let before_payment = ok(
        &mut w,
        "books.reimbursements",
        json!({"as_of":"2026-01-02"}),
    );
    let payment = post_entry(
        &mut w,
        "2026-01-03",
        "Paid one bill",
        &[("2170", "debit", "40.00"), ("1000", "credit", "40.00")],
    );
    ok(
        &mut w,
        "books.set_entry_settles",
        json!({"entry_id":payment,"settles":[purchase]}),
    );
    let before = books.journal_raw();
    for status in ["open", "unpaid", "partial", "paid", "overpaid"] {
        for payer in [None, Some("Alice"), Some("Bob")] {
            let r = ok(
                &mut w,
                "books.reimbursements",
                json!({"status":status,"payer":payer,"as_of":"2026-01-03"}),
            );
            assert_eq!(r["expenses"], json!([]));
            assert_eq!(r["payments"], json!([]));
            assert_eq!(r["outstanding"], "0.00");
            assert_eq!(r["excluded_unresolved_count"], 2, "{status} {payer:?}");
            assert_eq!(r["excluded_unresolved_credits"], "140.00");
            assert_eq!(r["excluded_unresolved_payment_count"], 1);
            assert_eq!(r["excluded_unresolved_debits"], "40.00");
            assert_eq!(
                r["excluded_unresolved_accounts"],
                json!([{"account_id":joint,"account_code":"2170","ledger_balance":"100.00"}])
            );
            let warning = r["payment_review"].as_str().unwrap();
            assert!(warning.contains("zero") && warning.contains("before paying"));
        }
    }
    assert!(
        before_payment["payment_review"]
            .as_str()
            .unwrap()
            .contains("zero")
    );
    for status in ["all", "needs_review", "legacy_linked"] {
        let r = ok(
            &mut w,
            "books.reimbursements",
            json!({"status":status,"account_id":joint,"as_of":"2026-01-03"}),
        );
        let legacy_only = status == "legacy_linked";
        assert_eq!(r["excluded_unresolved_count"], usize::from(legacy_only));
        assert_eq!(
            r["excluded_unresolved_credits"],
            if legacy_only { "100.00" } else { "0.00" }
        );
        assert_eq!(r["excluded_unresolved_payment_count"], 0);
        assert_eq!(
            r["excluded_unresolved_accounts"].as_array().unwrap().len(),
            usize::from(legacy_only)
        );
        assert_eq!(r["accounts"][0]["ledger_balance"], "100.00");
    }
    let empty = ok(
        &mut w,
        "books.reimbursements",
        json!({"account_id":separate,"status":"open","as_of":"2026-01-03"}),
    );
    assert_eq!(empty["excluded_unresolved_count"], 0);
    assert_eq!(empty["excluded_unresolved_payment_count"], 0);
    assert_eq!(empty["excluded_unresolved_accounts"], json!([]));
    assert!(empty["payment_review"].is_null());
    assert_eq!(before, books.journal_raw());
    println!(
        "Shared credits 140.00, linked payment 40.00, ledger balance 100.00. No confirmed individual amount. Every status discloses unresolved rows."
    );
}

#[test]
fn open_expenses_keep_unmatched_payments_in_sight_even_on_a_shared_account() {
    let books = Books::with("reimb-review", "USD", Some(SETTINGS));
    let mut w = books.session("review");
    add_account(&mut w, "1000", "Checking", "asset");
    let alice_due = add_account(&mut w, "2100", "Due to Alice", "liability");
    let joint = add_account(&mut w, "2170", "Due to members", "liability");
    add_account(&mut w, "6100", "Purchases", "expense");
    for (name, codes) in [("Alice", vec!["2100", "2170"]), ("Bob", vec!["2170"])] {
        let party = ok(
            &mut w,
            "books.add_party",
            json!({"name":name,"roles":["member"]}),
        )["party_id"]
            .as_u64()
            .unwrap();
        ok(
            &mut w,
            "books.update_party",
            json!({"party":party.to_string(),"creditor_of":codes}),
        );
    }
    let exp = post_entry(
        &mut w,
        "2026-01-01",
        "Paper",
        &[("6100", "debit", "100.00"), ("2100", "credit", "100.00")],
    );
    let pay = post_entry(
        &mut w,
        "2026-01-02",
        "Payment",
        &[("2100", "debit", "100.00"), ("1000", "credit", "100.00")],
    );
    let shared = post_entry(
        &mut w,
        "2026-01-02",
        "Unknown recipient",
        &[("2170", "debit", "45.00"), ("1000", "credit", "45.00")],
    );
    let before = books.journal_raw();
    for status in ["open", "unpaid"] {
        let report = ok(
            &mut w,
            "books.reimbursements",
            json!({"as_of":"2026-01-02","status":status,"payer":"Alice"}),
        );
        assert_eq!(report["payments"].as_array().unwrap().len(), 1);
        assert_eq!(report["payments"][0]["payment_id"], pay);
        assert_eq!(report["accounts"][0]["ledger_balance"], "0.00");
        assert_eq!(report["accounts"][0]["unallocated_payments"], "100.00");
        assert_eq!(report["known_paid"], "0.00");
        assert_eq!(report["outstanding"], "100.00", "no automatic allocation");
        assert_eq!(report["unallocated_payments"], "100.00");
        assert_eq!(report["excluded_unresolved_payment_count"], 1);
        assert_eq!(report["excluded_unresolved_debits"], "45.00");
        assert!(
            report["payment_review"]
                .as_str()
                .unwrap()
                .contains("before paying")
        );
    }
    let review = ok(
        &mut w,
        "books.reimbursements",
        json!({"as_of":"2026-01-02","status":"needs_review","account_id":joint}),
    );
    assert_eq!(review["payments"][0]["payment_id"], shared);
    assert_eq!(review["unallocated_payments"], "45.00");
    let prior = ok(
        &mut w,
        "books.reimbursements",
        json!({"as_of":"2026-01-01"}),
    );
    assert_eq!(prior["unallocated_payments"], "0.00");
    assert!(prior["payment_review"].is_null());
    assert_eq!(before, books.journal_raw());
    ok(
        &mut w,
        "books.set_entry_settles",
        json!({"entry_id":pay,"allocations":[{"expense_id":exp,"account_id":alice_due,"amount":"40.00"}],"as_of":"2026-01-02"}),
    );
    let partial = ok(
        &mut w,
        "books.reimbursements",
        json!({"as_of":"2026-01-02","status":"partial","account_id":alice_due}),
    );
    assert_eq!(partial["unallocated_payments"], "60.00");
    assert_eq!(partial["outstanding"], "60.00");
    assert_eq!(partial["payments"].as_array().unwrap().len(), 1);
    reverse_entry(&mut w, pay, "2026-01-03", "Payment returned");
    let reopened = ok(
        &mut w,
        "books.reimbursements",
        json!({"as_of":"2026-01-03","status":"open","account_id":alice_due}),
    );
    assert_eq!(reopened["unallocated_payments"], "0.00");
    assert_eq!(reopened["outstanding"], "100.00");
    assert_eq!(reopened["accounts"][0]["ledger_balance"], "100.00");
}

#[test]
fn a_return_cannot_silently_reassign_a_purchase_in_an_assistant_report() {
    let books = Books::with("reimb-retag", "USD", Some(SETTINGS));
    let mut w = books.session("retag");
    add_account(&mut w, "1000", "Checking", "asset");
    add_account(&mut w, "6100", "Purchases", "expense");
    let due = add_account(&mut w, "2170", "Advances", "liability");
    for name in ["Alice", "Bob"] {
        ok(
            &mut w,
            "books.add_party",
            json!({"name":name,"roles":["member"]}),
        );
        ok(
            &mut w,
            "books.update_party",
            json!({"party":name,"creditor_of":["2170"]}),
        );
    }
    let purchase = post_entry(
        &mut w,
        "2026-03-01",
        "Books",
        &[("6100", "debit", "100.00"), ("2170", "credit", "100.00")],
    );
    let first = post_entry(
        &mut w,
        "2026-03-02",
        "Repay Alice",
        &[("2170", "debit", "40.00"), ("1000", "credit", "40.00")],
    );
    let tag = |w: &mut Wire, id, name: &str| {
        ok(
            w,
            "books.set_entry_party",
            json!({"entry_id":id,"party":name}),
        );
    };
    let link = |payment, amount: &str| {
        json!({"entry_id":payment,"as_of":"2026-03-06",
        "allocations":[{"expense_id":purchase,"account_id":due,"amount":amount}]})
    };
    for id in [purchase, first] {
        tag(&mut w, id, "Alice");
    }
    ok(&mut w, "books.set_entry_settles", link(first, "40.00"));
    for id in [purchase, first] {
        tag(&mut w, id, "Bob");
    }
    reverse_entry(&mut w, first, "2026-03-05", "Bank return");
    let next = post_entry(
        &mut w,
        "2026-03-06",
        "Another payment",
        &[("2170", "debit", "100.00"), ("1000", "credit", "100.00")],
    );
    tag(&mut w, next, "Bob");
    let before = books.journal_raw();
    let verify = |w: &mut Wire| {
        for (date, paid) in [
            ("2026-03-01", "0.00"),
            ("2026-03-03", "40.00"),
            ("2026-03-06", "0.00"),
        ] {
            let r = ok(w, "books.reimbursements", json!({"as_of":date}));
            let row = &r["expenses"][0];
            assert_eq!(row["status"], "needs_review", "{date} {row}");
            assert!(row["open"].is_null());
            assert_eq!(row["payer"]["status"], "ambiguous");
            let names: Vec<_> = row["payer"]["candidates"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| p["name"].as_str().unwrap())
                .collect();
            assert_eq!(names, ["Alice", "Bob"]);
            assert_eq!(r["known_paid"], paid);
            assert_eq!(r["outstanding"], "0.00");
            assert_eq!(r["review_credits"], "100.00");
        }
        assert!(answer_of(&w.call("books.set_entry_settles", link(next, "100.00"))).is_err());
    };
    verify(&mut w);
    drop(w);
    books.restart();
    verify(&mut books.session("reopened"));
    assert_eq!(before, books.journal_raw());
}

#[test]
fn an_assistant_cannot_turn_a_former_owner_or_a_shop_into_a_repayment() {
    let books = Books::with("reimb-past", "USD", Some(SETTINGS));
    let mut w = books.session("past");
    add_account(&mut w, "1000", "Checking", "asset");
    add_account(&mut w, "6100", "Purchases", "expense");
    let due = add_account(&mut w, "2170", "Advances", "liability");
    for (name, role) in [
        ("Alice", "member"),
        ("Bob", "member"),
        ("Shop", "contractor"),
    ] {
        ok(
            &mut w,
            "books.add_party",
            json!({"name":name,"roles":[role]}),
        );
    }
    let creditor = |w: &mut Wire, name: &str, codes: Vec<&str>| {
        ok(
            w,
            "books.update_party",
            json!({"party":name,"creditor_of":codes}),
        );
    };
    let tag = |w: &mut Wire, id: u64, name: &str| {
        ok(
            w,
            "books.set_entry_party",
            json!({"entry_id":id,"party":name}),
        );
    };
    creditor(&mut w, "Alice", vec!["2170"]);
    let purchase = post_entry(
        &mut w,
        "2026-04-01",
        "Books",
        &[("6100", "debit", "100.00"), ("2170", "credit", "100.00")],
    );
    let payment = post_entry(
        &mut w,
        "2026-04-02",
        "Payment",
        &[("2170", "debit", "100.00"), ("1000", "credit", "100.00")],
    );
    creditor(&mut w, "Bob", vec!["2170"]);
    tag(&mut w, purchase, "Bob");
    let report = |w: &mut Wire| ok(w, "books.reimbursements", json!({"as_of":"2026-04-03"}));
    assert_eq!(report(&mut w)["expenses"][0]["payer"]["name"], "Bob");
    creditor(&mut w, "Bob", vec![]);
    ok(
        &mut w,
        "books.set_party_roles",
        json!({"party":"Bob","remove":["member"]}),
    );
    tag(&mut w, purchase, "Bob");
    let link = json!({"entry_id":payment,"as_of":"2026-04-03",
        "allocations":[{"expense_id":purchase,"account_id":due,"amount":"100.00"}]});
    let refused = |w: &mut Wire| {
        let before = books.journal_raw();
        assert!(answer_of(&w.call("books.set_entry_settles", link.clone())).is_err());
        assert_eq!(books.journal_raw(), before);
    };
    for pass in 0..2 {
        if pass == 1 {
            drop(w);
            books.restart();
            w = books.session("reopened");
        }
        let r = report(&mut w);
        assert_eq!(r["review_credits"], "100.00");
        assert_eq!(r["outstanding"], "0.00");
        assert!(r["expenses"][0]["open"].is_null());
        refused(&mut w);
    }
    // A shop on the purchase is evidence about where Alice spent her money.
    // A shop on the payment cannot confirm that the company paid Alice.
    tag(&mut w, purchase, "Shop");
    tag(&mut w, payment, "Shop");
    let r = report(&mut w);
    assert_eq!(r["outstanding"], "100.00");
    assert_eq!(r["expenses"][0]["payer"]["name"], "Alice");
    assert_ne!(r["payments"][0]["payer"]["status"], "known");
    refused(&mut w);
    tag(&mut w, payment, "Alice");
    ok(&mut w, "books.set_entry_settles", link);
    let r = report(&mut w);
    assert_eq!(r["outstanding"], "0.00");
    assert_eq!(r["known_paid"], "100.00");
}
