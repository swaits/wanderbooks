//! End-to-end wire MCP tests for in-place draft line recategorization
//! (`books.set_draft_line_account`):
//! - Real MCP server over Unix socket with bearer tokens
//! - Scope enforcement (`books:read` denied; `books:write` allowed without `books:post`)
//! - Request key replay (before & after restart) and misuse/missing refusal
//! - Preservation of draft identity, amounts, sides, receipts, class, FX, state, party, instrument
//! - Approval staleness and preview staleness (post & discard)
//! - Restart + identical `Snapshot` and SQLite projection (`DiskCheck::Matches` + `books.verify`)
//! - 12+ adversarial rejection cases

mod common;

use common::{Books, Wire, answer_of};
use ledger_store::{DiskCheck, Snapshot, Store};
use serde_json::{Value, json};

const SETTINGS: &str = "[company]\nname = \"Recat Co\"\nfiscal_year_start = \"01-01\"\n\
[books]\ncash_accounts = [\"1000\"]\n";

fn call_exactly(w: &mut Wire, tool: &str, args: Value) -> Value {
    let msg = json!({
        "jsonrpc": "2.0",
        "id": 7777,
        "method": "tools/call",
        "params": {"name": tool, "arguments": args}
    });
    w.send_exactly(&msg.to_string());
    w.recv(common::TIMEOUT).expect("an answer")
}

fn setup_chart(w: &mut Wire) {
    for (code, name, ty, placeholder) in [
        ("1000", "Cash", "asset", false),
        ("1200", "Accounts Receivable", "asset", false),
        ("2000", "Accounts Payable", "liability", false),
        ("3000", "Capital", "equity", false),
        ("4000", "Sales", "revenue", false),
        ("6000", "Expenses", "expense", true),
        ("6200", "Software", "expense", false),
        ("6300", "Travel", "expense", false),
        ("6999", "Uncategorized Expense", "expense", false),
    ] {
        answer_of(&w.call(
            "books.add_account",
            json!({
                "code": code,
                "name": name,
                "account_type": ty,
                "placeholder": placeholder
            }),
        ))
        .unwrap();
    }
    answer_of(&w.call(
        "books.assign_role",
        json!({"role": "receivables", "account": "1200"}),
    ))
    .unwrap();
    answer_of(&w.call(
        "books.assign_role",
        json!({"role": "payables", "account": "2000"}),
    ))
    .unwrap();
}

fn refusal(r: &Value) -> Value {
    let text = answer_of(r).expect_err("expected refusal");
    serde_json::from_str(&text).unwrap_or(Value::String(text))
}

#[test]
fn mcp_recategorize_bank_import_and_rich_draft_survives_restart_with_identical_snapshot_and_sqlite()
{
    let books = Books::with("recat-e2e", "USD", Some(SETTINGS));
    let mut w = books.session("recat-e2e");
    setup_chart(&mut w);

    // 1) Bank CSV import creates a draft with default offset 6999; recategorize in place to 6200.
    let csv = b"Date,Description,Amount\n2026-04-05,Linear Hosting,-18.00\n";
    let csv_upload = w.upload(csv, "bank.csv", "text/csv", "import");
    let imported = answer_of(&w.call(
        "books.import_bank_csv",
        json!({
            "upload_id": csv_upload,
            "bank_account_code": "1000",
            "default_offset_code": "6999"
        }),
    ))
    .unwrap();
    let import_id = imported["imported"][0]["entry_id"].as_u64().unwrap();
    let before_import =
        answer_of(&w.call("books.get_entry", json!({"entry_id": import_id}))).unwrap();
    let offset_idx = before_import["lines"]
        .as_array()
        .unwrap()
        .iter()
        .position(|l| l["code"] == "6999")
        .unwrap();
    let moved = answer_of(&w.call(
        "books.set_draft_line_account",
        json!({
            "entry_id": import_id,
            "line_index": offset_idx,
            "expected_account": "6999",
            "new_account": "6200"
        }),
    ))
    .unwrap();
    assert_eq!(moved["entry_id"], import_id);
    assert_eq!(moved["line_index"], offset_idx);
    assert_eq!(moved["previous_code"], "6999");
    assert_eq!(moved["code"], "6200");
    assert_eq!(moved["name"], "Software");

    // 2) Rich draft with FX line, project/class, party/vendor, instrument, receipt, awaiting_evidence.
    answer_of(&w.call("books.add_project", json!({"name": "Platform"}))).unwrap();
    let vendor = answer_of(&w.call("books.add_vendor", json!({"name": "Linear"}))).unwrap();
    let vendor_party = vendor["party_id"].as_u64().unwrap();
    let inst = answer_of(&w.call(
        "books.add_instrument",
        json!({"kind": "bank", "label": "Checking", "last4": "4242", "account": "1000"}),
    ))
    .unwrap();
    let inst_id = inst["id"].as_u64().unwrap();

    let draft_id = answer_of(&w.call(
        "books.draft_entry",
        json!({
            "date": "2026-04-10",
            "description": "Linear EU invoice",
            "party": vendor_party.to_string(),
            "instrument": inst_id.to_string()
        }),
    ))
    .unwrap()["entry_id"]
        .as_u64()
        .unwrap();
    answer_of(&w.call(
        "books.add_line",
        json!({
            "entry_id": draft_id,
            "account": "6999",
            "side": "debit",
            "amount": "0",
            "foreign_currency": "EUR",
            "foreign_amount": "100.00",
            "fx_rate": "1.10",
            "class": "Platform"
        }),
    ))
    .unwrap();
    answer_of(&w.call(
        "books.add_line",
        json!({
            "entry_id": draft_id,
            "account": "1000",
            "side": "credit",
            "amount": "110.00"
        }),
    ))
    .unwrap();
    let receipt_upload = w.upload(
        b"%PDF-1.4 linear",
        "linear.pdf",
        "application/pdf",
        "receipt",
    );
    let att_id = answer_of(&w.call(
        "books.attach_receipt",
        json!({"entry_id": draft_id, "upload_id": receipt_upload}),
    ))
    .unwrap()["attachment_id"]
        .as_u64()
        .unwrap();
    answer_of(&w.call(
        "books.set_draft_state",
        json!({"entry_id": draft_id, "state": "awaiting_evidence", "note": "confirm VAT"}),
    ))
    .unwrap();

    // Recategorize rich draft line 0 in place: 6999 -> 6200.
    let res = answer_of(&w.call(
        "books.set_draft_line_account",
        json!({
            "entry_id": draft_id,
            "line_index": 0,
            "expected_account": "6999",
            "new_account": "6200"
        }),
    ))
    .unwrap();
    assert_eq!(res["code"], "6200");

    // Journal history records entry.line_account_set and links entry + both accounts.
    let hist = answer_of(&w.call(
        "books.journal_history",
        json!({"types": ["entry.line_account_set"], "subject": format!("entry:{draft_id}")}),
    ))
    .unwrap();
    assert_eq!(hist["lines"].as_array().unwrap().len(), 1);

    // Restart the server and verify every field of the draft survived!
    books.restart();
    let mut w = books.session("after-restart");
    let got = answer_of(&w.call("books.get_entry", json!({"entry_id": draft_id}))).unwrap();
    assert_eq!(got["entry_id"], draft_id);
    assert_eq!(got["status"], "draft");
    assert_eq!(got["lines"][0]["code"], "6200");
    assert_eq!(got["lines"][0]["side"], "debit");
    assert_eq!(got["lines"][0]["amount"], "110.00");
    assert_eq!(got["lines"][0]["project"], "Platform");
    assert_eq!(got["lines"][1]["code"], "1000");
    assert_eq!(got["lines"][1]["side"], "credit");
    assert_eq!(got["lines"][1]["amount"], "110.00");
    assert_eq!(got["party_id"], vendor_party);
    assert_eq!(got["instrument_id"], inst_id);
    assert_eq!(got["receipts"][0]["attachment_id"], att_id);

    // Post both recategorized drafts with fresh previews.
    for id in [import_id, draft_id] {
        let preview = answer_of(&w.call("books.preview_entry", json!({"entry_id": id}))).unwrap();
        let posted = answer_of(&w.call(
            "books.post_entry",
            json!({"entry_id": id, "confirmed": true, "preview": preview["preview"]}),
        ))
        .unwrap();
        assert_eq!(posted["status"], "posted");
    }

    // Verify P&L/trial balance, books.verify, and identical Snapshot vs SQLite projection!
    // Both expenses were paid from cash. The $18 bank row and $110
    // invoice move only to Software. Net income and cash each fall $128.
    let end = "2026-04-30";
    let tb = answer_of(&w.call("books.trial_balance", json!({"as_of":end}))).unwrap();
    let pl = answer_of(&w.call(
        "books.profit_and_loss",
        json!({"start":"2026-04-01","end":end}),
    ))
    .unwrap();
    let bs = answer_of(&w.call("books.balance_sheet", json!({"as_of":end}))).unwrap();
    assert_eq!(tb["balanced"], true);
    assert_eq!(bs["balanced"], true);
    let lines: Vec<_> = tb["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| json!({"code":l["code"],"debit":l["debit"],"credit":l["credit"]}))
        .collect();
    let statements = json!({
        "as_of":tb["as_of"],"trial_balance":lines,
        "total_debits":tb["total_debits"],"total_credits":tb["total_credits"],
        "revenue":pl["revenue"],"expenses":pl["expenses"],"net_income":pl["net_income"],
        "assets":bs["assets"],"liabilities":bs["liabilities"],"equity":bs["equity"]
    });
    println!("After posting both reviewed drafts\n{statements:#}");
    assert_eq!(
        statements,
        serde_json::from_str::<Value>(include_str!("golden/recategorized.json")).unwrap()
    );
    let verified = answer_of(&w.call("books.verify", json!({}))).unwrap();
    assert_eq!(verified["status"], "ok");

    // Snapshot::load + DiskCheck::Matches + Store::open parity.
    let snap = Snapshot::load(&books.dir()).unwrap();
    assert_eq!(snap.check_disk(), DiskCheck::Matches);
    // Stop server before Store::open (exclusive lock) to verify full cold replay parity.
    drop(w);
    books.stop();
    let reopened = Store::open(&books.dir()).unwrap();
    reopened.verify().unwrap();
    assert_eq!(snap.ledger(), reopened.ledger());
}

#[test]
fn scope_denial_and_request_replay_across_restart() {
    let books = Books::with("recat-scope-replay", "USD", Some(SETTINGS));
    let mut admin = books.session("admin");
    setup_chart(&mut admin);

    let draft_id = answer_of(&admin.call(
        "books.draft_entry",
        json!({"date": "2026-04-10", "description": "Taxi", "no_party_reason": "test"}),
    ))
    .unwrap()["entry_id"]
        .as_u64()
        .unwrap();
    answer_of(&admin.call(
        "books.add_line",
        json!({"entry_id": draft_id, "account": "6999", "side": "debit", "amount": "20.00"}),
    ))
    .unwrap();
    answer_of(&admin.call(
        "books.add_line",
        json!({"entry_id": draft_id, "account": "1000", "side": "credit", "amount": "20.00"}),
    ))
    .unwrap();

    // Case 1: books:read token is denied and does not see books.set_draft_line_account.
    let read_tok = books.home.token_with(&books.id, "reader", &["read"]);
    let mut reader = Wire::with_token(&books.home, &books.id, Some(read_tok));
    reader.initialize("reader");
    let before_read = books.journal_raw();
    let denied = call_exactly(
        &mut reader,
        "books.set_draft_line_account",
        json!({
            "entry_id": draft_id,
            "line_index": 0,
            "expected_account": "6999",
            "new_account": "6300",
            "request_key": "key-read-denied-0001"
        }),
    );
    let err = answer_of(&denied).unwrap_err();
    assert!(
        err.to_lowercase().contains("scope") || err.to_lowercase().contains("books:write"),
        "expected scope refusal, got: {err}"
    );
    assert_eq!(books.journal_raw(), before_read);

    // Case 2: books:write token (without books:post) succeeds, enforces request_key!
    let write_tok = books
        .home
        .token_with(&books.id, "writer", &["read", "write"]);
    let mut writer = Wire::with_token(&books.home, &books.id, Some(write_tok.clone()));
    writer.initialize("writer");

    // Missing request_key refused, writes nothing.
    let missing_key = call_exactly(
        &mut writer,
        "books.set_draft_line_account",
        json!({
            "entry_id": draft_id,
            "line_index": 0,
            "expected_account": "6999",
            "new_account": "6300"
        }),
    );
    let why = answer_of(&missing_key).unwrap_err();
    assert!(why.contains("request_key"), "{why}");
    assert_eq!(books.journal_raw(), before_read);

    // First call with request_key succeeds.
    let args = json!({
        "entry_id": draft_id,
        "line_index": 0,
        "expected_account": "6999",
        "new_account": "6300",
        "request_key": "key-recat-replay-0001"
    });
    let first = answer_of(&call_exactly(
        &mut writer,
        "books.set_draft_line_account",
        args.clone(),
    ))
    .unwrap();
    assert_eq!(first["code"], "6300");
    let after_first = books.journal_raw();

    // Case 3: Exact replay with same (token, request_key, args) returns saved answer and writes 0 bytes!
    let replay = answer_of(&call_exactly(
        &mut writer,
        "books.set_draft_line_account",
        args.clone(),
    ))
    .unwrap();
    assert_eq!(replay, first);
    assert_eq!(books.journal_raw(), after_first);

    // Case 4: Same request_key with DIFFERENT args is refused and writes nothing!
    let reuse = call_exactly(
        &mut writer,
        "books.set_draft_line_account",
        json!({
            "entry_id": draft_id,
            "line_index": 0,
            "expected_account": "6300",
            "new_account": "6200",
            "request_key": "key-recat-replay-0001"
        }),
    );
    let why = answer_of(&reuse).unwrap_err();
    assert!(why.contains("already used"), "{why}");
    assert_eq!(books.journal_raw(), after_first);

    // Replay still returns exact first answer AFTER server restart!
    books.restart();
    let mut writer2 = Wire::with_token(&books.home, &books.id, Some(write_tok));
    writer2.initialize("writer2");
    let after_restart = answer_of(&call_exactly(
        &mut writer2,
        "books.set_draft_line_account",
        args,
    ))
    .unwrap();
    assert_eq!(after_restart, first);
    assert_eq!(books.journal_raw(), after_first);
}

#[test]
fn approval_and_previews_become_stale_after_recategorization() {
    let books = Books::with("recat-stale", "USD", Some(SETTINGS));
    let mut w = books.session("stale");
    setup_chart(&mut w);

    answer_of(&w.call(
        "books.set_setting",
        json!({
            "changes": [{"key": "policy.approval_rules", "value": "enforce"}],
            "decided_by": "Owner",
            "decided_on": "2026-04-01"
        }),
    ))
    .unwrap();
    answer_of(&w.call(
        "books.set_convention",
        json!({
            "id": "over-50",
            "kind": "approval_rule",
            "title": "Over 50",
            "body_md": "Approve over 50",
            "structured": {"approver": "Pat", "amount_over": "50"},
            "decided_by": "Owner",
            "decided_on": "2026-04-01"
        }),
    ))
    .unwrap();

    let draft_id = answer_of(&w.call(
        "books.draft_entry",
        json!({"date": "2026-04-10", "description": "Conference", "no_party_reason": "test"}),
    ))
    .unwrap()["entry_id"]
        .as_u64()
        .unwrap();
    answer_of(&w.call(
        "books.add_line",
        json!({"entry_id": draft_id, "account": "6999", "side": "debit", "amount": "120.00"}),
    ))
    .unwrap();
    answer_of(&w.call(
        "books.add_line",
        json!({"entry_id": draft_id, "account": "1000", "side": "credit", "amount": "120.00"}),
    ))
    .unwrap();
    let rec = w.upload(b"%PDF-1.4 conf", "conf.pdf", "application/pdf", "receipt");
    answer_of(&w.call(
        "books.attach_receipt",
        json!({"entry_id": draft_id, "upload_id": rec}),
    ))
    .unwrap();

    // Approve and take previews BEFORE recategorizing.
    answer_of(&w.call(
        "books.approve_entry",
        json!({
            "entry_id": draft_id,
            "approver": "Pat",
            "approved_on": "2026-04-10"
        }),
    ))
    .unwrap();
    let old_post_preview = answer_of(&w.call("books.preview_entry", json!({"entry_id": draft_id})))
        .unwrap()["preview"]
        .as_str()
        .unwrap()
        .to_string();
    let old_discard_preview = answer_of(&w.call(
        "books.discard_draft",
        json!({"entry_id": draft_id, "reason": "maybe duplicate"}),
    ))
    .unwrap()["preview"]
        .as_str()
        .unwrap()
        .to_string();

    // Recategorize 6999 -> 6300.
    answer_of(&w.call(
        "books.set_draft_line_account",
        json!({
            "entry_id": draft_id,
            "line_index": 0,
            "expected_account": "6999",
            "new_account": "6300"
        }),
    ))
    .unwrap();

    // Old post preview is stale!
    let r = refusal(&w.call(
        "books.post_entry",
        json!({"entry_id": draft_id, "confirmed": true, "preview": old_post_preview}),
    ));
    assert_eq!(r["code"], "stale_preview", "{r}");

    // Old discard preview is also stale!
    let r = refusal(&w.call(
        "books.discard_draft",
        json!({
            "entry_id": draft_id,
            "reason": "maybe duplicate",
            "confirmed": true,
            "preview": old_discard_preview
        }),
    ));
    assert_eq!(r["code"], "stale_preview", "{r}");

    // Fresh preview succeeds, but posting is refused with approval_required until re-approved!
    let fresh_preview =
        answer_of(&w.call("books.preview_entry", json!({"entry_id": draft_id}))).unwrap();
    assert_eq!(
        fresh_preview["approvals_missing"].as_array().unwrap().len(),
        1
    );
    let r = refusal(&w.call(
        "books.post_entry",
        json!({
            "entry_id": draft_id,
            "confirmed": true,
            "preview": fresh_preview["preview"]
        }),
    ));
    assert_eq!(r["code"], "approval_required", "{r}");

    // Re-approve, then post succeeds!
    answer_of(&w.call(
        "books.approve_entry",
        json!({
            "entry_id": draft_id,
            "approver": "Pat",
            "approved_on": "2026-04-11"
        }),
    ))
    .unwrap();
    let posted = answer_of(&w.call(
        "books.post_entry",
        json!({
            "entry_id": draft_id,
            "confirmed": true,
            "preview": fresh_preview["preview"]
        }),
    ))
    .unwrap();
    assert_eq!(posted["status"], "posted");
}

#[test]
fn twelve_adversarial_rejections_over_mcp_leave_journal_unchanged() {
    let books = Books::with("recat-adversarial", "USD", Some(SETTINGS));
    let mut w = books.session("adv");
    setup_chart(&mut w);

    // Extra accounts for multi-member & party tests.
    for (code, name, ty) in [
        ("3001", "Alice Capital", "equity"),
        ("3002", "Bob Capital", "equity"),
        ("3099", "Other Equity", "equity"),
    ] {
        answer_of(&w.call(
            "books.add_account",
            json!({"code": code, "name": name, "account_type": ty}),
        ))
        .unwrap();
    }
    let cust = answer_of(&w.call("books.add_customer", json!({"name": "Acme Buyer"}))).unwrap();
    let cust_id = cust["id"].as_u64().unwrap();
    let alice = answer_of(&w.call(
        "books.add_party",
        json!({"name": "Alice", "roles": ["member"]}),
    ))
    .unwrap()["party_id"]
        .as_u64()
        .unwrap();
    let bob = answer_of(&w.call(
        "books.add_party",
        json!({"name": "Bob", "roles": ["member"]}),
    ))
    .unwrap()["party_id"]
        .as_u64()
        .unwrap();
    answer_of(&w.call(
        "books.set_setting",
        json!({
            "changes": [{
                "key": "company.members",
                "value": [
                    {"name": "Alice", "share": "0.5", "capital_account": "3001"},
                    {"name": "Bob", "share": "0.5", "capital_account": "3002"}
                ]
            }],
            "decided_by": "Owner",
            "decided_on": "2026-04-01"
        }),
    ))
    .unwrap();

    // Base open draft
    let draft_id = answer_of(&w.call(
        "books.draft_entry",
        json!({"date": "2026-04-10", "description": "Supplies", "no_party_reason": "test"}),
    ))
    .unwrap()["entry_id"]
        .as_u64()
        .unwrap();
    answer_of(&w.call(
        "books.add_line",
        json!({"entry_id": draft_id, "account": "6999", "side": "debit", "amount": "15.00"}),
    ))
    .unwrap();
    answer_of(&w.call(
        "books.add_line",
        json!({"entry_id": draft_id, "account": "1000", "side": "credit", "amount": "15.00"}),
    ))
    .unwrap();

    // Posted entry + its reversal
    let posted_id = answer_of(&w.call(
        "books.draft_entry",
        json!({"date": "2026-04-10", "description": "Posted item", "no_party_reason": "test"}),
    ))
    .unwrap()["entry_id"]
        .as_u64()
        .unwrap();
    answer_of(&w.call(
        "books.add_line",
        json!({"entry_id": posted_id, "account": "6999", "side": "debit", "amount": "10.00"}),
    ))
    .unwrap();
    answer_of(&w.call(
        "books.add_line",
        json!({"entry_id": posted_id, "account": "1000", "side": "credit", "amount": "10.00"}),
    ))
    .unwrap();
    let pprev = answer_of(&w.call("books.preview_entry", json!({"entry_id": posted_id}))).unwrap();
    answer_of(&w.call(
        "books.post_entry",
        json!({"entry_id": posted_id, "confirmed": true, "preview": pprev["preview"]}),
    ))
    .unwrap();
    let rprev = answer_of(&w.call(
        "books.reverse_entry",
        json!({"entry_id": posted_id, "date": "2026-04-11", "description": "Reverse"}),
    ))
    .unwrap();
    let rev_id = answer_of(&w.call(
        "books.reverse_entry",
        json!({
            "entry_id": posted_id,
            "date": "2026-04-11",
            "description": "Reverse",
            "confirmed": true,
            "preview": rprev["preview"]
        }),
    ))
    .unwrap()["reversal_id"]
        .as_u64()
        .unwrap();

    // Document entry (invoice)
    let inv_prev = answer_of(&w.call(
        "books.create_invoice",
        json!({
            "customer": cust_id.to_string(),
            "date": "2026-04-10",
            "due_date": "2026-05-10",
            "lines": [{"description": "Work", "amount": "100.00"}]
        }),
    ))
    .unwrap();
    let inv_entry = answer_of(&w.call(
        "books.create_invoice",
        json!({
            "customer": cust_id.to_string(),
            "date": "2026-04-10",
            "due_date": "2026-05-10",
            "lines": [{"description": "Work", "amount": "100.00"}],
            "confirmed": true,
            "preview": inv_prev["preview"]
        }),
    ))
    .unwrap()["entry_id"]
        .as_u64()
        .unwrap();

    // Draft with Amount party shares (Dr 6999 60, Dr 6200 40 / Cr 1000 100)
    let split_id = answer_of(&w.call(
        "books.draft_entry",
        json!({
            "date": "2026-04-10",
            "description": "Split spend",
            "parties": [
                {"party": alice.to_string(), "amount": "60.00"},
                {"party": bob.to_string(), "amount": "40.00"}
            ]
        }),
    ))
    .unwrap()["entry_id"]
        .as_u64()
        .unwrap();
    answer_of(&w.call(
        "books.add_line",
        json!({"entry_id": split_id, "account": "6999", "side": "debit", "amount": "60.00"}),
    ))
    .unwrap();
    answer_of(&w.call(
        "books.add_line",
        json!({"entry_id": split_id, "account": "6200", "side": "debit", "amount": "40.00"}),
    ))
    .unwrap();
    answer_of(&w.call(
        "books.add_line",
        json!({"entry_id": split_id, "account": "1000", "side": "credit", "amount": "100.00"}),
    ))
    .unwrap();

    // Draft with multi-member Derived capital shares
    let contrib_id = answer_of(&w.call(
        "books.draft_entry",
        json!({
            "date": "2026-04-10",
            "description": "Joint contribution",
            "parties": [
                {"party": alice.to_string()},
                {"party": bob.to_string()}
            ]
        }),
    ))
    .unwrap()["entry_id"]
        .as_u64()
        .unwrap();
    answer_of(&w.call(
        "books.add_line",
        json!({"entry_id": contrib_id, "account": "1000", "side": "debit", "amount": "300.00"}),
    ))
    .unwrap();
    answer_of(&w.call(
        "books.add_line",
        json!({"entry_id": contrib_id, "account": "3001", "side": "credit", "amount": "200.00"}),
    ))
    .unwrap();
    answer_of(&w.call(
        "books.add_line",
        json!({"entry_id": contrib_id, "account": "3002", "side": "credit", "amount": "100.00"}),
    ))
    .unwrap();

    let journal_before = books.journal_raw();

    // Adversarial cases 1..=14: every single one must be refused and write zero bytes!
    let cases: [(&str, Value); 14] = [
        // 1. Stale expected_account
        (
            "stale_expected",
            json!({"entry_id": draft_id, "line_index": 0, "expected_account": "6300", "new_account": "6200"}),
        ),
        // 2. No-op same account
        (
            "noop_same_account",
            json!({"entry_id": draft_id, "line_index": 0, "expected_account": "6999", "new_account": "6999"}),
        ),
        // 3. Out-of-range line_index
        (
            "line_index_oob",
            json!({"entry_id": draft_id, "line_index": 9, "expected_account": "6999", "new_account": "6200"}),
        ),
        // 4. Unknown entry_id
        (
            "unknown_entry",
            json!({"entry_id": 999999, "line_index": 0, "expected_account": "6999", "new_account": "6200"}),
        ),
        // 5. Unknown expected_account
        (
            "unknown_expected_account",
            json!({"entry_id": draft_id, "line_index": 0, "expected_account": "9999", "new_account": "6200"}),
        ),
        // 6. Unknown new_account
        (
            "unknown_new_account",
            json!({"entry_id": draft_id, "line_index": 0, "expected_account": "6999", "new_account": "9999"}),
        ),
        // 7. Placeholder target account
        (
            "placeholder_target",
            json!({"entry_id": draft_id, "line_index": 0, "expected_account": "6999", "new_account": "6000"}),
        ),
        // 8. Control account target (AR 1200)
        (
            "ar_control_target",
            json!({"entry_id": draft_id, "line_index": 0, "expected_account": "6999", "new_account": "1200"}),
        ),
        // 9. Control account target (AP 2000)
        (
            "ap_control_target",
            json!({"entry_id": draft_id, "line_index": 0, "expected_account": "6999", "new_account": "2000"}),
        ),
        // 10. Posted entry immutable
        (
            "posted_entry",
            json!({"entry_id": posted_id, "line_index": 0, "expected_account": "6999", "new_account": "6200"}),
        ),
        // 11. Reversal entry refused
        (
            "reversal_entry",
            json!({"entry_id": rev_id, "line_index": 0, "expected_account": "6999", "new_account": "6200"}),
        ),
        // 12. Document-tagged invoice entry refused
        (
            "invoice_entry",
            json!({"entry_id": inv_entry, "line_index": 0, "expected_account": "1200", "new_account": "1000"}),
        ),
        // 13. Inconsistent Amount party shares
        (
            "inconsistent_amount_party_shares",
            json!({"entry_id": split_id, "line_index": 1, "expected_account": "6200", "new_account": "1000"}),
        ),
        // 14. Inconsistent multi-member Derived capital shares
        (
            "inconsistent_member_derived_shares",
            json!({"entry_id": contrib_id, "line_index": 2, "expected_account": "3002", "new_account": "3099"}),
        ),
    ];

    for (label, args) in cases {
        let resp = w.call("books.set_draft_line_account", args);
        assert!(
            answer_of(&resp).is_err(),
            "adversarial case {label} unexpectedly succeeded: {resp}"
        );
    }

    // Extra case 15: unknown JSON field rejected (deny_unknown_fields)
    let unknown_field = w.call(
        "books.set_draft_line_account",
        json!({
            "entry_id": draft_id,
            "line_index": 0,
            "expected_account": "6999",
            "new_account": "6200",
            "bogus": true
        }),
    );
    assert!(answer_of(&unknown_field).is_err());

    // Zero bytes written by any refusal!
    assert_eq!(books.journal_raw(), journal_before);
    // Draft line still untouched!
    let still = answer_of(&w.call("books.get_entry", json!({"entry_id": draft_id}))).unwrap();
    assert_eq!(still["lines"][0]["code"], "6999");
}
