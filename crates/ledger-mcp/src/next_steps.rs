//! The result envelope: what every tool result carries besides its own
//! fields (plan 4.6).
//!
//! ```text
//! GOAL: an agent never has to guess what to do after a call: every result
//!       says what follows (`next_steps`), what refused it and which tool
//!       remedies that (`guards`), what to tell the human (`warnings`),
//!       and, on a tool that can change the books, where the journal ends
//!       now (`head`).
//! SOURCE: plan/served.md 4.6 and P5 step 1; DECISION (P5).
//! INVARIANTS:
//!   1. The envelope is applied in one place (`apply`, called by
//!      `call_tool`), so no tool can forget it.
//!   2. Every result of a tool that is not read-only has a `head` (the
//!      journal after the call's last write) and at least one next step; a
//!      read has `next_steps` when something follows it and nothing else (a
//!      resource and its tool agree). `guards` is on a refusal, and a
//!      success without warnings has no `warnings` key.
//!   3. A tool's own fields are never overwritten: a payload that already
//!      has `next_steps`, `guards`, `warnings` or `head` keeps it.
//!   4. A refused call has no head and no steps; a refusal that is a
//!      guard (guards.rs) carries it as `structuredContent.guards`.
//!   5. Next steps from the books' attention list are the viewer's own
//!      items (ledger_package::attention), filtered to the subject the
//!      call touched.
//!   6. At a checkpoint (`books.digest`, and a preview-then-confirm tool
//!      once its confirmed call has committed) one more step says how many
//!      items need attention and tells the agent to work them, starting
//!      with books.start, which lists them and never says this itself
//!      (`nudge`): the count and fixed words, none of the books' text, and nothing
//!      when there are none or the caller may not read. Every other read,
//!      preview, draft step and refusal is without it. It is worked out
//!      when the answer is sent, so it is never in the journal and a
//!      repeated call says what is so now.
//!   7. No step moves the human's viewer: books.show is for when they ask.
//! ```

use super::BooksServer;
use super::{calls, guards};
use crate::scopes::{Needs, TABLE};
use ledger_package::{Integrity, Severity, Target};
use rmcp::model::{CallToolResponse, CallToolResult, ContentBlock};
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::sync::OnceLock;

/// One thing to do next.
#[derive(Clone, Debug)]
pub(crate) struct Step {
    /// The tool to call.
    pub tool: Option<String>,
    /// Or the prompt to run.
    pub prompt: Option<String>,
    /// Or a command for the human's computer (a download).
    pub command: Option<String>,
    /// Its arguments.
    pub args: Option<Value>,
    /// Why.
    pub why: String,
    /// Whether the work is not done without it.
    pub required: bool,
}

impl Step {
    pub(crate) fn tool(tool: &str, args: Option<Value>, why: &str, required: bool) -> Step {
        Step {
            tool: Some(tool.into()),
            prompt: None,
            command: None,
            args,
            why: why.into(),
            required,
        }
    }

    fn to_json(&self) -> Value {
        let mut o = Map::new();
        if let Some(t) = &self.tool {
            o.insert("tool".into(), json!(t));
        }
        if let Some(p) = &self.prompt {
            o.insert("prompt".into(), json!(p));
        }
        if let Some(c) = &self.command {
            o.insert("command".into(), json!(c));
        }
        if let Some(a) = &self.args {
            o.insert("args".into(), a.clone());
        }
        o.insert("why".into(), json!(self.why));
        o.insert("required".into(), json!(self.required));
        Value::Object(o)
    }
}

/// The tools that are not read-only: their results carry a `head`.
pub(crate) fn mutating_tools() -> &'static HashSet<String> {
    static SET: OnceLock<HashSet<String>> = OnceLock::new();
    SET.get_or_init(|| {
        BooksServer::tool_router()
            .list_all()
            .into_iter()
            .filter(|t| {
                !t.annotations
                    .as_ref()
                    .and_then(|a| a.read_only_hint)
                    .unwrap_or(false)
            })
            .map(|t| t.name.to_string())
            .collect()
    })
}

/// The steps a tool's own result implies (no books needed): the confirm
/// after a preview, and what follows a particular act.
pub(crate) fn tool_steps(
    tool: &str,
    args: Option<&Map<String, Value>>,
    result: &Value,
) -> Vec<Step> {
    let mut steps = Vec::new();
    let confirmed = args
        .and_then(|a| a.get("confirmed"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let entry = result
        .get("entry_id")
        .or_else(|| args.and_then(|a| a.get("entry_id")))
        .and_then(Value::as_u64);
    let with_entry = |id: u64| Some(json!({ "entry_id": id }));
    // A preview: what is missing first, then the human confirms, then the
    // action that accepts the digest.
    // An audit already run is not previewed: its run is the answer.
    let already_run = tool == "books.audit"
        && result.get("status").and_then(Value::as_str) == Some("already_run");
    if let (false, Some(preview), Some(args)) = (
        confirmed || already_run,
        result.get("preview").and_then(Value::as_str),
        args,
    ) {
        // The read-only preview and the posting tool return the same preview.
        let action = match tool {
            "books.preview_entry" => "books.post_entry",
            _ => tool,
        };
        if action == "books.post_entry"
            && result.get("receipt_missing").and_then(Value::as_bool) == Some(true)
            && let Some(id) = entry
        {
            steps.push(Step::tool(
                "books.attach_receipt",
                with_entry(id),
                "This entry needs a receipt before it posts: attach the file (upload it first).",
                true,
            ));
            steps.push(Step::tool(
                "books.set_draft_state",
                Some(json!({ "entry_id": id, "state": "awaiting_evidence" })),
                "Or leave the draft waiting, with a note saying what for, until the receipt arrives.",
                false,
            ));
        }
        let mut confirm = args.clone();
        confirm.insert("confirmed".into(), json!(true));
        confirm.insert("preview".into(), json!(preview));
        steps.push(Step::tool(
            action,
            Some(Value::Object(confirm)),
            &format!("Show this preview to the human. Only after they approve, call {action} with these arguments and a fresh request_key."),
            true,
        ));
        return steps;
    }
    match tool {
        "books.set_setting" | "books.add_account" => {
            steps.push(Step::tool(
                "books.add_account",
                None,
                "Add the accounts the human's chart needs, one at a time.",
                false,
            ));
            steps.push(Step::tool(
                "books.draft_entry",
                None,
                "Or record a transaction: draft it, add its lines, preview it, then post.",
                false,
            ));
        }
        "books.draft_entry" => {
            if let Some(id) = entry {
                steps.push(Step::tool(
                    "books.add_line",
                    with_entry(id),
                    "Add the draft's lines: each is an account, a side and an amount; debits must equal credits.",
                    true,
                ));
            }
        }
        "books.add_line" => {
            if let Some(id) = entry {
                steps.push(Step::tool(
                    "books.add_line",
                    with_entry(id),
                    "Add the next line of the draft.",
                    false,
                ));
                steps.push(Step::tool(
                    "books.post_entry",
                    with_entry(id),
                    "When the lines balance, preview the post for the human.",
                    false,
                ));
            }
        }
        "books.set_draft_state" => {
            if let Some(id) = entry {
                steps.push(Step::tool(
                    "books.attach_receipt",
                    with_entry(id),
                    "When the document arrives, upload and attach it to this draft.",
                    false,
                ));
            }
        }
        "books.set_draft_line_account" => {
            if let Some(id) = entry {
                steps.push(Step::tool(
                    "books.preview_entry",
                    with_entry(id),
                    "Preview the recategorized draft before posting (any earlier preview or approval is now stale).",
                    false,
                ));
            }
        }
        "books.attach_receipt" => {
            if let Some(id) = entry {
                steps.push(Step::tool(
                    "books.post_entry",
                    with_entry(id),
                    "The evidence is attached: preview the post again for the human.",
                    false,
                ));
            }
        }
        "books.post_entry" => {
            steps.push(digest_step());
            if let Some(id) = entry {
                steps.push(Step::tool(
                    "books.reverse_entry",
                    with_entry(id),
                    "Only if this was posted in error: reverse it (posted entries are never edited).",
                    false,
                ));
            }
        }
        "books.draft_from_template" => {
            if let Some(id) = entry {
                steps.push(Step::tool(
                    "books.post_entry",
                    with_entry(id),
                    "Preview the draft for the human, who then confirms it.",
                    false,
                ));
            }
        }
        "books.record_statement" => {
            steps.push(Step::tool(
                "books.mark_cleared",
                None,
                "Mark each transaction the statement shows as cleared.",
                true,
            ));
            let (account, end, close, attachment) = (
                result.get("account_code"),
                result.get("period_end"),
                result.get("closing_balance"),
                result.get("attachment_id"),
            );
            if let (Some(account), Some(end), Some(close), Some(attachment)) =
                (account, end, close, attachment)
            {
                steps.push(Step::tool(
                    "books.reconcile",
                    Some(json!({
                        "account": account,
                        "statement_date": end,
                        "statement_balance": close,
                        "statement_attachment": attachment,
                    })),
                    "When every line is marked, preview the reconciliation against the statement.",
                    false,
                ));
            }
        }
        "books.mark_cleared" => steps.push(Step::tool(
            "books.reconcile",
            None,
            "Mark the rest, then preview the reconciliation against the statement.",
            false,
        )),
        "books.reconcile" => steps.push(Step::tool(
            "books.reconciliations",
            None,
            "See the reconciliation among the account's others.",
            false,
        )),
        "books.list_periods" => {
            for p in result
                .get("periods")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(|p| p.get("status").and_then(Value::as_str) == Some("open"))
                .take(3)
            {
                if let Some(id) = p.get("id").and_then(Value::as_u64) {
                    steps.push(Step::tool(
                        "books.close_period",
                        Some(json!({ "period_id": id })),
                        "Once everything in this period is recorded and reconciled, preview its close.",
                        false,
                    ));
                }
            }
        }
        "books.close_period" => {
            let period = result
                .get("period_id")
                .or_else(|| args.and_then(|a| a.get("period_id")))
                .and_then(Value::as_u64);
            // The chain first (cheap, and what every close has always
            // offered: the month_end_close eval follows it), then the
            // audit the attestation rests on (P8).
            steps.push(Step::tool(
                "books.verify",
                None,
                "Verify the journal's chain and the projection after the close.",
                false,
            ));
            steps.push(Step::tool(
                "books.audit",
                Some(json!({ "scope": "month" })),
                "Audit the books through the month's end; the attestation rests on that run.",
                false,
            ));
            steps.push(Step::tool(
                "books.attest_period",
                period.map(|p| json!({ "period": p.to_string() })),
                "Once the audit is run and the receipts read, attest the period you closed.",
                false,
            ));
        }
        "books.audit" => {
            if let Some(id) = result.pointer("/run/id").and_then(Value::as_u64) {
                steps.push(Step::tool(
                    "books.workpaper",
                    Some(json!({ "id": id })),
                    "Read the workpaper: what was checked and every finding. Fix findings with journaled corrections, then audit again.",
                    false,
                ));
                steps.push(Step::tool(
                    "books.attest_receipt",
                    None,
                    "Have separate verifier agents read each receipt (books.get_receipt, then its page image) and attest it.",
                    false,
                ));
                steps.push(Step::tool(
                    "books.review_entry",
                    None,
                    "Review each posted entry whole.",
                    false,
                ));
                steps.push(Step::tool(
                    "books.attest_period",
                    None,
                    "Then attest the period this audit covers.",
                    false,
                ));
            }
        }
        "books.attest_receipt" => steps.push(Step::tool(
            "books.review_entry",
            args.and_then(|a| a.get("entry_id"))
                .map(|e| json!({ "entry_id": e })),
            "Review the whole entry the receipt supports.",
            false,
        )),
        "books.review_entry" => steps.push(Step::tool(
            "books.attestations",
            None,
            "See which claims count at the bar.",
            false,
        )),
        "books.attest_period" => {
            steps.push(Step::tool(
                "books.attestations",
                None,
                "See which claims count at the bar before the CPA package.",
                false,
            ));
            steps.push(Step::tool(
                "books.export_cpa_package",
                None,
                "When the year is audited and attested at the bar, hand the books to the CPA.",
                false,
            ));
        }
        "books.export_cpa_package" => {
            if let Some(cmd) = result.pointer("/file/download").and_then(Value::as_str) {
                steps.push(Step {
                    tool: None,
                    prompt: None,
                    command: Some(cmd.to_string()),
                    args: None,
                    why: "Run this to save the package in a folder you name, within 15 minutes."
                        .into(),
                    required: true,
                });
            }
        }
        "books.preview_bank_csv" => {
            let ready = result
                .get("ready_to_import")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let page = result.get("page");
            let next_cursor = page
                .and_then(|p| p.get("next_cursor"))
                .and_then(Value::as_str);
            let filtered =
                page.and_then(|p| p.get("view")).and_then(Value::as_str) == Some("unresolved_only");
            let sanitized_args = args.map(|a| {
                let mut m = a.clone();
                let rules_hold_tin =
                    m.get("rules")
                        .and_then(Value::as_object)
                        .is_some_and(|rules| {
                            rules
                                .keys()
                                .any(|k| ledger_core::settings::holds_printed_tin(k))
                        });
                if rules_hold_tin {
                    m.remove("rules");
                }
                (m, rules_hold_tin)
            });
            // Page and filter belong to a preview alone: no step but the next
            // page carries them, and none ever reaches the import.
            let whole = |mut m: Map<String, Value>| {
                m.remove("cursor");
                m.remove("unresolved_only");
                m
            };
            match (
                ready,
                result.get("preview_digest").and_then(Value::as_str),
                sanitized_args,
                next_cursor,
            ) {
                (_, _, Some((mut next_args, stripped_rules)), Some(cursor)) => {
                    next_args.insert("cursor".into(), json!(cursor));
                    steps.push(Step::tool(
                        "books.preview_bank_csv",
                        Some(Value::Object(next_args)),
                        if stripped_rules {
                            "Read the next page of this review with your rules and the same other arguments. Only the last page of the full review gives preview_digest."
                        } else {
                            "Read the next page of this review with the same arguments. Only the last page of the full review gives preview_digest."
                        },
                        true,
                    ));
                }
                (_, _, sanitized, None) if filtered => {
                    steps.push(Step::tool(
                        "books.preview_bank_csv",
                        sanitized.map(|(m, _)| Value::Object(whole(m))),
                        "This view lists only unresolved rows. Answer them with row_decisions, then read the full review from its first page, without unresolved_only: its last page gives preview_digest for the import.",
                        true,
                    ));
                }
                (true, Some(digest), Some((m, stripped_rules)), None) => {
                    let mut import_args = whole(m);
                    import_args.insert("preview_digest".into(), json!(digest));
                    let why = if stripped_rules {
                        "Show this preview to the human. After they approve, call books.import_bank_csv with these arguments, your rules, and a fresh request_key."
                    } else {
                        "Show this preview to the human. After they approve, call books.import_bank_csv with these arguments and a fresh request_key."
                    };
                    steps.push(Step::tool(
                        "books.import_bank_csv",
                        Some(Value::Object(import_args)),
                        why,
                        true,
                    ));
                }
                (_, _, sanitized, _) => {
                    steps.push(Step::tool(
                        "books.preview_bank_csv",
                        sanitized.map(|(m, _)| Value::Object(whole(m))),
                        "Resolve the flagged rows or mapping issues with row_decisions, columns, positive_purchases, or rules, then preview again.",
                        true,
                    ));
                }
            }
        }
        _ => {}
    }
    steps
}

/// As in the live viewer, apply only new journal lines and rehash only
/// new or changed files. Always compare the database with the journal.
/// Never cache a count: the day, settings and disk can change independently.
#[derive(Default)]
pub(super) struct AttentionReader {
    snapshot: Option<ledger_store::Snapshot>,
    verified: ledger_package::verified::VerifiedFiles,
}

impl AttentionReader {
    fn read(
        &mut self,
        store: &ledger_store::Store,
        today: chrono::NaiveDate,
        settings: &ledger_package::Settings<'_>,
    ) -> Vec<ledger_package::Attention> {
        if let Some(snap) = &mut self.snapshot
            && snap.refresh().is_err()
        {
            self.snapshot = None;
        }
        if self.snapshot.is_none() {
            self.snapshot = ledger_store::Snapshot::load(store.data_dir()).ok();
        }
        let Some(snap) = &self.snapshot else {
            // The store can still report an unreadable journal projection.
            return ledger_package::find(store, today, settings);
        };
        let (_, integrity) = self.verified.check(snap);
        ledger_package::find_with(snap, today, settings, &integrity)
    }
}

fn attention_settings(cfg: &crate::settings::Settings) -> ledger_package::Settings<'_> {
    ledger_package::Settings {
        company: &cfg.company,
        cash_accounts: &cfg.roles.cash,
        financing_accounts: &cfg.roles.financing,
        investing_accounts: &cfg.roles.investing,
    }
}

/// The full list for a checkpoint or books.start. Subject-specific steps
/// below are computed inside an open write, directly on the writer.
pub(super) fn attention(
    server: &BooksServer,
    store: &ledger_store::Store,
    today: chrono::NaiveDate,
) -> Vec<ledger_package::Attention> {
    let cfg = server.settings();
    let settings = attention_settings(&cfg);
    server
        .store
        .attention
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .read(store, today, &settings)
}

/// The attention items about the subject of the call, as steps.
fn attention_steps(
    server: &BooksServer,
    subject: Subject,
    store: &ledger_store::Store,
) -> Vec<Step> {
    let cfg = server.settings();
    let settings = attention_settings(&cfg);
    let today = ledger_core::settings::today_in(cfg.timezone.as_deref());
    ledger_package::find_with(store, today, &settings, &Integrity::default())
        .into_iter()
        .filter(|a| match (subject, a.target) {
            (Subject::Entry(s), Target::Entry(t)) => s == t,
            (Subject::Invoice(s), Target::Invoice(t)) => s == t,
            _ => false,
        })
        .filter_map(|a| {
            let (tool, args) = a.tool?;
            let args = if args.is_null() {
                match (a.target, tool.as_str()) {
                    (
                        Target::Entry(id),
                        "books.attach_receipt"
                        | "books.set_entry_party"
                        | "books.set_entry_settles",
                    ) => Some(json!({ "entry_id": id })),
                    _ => None,
                }
            } else {
                Some(args)
            };
            let title: String = a.title.chars().take(160).collect();
            Some(Step::tool(
                &tool,
                args,
                &title,
                a.severity == Severity::Problem,
            ))
        })
        .take(4)
        .collect()
}

/// What a call touched, for the attention filter.
#[derive(Clone, Copy)]
enum Subject {
    Entry(u64),
    Invoice(u64),
}

fn subject_of(args: Option<&Map<String, Value>>, result: &Value) -> Option<Subject> {
    let pick = |k: &str| {
        result
            .get(k)
            .or_else(|| args.and_then(|a| a.get(k)))
            .and_then(Value::as_u64)
    };
    pick("entry_id")
        .map(Subject::Entry)
        .or_else(|| pick("invoice_id").map(Subject::Invoice))
}

/// The fallback of a tool that changes things and has nothing particular
/// to follow it.
fn digest_step() -> Step {
    Step::tool(
        "books.digest",
        None,
        "See what changed and offer it to the human.",
        false,
    )
}

/// Whether a call that succeeded is a confirmed change, whose answer says
/// what else is open (INVARIANT 6); `books.digest` says it in its own body.
pub(crate) fn checkpoint(tool: &str, args: Option<&Map<String, Value>>) -> bool {
    calls::is_write_call(tool, args)
        && TABLE
            .iter()
            .any(|(n, needs)| *n == tool && *needs == Needs::PostWhenConfirmed)
}

/// The step for `open` items; none when nothing is open.
fn open_step(open: usize) -> Option<Step> {
    if open == 0 {
        return None;
    }
    let items = if open == 1 { "item" } else { "items" };
    let why = format!(
        "{open} {items} in Needs attention. Call books.start now unless already reviewed since the last change. Review every item. Resolve all authorized work. Ask for missing evidence or approval. Report remaining blockers once."
    );
    Some(Step::tool("books.start", None, &why, true))
}

/// What the books have open now, as that step.
pub(crate) fn open_now(server: &BooksServer, store: &ledger_store::Store) -> Option<Step> {
    let today = ledger_core::settings::today_in(server.settings().timezone.as_deref());
    open_step(attention(server, store, today).len())
}

/// Say on a [`checkpoint`]'s answer how much needs attention (INVARIANT
/// 6). Called once the call is closed, for a caller who may read the books:
/// the finder reads the committed journal, and counts an open call's own
/// work wrongly.
pub(crate) fn nudge(server: &BooksServer, out: &mut Result<CallToolResponse, rmcp::ErrorData>) {
    let Ok(CallToolResponse::Complete(r)) = out else {
        return;
    };
    if r.is_error == Some(true) {
        return;
    }
    let Some(Value::Object(mut body)) = r.structured_content.clone() else {
        return;
    };
    let Ok(Some(step)) = server.lock().map(|store| open_now(server, &store)) else {
        return;
    };
    if let Value::Array(steps) = body.entry("next_steps").or_insert_with(|| json!([])) {
        steps.push(step.to_json());
    }
    set_body(r, Value::Object(body));
}

/// Make `after` the answer's body: the structure, and the text block that
/// says the same JSON (server.rs INVARIANT 1).
fn set_body(r: &mut CallToolResult, after: Value) {
    let before = r.structured_content.take();
    for c in &mut r.content {
        if let ContentBlock::Text(t) = c
            && serde_json::from_str::<Value>(&t.text).ok() == before
        {
            t.text = after.to_string();
        }
    }
    r.structured_content = Some(after);
}

/// Put the envelope on a tool's answer (INVARIANT 1). `wrote` is the head
/// after the call's last write, when it wrote.
pub(crate) fn apply(
    server: &BooksServer,
    tool: &str,
    args: Option<&Map<String, Value>>,
    out: Result<CallToolResponse, rmcp::ErrorData>,
) -> Result<CallToolResponse, rmcp::ErrorData> {
    let Ok(CallToolResponse::Complete(mut r)) = out else {
        return out;
    };
    if r.is_error == Some(true) {
        // INVARIANT 4.
        let text = r
            .content
            .iter()
            .find_map(|c| match c {
                ContentBlock::Text(t) => Some(t.text.as_str()),
                _ => None,
            })
            .unwrap_or("");
        let guards = guards::from_refusal(tool, text);
        if !guards.is_empty() && r.structured_content.is_none() {
            r.structured_content = Some(json!({ "guards": guards }));
        }
        return Ok(CallToolResponse::Complete(r));
    }
    let Some(Value::Object(mut body)) = r.structured_content.clone() else {
        return Ok(CallToolResponse::Complete(r));
    };
    let mutating = mutating_tools().contains(tool);
    let result = Value::Object(body.clone());
    let mut steps = tool_steps(tool, args, &result);
    let head = if mutating {
        server.lock().ok().map(|store| {
            let (seq, hash) = store.head();
            if let Some(subject) = subject_of(args, &result)
                && steps.iter().all(|s| !s.required)
            {
                steps.extend(attention_steps(server, subject, &store));
            }
            json!({ "seq": seq, "hash": hash })
        })
    } else {
        None
    };
    if mutating && steps.is_empty() {
        steps.push(digest_step());
    }
    // A tool that can change the books always says what follows; a read
    // says it only when something does, so what it says is what a resource
    // of the same name says (`books://settings` is `books.settings`).
    // `guards` is on a refusal (above) and `warnings` is the tool's own:
    // a success that has none says none, as the tools always did.
    if !body.contains_key("next_steps") && (mutating || !steps.is_empty()) {
        body.insert(
            "next_steps".into(),
            Value::Array(steps.iter().map(Step::to_json).collect()),
        );
    }

    if let Some(head) = head {
        body.entry("head").or_insert(head);
    }
    set_body(&mut r, Value::Object(body));
    Ok(CallToolResponse::Complete(r))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preview_gets_its_confirm_step() {
        let args = json!({"entry_id": 3}).as_object().cloned().unwrap();
        let steps = tool_steps(
            "books.post_entry",
            Some(&args),
            &json!({"entry_id": 3, "preview": "abc", "status": "preview"}),
        );
        assert_eq!(steps.len(), 1);
        let a = steps[0].args.as_ref().unwrap();
        assert_eq!(a["confirmed"], true);
        assert_eq!(a["preview"], "abc");
        assert!(steps[0].required);
    }

    /// INVARIANT 6: where it is said, and what: nothing for nothing open.
    #[test]
    fn the_open_count_is_said_at_checkpoints_only() {
        assert!(open_step(0).is_none());
        for (n, says) in [
            (1, "1 item in Needs attention. Call books.start now"),
            (25, "25 items in Needs attention. Call books.start now"),
        ] {
            let step = open_step(n).unwrap().to_json();
            assert!(step["why"].as_str().unwrap().starts_with(says), "{step}");
            assert_eq!(step["required"], true, "{step}");
            assert!(step.to_string().len() < 300, "{step}");
        }
        let yes = json!({"confirmed": true}).as_object().cloned();
        for tool in BooksServer::tool_router().list_all() {
            let previews = TABLE
                .iter()
                .any(|(n, needs)| *n == tool.name && *needs == Needs::PostWhenConfirmed);
            assert!(!checkpoint(&tool.name, None), "{}", tool.name);
            assert_eq!(
                checkpoint(&tool.name, yes.as_ref()),
                previews,
                "{}",
                tool.name
            );
        }
    }

    #[test]
    fn every_step_a_tool_names_exists() {
        let names: HashSet<String> = BooksServer::tool_router()
            .list_all()
            .into_iter()
            .map(|t| t.name.to_string())
            .collect();
        let result = json!({"entry_id": 1, "file": {"download": "x"}});
        for tool in mutating_tools() {
            for s in tool_steps(tool, Some(&Map::new()), &result)
                .into_iter()
                .chain([digest_step()])
            {
                if let Some(t) = s.tool {
                    assert!(
                        names.contains(&t),
                        "{tool}: step names {t}, which is no tool"
                    );
                }
            }
        }
    }
}
