//! End-to-end MCP wire tests for bank and credit-card CSV mapping, read-only
//! preview, overlap/suspicion review, stale-digest refusal, idempotent retries,
//! directions, totals, TIN protection, permissions, and legacy compatibility.
//!
//! Scenarios 10-22 (complementing Scenarios 01-09 in `ledger-import`'s
//! `tests/bank_csv_review.rs`).

mod common;

use common::{Books, Home, Server, Wire, answer_of};
use serde_json::{Value, json};

const SETTINGS: &str = "[company]\nname = \"Bank Review Co\"\nfiscal_year_start = \"01-01\"\n\
[books]\ncash_accounts = [\"1000\"]\nreceipt_threshold = \"1000000.00\"\n";

fn setup(tag: &str) -> (Books, Wire) {
    let books = Books::with(tag, "USD", Some(SETTINGS));
    let mut w = books.session("bank-review");
    for (code, name, ty) in [
        ("1000", "Checking", "asset"),
        ("2100", "Business Card", "liability"),
        ("3000", "Capital", "equity"),
        ("4000", "Sales", "revenue"),
        ("6000", "General Expense", "expense"),
        ("6010", "Coffee", "expense"),
        ("6020", "Software", "expense"),
        ("6030", "Travel", "expense"),
    ] {
        answer_of(&w.call(
            "books.add_account",
            json!({"code": code, "name": name, "account_type": ty}),
        ))
        .unwrap();
    }
    (books, w)
}

fn call_exactly(w: &mut Wire, tool: &str, args: Value) -> Value {
    let msg = json!({
        "jsonrpc": "2.0",
        "id": 9101,
        "method": "tools/call",
        "params": {"name": tool, "arguments": args},
    });
    w.send_exactly(&msg.to_string());
    w.recv(common::TIMEOUT).expect("an answer")
}

fn draft_entry(
    w: &mut Wire,
    date: &str,
    desc: &str,
    bank: &str,
    bank_side: &str,
    offset: &str,
    amount: &str,
) -> u64 {
    let offset_side = if bank_side == "debit" {
        "credit"
    } else {
        "debit"
    };
    let e = answer_of(&w.call(
        "books.draft_entry",
        json!({"date": date, "description": desc, "no_party_reason": "test"}),
    ))
    .unwrap();
    let id = e["entry_id"].as_u64().unwrap();
    answer_of(&w.call(
        "books.add_line",
        json!({"entry_id": id, "account": bank, "side": bank_side, "amount": amount}),
    ))
    .unwrap();
    answer_of(&w.call(
        "books.add_line",
        json!({"entry_id": id, "account": offset, "side": offset_side, "amount": amount}),
    ))
    .unwrap();
    id
}

fn post_entry(w: &mut Wire, id: u64) {
    let prev = answer_of(&w.call("books.preview_entry", json!({"entry_id": id}))).unwrap();
    answer_of(&w.call(
        "books.post_entry",
        json!({"entry_id": id, "confirmed": true, "preview": prev["preview"]}),
    ))
    .unwrap();
}

#[test]
fn scenario_10_read_only_preview_is_discoverable_never_consumes_upload_or_writes() {
    let (books, mut w) = setup("s10-readonly");

    // Discoverable in tools/list with readOnlyHint=true and NO request_key.
    let listed = w.rpc("tools/list", json!({}));
    let tools = listed["result"]["tools"].as_array().unwrap();
    let prev_tool = tools
        .iter()
        .find(|t| t["name"] == "books.preview_bank_csv")
        .expect("books.preview_bank_csv listed");
    assert_eq!(prev_tool["annotations"]["readOnlyHint"], true);
    assert!(
        prev_tool["inputSchema"]["properties"]
            .get("request_key")
            .is_none(),
        "read-only preview must not ask for request_key"
    );

    // Inline csv_text refused on preview_bank_csv (D-46).
    let err = answer_of(&call_exactly(
        &mut w,
        "books.preview_bank_csv",
        json!({
            "csv_text": "Date,Description,Amount\n2026-04-01,Coffee,-4.50\n",
            "bank_account_code": "1000",
            "default_offset_code": "6000",
        }),
    ))
    .unwrap_err();
    assert!(err.contains("books.begin_upload"), "{err}");

    let csv = b"Transaction Date,Post Date,Description,Category,Amount\n\
                04/01/2026,04/02/2026,Blue Bottle Coffee,Dining,-6.50\n\
                04/03/2026,04/04/2026,Client Deposit,Income,400.00\n";
    let up = w.upload(csv, "chase.csv", "text/csv", "import");
    let before = books.journal_raw();

    // Call preview multiple times with different options — upload stays usable, journal unchanged.
    let base_cols = json!({
        "date": "Transaction Date",
        "description": "Description",
        "amount": "Amount",
        "extra_columns": ["Category"],
    });
    let p1 = answer_of(&call_exactly(
        &mut w,
        "books.preview_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "6000",
            "date_order": "month_first",
            "columns": base_cols,
        }),
    ))
    .unwrap();
    assert_eq!(p1["ready_to_import"], true, "{p1}");
    assert_eq!(p1["summary"]["total_rows"], 2);
    assert_eq!(p1["summary"]["unmatched_count"], 2);
    assert_eq!(p1["summary"]["money_in_total"], "400.00");
    assert_eq!(p1["summary"]["money_out_total"], "6.50");
    assert_eq!(p1["summary"]["net_total"], "393.50");
    assert_eq!(p1["rows"][0]["extra"]["Category"], "Dining");
    assert_eq!(
        p1["rows"][0]["entry_description"],
        "Bank import — Blue Bottle Coffee"
    );
    assert_eq!(books.journal_raw(), before, "preview wrote to journal");

    let p2 = answer_of(&call_exactly(
        &mut w,
        "books.preview_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "6000",
            "date_order": "month_first",
            "columns": base_cols,
            "rules": {"coffee": "6010"},
        }),
    ))
    .unwrap();
    assert_eq!(p2["rows"][0]["offset_account"], "6010");
    assert_eq!(p2["rows"][0]["category_source"], "rule");
    assert_eq!(p2["summary"]["unmatched_count"], 1);
    assert_ne!(p1["preview_digest"], p2["preview_digest"]);
    assert_eq!(
        books.journal_raw(),
        before,
        "second preview wrote to journal"
    );

    // Drafts are still zero.
    let drafts = answer_of(&w.call("books.list_drafts", json!({}))).unwrap();
    assert_eq!(drafts["drafts"].as_array().unwrap().len(), 0);

    // Next step points directly to books.import_bank_csv with preview_digest.
    let step = &p2["next_steps"][0];
    assert_eq!(step["tool"], "books.import_bank_csv");
    assert_eq!(step["args"]["preview_digest"], p2["preview_digest"]);

    // Import using the same upload succeeds and creates drafts only.
    let imp = answer_of(&w.call(
        "books.import_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "6000",
            "date_order": "month_first",
            "columns": base_cols,
            "rules": {"coffee": "6010"},
            "preview_digest": p2["preview_digest"],
        }),
    ))
    .unwrap();
    assert_eq!(imp["count"], 2);
    assert_eq!(imp["money_in_total"], "400.00");
    assert_eq!(imp["money_out_total"], "6.50");
    assert_eq!(imp["net_total"], "393.50");
    for row in imp["imported"].as_array().unwrap() {
        let e =
            answer_of(&w.call("books.get_entry", json!({"entry_id": row["entry_id"]}))).unwrap();
        assert_eq!(e["status"], "draft");
    }
}

#[test]
fn scenario_11_probable_overlap_against_existing_drafts_exact_and_near_date() {
    let (_books, mut w) = setup("s11-draft-overlap");
    let d1 = draft_entry(
        &mut w,
        "2026-04-05",
        "Bank import — Corner Coffee",
        "1000",
        "credit",
        "6010",
        "4.50",
    );
    let d2 = draft_entry(
        &mut w,
        "2026-04-11",
        "Acme Hosting",
        "1000",
        "credit",
        "6020",
        "29.00",
    );

    let csv = b"Date,Description,Amount\n\
                2026-04-05,Corner Coffee,-4.50\n\
                2026-04-10,ACME HOSTING INC,-29.00\n\
                2026-04-12,Fresh Expense,-15.00\n";
    let up = w.upload(csv, "bank.csv", "text/csv", "import");

    let prev = answer_of(&call_exactly(
        &mut w,
        "books.preview_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "6000",
        }),
    ))
    .unwrap();
    assert_eq!(prev["ready_to_import"], false, "{prev}");
    assert_eq!(prev["summary"]["overlap_count"], 2);
    assert_eq!(prev["summary"]["unresolved_count"], 2);
    assert_eq!(prev["rows"][0]["flags"][0]["code"], "existing_draft");
    assert_eq!(prev["rows"][0]["flags"][0]["related_entry_id"], d1);
    assert_eq!(prev["rows"][1]["flags"][0]["code"], "existing_draft");
    assert_eq!(prev["rows"][1]["flags"][0]["related_entry_id"], d2);

    // Reviewed import refused while overlaps are unresolved (upload preserved).
    let err = answer_of(&w.call(
        "books.import_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "6000",
            "preview_digest": prev["preview_digest"],
        }),
    ))
    .unwrap_err();
    assert!(err.contains("unresolved"), "{err}");

    // Resolve row 2 as skip, row 3 as explicit import (legitimate duplicate!).
    let decisions = json!([
        {"source_row": 2, "action": "skip"},
        {"source_row": 3, "action": "import", "offset_account_code": "6020", "accept_entry_ids": [d2]},
    ]);
    let prev2 = answer_of(&call_exactly(
        &mut w,
        "books.preview_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "6000",
            "row_decisions": decisions,
        }),
    ))
    .unwrap();
    assert_eq!(prev2["ready_to_import"], true, "{prev2}");
    assert_eq!(prev2["summary"]["import_count"], 2);
    assert_eq!(prev2["summary"]["skip_count"], 1);
    assert_eq!(prev2["summary"]["money_out_total"], "44.00");
    assert_eq!(prev2["summary"]["source_money_out_total"], "48.50");

    let imp = answer_of(&w.call(
        "books.import_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "6000",
            "row_decisions": decisions,
            "preview_digest": prev2["preview_digest"],
        }),
    ))
    .unwrap();
    assert_eq!(imp["count"], 2);
    assert_eq!(imp["skipped_count"], 1);
    assert_eq!(imp["skipped_rows"], json!([2]));
    assert_eq!(imp["imported"][0]["source_row"], 3);
    assert_eq!(imp["imported"][0]["offset_account"], "6020");
    assert_eq!(imp["imported"][1]["source_row"], 4);
}

#[test]
fn scenario_12_probable_overlap_against_posted_entries_and_reversed_entries_ignored() {
    let (_books, mut w) = setup("s12-posted-overlap");
    let active = draft_entry(
        &mut w,
        "2026-04-05",
        "Flight booking",
        "1000",
        "credit",
        "6030",
        "210.00",
    );
    post_entry(&mut w, active);

    let to_reverse = draft_entry(
        &mut w,
        "2026-04-06",
        "Train ticket",
        "1000",
        "credit",
        "6030",
        "55.00",
    );
    post_entry(&mut w, to_reverse);
    let rev_prev = answer_of(&w.call(
        "books.reverse_entry",
        json!({"entry_id": to_reverse, "date": "2026-04-06", "description": "Reversed mistake"}),
    ))
    .unwrap();
    answer_of(&w.call(
        "books.reverse_entry",
        json!({
            "entry_id": to_reverse,
            "date": "2026-04-06",
            "description": "Reversed mistake",
            "confirmed": true,
            "preview": rev_prev["preview"],
        }),
    ))
    .unwrap();

    let csv = b"Date,Description,Amount\n\
                2026-04-05,DELTA FLIGHT,-210.00\n\
                2026-04-06,Train ticket,-55.00\n";
    let up = w.upload(csv, "bank.csv", "text/csv", "import");

    let prev = answer_of(&call_exactly(
        &mut w,
        "books.preview_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "6000",
        }),
    ))
    .unwrap();
    // Row 2 overlaps active posted entry; row 3 does NOT overlap the reversed entry.
    assert_eq!(prev["summary"]["overlap_count"], 1, "{prev}");
    assert_eq!(prev["rows"][0]["flags"][0]["code"], "existing_posted");
    assert_eq!(prev["rows"][0]["flags"][0]["related_entry_id"], active);
    assert!(
        prev["rows"][1].get("flags").is_none(),
        "reversed posted entry must not trigger overlap: {}",
        prev["rows"][1]
    );
}

#[test]
fn scenario_13_repeated_source_rows_never_silently_discarded() {
    let (_books, mut w) = setup("s13-repeated-rows");
    let csv = b"Date,Description,Amount\n\
                2026-04-07,Coffee Shop,-4.50\n\
                2026-04-07,Coffee Shop,-4.50\n";
    let up = w.upload(csv, "dups.csv", "text/csv", "import");

    let prev = answer_of(&call_exactly(
        &mut w,
        "books.preview_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "6010",
        }),
    ))
    .unwrap();
    assert_eq!(prev["ready_to_import"], false, "{prev}");
    assert_eq!(prev["rows"][1]["flags"][0]["code"], "repeated_source_row");
    assert_eq!(
        prev["rows"][1]["flags"][0]["related_source_rows"],
        json!([2])
    );

    // Unresolved repeat refused.
    assert!(
        answer_of(&w.call(
            "books.import_bank_csv",
            json!({
                "upload_id": up,
                "bank_account_code": "1000",
                "default_offset_code": "6010",
                "preview_digest": prev["preview_digest"],
            }),
        ))
        .is_err()
    );

    // Explicit `import` keeps BOTH legitimate duplicates!
    let keep_both = json!([{"source_row": 3, "action": "import"}]);
    let prev_both = answer_of(&call_exactly(
        &mut w,
        "books.preview_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "6010",
            "row_decisions": keep_both,
        }),
    ))
    .unwrap();
    assert_eq!(prev_both["ready_to_import"], true, "{prev_both}");
    assert_eq!(prev_both["summary"]["money_out_total"], "9.00");

    let imp = answer_of(&w.call(
        "books.import_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "6010",
            "row_decisions": keep_both,
            "preview_digest": prev_both["preview_digest"],
        }),
    ))
    .unwrap();
    assert_eq!(
        imp["count"], 2,
        "both legitimate duplicates must be imported"
    );
    assert_eq!(imp["money_out_total"], "9.00");
}

#[test]
fn scenario_14_credit_card_positive_purchases_suspicion_inversion_and_opposite_direction() {
    let (_books, mut w) = setup("s14-card-signs");
    // Credit card CSV where purchases are POSITIVE and payments are NEGATIVE.
    let csv = b"Date,Merchant,Amount\n\
                2026-04-01,AWS Cloud,120.00\n\
                2026-04-02,Delta Air,300.00\n\
                2026-04-05,Card Payment,-420.00\n";
    let up = w.upload(csv, "amex.csv", "text/csv", "import");

    // 1) Without positive_purchases against liability 2100 -> flagged as possible_inverted_card_signs!
    let prev = answer_of(&call_exactly(
        &mut w,
        "books.preview_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "2100",
            "default_offset_code": "6000",
        }),
    ))
    .unwrap();
    assert_eq!(prev["ready_to_import"], false, "{prev}");
    assert_eq!(prev["bank_account_type"], "liability");
    assert_eq!(
        prev["file_flags"][0]["code"],
        "possible_inverted_card_signs"
    );

    // Refused while unresolved.
    assert!(
        answer_of(&w.call(
            "books.import_bank_csv",
            json!({
                "upload_id": up,
                "bank_account_code": "2100",
                "default_offset_code": "6000",
                "preview_digest": prev["preview_digest"],
            }),
        ))
        .is_err()
    );

    // 2) With explicit positive_purchases=true -> purchases credit 2100 (increase liability), payment debits 2100.
    let prev_inv = answer_of(&call_exactly(
        &mut w,
        "books.preview_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "2100",
            "default_offset_code": "6000",
            "positive_purchases": true,
            "rules": {"aws": "6020", "delta": "6030", "payment": "1000"},
        }),
    ))
    .unwrap();
    assert_eq!(prev_inv["ready_to_import"], true, "{prev_inv}");
    assert_eq!(prev_inv["rows"][0]["direction"], "out");
    assert_eq!(prev_inv["rows"][0]["bank_side"], "credit");
    assert_eq!(prev_inv["rows"][0]["offset_side"], "debit");
    assert_eq!(prev_inv["rows"][2]["direction"], "in");
    assert_eq!(prev_inv["rows"][2]["bank_side"], "debit");
    assert_eq!(prev_inv["rows"][2]["offset_side"], "credit");
    assert_eq!(prev_inv["summary"]["money_in_total"], "420.00");
    assert_eq!(prev_inv["summary"]["money_out_total"], "420.00");
    assert_eq!(prev_inv["summary"]["net_total"], "0.00");

    let imp = answer_of(&w.call(
        "books.import_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "2100",
            "default_offset_code": "6000",
            "positive_purchases": true,
            "rules": {"aws": "6020", "delta": "6030", "payment": "1000"},
            "preview_digest": prev_inv["preview_digest"],
        }),
    ))
    .unwrap();
    assert_eq!(imp["count"], 3);

    // 3) Re-previewing the SAME CSV with positive_purchases=false now flags opposite_direction_overlap!
    let up2 = w.upload(csv, "amex-again.csv", "text/csv", "import");
    let prev_opp = answer_of(&call_exactly(
        &mut w,
        "books.preview_bank_csv",
        json!({
            "upload_id": up2,
            "bank_account_code": "2100",
            "default_offset_code": "6000",
            "positive_purchases": false,
        }),
    ))
    .unwrap();
    assert_eq!(prev_opp["ready_to_import"], false, "{prev_opp}");
    assert_eq!(
        prev_opp["rows"][0]["flags"][0]["code"],
        "opposite_direction_overlap"
    );
}

#[test]
fn scenario_15_ambiguous_rule_tie_requires_override_or_skip() {
    let (_books, mut w) = setup("s15-ambiguous-rule");
    let csv = b"Date,Description,Amount\n2026-04-08,ACME CORP CLOUD,-50.00\n";
    let up = w.upload(csv, "bank.csv", "text/csv", "import");
    let rules = json!({"acme": "6020", "corp": "6030"});

    let prev = answer_of(&call_exactly(
        &mut w,
        "books.preview_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "6000",
            "rules": rules,
        }),
    ))
    .unwrap();
    assert_eq!(prev["ready_to_import"], false, "{prev}");
    assert_eq!(prev["rows"][0]["category_source"], "ambiguous_rule");
    assert_eq!(
        prev["rows"][0]["competing_rules"].as_array().unwrap().len(),
        2
    );
    assert_eq!(prev["rows"][0]["flags"][0]["code"], "ambiguous_rule");

    // Bare action="import" WITHOUT offset_account_code still leaves ambiguous_rule unresolved!
    let bare = json!([{"source_row": 2, "action": "import"}]);
    let prev_bare = answer_of(&call_exactly(
        &mut w,
        "books.preview_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "6000",
            "rules": rules,
            "row_decisions": bare,
        }),
    ))
    .unwrap();
    assert_eq!(prev_bare["ready_to_import"], false, "{prev_bare}");

    // Explicit offset_account_code resolves it cleanly.
    let fixed = json!([{"source_row": 2, "action": "import", "offset_account_code": "6020"}]);
    let prev_ok = answer_of(&call_exactly(
        &mut w,
        "books.preview_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "6000",
            "rules": rules,
            "row_decisions": fixed,
        }),
    ))
    .unwrap();
    assert_eq!(prev_ok["ready_to_import"], true, "{prev_ok}");
    assert_eq!(prev_ok["rows"][0]["category_source"], "override");
    let imp = answer_of(&w.call(
        "books.import_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "6000",
            "rules": rules,
            "row_decisions": fixed,
            "preview_digest": prev_ok["preview_digest"],
        }),
    ))
    .unwrap();
    assert_eq!(imp["imported"][0]["offset_account"], "6020");
}

#[test]
fn scenario_16_closed_period_flagged_in_preview_skippable_or_rolled_back() {
    let (books, mut w) = setup("s16-closed-period");
    let p = answer_of(&w.call(
        "books.create_period",
        json!({"name": "2026-01", "start": "2026-01-01", "end": "2026-01-31"}),
    ))
    .unwrap();
    let cp =
        answer_of(&w.call("books.close_period", json!({"period_id": p["period_id"]}))).unwrap();
    answer_of(&w.call(
        "books.close_period",
        json!({"period_id": p["period_id"], "confirmed": true, "preview": cp["preview"]}),
    ))
    .unwrap();

    let csv = b"Date,Description,Amount\n\
                2026-01-15,Closed Month Fee,-10.00\n\
                2026-02-10,Open Month Coffee,-5.00\n";
    let up = w.upload(csv, "mixed.csv", "text/csv", "import");

    // Preview succeeds and flags row 2 as closed_period without failing the whole preview!
    let prev = answer_of(&call_exactly(
        &mut w,
        "books.preview_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "6000",
        }),
    ))
    .unwrap();
    assert_eq!(prev["ready_to_import"], false, "{prev}");
    assert_eq!(prev["rows"][0]["flags"][0]["code"], "closed_period");
    assert!(
        prev["rows"][0]["rehearsal_error"]
            .as_str()
            .unwrap()
            .contains("closed")
    );

    // Attempting import without skipping refuses and writes nothing, keeping upload.
    let before = books.journal_raw();
    assert!(
        answer_of(&w.call(
            "books.import_bank_csv",
            json!({
                "upload_id": up,
                "bank_account_code": "1000",
                "default_offset_code": "6000",
                "preview_digest": prev["preview_digest"],
            }),
        ))
        .is_err()
    );
    assert_eq!(books.journal_raw(), before);

    // Skipping the closed-period row lets the open-month row import cleanly!
    let skip_closed = json!([{"source_row": 2, "action": "skip"}]);
    let prev2 = answer_of(&call_exactly(
        &mut w,
        "books.preview_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "6000",
            "row_decisions": skip_closed,
        }),
    ))
    .unwrap();
    assert_eq!(prev2["ready_to_import"], true, "{prev2}");
    let imp = answer_of(&w.call(
        "books.import_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "6000",
            "row_decisions": skip_closed,
            "preview_digest": prev2["preview_digest"],
        }),
    ))
    .unwrap();
    assert_eq!(imp["count"], 1);
    assert_eq!(imp["skipped_rows"], json!([2]));
    assert_eq!(imp["imported"][0]["date"], "2026-02-10");
}

#[test]
fn scenario_17_stale_preview_digest_rejected_on_every_state_or_input_change() {
    let (_books, mut w) = setup("s17-stale");
    let csv = b"Date,Description,Amount\n2026-04-10,Coffee,-4.50\n";
    let up = w.upload(csv, "bank.csv", "text/csv", "import");

    // 1) Mapped/reviewed options WITHOUT preview_digest are refused with stale_preview.
    let no_digest = answer_of(&w.call(
        "books.import_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "6000",
            "positive_purchases": false,
        }),
    ))
    .unwrap_err();
    assert!(no_digest.contains("stale_preview"), "{no_digest}");

    let prev = answer_of(&call_exactly(
        &mut w,
        "books.preview_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "6000",
        }),
    ))
    .unwrap();
    let digest = prev["preview_digest"].as_str().unwrap().to_string();

    // 2) Changing rules relative to preview is rejected as stale_preview.
    let changed_rules = answer_of(&w.call(
        "books.import_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "6000",
            "rules": {"coffee": "6010"},
            "preview_digest": digest,
        }),
    ))
    .unwrap_err();
    assert!(changed_rules.contains("stale_preview"), "{changed_rules}");

    // 3) Changing upload bytes with old digest is rejected as stale_preview.
    let up_other = w.upload(
        b"Date,Description,Amount\n2026-04-10,Coffee,-4.51\n",
        "bank2.csv",
        "text/csv",
        "import",
    );
    let changed_upload = answer_of(&w.call(
        "books.import_bank_csv",
        json!({
            "upload_id": up_other,
            "bank_account_code": "1000",
            "default_offset_code": "6000",
            "preview_digest": digest,
        }),
    ))
    .unwrap_err();
    assert!(changed_upload.contains("stale_preview"), "{changed_upload}");

    // 4) Mutating the books (another draft written) invalidates the preview digest!
    let _unrelated = draft_entry(
        &mut w,
        "2026-04-20",
        "Unrelated rent",
        "1000",
        "credit",
        "6000",
        "900.00",
    );
    let stale_books = answer_of(&w.call(
        "books.import_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "6000",
            "preview_digest": digest,
        }),
    ))
    .unwrap_err();
    assert!(stale_books.contains("stale_preview"), "{stale_books}");
}

#[test]
fn scenario_18_identical_reviewed_retry_is_idempotent_and_key_misuse_refused() {
    let (books, mut w) = setup("s18-retry");
    let csv = b"Date,Description,Amount\n2026-04-10,Coffee,-4.50\n2026-04-11,Deposit,100.00\n";
    let up = w.upload(csv, "bank.csv", "text/csv", "import");

    let prev = answer_of(&call_exactly(
        &mut w,
        "books.preview_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "6000",
        }),
    ))
    .unwrap();
    let import_args = json!({
        "upload_id": up,
        "bank_account_code": "1000",
        "default_offset_code": "6000",
        "preview_digest": prev["preview_digest"],
        "request_key": "rk-bank-review-0001",
    });

    let first = answer_of(&call_exactly(
        &mut w,
        "books.import_bank_csv",
        import_args.clone(),
    ))
    .unwrap();
    assert_eq!(first["count"], 2);
    let after_first = books.journal_raw();

    // Exact retry with the SAME request_key returns the identical first answer and writes nothing.
    let retry = answer_of(&call_exactly(&mut w, "books.import_bank_csv", import_args)).unwrap();
    assert_eq!(retry, first);
    assert_eq!(books.journal_raw(), after_first);

    // Same request_key with DIFFERENT arguments is refused.
    let misuse = answer_of(&call_exactly(
        &mut w,
        "books.import_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "6010",
            "preview_digest": prev["preview_digest"],
            "request_key": "rk-bank-review-0001",
        }),
    ))
    .unwrap_err();
    assert!(misuse.contains("already used"), "{misuse}");
}

#[test]
fn scenario_19_legacy_unambiguous_import_and_attachment_linking_preserved() {
    let (_books, mut w) = setup("s19-legacy");
    // Explicit directions keep this a direct, unambiguous import.
    let csv =
        b"Date,Description,Money out,Money in\n2026-04-01,Coffee,4.50,\n2026-04-02,Refund,,12.00\n";
    let doc_up = w.upload(csv, "bank.csv", "text/csv", "document");
    let src_id = answer_of(&w.call(
        "books.file_document",
        json!({"category": "import_source", "upload_id": doc_up}),
    ))
    .unwrap()["attachment_id"]
        .as_u64()
        .unwrap();

    let up = w.upload(csv, "bank.csv", "text/csv", "import");
    let imp = answer_of(&w.call(
        "books.import_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "6000",
            "source_attachment_id": src_id,
        }),
    ))
    .unwrap();
    assert_eq!(imp["count"], 2);
    assert_eq!(imp["source_linked"], true);
    assert_eq!(imp["money_in_total"], "12.00");
    assert_eq!(imp["money_out_total"], "4.50");
    assert_eq!(imp["net_total"], "7.50");
}

#[test]
fn scenario_20_tin_protection_in_preview_extras_rules_and_override_refusal() {
    let (books, mut w) = setup("s20-tin");
    let csv = b"Date,Description,Amount,Memo\n\
                2026-04-01,ACH 123-45-6789 payroll,-100.00,EIN 12-3456789\n";
    let up = w.upload(csv, "tin.csv", "text/csv", "import");
    let cols = json!({
        "date": "Date",
        "description": "Description",
        "amount": "Amount",
        "extra_columns": ["Memo"],
    });
    let rules = json!({"123-45-6789": "6020"});

    let prev = answer_of(&call_exactly(
        &mut w,
        "books.preview_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "6000",
            "columns": cols,
            "rules": rules,
        }),
    ))
    .unwrap();
    let prev_text = serde_json::to_string(&prev).unwrap();
    assert!(
        !prev_text.contains("123-45-6789"),
        "SSN leaked in preview: {prev_text}"
    );
    assert!(
        !prev_text.contains("12-3456789"),
        "EIN leaked in preview: {prev_text}"
    );
    assert_eq!(
        prev["rows"][0]["offset_account"], "6020",
        "rule must still match raw bank description"
    );
    assert_eq!(prev["masked_count"], 2);

    // Caller-supplied description override holding a TIN MUST be refused by text_fields!
    let tin_override = json!([{
        "source_row": 2,
        "action": "import",
        "description": "Payroll 123-45-6789",
    }]);
    let err = answer_of(&w.call(
        "books.import_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "6000",
            "columns": cols,
            "rules": rules,
            "row_decisions": tin_override,
            "preview_digest": prev["preview_digest"],
        }),
    ))
    .unwrap_err();
    assert!(err.contains("tax id"), "{err}");

    // Clean reviewed import masks bank text and leaves zero TINs in journal.
    let imp = answer_of(&w.call(
        "books.import_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "6000",
            "columns": cols,
            "rules": rules,
            "preview_digest": prev["preview_digest"],
        }),
    ))
    .unwrap();
    assert_eq!(imp["count"], 1);
    let journal = String::from_utf8(books.journal_raw()).unwrap();
    assert!(!journal.contains("123-45-6789"));
    assert!(!journal.contains("12-3456789"));
}

#[test]
fn scenario_21_invalid_row_decisions_blank_desc_self_offset_and_exact_rehearsal() {
    let (_books, mut w) = setup("s21-validation");
    let csv = b"Date,Description,Amount\n2026-04-01,,-10.00\n";
    let up = w.upload(csv, "blank.csv", "text/csv", "import");

    // Blank description + self-offset both flagged!
    let prev = answer_of(&call_exactly(
        &mut w,
        "books.preview_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "1000",
        }),
    ))
    .unwrap();
    assert_eq!(prev["ready_to_import"], false, "{prev}");
    let codes: Vec<&str> = prev["rows"][0]["flags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["code"].as_str().unwrap())
        .collect();
    assert!(codes.contains(&"self_offset"), "{codes:?}");
    assert!(codes.contains(&"blank_description"), "{codes:?}");

    // Invalid source_row refused.
    assert!(
        answer_of(&call_exactly(
            &mut w,
            "books.preview_bank_csv",
            json!({
                "upload_id": up,
                "bank_account_code": "1000",
                "default_offset_code": "6000",
                "row_decisions": [{"source_row": 99, "action": "skip"}],
            }),
        ))
        .is_err()
    );

    // Skip combined with offset_account_code refused.
    assert!(
        answer_of(&call_exactly(
            &mut w,
            "books.preview_bank_csv",
            json!({
                "upload_id": up,
                "bank_account_code": "1000",
                "default_offset_code": "6000",
                "row_decisions": [{"source_row": 2, "action": "skip", "offset_account_code": "6010"}],
            }),
        ))
        .is_err()
    );

    // Resolving both with override account + description rehearses exact `"Bank import — ..."` written!
    let fix = json!([{
        "source_row": 2,
        "action": "import",
        "offset_account_code": "6010",
        "description": "Cash withdrawal fee",
    }]);
    let prev2 = answer_of(&call_exactly(
        &mut w,
        "books.preview_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "1000",
            "row_decisions": fix,
        }),
    ))
    .unwrap();
    assert_eq!(prev2["ready_to_import"], true, "{prev2}");
    assert_eq!(
        prev2["rows"][0]["entry_description"],
        "Bank import — Cash withdrawal fee"
    );

    let imp = answer_of(&w.call(
        "books.import_bank_csv",
        json!({
            "upload_id": up,
            "bank_account_code": "1000",
            "default_offset_code": "1000",
            "row_decisions": fix,
            "preview_digest": prev2["preview_digest"],
        }),
    ))
    .unwrap();
    let eid = imp["imported"][0]["entry_id"].as_u64().unwrap();
    let entry = answer_of(&w.call("books.get_entry", json!({"entry_id": eid}))).unwrap();
    assert_eq!(entry["description"], "Bank import — Cash withdrawal fee");
}

#[test]
fn scenario_22_permissions_scopes_read_vs_write_tokens() {
    let home = Home::new("s22-scopes");
    let _server = Server::start(&home);
    home.create("acme", "USD");

    let read_tok = home.token_with("acme", "reader", &["books:read"]);
    let mut reader = Wire::with_token(&home, "acme", Some(read_tok));
    reader.initialize("reader");

    let listed = reader.rpc("tools/list", json!({}));
    let names: Vec<&str> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"books.preview_bank_csv"),
        "books:read token must discover books.preview_bank_csv"
    );
    assert!(
        !names.contains(&"books.import_bank_csv"),
        "books:read token must not discover books.import_bank_csv"
    );

    // Calling books.import_bank_csv with read-only token is refused for scope.
    let err = answer_of(&call_exactly(
        &mut reader,
        "books.import_bank_csv",
        json!({
            "upload_id": "up_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "bank_account_code": "1000",
            "default_offset_code": "6000",
            "request_key": "rk-scope-test-0001",
        }),
    ))
    .unwrap_err();
    assert!(
        err.to_lowercase().contains("scope") || err.to_lowercase().contains("books:write"),
        "{err}"
    );
}

fn standard_csv(w: &mut Wire, csv: &[u8]) -> Value {
    let up = w.upload(csv, "checking.csv", "text/csv", "import");
    json!({"upload_id":up,"bank_account_code":"1000","default_offset_code":"6010"})
}

#[test]
fn guard_against_legacy_import_bypassing_review() {
    let (books, mut w) = setup("legacy-check");
    let csv = b"Date,Description,Amount\n2026-04-07,Coffee,-4.50\n";
    let one = standard_csv(&mut w, csv);
    answer_of(&w.call("books.import_bank_csv", one)).unwrap();
    let another = standard_csv(&mut w, csv);
    let head = books.journal_raw();
    let refusal = answer_of(&w.call("books.import_bank_csv", another.clone())).unwrap_err();
    assert!(refusal.contains("books.preview_bank_csv"), "{refusal}");
    assert_eq!(books.journal_raw(), head);
    let p = answer_of(&w.call("books.preview_bank_csv", another)).unwrap();
    assert_eq!(p["ready_to_import"], false);
}

#[test]
fn guard_against_a_preview_crossing_books_with_equal_sequences() {
    let (_a, mut a) = setup("bank-preview-first");
    let (b_books, mut b) = setup("bank-preview-second");
    let csv = b"Date,Description,Amount\n2026-04-07,Coffee,-4.50\n";
    let x = standard_csv(&mut a, csv);
    let mut y = standard_csv(&mut b, csv);
    let pa = answer_of(&a.call("books.preview_bank_csv", x)).unwrap();
    let pb = answer_of(&b.call("books.preview_bank_csv", y.clone())).unwrap();
    assert_eq!(pa["rows"], pb["rows"]);
    assert_ne!(pa["preview_digest"], pb["preview_digest"]);
    y["preview_digest"] = pa["preview_digest"].clone();
    let head = b_books.journal_raw();
    assert!(answer_of(&b.call("books.import_bank_csv", y)).is_err());
    assert_eq!(head, b_books.journal_raw());
}

#[test]
fn guard_counts_an_existing_payment_once_and_separates_source_repeats() {
    let (_books, mut w) = setup("count-coffees");
    draft_entry(
        &mut w,
        "2026-04-07",
        "Coffee",
        "1000",
        "credit",
        "6010",
        "4.50",
    );
    let rows=standard_csv(&mut w,b"Date,Description,Amount\n2026-04-07,Coffee,-4.50\n2026-04-07,Coffee,-4.50\n2026-04-07,Coffee,-4.50\n");
    let p = answer_of(&w.call("books.preview_bank_csv", rows)).unwrap();
    let count = |code: &str| {
        p["rows"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|r| r["flags"].as_array().into_iter().flatten())
            .filter(|f| f["code"] == code)
            .count()
    };
    assert_eq!(count("existing_draft"), 1);
    assert_eq!(count("repeated_source_row"), 2);
    assert_eq!(p["ready_to_import"], false);
}

#[test]
fn guard_reinstated_payment_is_again_an_overlap() {
    let (_books, mut w) = setup("restored-debit");
    let original = draft_entry(
        &mut w,
        "2026-04-07",
        "Coffee",
        "1000",
        "credit",
        "6010",
        "4.50",
    );
    post_entry(&mut w, original);
    let mut target = original;
    for reason in ["Recorded by mistake", "Confirmed by statement"] {
        let mut args = json!({"date":"2026-04-08","entry_id":target,"description":reason});
        let p = answer_of(&w.call("books.reverse_entry", args.clone())).unwrap();
        args["confirmed"] = json!(true);
        args["preview"] = p["preview"].clone();
        let r = answer_of(&w.call("books.reverse_entry", args)).unwrap();
        target = r["reversal_id"]
            .as_u64()
            .or_else(|| r["entry_id"].as_u64())
            .unwrap_or_else(|| panic!("{r}"));
    }
    let rows = standard_csv(
        &mut w,
        b"Date,Description,Amount\n2026-04-07,Coffee,-4.50\n",
    );
    let p = answer_of(&w.call("books.preview_bank_csv", rows)).unwrap();
    assert_eq!(
        p["rows"][0]["flags"][0]["related_entry_id"], original,
        "{p}"
    );
}

/// Reverse posted entry `target`, and give the reversal's id.
fn reverse(w: &mut Wire, target: u64, date: &str, reason: &str) -> u64 {
    let mut args = json!({"entry_id": target, "date": date, "description": reason});
    let p = answer_of(&w.call("books.reverse_entry", args.clone())).unwrap();
    args["confirmed"] = json!(true);
    args["preview"] = p["preview"].clone();
    let r = answer_of(&w.call("books.reverse_entry", args)).unwrap();
    r["reversal_id"]
        .as_u64()
        .or_else(|| r["entry_id"].as_u64())
        .unwrap_or_else(|| panic!("{r}"))
}

/// A payment out of checking on `dates[0]`, then a chain of reversals, each
/// of the one before. Gives every entry's id in order.
fn paid_then_reversed(w: &mut Wire, amount: &str, dates: &[&str]) -> Vec<u64> {
    let first = draft_entry(
        w,
        dates[0],
        "Deposit to landlord",
        "1000",
        "credit",
        "6030",
        amount,
    );
    post_entry(w, first);
    let mut ids = vec![first];
    for (i, date) in dates.iter().enumerate().skip(1) {
        let reason = if i % 2 == 1 {
            "Payment returned by bank"
        } else {
            "Payment went through again"
        };
        ids.push(reverse(w, ids[i - 1], date, reason));
    }
    ids
}

#[test]
fn guard_a_returned_payment_and_its_return_are_both_already_booked() {
    let (books, mut w) = setup("returned-payment");
    let ids = paid_then_reversed(&mut w, "500.00", &["2026-03-03", "2026-04-01"]);
    let mut args = standard_csv(
        &mut w,
        b"Date,Description,Amount\n2026-03-03,Deposit to landlord,-500.00\n\
          2026-04-01,Payment returned by bank,500.00\n",
    );
    let p = preview(&mut w, &args);
    let posted = |id: u64, ok: bool| [("existing_posted".to_string(), Some(id), ok)];
    assert_eq!(flags(&p, 0), posted(ids[0], false), "{p}");
    assert_eq!(flags(&p, 1), posted(ids[1], false), "{p}");
    assert_eq!(p["ready_to_import"], false);

    // A plain call, with no preview, is refused whole too.
    let refusal = refused_whole(&books, &mut w, args.clone());
    assert!(refusal.contains("books.preview_bank_csv"), "{refusal}");

    // Each row answers for its own entry: the other's id settles nothing.
    args["row_decisions"] = json!([
        {"source_row": 2, "action": "import", "accept_entry_ids": [ids[1]]},
        {"source_row": 3, "action": "skip"},
    ]);
    let p = preview(&mut w, &args);
    assert_eq!(p["ready_to_import"], false, "{p}");
    assert!(flags(&p, 0).contains(&("accepted_entry_not_matched".into(), Some(ids[1]), false)));

    // Separate transactions, said by name: both kept, once per request_key.
    args["row_decisions"] = json!([
        {"source_row": 2, "action": "import", "accept_entry_ids": [ids[0]]},
        {"source_row": 3, "action": "import", "accept_entry_ids": [ids[1]]},
    ]);
    let p = preview(&mut w, &args);
    assert_eq!(p["ready_to_import"], true, "{p}");
    args["preview_digest"] = p["preview_digest"].clone();
    args["request_key"] = json!("returned-payment-1");
    let once = answer_of(&w.call("books.import_bank_csv", args.clone())).unwrap();
    assert_eq!(once["count"], 2);
    let journal = books.journal_raw();
    let again = answer_of(&w.call("books.import_bank_csv", args)).unwrap();
    assert_eq!(again["imported"], once["imported"]);
    assert_eq!(books.journal_raw(), journal, "a retry wrote");
}

#[test]
fn guard_same_day_void_is_reviewed_if_the_statement_shows_both_sides() {
    let (books, mut w) = setup("same-day-bank-return");
    let dates = ["2026-03-03"; 2];
    let ids = paid_then_reversed(&mut w, "500.00", &dates);
    let args = standard_csv(
        &mut w,
        b"Date,Description,Amount\n2026-03-03,Transfer out,-500.00\n2026-03-03,Rejection,500.00\n",
    );
    let p = preview(&mut w, &args);
    assert_eq!(p["ready_to_import"], false);
    for (r, id) in ids.iter().enumerate() {
        assert_eq!(flags(&p, r), [("existing_posted".into(), Some(*id), false)]);
    }
    assert!(refused_whole(&books, &mut w, args).contains("books.preview_bank_csv"));
}

/// Every chain shape: which of its entries the bank's own rows for those
/// dates must be matched to. Check the original net effect when the file
/// shows one side only. With both sides, require review of every entry.
#[test]
fn guard_every_dated_movement_of_a_reversal_chain_is_an_overlap() {
    const A: &str = "2026-03-03";
    const B: &str = "2026-04-01";
    const C: &str = "2026-05-06";
    const D: &str = "2026-06-09";
    // Chain dates, then the positions in it still matched.
    let chains: [(&[&str], &[usize]); 10] = [
        (&[A], &[0]),
        (&[A, A], &[]),           // a mistake voided the same day
        (&[A, B], &[0, 1]),       // returned later
        (&[A, A, A], &[0]),       // voided and restored the same day
        (&[A, B, B], &[0]),       // the return itself was a mistake
        (&[A, B, C], &[0, 1, 2]), // returned, then paid again later
        (&[A, A, B], &[2]),       // voided the same day, restored later
        (&[A, B, B, B], &[0, 1]), // the return voided and restored
        (&[A, B, B, C], &[0, 3]), // a mistaken return, a real one later
        (&[A, B, C, D], &[0, 1, 2, 3]),
    ];
    // Keep each book below the 16 pending uploads per agent. Preview
    // leaves the upload available, even after we check its matches.
    for batch in chains.chunks(5) {
        let (_books, mut w) = setup("reversal-chains");
        for (n, (dates, kept)) in batch.iter().enumerate() {
            let amount = format!("{}.00", 100 + n);
            let ids = paid_then_reversed(&mut w, &amount, dates);
            // One bank row for every date and direction the chain touches.
            let mut rows: Vec<(&str, bool)> = Vec::new();
            for (i, date) in dates.iter().enumerate() {
                if !rows.contains(&(*date, i % 2 == 1)) {
                    rows.push((*date, i % 2 == 1));
                }
            }
            // Two files with one sign each, then all rows together. Each
            // direction separately retains the original same-day void rule.
            for direction in [Some(false), Some(true), None] {
                let selected: Vec<_> = rows
                    .iter()
                    .copied()
                    .filter(|(_, inflow)| direction.is_none_or(|d| d == *inflow))
                    .collect();
                if selected.is_empty() {
                    continue;
                }
                let mut csv = String::from("Date,Description,Amount\n");
                for (date, money_in) in &selected {
                    let sign = if *money_in { "" } else { "-" };
                    // Dissimilar descriptions. Only date, side and amount match.
                    csv.push_str(&format!("{date},ACH 77,{sign}{amount}\n"));
                }
                let args = standard_csv(&mut w, csv.as_bytes());
                let p = preview(&mut w, &args);
                let mut any = false;
                for (r, (date, money_in)) in selected.iter().enumerate() {
                    let want: Vec<_> = (0..dates.len())
                        .filter(|i| direction.is_none() || kept.contains(i))
                        .filter(|&i| dates[i] == *date && (i % 2 == 1) == *money_in)
                        .map(|i| ("existing_posted".to_string(), Some(ids[i]), false))
                        .collect();
                    if direction.is_some() {
                        assert!(want.len() <= 1);
                    }
                    any |= !want.is_empty();
                    assert_eq!(flags(&p, r), want, "chain {dates:?}, row {r}: {p}");
                }
                assert_eq!(p["ready_to_import"], !any, "chain {dates:?}");
            }
        }
    }
}

#[test]
fn guard_a_reversed_payment_takes_one_row_and_keeps_the_match_windows() {
    let (_books, mut w) = setup("reversed-one-to-one");
    let ids = paid_then_reversed(&mut w, "500.00", &["2026-03-03", "2026-04-01"]);
    // Two like payments in the file, one booked: one match, one repeat. The
    // bank's dates differ from the books' by a day or two.
    let args = standard_csv(
        &mut w,
        b"Date,Description,Amount\n2026-03-04,Deposit to landlord,-500.00\n\
          2026-03-04,Deposit to landlord,-500.00\n\
          2026-04-03,RETURNED PAYMENT,500.00\n\
          2026-04-20,Payment returned by bank,500.00\n\
          2026-04-01,Payment,500.01\n",
    );
    let p = preview(&mut w, &args);
    let posted = |id: u64| ("existing_posted".to_string(), Some(id), false);
    assert_eq!(flags(&p, 0), [posted(ids[0])], "{p}");
    assert_eq!(flags(&p, 1), [("repeated_source_row".into(), None, false)]);
    assert_eq!(flags(&p, 2), [posted(ids[1])], "{p}");
    assert_eq!(flags(&p, 3), [], "19 days is too far: {p}");
    assert_eq!(flags(&p, 4), [], "another amount: {p}");
}

// ------------------------------------------------- review guards

/// What a refused import must leave alone: the journal, and the upload.
fn refused_whole(books: &Books, w: &mut Wire, args: Value) -> String {
    let before = books.journal_raw();
    let err = answer_of(&w.call("books.import_bank_csv", args)).unwrap_err();
    assert_eq!(books.journal_raw(), before, "a refused import wrote: {err}");
    err
}

fn preview(w: &mut Wire, args: &Value) -> Value {
    let mut args = args.clone();
    args.as_object_mut().unwrap().remove("preview_digest");
    answer_of(&w.call("books.preview_bank_csv", args)).unwrap()
}

/// Preview `args`, then import with that preview's digest.
fn reviewed(w: &mut Wire, args: &Value) -> Result<Value, String> {
    let p = preview(w, args);
    let mut args = args.clone();
    args["preview_digest"] = p["preview_digest"].clone();
    answer_of(&w.call("books.import_bank_csv", args))
}

fn flags(p: &Value, row: usize) -> Vec<(String, Option<u64>, bool)> {
    p["rows"][row]["flags"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|f| {
            assert!(
                f["how_to_resolve"].as_str().is_some_and(|s| !s.is_empty()),
                "{f}"
            );
            (
                f["code"].as_str().unwrap().to_string(),
                f["related_entry_id"].as_u64(),
                f["resolved"].as_bool().unwrap(),
            )
        })
        .collect()
}

fn coffee(w: &mut Wire, date: &str, desc: &str) -> u64 {
    draft_entry(w, date, desc, "1000", "credit", "6010", "4.50")
}

#[test]
fn guard_card_signs_are_asked_whatever_their_balance() {
    let (books, mut w) = setup("card-signs-balance");
    for (what, csv) in [
        (
            "balanced",
            "Date,Description,Amount\n2026-04-01,AWS,120.00\n2026-04-05,Card payment,-120.00\n",
        ),
        (
            "mostly negative",
            "Date,Description,Amount\n2026-04-01,AWS,120.00\n2026-04-05,Card payment,-100.00\n2026-04-06,Card payment,-20.00\n",
        ),
        (
            "all negative",
            "Date,Description,Amount\n2026-04-01,AWS,-120.00\n",
        ),
    ] {
        let mut args = standard_csv(&mut w, csv.as_bytes());
        args["bank_account_code"] = json!("2100");
        let p = preview(&mut w, &args);
        assert_eq!(p["ready_to_import"], false, "{what}: {p}");
        assert_eq!(
            p["file_flags"][0]["code"], "possible_inverted_card_signs",
            "{what}"
        );
        // A plain call, and one carrying the unanswered preview's digest.
        let err = refused_whole(&books, &mut w, args.clone());
        assert!(err.contains("positive_purchases=true"), "{err}");
        assert!(err.contains("positive_purchases=false"), "{err}");
        args["preview_digest"] = p["preview_digest"].clone();
        refused_whole(&books, &mut w, args);
    }
}

#[test]
fn guard_card_signs_answered_either_way_and_split_files_keep_their_direction() {
    let (_books, mut w) = setup("card-signs-answered");
    let csv = b"Date,Description,Amount\n2026-04-01,AWS,120.00\n2026-04-05,Card payment,-120.00\n";
    let mut args = standard_csv(&mut w, csv);
    args["bank_account_code"] = json!("2100");
    for (answer, sides) in [(false, ["debit", "credit"]), (true, ["credit", "debit"])] {
        args["positive_purchases"] = json!(answer);
        let p = preview(&mut w, &args);
        assert_eq!(p["ready_to_import"], true, "{p}");
        assert_eq!(p["rows"][0]["bank_side"], sides[0]);
        assert_eq!(p["rows"][1]["bank_side"], sides[1]);
    }
    let out = reviewed(&mut w, &args).unwrap();
    let aws = answer_of(&w.call(
        "books.get_entry",
        json!({"entry_id": out["imported"][0]["entry_id"]}),
    ))
    .unwrap();
    let card = aws["lines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l.to_string().contains("2100"))
        .unwrap();
    assert_eq!(card["side"], "credit", "a purchase owes more: {aws}");

    // Split columns say the direction themselves: a plain call still works.
    let mut split = standard_csv(
        &mut w,
        b"Date,Description,Money out,Money in\n2026-05-01,Hosting,30.00,\n2026-05-05,Payment,,30.00\n",
    );
    split["bank_account_code"] = json!("2100");
    let p = preview(&mut w, &split);
    assert_eq!(p["ready_to_import"], true, "{p}");
    assert_eq!(p["rows"][0]["bank_side"], "credit");
    assert_eq!(p["rows"][1]["bank_side"], "debit");
    assert_eq!(
        answer_of(&w.call("books.import_bank_csv", split)).unwrap()["count"],
        2
    );
}

#[test]
fn guard_a_category_choice_does_not_accept_a_match_that_appeared_since() {
    let (books, mut w) = setup("category-then-match");
    let mut args = standard_csv(
        &mut w,
        b"Date,Description,Amount\n2026-04-07,Coffee,-4.50\n2026-04-20,Paper,-9.00\n",
    );
    args["row_decisions"] =
        json!([{"source_row": 2, "action": "import", "offset_account_code": "6030"}]);
    assert_eq!(preview(&mut w, &args)["ready_to_import"], true);

    let first = coffee(&mut w, "2026-04-07", "Coffee");
    let p = preview(&mut w, &args);
    assert_eq!(p["ready_to_import"], false, "{p}");
    assert_eq!(
        flags(&p, 0),
        [("existing_draft".to_string(), Some(first), false)]
    );
    assert!(
        p["rows"][0]["flags"][0]["how_to_resolve"]
            .as_str()
            .unwrap()
            .contains("accept_entry_ids")
    );
    assert!(p["rows"][1].get("flags").is_none(), "{p}");
    args["preview_digest"] = p["preview_digest"].clone();
    let err = refused_whole(&books, &mut w, args.clone());
    assert!(err.contains(&format!("#{first}")), "{err}");

    // Accepted by name, it is kept. Then a second one, less close, appears.
    args["row_decisions"][0]["accept_entry_ids"] = json!([first]);
    assert_eq!(preview(&mut w, &args)["ready_to_import"], true);
    let second = coffee(&mut w, "2026-04-09", "Coffee shop");
    let p = preview(&mut w, &args);
    assert_eq!(
        flags(&p, 0),
        [
            ("existing_draft".to_string(), Some(first), true),
            ("existing_draft".to_string(), Some(second), false),
        ],
        "{p}"
    );
    args["preview_digest"] = p["preview_digest"].clone();
    refused_whole(&books, &mut w, args.clone());

    args["row_decisions"][0]["accept_entry_ids"] = json!([second, first, first]);
    assert_eq!(reviewed(&mut w, &args).unwrap()["count"], 2);
}

#[test]
fn guard_accepting_the_wrong_entry_resolves_nothing() {
    let (books, mut w) = setup("accept-wrong");
    let match_id = coffee(&mut w, "2026-04-07", "Coffee");
    let other = coffee(&mut w, "2026-06-07", "Coffee");
    let mut args = standard_csv(
        &mut w,
        b"Date,Description,Amount\n2026-04-07,Coffee,-4.50\n",
    );
    for ids in [json!([other]), json!([match_id, 9999])] {
        args["row_decisions"] =
            json!([{"source_row": 2, "action": "import", "accept_entry_ids": ids}]);
        let p = preview(&mut w, &args);
        assert_eq!(p["ready_to_import"], false, "{p}");
        assert!(
            flags(&p, 0)
                .iter()
                .any(|f| f.0 == "accepted_entry_not_matched" && !f.2),
            "{p}"
        );
        let mut call = args.clone();
        call["preview_digest"] = p["preview_digest"].clone();
        refused_whole(&books, &mut w, call);
    }
    // Skip needs no ids, and takes none.
    args["row_decisions"] =
        json!([{"source_row": 2, "action": "skip", "accept_entry_ids": [match_id]}]);
    let err = answer_of(&w.call("books.preview_bank_csv", args.clone())).unwrap_err();
    assert!(err.contains("accept_entry_ids"), "{err}");
    args["row_decisions"] = json!([{"source_row": 2, "action": "skip"}]);
    assert_eq!(preview(&mut w, &args)["ready_to_import"], true);
}

#[test]
fn guard_an_opposite_side_match_is_accepted_by_name_too() {
    let (_books, mut w) = setup("opposite-accept");
    let refund = draft_entry(
        &mut w,
        "2026-04-07",
        "Coffee",
        "1000",
        "debit",
        "6010",
        "4.50",
    );
    let mut args = standard_csv(
        &mut w,
        b"Date,Description,Amount\n2026-04-07,Coffee,-4.50\n",
    );
    args["row_decisions"] = json!([{"source_row": 2, "action": "import"}]);
    let p = preview(&mut w, &args);
    assert_eq!(
        flags(&p, 0),
        [(
            "opposite_direction_overlap".to_string(),
            Some(refund),
            false
        )]
    );
    args["row_decisions"][0]["accept_entry_ids"] = json!([refund]);
    assert_eq!(reviewed(&mut w, &args).unwrap()["count"], 1);
}

#[test]
fn guard_identical_rows_answer_for_every_match_between_them() {
    let (_books, mut w) = setup("repeat-and-matches");
    let a = coffee(&mut w, "2026-04-07", "Coffee");
    let b = coffee(&mut w, "2026-04-07", "Coffee");
    let mut args = standard_csv(
        &mut w,
        b"Date,Description,Amount\n2026-04-07,Coffee,-4.50\n2026-04-07,Coffee,-4.50\n",
    );
    args["row_decisions"] = json!([
        {"source_row": 2, "action": "import", "accept_entry_ids": [a]},
        {"source_row": 3, "action": "skip"},
    ]);
    let p = preview(&mut w, &args);
    assert_eq!(p["ready_to_import"], true, "{p}");
    assert_eq!(flags(&p, 1)[0], ("existing_draft".into(), Some(b), true));

    // A third one shows on the kept row, not only on the skipped one.
    let c = coffee(&mut w, "2026-04-07", "Coffee");
    let p = preview(&mut w, &args);
    assert_eq!(p["ready_to_import"], false, "{p}");
    assert!(flags(&p, 0).contains(&("existing_draft".into(), Some(c), false)));
}

#[test]
fn guard_the_match_window_is_three_days_or_ten_for_the_same_description() {
    let (_books, mut w) = setup("match-window");
    let mut args = standard_csv(
        &mut w,
        b"Date,Description,Amount\n2026-04-15,Coffee,-4.50\n",
    );
    for (date, desc) in [
        ("2026-04-04", "Coffee"),      // 11 days: too far
        ("2026-04-11", "Coffee shop"), // 4 days, only similar
        ("2026-04-14", "Stationery"),  // 1 day, unlike
    ] {
        coffee(&mut w, date, desc);
    }
    draft_entry(
        &mut w,
        "2026-04-10",
        "Coffee",
        "1000",
        "credit",
        "6010",
        "4.51",
    );
    let p = preview(&mut w, &args);
    assert_eq!(p["ready_to_import"], true, "{p}");
    let note = p["matching_note"].as_str().unwrap();
    assert!(note.contains("within 3 days") && note.contains("within 10 days"));

    let early = coffee(&mut w, "2026-04-05", "Bank import — COFFEE");
    let late = coffee(&mut w, "2026-04-25", "Coffee");
    let near = coffee(&mut w, "2026-04-18", "Corner coffee");
    let p = preview(&mut w, &args);
    let ids: Vec<_> = flags(&p, 0).into_iter().map(|f| f.1.unwrap()).collect();
    assert_eq!(ids, [near, early, late], "closest first, all shown: {p}");
    args["row_decisions"] =
        json!([{"source_row": 2, "action": "import", "accept_entry_ids": [near]}]);
    assert_eq!(preview(&mut w, &args)["ready_to_import"], false);
}

#[test]
fn guard_last_weeks_charge_in_the_same_file_is_not_this_weeks_match() {
    let (_books, mut w) = setup("weekly-charge");
    let week1 = coffee(&mut w, "2026-04-01", "Cleaning");
    let args = standard_csv(
        &mut w,
        b"Date,Description,Amount\n2026-04-01,Cleaning,-4.50\n2026-04-08,Cleaning,-4.50\n",
    );
    let p = preview(&mut w, &args);
    assert_eq!(
        flags(&p, 0),
        [("existing_draft".to_string(), Some(week1), false)]
    );
    assert!(p["rows"][1].get("flags").is_none(), "{p}");
}

#[test]
fn guard_many_matches_are_listed_in_parts_and_all_need_an_answer() {
    let (_books, mut w) = setup("many-matches");
    let ids: Vec<u64> = (0..12)
        .map(|i| coffee(&mut w, "2026-04-07", &format!("Till {i}")))
        .collect();
    let mut args = standard_csv(
        &mut w,
        b"Date,Description,Amount\n2026-04-07,Coffee,-4.50\n",
    );
    let p = preview(&mut w, &args);
    let found = flags(&p, 0);
    assert_eq!(found.len(), 11, "ten, and the count of the rest: {p}");
    assert_eq!(found[10].0, "more_matches");
    args["row_decisions"] =
        json!([{"source_row": 2, "action": "import", "accept_entry_ids": ids[..10]}]);
    let p = preview(&mut w, &args);
    assert_eq!(p["summary"]["unresolved_count"], 2, "{p}");
    args["row_decisions"][0]["accept_entry_ids"] = json!(ids);
    assert_eq!(preview(&mut w, &args)["ready_to_import"], true);
}

#[test]
fn guard_the_source_is_this_very_file_filed_as_an_import_source() {
    let (books, mut w) = setup("source-bytes");
    let csv = b"Date,Description,Amount\n2026-04-07,Coffee,-4.50\n";
    let file = |w: &mut Wire, category: &str, bytes: &[u8]| {
        let up = w.upload(bytes, "april.csv", "text/csv", "document");
        answer_of(&w.call(
            "books.file_document",
            json!({"category": category, "upload_id": up}),
        ))
        .unwrap()["attachment_id"]
            .as_u64()
            .unwrap()
    };
    let mut args = standard_csv(&mut w, csv);
    let refused = |w: &mut Wire, args: &mut Value, id: u64, why: &str| {
        args["source_attachment_id"] = json!(id);
        let err = answer_of(&w.call("books.preview_bank_csv", args.clone())).unwrap_err();
        assert!(err.contains(why), "{err}");
        let err = refused_whole(&books, w, args.clone());
        assert!(err.contains(why), "{err}");
    };
    // The same rows to a reader, another file by its bytes.
    let crlf = file(
        &mut w,
        "import_source",
        b"Date,Description,Amount\r\n2026-04-07,Coffee,-4.50\r\n",
    );
    refused(&mut w, &mut args, crlf, "SHA-256");
    refused(&mut w, &mut args, 9999, "unknown attachment");
    // These bytes, first as a statement, then as a source since withdrawn.
    for (category, why) in [("statement", "import_source"), ("import_source", "")] {
        let id = file(&mut w, category, csv);
        if !why.is_empty() {
            refused(&mut w, &mut args, id, why);
        }
        answer_of(&w.call(
            "books.withdraw_attachment",
            json!({"attachment_id": id, "reason": "filed wrongly"}),
        ))
        .unwrap();
        refused(&mut w, &mut args, id, "withdrawn");
    }
    // Every refusal left the upload for this call.
    let right = file(&mut w, "import_source", csv);
    args["source_attachment_id"] = json!(right);
    let out = answer_of(&w.call("books.import_bank_csv", args)).unwrap();
    assert_eq!(out["count"], 1);
    assert_eq!(out["source_linked"], true);
}

#[test]
fn physical_lines_limit_a_skip_to_one_purchase_in_a_cr_only_statement() {
    let (books, mut w) = setup("separate-rows");
    let mut args = standard_csv(
        &mut w,
        b"Date,Description,Amount\r2026-03-01,Paper,-10.00\r2026-03-01,Ink,-40.00\r",
    );
    let before = books.journal_raw();
    let p = preview(&mut w, &args);
    assert_eq!(p["rows"][0]["source_row"], 2);
    assert_eq!(p["rows"][1]["source_row"], 3);
    args["row_decisions"] = json!([{"source_row":2,"action":"skip"}]);
    let p = preview(&mut w, &args);
    assert_eq!(p["summary"]["source_money_out_total"], "50.00");
    assert_eq!(p["summary"]["money_out_total"], "40.00");
    assert_eq!(books.journal_raw(), before);
    let result = reviewed(&mut w, &args).unwrap();
    assert_eq!(result["money_out_total"], "40.00");
}

// ------------------------------------------------- paged previews
//
// A statement of many rows is reviewed 25 rows at a time. The plan, its
// totals, flags and digest are of the whole file on every page; only the
// last page of the unfiltered review hands out preview_digest.

const PAGE: usize = 25;

fn big_csv(rows: usize) -> String {
    let mut s = String::from("Date,Description,Amount\n");
    for i in 1..=rows {
        s += &format!("2026-04-{:02},Vendor {i:03},-{}.00\n", 1 + i % 28, 10 + i);
    }
    s
}

/// 60 rows, whose second to last (line 60) matches a draft already booked.
fn paged_setup(tag: &str) -> (Books, Wire, String, u64) {
    let (books, mut w) = setup(tag);
    let up = w.upload(big_csv(60).as_bytes(), "big.csv", "text/csv", "import");
    let draft = draft_entry(
        &mut w,
        "2026-04-02",
        "Bank import — Vendor 059",
        "1000",
        "credit",
        "6000",
        "69.00",
    );
    (books, w, up, draft)
}

fn base(up: &str) -> Value {
    json!({"upload_id": up, "bank_account_code": "1000", "default_offset_code": "6000"})
}

fn with(args: &Value, extra: Value) -> Value {
    let mut a = args.clone();
    for (k, v) in extra.as_object().unwrap() {
        a[k] = v.clone();
    }
    a
}

fn page(w: &mut Wire, args: &Value) -> Result<Value, String> {
    answer_of(&w.call("books.preview_bank_csv", args.clone()))
}

fn rows_of(p: &Value) -> Vec<u64> {
    p["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["source_row"].as_u64().unwrap())
        .collect()
}

fn cursor(p: &Value) -> String {
    p["page"]["next_cursor"].as_str().unwrap().to_string()
}

fn step_tools(p: &Value) -> Vec<String> {
    p["next_steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s["tool"].as_str().map(String::from))
        .collect()
}

fn first_step(p: &Value, tool: &str) -> Value {
    p["next_steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["tool"] == tool)
        .unwrap_or_else(|| panic!("no {tool} step in {}", p["next_steps"]))["args"]
        .clone()
}

#[test]
fn paged_every_row_once_with_whole_plan_totals_and_a_late_flag_on_the_last_page() {
    let (books, mut w, up, draft) = paged_setup("paged-walk");
    let before = books.journal_raw();
    let args = base(&up);

    let p1 = page(&mut w, &args).unwrap();
    // Measured: the first page of ordinary data stays well under 25 KB.
    let structured = serde_json::to_string(&p1).unwrap().len();
    eprintln!(
        "first page: {structured} bytes structured, {} rows",
        p1["rows"].as_array().unwrap().len()
    );
    assert!(structured < 25_000, "{structured} bytes");
    assert_eq!(rows_of(&p1), (2..2 + PAGE as u64).collect::<Vec<_>>());
    assert_eq!(p1["page"]["matching_rows"], 60);
    assert_eq!(p1["page"]["view"], "all_rows");
    // Not the last page: no digest, never ready.
    assert!(p1.get("preview_digest").is_none(), "{p1}");
    assert_eq!(p1["ready_to_import"], false);
    // Whole-plan counts and totals are on every page.
    assert_eq!(p1["summary"]["total_rows"], 60);
    assert_eq!(p1["summary"]["unresolved_count"], 1);
    assert_eq!(p1["summary"]["source_money_out_total"], "2430.00");
    assert_eq!(p1["summary"]["money_out_total"], "2430.00");
    assert_eq!(p1["summary"]["overlap_count"], 1);

    let p2 = page(&mut w, &with(&args, json!({"cursor": cursor(&p1)}))).unwrap();
    assert_eq!(rows_of(&p2), (27..27 + PAGE as u64).collect::<Vec<_>>());
    assert!(p2.get("preview_digest").is_none());
    assert_eq!(p2["summary"], p1["summary"]);

    let p3 = page(&mut w, &with(&args, json!({"cursor": cursor(&p2)}))).unwrap();
    assert_eq!(rows_of(&p3), (52..=61).collect::<Vec<_>>());
    assert_eq!(p3["summary"], p1["summary"]);
    assert!(p3["page"].get("next_cursor").is_none());
    // The late match is only on the last page, and the digest is kept with it
    // although a flag is unresolved.
    let late = p3["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["source_row"] == 60)
        .unwrap();
    assert_eq!(late["flags"][0]["code"], "existing_draft");
    assert_eq!(late["flags"][0]["related_entry_id"], draft);
    assert_eq!(p3["ready_to_import"], false);
    assert!(p3["preview_digest"].as_str().is_some_and(|d| d.len() == 64));
    // The cursors never carry the digest.
    for c in [cursor(&p1), cursor(&p2)] {
        assert!(!c.contains(p3["preview_digest"].as_str().unwrap()), "{c}");
        assert!(c.len() < 80, "{c}");
    }
    // Paging wrote nothing and the upload is still there.
    assert_eq!(books.journal_raw(), before);
    page(&mut w, &args).unwrap();
}

#[test]
fn paged_unresolved_only_lists_every_unresolved_row_and_never_hands_out_a_digest() {
    let (_books, mut w, up, draft) = paged_setup("paged-unresolved");
    let args = with(&base(&up), json!({"unresolved_only": true}));
    let p = page(&mut w, &args).unwrap();
    assert_eq!(rows_of(&p), vec![60]);
    assert_eq!(p["rows"][0]["flags"][0]["related_entry_id"], draft);
    assert_eq!(p["page"]["matching_rows"], 1);
    assert_eq!(p["page"]["view"], "unresolved_only");
    assert!(p.get("preview_digest").is_none(), "{p}");
    assert_eq!(p["ready_to_import"], false);
    assert_eq!(p["summary"]["total_rows"], 60);
    assert_eq!(p["summary"]["unresolved_count"], 1);
    // The way forward is the full review, never an import.
    let tools = step_tools(&p);
    assert!(!tools.contains(&"books.import_bank_csv".to_string()), "{p}");
    let again = first_step(&p, "books.preview_bank_csv");
    assert!(again.get("unresolved_only").is_none(), "{again}");
    assert!(again.get("cursor").is_none(), "{again}");

    // Answered, the view is empty and still shows the whole plan.
    let decided = with(
        &args,
        json!({"row_decisions": [{"source_row": 60, "action": "skip"}]}),
    );
    let p = page(&mut w, &decided).unwrap();
    assert_eq!(p["page"]["matching_rows"], 0);
    assert!(p["rows"].as_array().unwrap().is_empty());
    assert!(p.get("preview_digest").is_none());
    assert_eq!(p["summary"]["unresolved_count"], 0);
    assert_eq!(p["summary"]["skip_count"], 1);

    // A small file asked unresolved-only is a filtered view too.
    let small = w.upload(big_csv(3).as_bytes(), "s.csv", "text/csv", "import");
    let p = page(
        &mut w,
        &with(&base(&small), json!({"unresolved_only": true})),
    )
    .unwrap();
    assert!(p.get("preview_digest").is_none(), "{p}");
    assert_eq!(p["ready_to_import"], false);
}

#[test]
fn paged_unresolved_only_pages_through_many_unresolved_rows() {
    let (_books, mut w) = setup("paged-many-unresolved");
    // 30 rows all matching booked drafts.
    for i in 1..=30 {
        coffee(
            &mut w,
            "2026-04-02",
            &format!("Bank import — Vendor {i:03}"),
        );
    }
    let mut csv = String::from("Date,Description,Amount\n");
    for i in 1..=30 {
        csv += &format!("2026-04-02,Vendor {i:03},-4.50\n");
    }
    let up = w.upload(csv.as_bytes(), "m.csv", "text/csv", "import");
    let args = with(&base(&up), json!({"unresolved_only": true}));
    let p1 = page(&mut w, &args).unwrap();
    assert_eq!(p1["rows"].as_array().unwrap().len(), PAGE);
    assert_eq!(p1["page"]["matching_rows"], 30);
    let p2 = page(&mut w, &with(&args, json!({"cursor": cursor(&p1)}))).unwrap();
    assert_eq!(rows_of(&p2), (27..=31).collect::<Vec<_>>());
    // Its next step keeps the filter and takes the next cursor.
    let next = first_step(&p1, "books.preview_bank_csv");
    assert_eq!(next["unresolved_only"], true);
    assert_eq!(next["cursor"], cursor(&p1));
    assert!(!step_tools(&p1).contains(&"books.import_bank_csv".to_string()));
}

#[test]
fn paged_stale_cursors_are_refused_whatever_changed() {
    let (_books, mut w, up, _draft) = paged_setup("paged-stale");
    let args = base(&up);
    let c = cursor(&page(&mut w, &args).unwrap());
    let go = |w: &mut Wire, a: Value| page(w, &with(&a, json!({"cursor": c}))).unwrap_err();

    // The same cursor works unchanged.
    page(&mut w, &with(&args, json!({"cursor": c}))).unwrap();

    // Rules, decisions, mapping, other bytes, another account.
    for changed in [
        with(&args, json!({"rules": {"vendor 0": "6010"}})),
        with(
            &args,
            json!({"row_decisions": [{"source_row": 2, "action": "skip"}]}),
        ),
        with(&args, json!({"date_order": "day_first"})),
        with(&args, json!({"default_offset_code": "6010"})),
    ] {
        let err = go(&mut w, changed.clone());
        assert!(err.contains("stale_preview"), "{changed}: {err}");
    }
    let other = w.upload(big_csv(61).as_bytes(), "o.csv", "text/csv", "import");
    let err = go(&mut w, base(&other));
    assert!(err.contains("stale_preview"), "{err}");

    // The books moved on.
    draft_entry(
        &mut w,
        "2026-04-20",
        "Unrelated",
        "1000",
        "credit",
        "6000",
        "9.00",
    );
    let err = go(&mut w, args.clone());
    assert!(err.contains("stale_preview"), "{err}");
}

#[test]
fn paged_switched_and_malformed_cursors_are_refused() {
    let (_books, mut w, up, _draft) = paged_setup("paged-switched");
    let args = base(&up);
    let c = cursor(&page(&mut w, &args).unwrap());

    // An unfiltered cursor does not open the filtered view, nor the reverse.
    let err = page(
        &mut w,
        &with(&args, json!({"cursor": c, "unresolved_only": true})),
    )
    .unwrap_err();
    assert!(err.contains("stale_preview"), "{err}");
    let many = {
        // 30 matched rows make a filtered cursor.
        for i in 1..=30 {
            coffee(&mut w, "2026-04-02", &format!("Bank import — Item {i:03}"));
        }
        let mut csv = String::from("Date,Description,Amount\n");
        for i in 1..=30 {
            csv += &format!("2026-04-02,Item {i:03},-4.50\n");
        }
        w.upload(csv.as_bytes(), "m.csv", "text/csv", "import")
    };
    let f = with(&base(&many), json!({"unresolved_only": true}));
    let fc = cursor(&page(&mut w, &f).unwrap());
    let err = page(&mut w, &with(&base(&many), json!({"cursor": fc}))).unwrap_err();
    assert!(err.contains("stale_preview"), "{err}");

    // Edited, truncated or invented cursors.
    let parts: Vec<&str> = c.split('.').collect();
    assert_eq!(parts.len(), 3, "{c}");
    let forged = [
        String::new(),
        "junk".to_string(),
        "25".to_string(),
        "25.a".to_string(),
        "-25.a.00".to_string(),
        "25.x.00".to_string(),
        format!("50.{}.{}", parts[1], parts[2]),
        format!("{}.{}.{}", parts[0], parts[1], "0".repeat(parts[2].len())),
        format!("99999999999999999999999999.{}.{}", parts[1], parts[2]),
        format!("{c}.extra"),
    ];
    for bad in forged {
        let err = page(&mut w, &with(&args, json!({"cursor": bad}))).unwrap_err();
        assert!(err.to_lowercase().contains("cursor"), "{bad:?}: {err}");
    }
}

#[test]
fn paged_review_to_a_matched_import_reads_back_and_keeps_upload_and_journal() {
    let (books, mut w, up, draft) = paged_setup("paged-import");
    let before = books.journal_raw();
    let decided = with(
        &base(&up),
        json!({"row_decisions": [{"source_row": 60, "action": "import", "accept_entry_ids": [draft]}]}),
    );
    // Walk every page; only the last carries the digest and the way to import.
    let mut p = page(&mut w, &decided).unwrap();
    let mut seen = rows_of(&p);
    let mut pages = 1;
    while p["page"].get("next_cursor").is_some() {
        assert!(p.get("preview_digest").is_none());
        assert_eq!(p["ready_to_import"], false);
        let tools = step_tools(&p);
        assert!(!tools.contains(&"books.import_bank_csv".to_string()), "{p}");
        let next = first_step(&p, "books.preview_bank_csv");
        assert_eq!(next["cursor"], cursor(&p));
        p = page(&mut w, &next).unwrap();
        seen.extend(rows_of(&p));
        pages += 1;
    }
    assert_eq!(pages, 3);
    assert_eq!(seen, (2..=61).collect::<Vec<_>>());
    assert_eq!(books.journal_raw(), before, "previews write nothing");
    assert_eq!(p["summary"]["unresolved_count"], 0);
    assert_eq!(p["ready_to_import"], true);
    let digest = p["preview_digest"].as_str().unwrap().to_string();

    // Its import step carries no preview-only argument.
    let mut imp = first_step(&p, "books.import_bank_csv");
    assert_eq!(imp["preview_digest"], digest);
    assert!(
        imp.get("cursor").is_none() && imp.get("unresolved_only").is_none(),
        "{imp}"
    );
    // The same digest is the one an unpaged, direct review would give.
    imp["request_key"] = json!("paged-import-0001");
    let done = answer_of(&w.call("books.import_bank_csv", imp)).unwrap();
    assert_eq!(done["count"], 60);
    assert_eq!(done["money_out_total"], "2430.00");
    assert_eq!(done["preview_digest"], digest);
    let ids: Vec<u64> = done["imported"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["entry_id"].as_u64().unwrap())
        .collect();
    assert_eq!(ids.len(), 60);
    let rows: Vec<u64> = done["imported"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["source_row"].as_u64().unwrap())
        .collect();
    assert_eq!(rows, (2..=61).collect::<Vec<_>>());
    // Read one back.
    let e = answer_of(&w.call("books.get_entry", json!({"entry_id": ids[58]}))).unwrap();
    assert!(e.to_string().contains("Vendor 059"), "{e}");
    // The consumed upload is gone.
    assert!(page(&mut w, &base(&up)).is_err());
    // The import is refused with preview-only arguments.
    let mut bad = base(&up);
    bad["cursor"] = json!("25.a.00");
    let err = answer_of(&w.call("books.import_bank_csv", bad)).unwrap_err();
    assert!(err.contains("cursor"), "{err}");
}

#[test]
fn paged_a_small_preview_is_exactly_what_it_was() {
    let (_books, mut w) = setup("paged-small");
    for rows in [3, PAGE] {
        let up = w.upload(big_csv(rows).as_bytes(), "s.csv", "text/csv", "import");
        let p = page(&mut w, &base(&up)).unwrap();
        assert!(p.get("page").is_none(), "{rows}: {}", p["page"]);
        assert_eq!(p["rows"].as_array().unwrap().len(), rows);
        assert_eq!(p["ready_to_import"], true);
        assert!(p["preview_digest"].as_str().is_some());
        let imp = first_step(&p, "books.import_bank_csv");
        assert!(imp.get("cursor").is_none() && imp.get("unresolved_only").is_none());
    }
    // One more row is a paged preview.
    let up = w.upload(big_csv(PAGE + 1).as_bytes(), "s.csv", "text/csv", "import");
    let p = page(&mut w, &base(&up)).unwrap();
    assert_eq!(p["page"]["matching_rows"], PAGE + 1);
    // A cursor on a preview that was never paged is refused.
    let err = page(
        &mut w,
        &with(
            &base(&up),
            json!({"cursor": cursor(&p), "date_order": "day_first"}),
        ),
    )
    .unwrap_err();
    assert!(err.contains("stale_preview"), "{err}");
}

#[test]
fn paged_masked_values_stay_masked_on_every_page_and_in_next_steps() {
    let (_books, mut w) = setup("paged-privacy");
    let mut csv = big_csv(40);
    csv = csv.replace("Vendor 030", "ACH 123-45-6789 payroll");
    let up = w.upload(csv.as_bytes(), "t.csv", "text/csv", "import");
    let args = with(&base(&up), json!({"rules": {"123-45-6789": "6020"}}));
    let p1 = page(&mut w, &args).unwrap();
    let p2 = page(&mut w, &with(&args, json!({"cursor": cursor(&p1)}))).unwrap();
    for p in [&p1, &p2] {
        let text = serde_json::to_string(p).unwrap();
        assert!(!text.contains("123-45-6789"), "{text}");
        assert_eq!(p["masked_count"], 1);
        assert!(
            p["masked_note"]
                .as_str()
                .is_some_and(|n| n.contains("masked"))
        );
    }
    // The rule that names the tax id is left out of the next step.
    let next = first_step(&p1, "books.preview_bank_csv");
    assert!(next.get("rules").is_none(), "{next}");
    assert!(next["cursor"].is_string());
    let last = first_step(&p2, "books.import_bank_csv");
    assert!(
        last.get("rules").is_none() && last.get("cursor").is_none(),
        "{last}"
    );
}

#[test]
fn a_missing_digest_on_a_partial_preview_does_not_request_a_legacy_import() {
    let (books, mut w) = setup("paged-direct");
    let mut args = standard_csv(&mut w, big_csv(PAGE + 1).as_bytes());
    let head = books.journal_raw();
    let first = preview(&mut w, &args);
    assert_eq!(first["ready_to_import"], false);
    assert!(first["preview_digest"].is_null());
    // An assistant copying the digest from an incomplete response
    // should get back to review without consuming the statement.
    for attempt in [args.clone(), with(&args, json!({"preview_digest": null}))] {
        let msg = answer_of(&w.call("books.import_bank_csv", attempt)).unwrap_err();
        assert!(
            msg.contains("preview_digest") && msg.contains("books.preview_bank_csv"),
            "{msg}"
        );
        assert_eq!(books.journal_raw(), head);
    }
    let last = page(&mut w, &with(&args, json!({"cursor":cursor(&first)}))).unwrap();
    assert_eq!(last["ready_to_import"], true);
    args["preview_digest"] = last["preview_digest"].clone();
    let result = answer_of(&w.call("books.import_bank_csv", args)).unwrap();
    assert_eq!(result["money_out_total"], "611.00");
}

#[test]
fn masked_statements_keep_the_whole_count_and_the_current_pages_details() {
    let (_books, mut w) = setup("paged-masks");
    let csv = big_csv(55).replace("Vendor", "Vendor 000-00-0000");
    let args = standard_csv(&mut w, csv.as_bytes());
    let mut all = Vec::new();
    let mut p = preview(&mut w, &args);
    loop {
        let text = serde_json::to_string(&p).unwrap();
        assert!(!text.contains("000-00-0000"));
        assert_eq!(p["masked_count"], 55);
        let locations: Vec<_> = p["masked"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["row"].as_u64().unwrap())
            .collect();
        assert_eq!(locations, rows_of(&p));
        assert!(p["masked_note"].as_str().unwrap().contains("page"));
        all.extend(locations);
        let Some(next) = p["page"]["next_cursor"].as_str() else {
            break;
        };
        p = page(&mut w, &with(&args, json!({"cursor":next}))).unwrap();
    }
    assert_eq!(all, (2..=56).collect::<Vec<_>>());
}

#[test]
fn continuing_a_review_checks_every_option_and_other_sessions_writes() {
    let (books, mut reader) = setup("page-session");
    let mut peer = books.session("peer");
    let args = standard_csv(&mut reader, big_csv(54).as_bytes());
    let before = books.journal_raw();
    let first = page(&mut reader, &args).unwrap();
    let next = with(&args, json!({"cursor":cursor(&first)}));
    let warm = page(&mut reader, &next).unwrap();
    let fresh = page(&mut peer, &next).unwrap();
    for key in [
        "summary",
        "page",
        "rows",
        "mapping",
        "file_flags",
        "ready_to_import",
    ] {
        assert_eq!(warm[key], fresh[key], "{key}");
    }
    for change in [
        json!({"row_decisions":[{"source_row":35,"action":"skip"}]}),
        json!({"rules":{"vendor":"6010"}}),
        json!({"positive_purchases":true}),
        json!({"columns":{"date":"Date","description":"Description","amount":"Amount"}}),
        json!({"default_offset_code":"6000"}),
    ] {
        assert_ne!(with(&next, change.clone()), next);
        assert_eq!(page(&mut reader, &next).unwrap()["rows"], warm["rows"]);
        let error = page(&mut reader, &with(&next, change)).unwrap_err();
        assert!(error.contains("stale_preview"), "{error}");
    }
    assert_eq!(books.journal_raw(), before);
    page(&mut reader, &next).unwrap();
    draft_entry(
        &mut peer,
        "2026-04-02",
        "Bank import — Vendor 029",
        "1000",
        "credit",
        "6000",
        "39.00",
    );
    let after = books.journal_raw();
    assert!(
        page(&mut reader, &next)
            .unwrap_err()
            .contains("stale_preview")
    );
    let changed = page(&mut reader, &args).unwrap();
    assert_eq!(changed["summary"]["unresolved_count"], 1);
    assert_eq!(books.journal_raw(), after);
}

#[test]
fn a_saved_page_cannot_outlive_the_upload() {
    let (books, mut reader) = setup("page-expire");
    let mut writer = books.session("writer");
    let args = standard_csv(&mut reader, big_csv(PAGE + 1).as_bytes());
    let first = page(&mut reader, &args).unwrap();
    let next = with(&args, json!({"cursor":cursor(&first)}));
    let last = page(&mut writer, &next).unwrap();
    let import = with(&args, json!({"preview_digest":last["preview_digest"]}));
    let result = answer_of(&writer.call("books.import_bank_csv", import)).unwrap();
    assert_eq!(result["count"], PAGE + 1);
    let before = books.journal_raw();
    let message = page(&mut reader, &next).unwrap_err();
    assert!(message.contains("upload"), "{message}");
    assert_eq!(books.journal_raw(), before);
}

#[test]
fn nonstandard_headings_never_turn_an_incoming_amount_and_blank_memo_into_a_purchase() {
    let (books, mut w) = setup("signed-with-extra-column");
    let file = b"Date,Description,Amount,Memo\n2026-04-01,Sale,75.00,\n";
    let upload = w.upload(file, "sales.csv", "text/csv", "import");
    let mut args = json!({
        "upload_id": upload,
        "bank_account_code": "1000",
        "default_offset_code": "4000",
    });
    let before = books.journal_raw();
    for tool in ["books.import_bank_csv", "books.preview_bank_csv"] {
        let msg = answer_of(&w.call(tool, args.clone())).unwrap_err();
        assert!(
            msg.contains("columns")
                && msg.contains("books.preview_bank_csv")
                && msg.contains("Memo"),
            "{msg}"
        );
        assert_eq!(books.journal_raw(), before);
    }
    args["columns"] = json!({"date":"Date","description":"Description","amount":"Amount"});
    let preview = answer_of(&w.call("books.preview_bank_csv", args.clone())).unwrap();
    assert_eq!(preview["rows"][0]["bank_side"], "debit");
    assert_eq!(preview["summary"]["net_total"], "75.00");
    assert_eq!(books.journal_raw(), before);
    args["preview_digest"] = preview["preview_digest"].clone();
    let imported = answer_of(&w.call("books.import_bank_csv", args)).unwrap();
    assert_eq!(imported["money_in_total"], "75.00");
    assert_eq!(imported["count"], 1);
    let entry = answer_of(&w.call(
        "books.get_entry",
        json!({"entry_id":imported["imported"][0]["entry_id"]}),
    ))
    .unwrap();
    assert_eq!(entry["status"], "draft");
    assert_eq!(entry["lines"][0]["code"], "1000");
    assert_eq!(entry["lines"][0]["side"], "debit");
    assert_eq!(entry["lines"][0]["amount"], "75.00");
    assert_eq!(entry["lines"][1]["code"], "4000");
    assert_eq!(entry["lines"][1]["side"], "credit");
    assert_eq!(entry["lines"][1]["amount"], "75.00");
}

#[test]
fn a_split_with_two_possible_directions_needs_a_mapping_even_on_a_direct_call() {
    for (header, out, incoming, net) in [
        // Intuit's example labels the money-out column Credit.
        (
            "Date,Description,Credit,Debit\n",
            "Credit",
            "Debit",
            "-75.00",
        ),
        // The same labels in the bank's perspective give the opposite answer.
        (
            "Date,Description,Credit,Debit\n",
            "Debit",
            "Credit",
            "75.00",
        ),
        (
            "Date,Description,Debit,Credit\n",
            "Debit",
            "Credit",
            "-75.00",
        ),
        ("", "4", "3", "75.00"),
    ] {
        let (books, mut w) = setup("ambiguous-split");
        let csv = format!("{header}2026-04-01,Transfer,75.00,\n");
        let mut args = standard_csv(&mut w, csv.as_bytes());
        let before = books.journal_raw();
        let p = preview(&mut w, &args);
        assert_eq!(p["ready_to_import"], false, "{header:?}");
        assert_eq!(p["file_flags"][0]["code"], "confirm_split_columns");
        for attempt in [
            args.clone(),
            with(&args, json!({"preview_digest":p["preview_digest"]})),
        ] {
            let msg = refused_whole(&books, &mut w, attempt);
            assert!(
                msg.contains("money_out") && msg.contains("money_in"),
                "{msg}"
            );
        }
        assert_eq!(books.journal_raw(), before);
        args["columns"] = json!({"has_header":!header.is_empty(), "date":"1","description":"2","money_out":out,"money_in":incoming});
        let result = reviewed(&mut w, &args).unwrap();
        assert_eq!(result["net_total"], net);
        assert_eq!(result["imported"][0]["amount"], net);
    }
}
