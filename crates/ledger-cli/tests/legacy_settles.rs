//! Over MCP, a legacy ID-only link is dropped only on purpose: the two
//! reported losses are refused, write nothing, and say what to send instead
//! (WB-ledger-15).

mod common;

use common::{BOOK, Home, Server, Wire, answer_of};
use serde_json::{Value, json};

fn ok(w: &mut Wire, tool: &str, args: Value) -> Value {
    answer_of(&w.call(tool, args)).unwrap_or_else(|e| panic!("{tool} failed: {e}"))
}

fn connect(home: &Home) -> Wire {
    let mut w = Wire::with_token(home, BOOK, Some(home.token(BOOK)));
    w.initialize("legacy links");
    w
}

fn add_account(w: &mut Wire, code: &str, name: &str, ty: &str) -> u64 {
    let args = json!({"code": code, "name": name, "account_type": ty});
    ok(w, "books.add_account", args)["account_id"]
        .as_u64()
        .unwrap()
}

fn post_entry(w: &mut Wire, date: &str, desc: &str, lines: &[(&str, &str, &str)]) -> u64 {
    let args = json!({"date": date, "description": desc});
    let id = ok(w, "books.draft_entry", args)["entry_id"].clone();
    for (account, side, amount) in lines {
        let line = json!({"entry_id": id, "account": account, "side": side, "amount": amount});
        ok(w, "books.add_line", line);
    }
    let seen = ok(w, "books.post_entry", json!({"entry_id": id}));
    let confirm = json!({"entry_id": id, "confirmed": true, "preview": seen["preview"]});
    ok(w, "books.post_entry", confirm);
    id.as_u64().unwrap()
}

const SET: &str = "books.set_entry_settles";

#[test]
fn a_legacy_split_survives_every_silent_drop_and_yields_to_an_explicit_one() {
    let home = Home::new("legacy-settles");
    let server = Server::start(&home);
    home.create(BOOK, "USD");
    let mut w = connect(&home);
    add_account(&mut w, "1000", "Checking", "asset");
    let alice = add_account(&mut w, "2100", "Due to Alice", "liability");
    let bob = add_account(&mut w, "2160", "Due to Bob", "liability");
    add_account(&mut w, "6100", "Supplies", "expense");
    let changes = json!([
        {"key": "books.cash_accounts", "value": ["1000"]},
        {"key": "policy.evidence.threshold", "value": "10000.00"},
    ]);
    ok(
        &mut w,
        "books.set_setting",
        json!({"changes": changes, "decided_by": "Test Owner"}),
    );
    for (name, code) in [("Alice", "2100"), ("Bob", "2160")] {
        let added = ok(
            &mut w,
            "books.add_party",
            json!({"name": name, "roles": ["member"]}),
        );
        let party = added["party_id"].as_u64().unwrap().to_string();
        ok(
            &mut w,
            "books.update_party",
            json!({"party": party, "creditor_of": [code]}),
        );
    }
    let expense = post_entry(
        &mut w,
        "2026-01-10",
        "Shared supplies",
        &[
            ("6100", "debit", "100.00"),
            ("2100", "credit", "60.00"),
            ("2160", "credit", "40.00"),
        ],
    );
    let payment = post_entry(
        &mut w,
        "2026-01-20",
        "Pay both back",
        &[
            ("2100", "debit", "60.00"),
            ("2160", "debit", "40.00"),
            ("1000", "credit", "100.00"),
        ],
    );
    let link = json!({"entry_id": payment, "settles": [expense]});
    ok(&mut w, SET, link.clone());

    let to_alice = json!({"expense_id": expense, "account_id": alice, "amount": "60.00"});
    let to_bob = json!({"expense_id": expense, "account_id": bob, "amount": "40.00"});
    let day = "2026-01-31";
    let journal = home.book_dir(BOOK).join("journal.jsonl");
    let before = std::fs::read(&journal).unwrap();
    for drops in [
        json!({"entry_id": payment, "allocations": [to_alice], "as_of": day}),
        json!({"entry_id": payment, "allocations": [], "as_of": day}),
        json!({"entry_id": payment, "settles": []}),
    ] {
        let refusal = answer_of(&w.call(SET, drops.clone())).unwrap_err();
        assert!(refusal.contains("replace=true"), "{drops}: {refusal}");
    }
    assert_eq!(std::fs::read(&journal).unwrap(), before);

    // The link is still there for the next session.
    drop(w);
    drop(server);
    let _server = Server::start(&home);
    let mut w = connect(&home);
    let kept = ok(&mut w, "books.get_entry", json!({"entry_id": payment}));
    assert_eq!(kept["settlement_kind"], "legacy");
    assert_eq!(kept["settles"], json!([expense]));

    let clear = json!({"entry_id": payment, "allocations": [], "replace": true, "as_of": day});
    let cleared = ok(&mut w, SET, clear);
    assert_eq!(cleared["settles"], json!([]));
    assert_eq!(cleared["settlement_kind"], Value::Null);

    // Linked again, then confirmed whole: both members keep their share.
    ok(&mut w, SET, link.clone());
    let both = json!({"entry_id": payment, "allocations": [to_alice, to_bob], "as_of": day});
    let set = ok(&mut w, SET, both);
    assert_eq!(set["settlement_kind"], "explicit");
    let report = ok(&mut w, "books.reimbursements", json!({"as_of": day}));
    let rows = report["expenses"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| r["status"] == "paid"), "{rows:?}");
    // An ID-only list never takes the amounts back.
    let before = std::fs::read(&journal).unwrap();
    assert!(answer_of(&w.call(SET, link)).is_err());
    assert_eq!(std::fs::read(&journal).unwrap(), before);
}
