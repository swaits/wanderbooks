//! Audits and attestations over the wire (plan P8; BS-ledger-13, D-9):
//! a deterministic run and workpaper, claims weighed against the bar when
//! asked, the CPA package that waits for a counted audit, and books that
//! have not declared `audits`.
//!
//! Expected behavior comes from `docs/mcp-interface.md` ("Tools — audit
//! and attestations") and BS-ledger-13. Every call goes through a real
//! books server as an agent reaches it (`common.rs`).

mod common;

use common::{Books, answer_of};
use serde_json::{Value, json};

/// Cash at 1000, the default 25.00 receipt threshold.
const SETTINGS: &str = "[company]\nname = \"Audit Co\"\nfiscal_year_start = \"01-01\"\n\
[books]\ncash_accounts = [\"1000\"]\n";

fn chart(w: &mut common::Wire) {
    for (code, name, ty) in [
        ("1000", "Cash", "asset"),
        ("3000", "Capital", "equity"),
        ("4000", "Sales", "revenue"),
        ("6000", "Supplies", "expense"),
    ] {
        answer_of(&w.call(
            "books.add_account",
            json!({"code": code, "name": name, "account_type": ty}),
        ))
        .unwrap();
    }
}

/// A posted entry of `amount` supplies paid from cash on `date`.
fn post(w: &mut common::Wire, date: &str, what: &str, amount: &str) -> u64 {
    let r = answer_of(&w.call(
        "books.draft_entry",
        json!({"date": date, "description": what, "no_party_reason": "test"}),
    ))
    .unwrap();
    let id = r["entry_id"].as_u64().unwrap();
    for (account, side) in [("6000", "debit"), ("1000", "credit")] {
        answer_of(&w.call(
            "books.add_line",
            json!({"entry_id": id, "account": account, "side": side, "amount": amount}),
        ))
        .unwrap();
    }
    id
}

fn receipt(w: &mut common::Wire, entry: u64, text: &str) -> u64 {
    let upload = w.upload(text.as_bytes(), "receipt.txt", "text/plain", "receipt");
    answer_of(&w.call(
        "books.attach_receipt",
        json!({"entry_id": entry, "upload_id": upload}),
    ))
    .unwrap()["attachment_id"]
        .as_u64()
        .unwrap()
}

fn confirm_post(w: &mut common::Wire, id: u64) {
    let r = answer_of(&w.call(
        "books.post_entry",
        json!({"entry_id": id, "confirmed": true}),
    ))
    .unwrap();
    assert_eq!(r["status"], "posted", "{r}");
}

/// Capital in, a 40.00 purchase with its receipt, and a 60.00 one with
/// none. Returns (receipted entry, its receipt, the bare entry).
fn setup(tag: &str) -> (Books, common::Wire, u64, u64, u64) {
    let books = Books::with(tag, "USD", Some(SETTINGS));
    let mut w = books.session("p8");
    chart(&mut w);
    let cap = answer_of(&w.call(
        "books.draft_entry",
        json!({"date": "2026-03-01", "description": "Capital", "no_party_reason": "test"}),
    ))
    .unwrap()["entry_id"]
        .as_u64()
        .unwrap();
    for (account, side) in [("1000", "debit"), ("3000", "credit")] {
        answer_of(&w.call(
            "books.add_line",
            json!({"entry_id": cap, "account": account, "side": side, "amount": "1000.00"}),
        ))
        .unwrap();
    }
    receipt(&mut w, cap, "Opening deposit 1000.00 2026-03-01");
    confirm_post(&mut w, cap);
    let paper = post(&mut w, "2026-03-05", "Printer paper", "40.00");
    let rid = receipt(&mut w, paper, "Printer paper 40.00 2026-03-05");
    confirm_post(&mut w, paper);
    // The 60.00 purchase is posted while the books' receipt threshold was
    // higher, as it could have been before the rule was tightened.
    set_threshold(&mut w, "1000.00");
    let bare = post(&mut w, "2026-03-07", "Toner", "60.00");
    confirm_post(&mut w, bare);
    set_threshold(&mut w, "25.00");
    (books, w, paper, rid, bare)
}

fn set_threshold(w: &mut common::Wire, amount: &str) {
    answer_of(&w.call(
        "books.set_setting",
        json!({"decided_by": "Avery Quill",
               "changes": [{"key": "policy.evidence.threshold", "value": amount}]}),
    ))
    .unwrap();
}

fn audit(w: &mut common::Wire, scope: &str, through: &str) -> Value {
    answer_of(&w.call(
        "books.audit",
        json!({"scope": scope, "through": through, "confirmed": true}),
    ))
    .unwrap_or_else(|e| panic!("books.audit: {e}"))
}

fn codes(out: &Value) -> Vec<String> {
    out["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["code"].as_str().unwrap().to_string())
        .collect()
}

/// The same books, day and scope give the same run, findings and
/// workpaper; asking again files and journals nothing; an entry makes it a
/// new audit.
#[test]
fn audit_is_deterministic() {
    let (books, mut w, _, _, bare) = setup("p8-deterministic");
    let preview = answer_of(&w.call(
        "books.audit",
        json!({"scope": "full", "through": "2026-03-31"}),
    ))
    .unwrap();
    assert_eq!(preview["status"], "preview");
    assert!(preview["run"].is_null());
    assert!(
        preview["checks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["code"] == "evidence_missing")
    );
    let first = audit(&mut w, "full", "2026-03-31");
    assert_eq!(first["status"], "audited", "{first}");
    assert!(
        codes(&first).contains(&"evidence_missing".to_string()),
        "the bare 60.00 entry has no receipt: {first}"
    );
    let run = first["run"].clone();
    assert_eq!(run["at_current_head"], true);
    let journal = books.journal_raw();
    let again = audit(&mut w, "full", "2026-03-31");
    assert_eq!(again["status"], "already_run");
    assert_eq!(again["run"]["id"], run["id"]);
    assert_eq!(again["run"]["findings_sha256"], run["findings_sha256"]);
    assert_eq!(again["findings"], first["findings"]);
    assert_eq!(
        books.journal_raw(),
        journal,
        "asking again journals nothing"
    );
    // The workpaper is the same twice, JSON and PDF.
    let id = run["id"].clone();
    let one = answer_of(&w.call("books.workpaper", json!({"id": id}))).unwrap();
    let two = answer_of(&w.call("books.workpaper", json!({"id": id}))).unwrap();
    assert_eq!(one["workpaper"], two["workpaper"]);
    assert_eq!(one["pdf"]["sha256"], two["pdf"]["sha256"]);
    assert_eq!(one["workpaper"]["findings_sha256"], run["findings_sha256"]);
    let pdf = w.fetch(&one["pdf"]);
    assert!(pdf.starts_with(b"%PDF"));
    // The audit fixes nothing and moves no figure; an entry makes it stale.
    let tb = answer_of(&w.call("books.trial_balance", json!({"as_of": "2026-03-31"}))).unwrap();
    assert_eq!(tb["balanced"], true);
    let extra = post(&mut w, "2026-03-09", "Stamps", "10.00");
    confirm_post(&mut w, extra);
    let third = audit(&mut w, "full", "2026-03-31");
    assert_eq!(third["status"], "audited");
    assert_ne!(third["run"]["id"], run["id"]);
    let _ = bare;
}

/// A reading that differs from the entry never counts; one that agrees
/// counts only at the bar, and the bar is read when asked.
#[test]
fn attestations_count_against_the_bar_when_asked() {
    let (_books, mut w, paper, rid, _) = setup("p8-bar");
    let good = answer_of(&w.call(
        "books.attest_receipt",
        json!({"attachment_id": rid, "entry_id": paper, "amount": "40.00", "date": "2026-03-05",
               "method": {"model": "opus", "reasoning_effort": "high"}}),
    ))
    .unwrap();
    assert_eq!(good["attestation"]["counted"], true, "{good}");
    assert_eq!(good["attestation"]["by"], "test");
    let wrong = answer_of(&w.call(
        "books.attest_receipt",
        json!({"attachment_id": rid, "entry_id": paper, "amount": "41.00", "date": "2026-03-05",
               "method": {"reasoning_effort": "max", "adversarial": true, "verifier_agents": 5}}),
    ))
    .unwrap();
    assert_eq!(wrong["attestation"]["disagrees"], true);
    assert_eq!(wrong["attestation"]["counted"], false);
    assert!(
        wrong["why_not_counted"]
            .as_str()
            .unwrap()
            .contains("differs")
    );
    let low = answer_of(&w.call(
        "books.review_entry",
        json!({"entry_id": paper, "method": {"reasoning_effort": "medium"}}),
    ))
    .unwrap();
    assert_eq!(low["attestation"]["counted"], false);
    assert!(low["why_not_counted"].as_str().unwrap().contains("high"));
    let none = answer_of(&w.call("books.review_entry", json!({"entry_id": paper}))).unwrap();
    assert_eq!(none["attestation"]["counted"], false, "no claim, no count");
    let listed = answer_of(&w.call("books.attestations", json!({}))).unwrap();
    assert_eq!(listed["attestations"].as_array().unwrap().len(), 4);
    assert_eq!(listed["counted"], 1);
    assert_eq!(listed["bar"], "effort=high verifiers=2 adversarial=true");
    let by_kind = answer_of(&w.call("books.attestations", json!({"kind": "entry"}))).unwrap();
    assert_eq!(by_kind["attestations"].as_array().unwrap().len(), 2);
    // The bar is read when asked: lowered, the medium review counts.
    answer_of(&w.call(
        "books.set_setting",
        json!({"decided_by": "Avery Quill",
               "changes": [{"key": "policy.attestation_bar", "value": "effort=medium"}]}),
    ))
    .unwrap();
    let after = answer_of(&w.call("books.attestations", json!({"kind": "entry"}))).unwrap();
    assert_eq!(after["bar"], "effort=medium verifiers=2 adversarial=true");
    assert_eq!(after["attestations"][0]["counted"], true);
    assert_eq!(after["attestations"][1]["counted"], false);
    // Refused: bad method words, an unposted entry.
    let bad = w.call(
        "books.review_entry",
        json!({"entry_id": paper, "method": {"reasoning_effort": "wild"}}),
    );
    assert!(answer_of(&bad).unwrap_err().contains("reasoning_effort"));
}

/// A period is attested only on an audit that still stands.
#[test]
fn a_period_is_attested_on_a_standing_audit() {
    let (_books, mut w, paper, _, _) = setup("p8-period");
    answer_of(&w.call(
        "books.create_period",
        json!({"name": "2026-03", "start": "2026-03-01", "end": "2026-03-31"}),
    ))
    .unwrap();
    let method = json!({"reasoning_effort": "high"});
    let none = w.call(
        "books.attest_period",
        json!({"period": "2026-03", "method": method}),
    );
    assert!(answer_of(&none).unwrap_err().contains("books.audit"));
    let run = audit(&mut w, "month", "2026-03-31");
    let ok = answer_of(&w.call(
        "books.attest_period",
        json!({"period": "2026-03", "method": method}),
    ))
    .unwrap();
    assert_eq!(ok["attestation"]["audit_run_id"], run["run"]["id"]);
    assert_eq!(
        ok["attestation"]["counted"], true,
        "a month needs the effort only"
    );
    // A change since the audit: refused until it is run again.
    let extra = post(&mut w, "2026-03-20", "Stamps", "5.00");
    confirm_post(&mut w, extra);
    let stale = w.call(
        "books.attest_period",
        json!({"period": "2026-03", "method": method}),
    );
    assert!(answer_of(&stale).unwrap_err().contains("books.audit"));
    let listing = answer_of(&w.call("books.workpaper", json!({"id": run["run"]["id"]}))).unwrap();
    assert_eq!(listing["run"]["at_current_head"], false);
    let _ = paper;
}

/// D-9: the CPA package waits for a counted audit for the handoff; a
/// reason overrides it and is journaled as a decision; the bar is the
/// whole bar for a year.
#[test]
fn cpa_package_refuses_without_a_counted_audit_unless_a_reason_is_given() {
    let (_books, mut w, paper, rid, bare) = setup("p8-cpa");
    // Unset, the package warns until the books hold an audit run; the
    // owner who wants it refused from the start says so.
    answer_of(&w.call(
        "books.set_setting",
        json!({"decided_by": "Avery Quill",
               "changes": [{"key": "policy.cpa_package_requires_audit", "value": "refuse"}]}),
    ))
    .unwrap();
    let export = |w: &mut common::Wire, extra: Value| {
        let mut args = json!({"as_of": "2026-03-31", "cash_accounts": ["1000"],
                              "include_receipts": false, "include_tins": false});
        for (k, v) in extra.as_object().unwrap() {
            args[k] = v.clone();
        }
        w.call("books.export_cpa_package", args)
    };
    let refused = export(&mut w, json!({}));
    let err: Value = serde_json::from_str(&answer_of(&refused).unwrap_err()).unwrap();
    assert_eq!(err["code"], "audit_required", "{err}");
    assert_eq!(err["remedy_tool"], "books.audit");
    // A reason lets it go, and is a decision in the journal.
    let before = answer_of(&w.call("books.decisions", json!({}))).unwrap();
    answer_of(&export(
        &mut w,
        json!({"without_audit_reason": "  the CPA asked for it early "}),
    ))
    .unwrap();
    let after = answer_of(&w.call("books.decisions", json!({}))).unwrap();
    assert_eq!(
        after["decisions"].as_array().unwrap().len(),
        before["decisions"].as_array().unwrap().len() + 1
    );
    assert!(after.to_string().contains("without a counted audit"));
    // A refusal that comes after the reason (an open draft, with no reason of
    // its own) journals nothing: no decision stands for a package that was
    // never made.
    let open = post(&mut w, "2026-03-25", "Still open", "3.00");
    let held_off = export(
        &mut w,
        json!({"without_audit_reason": "the CPA asked for it early"}),
    );
    let err: Value = serde_json::from_str(&answer_of(&held_off).unwrap_err()).unwrap();
    assert_eq!(err["code"], "open_drafts", "{err}");
    let still = answer_of(&w.call("books.decisions", json!({}))).unwrap();
    assert_eq!(
        still["decisions"].as_array().unwrap().len(),
        after["decisions"].as_array().unwrap().len(),
        "a decision was journaled for a package that was refused"
    );
    confirm_post(&mut w, open);
    // An audit alone does not open it; nor one attested below the bar.
    answer_of(&w.call(
        "books.create_period",
        json!({"name": "2026-03", "start": "2026-03-01", "end": "2026-03-31"}),
    ))
    .unwrap();
    audit(&mut w, "cpa_handoff", "2026-03-31");
    assert!(answer_of(&export(&mut w, json!({}))).is_err());
    answer_of(&w.call(
        "books.attest_period",
        json!({"period": "2026-03", "method": {"reasoning_effort": "high"}}),
    ))
    .unwrap();
    assert!(
        answer_of(&export(&mut w, json!({}))).is_err(),
        "a year-level audit needs the adversarial check and the verifiers"
    );
    answer_of(&w.call(
        "books.attest_period",
        json!({"period": "2026-03", "method": {"reasoning_effort": "high",
               "adversarial": true, "verifier_agents": 2}}),
    ))
    .unwrap();
    let made = answer_of(&export(&mut w, json!({}))).unwrap();
    assert!(made["file"]["sha256"].is_string(), "{made}");
    // A change since: the audit no longer stands, and the package waits again.
    let extra = post(&mut w, "2026-03-20", "Stamps", "5.00");
    confirm_post(&mut w, extra);
    assert!(answer_of(&export(&mut w, json!({}))).is_err());
    // Under warn the package is made and says so.
    answer_of(&w.call(
        "books.set_setting",
        json!({"decided_by": "Avery Quill",
               "changes": [{"key": "policy.cpa_package_requires_audit", "value": "warn"}]}),
    ))
    .unwrap();
    let warned = answer_of(&export(&mut w, json!({}))).unwrap();
    assert!(
        warned["warnings"]
            .to_string()
            .contains("No counted audit stands behind this package"),
        "{warned}"
    );
    let _ = (paper, rid, bare);
}

/// 8.0.6: books the version before P8 wrote (the fixture `p8_before`)
/// open with no upgrade; the audit's preview works, its run and every
/// attestation are refused with format_upgrade_pending, nothing is
/// journaled, and the CPA package is not held up by an audit it cannot ask
/// for.
#[test]
fn audits_wait_for_the_upgrade() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../ledger-store/tests/fixtures/old-books/p8_before");
    let only = tempfile::tempdir().unwrap();
    std::fs::copy(src.join("journal.jsonl"), only.path().join("journal.jsonl")).unwrap();
    common::copy_private(&src.join("blobs"), &only.path().join("blobs"));
    let books = Books::placed("p8-waits", only.path());
    let mut w = books.session("p8");
    let preview = answer_of(&w.call(
        "books.audit",
        json!({"scope": "full", "through": "2026-02-28"}),
    ))
    .unwrap();
    assert_eq!(preview["status"], "preview");
    let journal = books.journal_raw();
    for (tool, args) in [
        (
            "books.audit",
            json!({"scope": "full", "through": "2026-02-28", "confirmed": true}),
        ),
        (
            "books.review_entry",
            json!({"entry_id": 1, "method": {"reasoning_effort": "high"}}),
        ),
        (
            "books.attest_receipt",
            json!({"attachment_id": 1, "entry_id": 1, "amount": "1000.00",
                   "date": "2026-01-01"}),
        ),
    ] {
        let e = answer_of(&w.call(tool, args)).unwrap_err();
        assert!(e.starts_with("format_upgrade_pending"), "{tool}: {e}");
    }
    assert_eq!(books.journal_raw(), journal, "a refusal journals nothing");
    // The package is held up only by what it always was: an open draft.
    let args = json!({"as_of": "2026-01-31", "cash_accounts": ["1000"],
                      "include_receipts": false, "include_tins": false});
    let made = answer_of(&w.call("books.export_cpa_package", args)).unwrap();
    assert!(made["file"]["sha256"].is_string(), "{made}");
    let listed = answer_of(&w.call("books.attestations", json!({}))).unwrap();
    assert!(listed["attestations"].as_array().unwrap().is_empty());
}

/// Every file under `dir` with its bytes, sorted: what the books keep on
/// disk, so a test that a call "filed nothing" says so of the files.
fn files_under(dir: &std::path::Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    fn walk(dir: &std::path::Path, out: &mut Vec<(std::path::PathBuf, Vec<u8>)>) {
        let Ok(read) = std::fs::read_dir(dir) else {
            return;
        };
        for e in read.map(|e| e.unwrap()) {
            let path = e.path();
            if path.is_dir() {
                walk(&path, out);
            } else {
                out.push((path.clone(), std::fs::read(&path).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, &mut out);
    out.sort();
    out
}

/// The stored file of the first attachment, by its place on disk.
fn a_blob(books: &Books) -> std::path::PathBuf {
    files_under(&books.dir().join("blobs"))
        .into_iter()
        .next()
        .expect("the books hold a stored file")
        .0
}

/// `check_only` runs the programme over the books as they are now and
/// answers with its findings: it files no workpaper, journals neither the
/// run nor a call, moves no head, and answers the same findings the
/// confirmed audit files.
#[test]
fn check_only_answers_fresh_findings_and_writes_nothing() {
    let (books, mut w, _, _, _) = setup("p8-check-only");
    let journal = books.journal_raw();
    let files = files_under(&books.dir().join("blobs"));
    let checked = answer_of(&w.call(
        "books.audit",
        json!({"scope": "full", "through": "2026-03-31", "check_only": true}),
    ))
    .unwrap();
    assert_eq!(checked["status"], "checked", "{checked}");
    assert_eq!(checked["through"], "2026-03-31");
    assert!(checked["run"].is_null(), "no run is made: {checked}");
    assert!(
        checked["preview"].is_null(),
        "nothing to confirm: {checked}"
    );
    assert!(
        codes(&checked).contains(&"evidence_missing".to_string()),
        "the bare 60.00 entry has no receipt: {checked}"
    );
    assert!(checked["summary"].as_str().unwrap().contains("failure"));
    assert!(!checked["checks"].as_array().unwrap().is_empty());
    assert_eq!(
        books.journal_raw(),
        journal,
        "nothing is journaled: no run, no call frame"
    );
    assert_eq!(
        files_under(&books.dir().join("blobs")),
        files,
        "no workpaper, no file of any kind is stored"
    );
    // It made nothing for the preview to find, and a later confirmed audit
    // is the first run, whose findings are the ones the check gave.
    let preview = answer_of(&w.call(
        "books.audit",
        json!({"scope": "full", "through": "2026-03-31"}),
    ))
    .unwrap();
    assert_eq!(preview["status"], "preview", "{preview}");
    assert_eq!(preview["head"], checked["head"]);
    let first = audit(&mut w, "full", "2026-03-31");
    assert_eq!(first["status"], "audited");
    assert_eq!(first["run"]["id"], 1);
    assert_eq!(first["findings"], checked["findings"]);
    assert_eq!(first["head"], checked["head"]);
    // With a run on file, the check still gives no run and files nothing
    // more: asking it again is the same answer.
    let journal = books.journal_raw();
    let files = files_under(&books.dir().join("blobs"));
    let again = answer_of(&w.call(
        "books.audit",
        json!({"scope": "full", "through": "2026-03-31", "check_only": true}),
    ))
    .unwrap();
    assert_eq!(again["status"], "checked", "{again}");
    assert!(again["run"].is_null());
    assert_eq!(again["findings"], first["findings"]);
    assert_eq!(books.journal_raw(), journal);
    assert_eq!(files_under(&books.dir().join("blobs")), files);
    let runs = answer_of(&w.call(
        "books.audit",
        json!({"scope": "full", "through": "2026-03-31"}),
    ))
    .unwrap();
    assert_eq!(runs["status"], "already_run");
    assert_eq!(runs["run"]["id"], 1, "no second run");
}

/// A run that stands is never the answer: damage that leaves the head
/// where it was shows in a check, while the confirmed audit still returns
/// the cached run.
#[test]
fn check_only_never_returns_a_stored_run() {
    let (books, mut w, _, _, _) = setup("p8-check-only-stale");
    let first = audit(&mut w, "full", "2026-03-31");
    assert!(
        !codes(&first).contains(&"blob_damaged".to_string()),
        "{first}"
    );
    std::fs::write(a_blob(&books), b"tampered after the audit").unwrap();
    let cached = audit(&mut w, "full", "2026-03-31");
    assert_eq!(cached["status"], "already_run");
    assert!(!codes(&cached).contains(&"blob_damaged".to_string()));
    let journal = books.journal_raw();
    let checked = answer_of(&w.call(
        "books.audit",
        json!({"scope": "full", "through": "2026-03-31", "check_only": true}),
    ))
    .unwrap();
    assert_eq!(checked["status"], "checked", "{checked}");
    assert!(checked["run"].is_null());
    assert!(
        codes(&checked).contains(&"blob_damaged".to_string()),
        "the damage is found now: {checked}"
    );
    assert_eq!(books.journal_raw(), journal);
    // A change since moves the head the check reports.
    let extra = post(&mut w, "2026-03-09", "Stamps", "10.00");
    confirm_post(&mut w, extra);
    let later = answer_of(&w.call(
        "books.audit",
        json!({"scope": "full", "through": "2026-03-31", "check_only": true}),
    ))
    .unwrap();
    assert!(later["head"].as_u64() > checked["head"].as_u64(), "{later}");
    assert_eq!(later["status"], "checked");
}

/// A stored file that exists and cannot be read is a finding, not a pass.
#[test]
fn check_only_does_not_pass_an_unreadable_stored_file() {
    let (books, mut w, _, _, _) = setup("p8-check-only-unreadable");
    let blob = a_blob(&books);
    std::fs::remove_file(&blob).unwrap();
    // A directory where the file was: it exists, and no read of it works.
    std::fs::create_dir(&blob).unwrap();
    let checked = answer_of(&w.call(
        "books.audit",
        json!({"scope": "full", "through": "2026-03-31", "check_only": true}),
    ))
    .unwrap();
    let found: Vec<&Value> = checked["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["code"] == "blob_damaged")
        .collect();
    assert_eq!(found.len(), 1, "{checked}");
    assert!(
        found[0]["message"]
            .as_str()
            .unwrap()
            .contains("can't be read"),
        "{checked}"
    );
    assert!(
        !checked["summary"]
            .as_str()
            .unwrap()
            .starts_with("0 failure"),
        "{checked}"
    );
}

/// Misuse is refused before anything is read or written: a check does not
/// take the confirmation or the preview of a run, and its scope is still
/// one of the four.
#[test]
fn check_only_refuses_what_contradicts_it() {
    let (books, mut w, _, _, _) = setup("p8-check-only-misuse");
    let journal = books.journal_raw();
    let files = files_under(&books.dir().join("blobs"));
    let preview = answer_of(&w.call(
        "books.audit",
        json!({"scope": "full", "through": "2026-03-31"}),
    ))
    .unwrap();
    let digest = preview["preview"].as_str().unwrap().to_string();
    for (what, args) in [
        (
            "confirmed",
            json!({"scope": "full", "through": "2026-03-31", "check_only": true,
                   "confirmed": true}),
        ),
        (
            "preview",
            json!({"scope": "full", "through": "2026-03-31", "check_only": true,
                   "preview": digest}),
        ),
        (
            "both",
            json!({"scope": "full", "through": "2026-03-31", "check_only": true,
                   "confirmed": true, "preview": digest}),
        ),
    ] {
        let e = answer_of(&w.call_raw("books.audit", args)).unwrap_err();
        assert!(e.contains("check_only"), "{what}: {e}");
        assert!(
            e.contains("confirmed") || e.contains("preview"),
            "{what}: {e}"
        );
    }
    let bad = answer_of(&w.call(
        "books.audit",
        json!({"scope": "weekly", "check_only": true}),
    ))
    .unwrap_err();
    assert!(bad.contains("bad scope"), "{bad}");
    assert_eq!(books.journal_raw(), journal, "a refusal journals nothing");
    assert_eq!(files_under(&books.dir().join("blobs")), files);
    // check_only: false is the ordinary audit.
    let plain = answer_of(&w.call(
        "books.audit",
        json!({"scope": "full", "through": "2026-03-31", "check_only": false}),
    ))
    .unwrap();
    assert_eq!(plain["status"], "preview", "{plain}");
}

/// Books that have not declared `audits` can still be checked: nothing is
/// filed, so nothing waits on the upgrade, and the books are left as they
/// were.
#[test]
fn check_only_works_on_books_waiting_for_the_upgrade() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../ledger-store/tests/fixtures/old-books/p8_before");
    let only = tempfile::tempdir().unwrap();
    std::fs::copy(src.join("journal.jsonl"), only.path().join("journal.jsonl")).unwrap();
    common::copy_private(&src.join("blobs"), &only.path().join("blobs"));
    let books = Books::placed("p8-check-only-legacy", only.path());
    let mut w = books.session("p8");
    let journal = books.journal_raw();
    let files = files_under(&books.dir().join("blobs"));
    let checked = answer_of(&w.call(
        "books.audit",
        json!({"scope": "full", "through": "2026-02-28", "check_only": true}),
    ))
    .unwrap();
    assert_eq!(checked["status"], "checked", "{checked}");
    assert!(checked["run"].is_null());
    assert_eq!(books.journal_raw(), journal, "no format upgrade, no line");
    assert_eq!(files_under(&books.dir().join("blobs")), files);
    // The run is still refused until the upgrade.
    let e = answer_of(&w.call(
        "books.audit",
        json!({"scope": "full", "through": "2026-02-28", "confirmed": true}),
    ))
    .unwrap_err();
    assert!(e.starts_with("format_upgrade_pending"), "{e}");
}

#[test]
fn check_only_cannot_initialize_a_write_key_when_given_conflicting_arguments() {
    let books = Books::new("check-conflict");
    let mut w = books.session("auditor");
    let head = books.journal_raw();
    let before = files_under(&books.dir().join("keys"));
    let err = answer_of(&w.call_raw(
        "books.audit",
        json!({
            "scope":"full", "check_only":true, "confirmed":true,
            "request_key":"audit-check-conflict-0001"
        }),
    ))
    .unwrap_err();
    assert!(err.contains("check_only"), "{err}");
    assert_eq!(books.journal_raw(), head);
    assert!(
        files_under(&books.dir().join("keys")) == before,
        "attempted inspection initialized a write key"
    );
}
