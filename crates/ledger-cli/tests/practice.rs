//! The practice guide (docs/practice.md, ledger-gui practice.rs) driven
//! the way an assistant drives it: through a real `wanderbooks server` on
//! a disposable root, one MCP session per company, one book's token each.
//!
//! ```text
//! GOAL: the first-run loop (set up a sample studio, draft a $29 software
//!       subscription, file a sample receipt, preview, post only the
//!       reviewed version) moves the practice books exactly as accounting
//!       says, and a separate, real-looking book beside it never moves.
//! SOURCE: docs/practice.md (the four steps); WB-assist-2 (an assistant
//!         is connected to one company); BS-ledger-1 (every entry balances);
//!         BS-statement-1 (the statements are pure functions of the books).
//! INVARIANTS:
//!   1. Every figure is derived by hand from one $29.00 debit to 6000
//!      Software and credit to 1000 Checking: expenses 29.00, net income
//!      -29.00, checking -29.00 (it starts at zero), a balanced sheet.
//!   2. A draft moves no statement; a post of anything but the reviewed
//!      preview and total moves nothing.
//!   3. The other book's statements and its journal (call frames aside)
//!      are the same before and after, and the practice token is
//!      refused at its door.
//!   4. Only the disposable home and its explicit --root are touched
//!      (common::Home, common::Server).
//! ```
mod common;

use common::{Home, Server, Wire, answer_of, without_call_lines};
use serde_json::{Value, json};

const PRACTICE: &str = "practice-20261216";
const RENTAL: &str = "rental-sample";
/// A fixed past day, so every figure is the same on every run.
const DAY: &str = "2026-03-18";

fn ask(w: &mut Wire, tool: &str, args: Value) -> Value {
    answer_of(&w.call(tool, args)).unwrap_or_else(|e| panic!("{tool}: {e}"))
}

/// A call the server refuses: its result (with the guard, if it is one).
fn refused(w: &mut Wire, tool: &str, args: Value) -> Value {
    let r = w.call_raw(tool, args);
    assert_eq!(r["result"]["isError"], true, "{tool} was not refused: {r}");
    r["result"].clone()
}

fn session(home: &Home, book: &str) -> Wire {
    let mut w = Wire::new(home, book);
    w.initialize("practice-test-assistant");
    w
}

/// The three statements of `w`'s books, as of [`DAY`].
fn statements(w: &mut Wire) -> Value {
    json!({
        "tb": ask(w, "books.trial_balance", json!({"as_of": DAY})),
        "pl": ask(w, "books.profit_and_loss", json!({"start": "2026-01-01", "end": DAY})),
        "bs": ask(w, "books.balance_sheet", json!({"as_of": DAY})),
    })
}

fn print_statements(label: &str, s: &Value) {
    println!("--- {label}");
    for l in s["tb"]["lines"].as_array().unwrap() {
        println!(
            "TB  {} {:<10} debit {:>8} credit {:>8}",
            l["code"].as_str().unwrap(),
            l["name"].as_str().unwrap(),
            l["debit"].as_str().unwrap(),
            l["credit"].as_str().unwrap()
        );
    }
    let (tb, pl, bs) = (&s["tb"], &s["pl"], &s["bs"]);
    println!(
        "TB  totals debit {} credit {}",
        tb["total_debits"], tb["total_credits"]
    );
    println!(
        "P&L revenue {} expenses {} net income {}",
        pl["revenue"], pl["expenses"], pl["net_income"]
    );
    println!(
        "BS  assets {} liabilities {} equity {} (current earnings {})",
        bs["assets"], bs["liabilities"], bs["equity"], bs["current_earnings"]
    );
}

/// The other book: 1000 Checking, 4000 Rent, $1,200.00 of rent received.
fn seed_rental(w: &mut Wire) {
    for (code, name, ty) in [("1000", "Checking", "asset"), ("4000", "Rent", "revenue")] {
        ask(
            w,
            "books.add_account",
            json!({"code": code, "name": name, "account_type": ty}),
        );
    }
    let changes = json!([{"key": "company.name", "value": "Rental Sample"}]);
    ask(
        w,
        "books.set_setting",
        json!({"changes": changes, "decided_by": "Sample owner"}),
    );
    let id = ask(
        w,
        "books.draft_entry",
        json!({"date": "2026-03-01", "description": "March rent", "no_party_reason": "sample"}),
    )["entry_id"]
        .as_u64()
        .unwrap();
    for (account, side) in [("1000", "debit"), ("4000", "credit")] {
        let line = json!({"entry_id": id, "account": account, "side": side, "amount": "1200.00"});
        ask(w, "books.add_line", line);
    }
    let upload = w.upload(
        b"SAMPLE rent 1200.00 USD\n",
        "rent.txt",
        "text/plain",
        "receipt",
    );
    ask(
        w,
        "books.attach_receipt",
        json!({"entry_id": id, "upload_id": upload}),
    );
    let posted = ask(
        w,
        "books.post_entry",
        json!({"entry_id": id, "confirmed": true}),
    );
    assert_eq!(posted["status"], "posted", "{posted}");
}

#[test]
fn the_practice_guide_posts_one_reviewed_29_dollar_draft_and_leaves_the_other_book_alone() {
    let home = Home::new("practice");
    let _server = Server::start(&home);
    home.create(PRACTICE, "USD");
    home.create(RENTAL, "USD");

    // The other book, as it stands before any practice.
    let mut rental = session(&home, RENTAL);
    seed_rental(&mut rental);
    let rental_before = statements(&mut rental);
    let rental_journal =
        || without_call_lines(&std::fs::read(home.book_dir(RENTAL).join("journal.jsonl")).unwrap());
    let rental_journal_before = rental_journal();
    assert!(
        !rental_journal_before.is_empty(),
        "the comparison reads a real journal"
    );
    print_statements("rental-sample before", &rental_before);
    assert_eq!(rental_before["pl"]["net_income"], "1200.00");

    // Step 1: the assistant confirms the company, then sets up the studio.
    let mut w = session(&home, PRACTICE);
    let start = ask(&mut w, "books.start", json!({}));
    assert_eq!(start["book"]["id"], PRACTICE, "{start}");
    assert_eq!(start["book"]["url"], format!("/b/{PRACTICE}/mcp"));
    assert_eq!(start["you"]["kind"], "agent", "{start}");
    for (code, name, ty) in [
        ("1000", "Checking", "asset"),
        ("6000", "Software", "expense"),
    ] {
        ask(
            &mut w,
            "books.add_account",
            json!({"code": code, "name": name, "account_type": ty}),
        );
    }
    let changes = json!([
        {"key": "company.name", "value": "Sample Studio"},
        {"key": "books.cash_accounts", "value": ["1000"]},
    ]);
    ask(
        &mut w,
        "books.set_setting",
        json!({"changes": changes, "decided_by": "Practice owner"}),
    );
    let start = ask(&mut w, "books.start", json!({}));
    assert_eq!(start["book"]["name"], "Sample Studio", "{start}");
    let chart = ask(&mut w, "books.chart", json!({}));
    let accounts: Vec<_> = chart["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| {
            (
                a["code"].as_str().unwrap(),
                a["account_type"].as_str().unwrap(),
                a["balance"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        accounts,
        [("1000", "asset", "0.00"), ("6000", "expense", "0.00")]
    );

    // Step 2: a $29 software subscription from checking, as a draft.
    let id = ask(
        &mut w,
        "books.draft_entry",
        json!({"date": DAY, "description": "Practice software subscription"}),
    )["entry_id"]
        .as_u64()
        .unwrap();
    for (account, side) in [("6000", "debit"), ("1000", "credit")] {
        let line = json!({"entry_id": id, "account": account, "side": side, "amount": "29.00"});
        ask(&mut w, "books.add_line", line);
    }
    let entry = ask(&mut w, "books.get_entry", json!({"entry_id": id}));
    let lines: Vec<_> = entry["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            (
                l["code"].as_str().unwrap(),
                l["side"].as_str().unwrap(),
                l["amount"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(entry["status"], "draft");
    assert_eq!(
        lines,
        [("6000", "debit", "29.00"), ("1000", "credit", "29.00")]
    );
    let draft = statements(&mut w);
    print_statements("practice draft", &draft);
    assert_eq!(
        draft["tb"]["lines"],
        json!([]),
        "a draft is not on the trial balance"
    );
    assert_eq!(draft["pl"]["net_income"], "0.00");
    assert_eq!(draft["bs"]["assets"], "0.00");

    // Step 3: the sample receipt, filed on that draft and read back.
    let early = ask(&mut w, "books.preview_entry", json!({"entry_id": id}));
    assert_eq!(early["receipt_missing"], true, "{early}");
    let text = "SAMPLE\nDate: 2026-03-18\nDescription: Practice software subscription\nAmount: 29.00 USD\n";
    let upload = w.upload(
        text.as_bytes(),
        "practice-receipt.txt",
        "text/plain",
        "receipt",
    );
    let attached = ask(
        &mut w,
        "books.attach_receipt",
        json!({"entry_id": id, "upload_id": upload}),
    );
    let receipt = ask(
        &mut w,
        "books.get_receipt",
        json!({"attachment_id": attached["attachment_id"], "view": "text"}),
    );
    assert_eq!(receipt["text"], text);
    assert_eq!(receipt["entry_id"], id);

    // Step 4: the reviewed preview, and what refuses anything else.
    let preview = ask(&mut w, "books.preview_entry", json!({"entry_id": id}));
    assert_eq!(preview["status"], "preview");
    assert_eq!(preview["total"], "29.00");
    assert_eq!(preview["receipt_missing"], false);
    assert_eq!(preview["receipts"].as_array().unwrap().len(), 1);
    let reviewed = preview["preview"].as_str().unwrap();
    let guard = |r: &Value| r["structuredContent"]["guards"][0]["code"].clone();
    let post = |preview: Value, total: &str| json!({"entry_id": id, "confirmed": true, "preview": preview, "expected_total": total});
    // The approval named an earlier version (before the receipt): refused.
    let stale = refused(
        &mut w,
        "books.post_entry",
        post(early["preview"].clone(), "29.00"),
    );
    assert_eq!(guard(&stale), "stale_preview", "{stale}");
    // No preview at all: refused.
    let bare = refused(
        &mut w,
        "books.post_entry",
        json!({"entry_id": id, "confirmed": true}),
    );
    assert_eq!(guard(&bare), "stale_preview", "{bare}");
    // The reviewed version with a total that was not approved: refused.
    let wrong = refused(&mut w, "books.post_entry", post(json!(reviewed), "28.00"));
    assert!(
        wrong["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("expected_total mismatch"),
        "{wrong}"
    );
    assert_eq!(
        statements(&mut w)["tb"]["lines"],
        json!([]),
        "refusals post nothing"
    );

    // Approved: the reviewed preview and total post.
    let posted = ask(&mut w, "books.post_entry", post(json!(reviewed), "29.00"));
    assert_eq!(posted["status"], "posted", "{posted}");
    assert_eq!(posted["total"], "29.00");
    let must_check_start = posted["next_steps"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s["tool"] == "books.start" && s["required"] == true);
    assert!(
        must_check_start,
        "post sends the assistant back to Needs attention: {posted}"
    );

    let after = statements(&mut w);
    print_statements("practice posted", &after);
    let tb: Vec<_> = after["tb"]["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            (
                l["code"].as_str().unwrap(),
                l["debit"].as_str().unwrap(),
                l["credit"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(tb, [("1000", "0.00", "29.00"), ("6000", "29.00", "0.00")]);
    assert_eq!(
        (&after["tb"]["total_debits"], &after["tb"]["total_credits"]),
        (&json!("29.00"), &json!("29.00"))
    );
    assert_eq!(after["tb"]["balanced"], true);
    assert_eq!(after["pl"]["expenses"], "29.00");
    assert_eq!(after["pl"]["net_income"], "-29.00");
    assert_eq!(after["bs"]["assets"], "-29.00");
    assert_eq!(after["bs"]["equity"], "-29.00");
    assert_eq!(after["bs"]["current_earnings"], "-29.00");
    assert_eq!(after["bs"]["balanced"], true);

    // The other book never moved, and the practice token is not its key.
    let mut intruder = Wire::with_token(&home, RENTAL, Some(home.token(PRACTICE)));
    intruder.send(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"protocolVersion": common::PROTOCOL, "capabilities": {},
                   "clientInfo": {"name": "practice-test-assistant", "version": "0.1.0"}}}));
    assert_eq!(intruder.status, 403, "{:?}", intruder.refused);
    assert!(intruder.refused.as_ref().unwrap().body.contains(PRACTICE));
    assert_eq!(
        rental_journal(),
        rental_journal_before,
        "no write reached rental-sample"
    );
    let rental_after = statements(&mut rental);
    print_statements("rental-sample after (same as before)", &rental_after);
    assert_eq!(rental_after, rental_before);
    let start = ask(&mut rental, "books.start", json!({}));
    assert_eq!(
        (&start["book"]["id"], &start["book"]["name"]),
        (&json!(RENTAL), &json!("Rental Sample"))
    );
    let seen = ask(
        &mut rental,
        "books.search_entries",
        json!({"text": "Practice"}),
    );
    assert_eq!(seen["entries"], json!([]), "{seen}");
}
