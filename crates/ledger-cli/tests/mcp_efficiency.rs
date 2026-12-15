//! Opt-in MCP response-efficiency measurement harness.
//!
//! Measures ACTUAL JSON-RPC 2.0 responses returned by a real `wanderbooks server`
//! over its local MCP HTTP/Unix-socket endpoint (`common::Home`, `common::Server`,
//! `common::Place`, `common::Books`) against disposable populated fixtures only.
//!
//! NEVER reads live books, user `$HOME`, user config, external services, MCP apps,
//! or external agents. Every fixture is created inside a fresh `tempfile::TempDir`
//! with an isolated environment and verified with `home.assert_hidden`.
//!
//! ## Reproducible commands
//!
//! Headless / server-only (synthetic populated studio + `p2-served` fixture):
//! ```bash
//! CARGO_PROFILE_DEV_DEBUG=0 CARGO_BUILD_JOBS=4 \
//!   prlimit --core=1:1 -- rustup run 1.100.1 cargo test -p ledger-cli \
//!   --no-default-features --test mcp_efficiency -- --ignored --nocapture
//! ```
//!
//! Full build including the viewer's Juniper Studio LLC demo books (`gui` feature):
//! ```bash
//! CARGO_PROFILE_DEV_DEBUG=0 CARGO_BUILD_JOBS=4 \
//!   prlimit --core=1:1 -- rustup run 1.100.1 cargo test -p ledger-cli \
//!   --test mcp_efficiency measure_mcp_responses_demo_books -- --ignored --exact --nocapture
//! ```
//!
//! Fast self-checks (byte/token accounting and deterministic projection invariants)
//! run by default with normal `cargo test -p ledger-cli --no-default-features --test mcp_efficiency`.

mod common;

use chrono::{Datelike, Days, Months, NaiveDate};
use common::{Books, Home, Place, TIMEOUT};
use ledger_core::arap::DocumentLine;
use ledger_core::kernel::{Amount, Rounding, round_places};
use ledger_core::money::{add_in_range, sub_in_range};
use ledger_core::{
    AccountType, CloseTo, Currency, Dated1099, Decision1099, Form1099, Frequency, InstrumentKind,
    Money, NewAsset, NewRecurring, NewSchedule, PartyField, ProjectFacts, ProjectKind, Role,
    ScheduleKind, Side, W9Facts,
};
use ledger_store::{Statement, Store, StoreError, Subject};
use rust_decimal::Decimal;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::Path;

/// Fixed reference date for deterministic synthetic and demo fixtures.
const FIXED_TODAY: NaiveDate = match NaiveDate::from_ymd_opt(2026, 6, 15) {
    Some(d) => d,
    None => unreachable!(),
};

/// Synthetic company settings for the headless populated studio fixture.
const SYNTHETIC_STUDIO_TOML: &str = r#"[company]
name = "Northwind Design Studio LLC"
entity_type = "LLC, single-member"
tax_classification = "disregarded entity"
fiscal_year_start = "01-01"
formation_state = "OR"
formed = "2025-03-01"
ein = "00-0000000"
address = "1200 NW Synthetic Way, Portland, OR 97209"
owner = "Alex Mercer"

[books]
accounting_basis = "accrual"
receipt_threshold = "25.00"
close_into = "3000"
close_sweep = ["3100"]
cash_accounts = ["1000", "1010"]
"#;

/// Labeled token estimate: `floor(UTF-8 bytes / 4)`.
/// Clearly an approximation, not a provider tokenizer count.
fn est_tokens(utf8_bytes: usize) -> usize {
    utf8_bytes / 4
}

fn pct_reduction(before: usize, after: usize) -> f64 {
    if before == 0 {
        0.0
    } else {
        ((before.saturating_sub(after)) as f64 / before as f64) * 100.0
    }
}

/// Exact byte measurements captured from one real JSON-RPC exchange.
#[derive(Debug, Clone)]
struct Measurement {
    family: &'static str,
    label: String,
    method_or_tool: String,
    http_status: u16,
    is_sse: bool,
    is_error: bool,
    /// Raw HTTP response body bytes (including SSE `data: ...\n\n` framing when streamed).
    http_body_bytes: usize,
    /// Exact verbatim UTF-8 bytes of the JSON-RPC 2.0 message payload on the wire.
    wire_bytes: usize,
    /// Compact re-serialized `serde_json::to_string(&parsed).len()`, checked against `wire_bytes`.
    reparsed_wire_bytes: usize,
    /// Compact JSON UTF-8 bytes of `result.structuredContent` (0 if absent).
    structured_bytes: usize,
    /// Unescaped UTF-8 bytes of text blocks (`result.content[*].text`, `result.contents[*].text`,
    /// or `result.messages[*].content.text`).
    text_bytes: usize,
    /// Unescaped UTF-8 bytes of base64 `blob` blocks (`result.contents[*].blob`, e.g. inline PNG).
    inline_blob_bytes: usize,
    /// JSON-encoded bytes of `result.content` / `result.contents` / `result.messages` inside wire JSON
    /// (captures JSON string escaping tax for `\"`, `\n`, `\\`).
    wire_content_bytes: usize,
    /// Out-of-band file bytes verified via `/b/{book}/x/ex_...` (0 if none).
    handed_file_bytes: usize,
    /// Optional concise item/row count note (never raw payload text).
    note: String,
}

/// One deterministic projection modeled from actual measured JSON-RPC reply(s).
#[derive(Debug, Clone)]
struct ModeledProjection {
    id: &'static str,
    target: String,
    mechanism: &'static str,
    baseline_kind: &'static str,
    baseline_bytes: usize,
    projected_bytes: usize,
}

impl ModeledProjection {
    fn new(
        id: &'static str,
        target: impl Into<String>,
        mechanism: &'static str,
        baseline_kind: &'static str,
        baseline_bytes: usize,
        projected_bytes: usize,
    ) -> Self {
        assert!(
            projected_bytes <= baseline_bytes,
            "deterministic projection {id} increased size ({projected_bytes} > {baseline_bytes})"
        );
        Self {
            id,
            target: target.into(),
            mechanism,
            baseline_kind,
            baseline_bytes,
            projected_bytes,
        }
    }
}

/// Raw MCP HTTP session built directly on `common::Home` and `common::mcp_http_builder`,
/// capturing verbatim HTTP body and verbatim JSON-RPC line bytes before parsing.
struct RawSession {
    http: reqwest::Client,
    book: String,
    token: String,
    session: Option<String>,
    version: Option<String>,
    next_id: u64,
    rt: tokio::runtime::Runtime,
}

struct RawReply {
    http_status: u16,
    is_sse: bool,
    http_body_bytes: usize,
    wire_raw: String,
    parsed: Value,
}

impl RawSession {
    fn new(home: &Home, book: &str) -> Self {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let http = common::mcp_http_builder(home)
            .timeout(TIMEOUT)
            .build()
            .unwrap();
        let token = home.token(book);
        Self {
            http,
            book: book.to_string(),
            token,
            session: None,
            version: None,
            next_id: 10_000,
            rt,
        }
    }

    fn send_raw(&mut self, body_text: &str, method_hint: Option<&str>) -> Vec<RawReply> {
        let mut req = self
            .http
            .post(format!("http://localhost/b/{}/mcp", self.book))
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .bearer_auth(&self.token)
            .body(body_text.to_string());
        if let Some(s) = &self.session {
            req = req.header("mcp-session-id", s);
        }
        if let Some(v) = &self.version {
            req = req.header("mcp-protocol-version", v);
        }
        let (status, headers, body) = self.rt.block_on(async {
            let r = req.send().await.expect("server MCP socket answered");
            let status = r.status().as_u16();
            let headers = r.headers().clone();
            let body = r.text().await.unwrap_or_default();
            (status, headers, body)
        });
        if method_hint == Some("initialize")
            && let Some(s) = headers.get("mcp-session-id").and_then(|v| v.to_str().ok())
        {
            self.session = Some(s.to_string());
        }
        let ctype = headers
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        let is_sse = ctype.starts_with("text/event-stream");
        let is_json = ctype.starts_with("application/json");
        let http_body_bytes = body.len();

        let raw_messages: Vec<String> = if is_sse {
            body.lines()
                .filter_map(|l| l.strip_prefix("data:"))
                .map(str::trim)
                .filter(|d| !d.is_empty())
                .map(str::to_string)
                .collect()
        } else if is_json && !body.trim().is_empty() {
            vec![body.trim().to_string()]
        } else {
            Vec::new()
        };

        let mut replies = Vec::new();
        for raw in raw_messages {
            let parsed: Value = serde_json::from_str(&raw)
                .unwrap_or_else(|e| panic!("server returned non-JSON ({e}): {raw}"));
            if method_hint == Some("initialize")
                && let Some(v) = parsed
                    .pointer("/result/protocolVersion")
                    .and_then(Value::as_str)
            {
                self.version = Some(v.to_string());
            }
            if parsed.get("id").is_none() && parsed.get("method").is_some() {
                continue;
            }
            replies.push(RawReply {
                http_status: status,
                is_sse,
                http_body_bytes,
                wire_raw: raw,
                parsed,
            });
        }
        replies
    }

    fn rpc(&mut self, method: &str, params: Value) -> RawReply {
        let id = self.next_id;
        self.next_id += 1;
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let text = common::with_request_key(&msg.to_string());
        let mut replies = self.send_raw(&text, Some(method));
        assert_eq!(
            replies.len(),
            1,
            "expected exactly 1 JSON-RPC reply for {method} (id {id}), got {}",
            replies.len()
        );
        let reply = replies.remove(0);
        assert_eq!(
            reply.http_status, 200,
            "{method} HTTP {}",
            reply.http_status
        );
        assert_eq!(reply.parsed["id"], json!(id), "{method} reply id mismatch");
        reply
    }

    fn initialize(&mut self, client: &str) -> RawReply {
        let init = self.rpc(
            "initialize",
            json!({
                "protocolVersion": common::PROTOCOL,
                "capabilities": {},
                "clientInfo": {"name": client, "version": "0.1.0"}
            }),
        );
        assert!(init.parsed.get("result").is_some(), "initialize failed");
        let notif = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        let _ = self.send_raw(&notif.to_string(), None);
        init
    }

    fn call_raw(&mut self, tool: &str, args: Value) -> RawReply {
        self.rpc("tools/call", json!({"name": tool, "arguments": args}))
    }

    fn put_upload(&mut self, upload_id: &str, bytes: &[u8]) {
        let req = self
            .http
            .put(format!("http://localhost/b/{}/u/{upload_id}", self.book))
            .bearer_auth(&self.token)
            .body(bytes.to_vec());
        let status = self.rt.block_on(async {
            req.send()
                .await
                .expect("upload socket answered")
                .status()
                .as_u16()
        });
        assert_eq!(status, 200, "upload {upload_id} failed with HTTP {status}");
    }

    /// Fetch and SHA-256 verify a `HandedFile` returned by a tool.
    fn verify_handed_file(&mut self, file: &Value) -> usize {
        let command = file["download"]
            .as_str()
            .unwrap_or_else(|| panic!("no download command in HandedFile"));
        let id = command
            .split(' ')
            .find(|w| w.starts_with("ex_"))
            .unwrap_or_else(|| panic!("no export id in download command"));
        let req = self
            .http
            .get(format!("http://localhost/b/{}/x/{id}", self.book))
            .bearer_auth(&self.token);
        let (status, bytes) = self.rt.block_on(async {
            let r = req.send().await.expect("export download socket answered");
            let status = r.status().as_u16();
            let bytes = r.bytes().await.unwrap_or_default().to_vec();
            (status, bytes)
        });
        assert_eq!(
            status, 200,
            "fetching handed file {id} failed: HTTP {status}"
        );
        assert_eq!(
            file["size_bytes"],
            json!(bytes.len()),
            "handed file size mismatch for {id}"
        );
        assert_eq!(
            file["sha256"],
            json!(ledger_store::journal::sha256_hex(&bytes)),
            "handed file SHA-256 mismatch for {id}"
        );
        bytes.len()
    }

    fn end(&mut self) {
        let Some(s) = self.session.take() else {
            return;
        };
        let req = self
            .http
            .delete(format!("http://localhost/b/{}/mcp", self.book))
            .header("mcp-session-id", s)
            .bearer_auth(&self.token);
        let _ = self.rt.block_on(async { req.send().await });
    }
}

/// Compute exact wire/structured/text byte metrics from a raw JSON-RPC reply.
fn analyze_reply(
    family: &'static str,
    label: impl Into<String>,
    method_or_tool: impl Into<String>,
    reply: &RawReply,
    handed_file_bytes: usize,
    note: impl Into<String>,
) -> Measurement {
    let wire_bytes = reply.wire_raw.len();
    let reparsed_wire_bytes = serde_json::to_string(&reply.parsed).unwrap().len();
    assert_eq!(
        wire_bytes, reparsed_wire_bytes,
        "wire JSON-RPC byte count diverged from compact serde_json re-serialization"
    );

    let is_error = reply.parsed.get("error").is_some()
        || reply.parsed.pointer("/result/isError") == Some(&json!(true));

    let structured_bytes = reply
        .parsed
        .pointer("/result/structuredContent")
        .map(|v| serde_json::to_string(v).unwrap().len())
        .unwrap_or(0);

    let mut text_bytes = 0usize;
    let mut inline_blob_bytes = 0usize;
    let mut wire_content_bytes = 0usize;

    if let Some(content) = reply.parsed.pointer("/result/content") {
        wire_content_bytes = serde_json::to_string(content).unwrap().len();
        if let Some(arr) = content.as_array() {
            for item in arr {
                if let Some(t) = item.get("text").and_then(Value::as_str) {
                    text_bytes += t.len();
                }
                if let Some(b) = item.get("data").and_then(Value::as_str) {
                    inline_blob_bytes += b.len();
                }
            }
        }
    } else if let Some(contents) = reply.parsed.pointer("/result/contents") {
        wire_content_bytes = serde_json::to_string(contents).unwrap().len();
        if let Some(arr) = contents.as_array() {
            for item in arr {
                if let Some(t) = item.get("text").and_then(Value::as_str) {
                    text_bytes += t.len();
                }
                if let Some(b) = item.get("blob").and_then(Value::as_str) {
                    inline_blob_bytes += b.len();
                }
            }
        }
    } else if let Some(messages) = reply.parsed.pointer("/result/messages") {
        wire_content_bytes = serde_json::to_string(messages).unwrap().len();
        if let Some(arr) = messages.as_array() {
            for m in arr {
                if let Some(t) = m.pointer("/content/text").and_then(Value::as_str) {
                    text_bytes += t.len();
                }
            }
        }
    }

    // Consistency checks against the real reply.
    assert!(wire_bytes > 0, "empty wire JSON-RPC reply");
    assert!(
        reply.http_body_bytes >= wire_bytes,
        "HTTP body ({}) smaller than JSON-RPC message ({wire_bytes})",
        reply.http_body_bytes
    );
    if structured_bytes > 0 && text_bytes > 0 {
        assert!(
            wire_bytes > structured_bytes + text_bytes,
            "wire bytes ({wire_bytes}) must exceed structured ({structured_bytes}) + text ({text_bytes})"
        );
    }

    Measurement {
        family,
        label: label.into(),
        method_or_tool: method_or_tool.into(),
        http_status: reply.http_status,
        is_sse: reply.is_sse,
        is_error,
        http_body_bytes: reply.http_body_bytes,
        wire_bytes,
        reparsed_wire_bytes,
        structured_bytes,
        text_bytes,
        inline_blob_bytes,
        wire_content_bytes,
        handed_file_bytes,
        note: note.into(),
    }
}

/// Assert no temp/home path or synthetic dummy TIN leaks in raw wire JSON.
fn assert_safe_wire(home: &Home, raw: &str) {
    home.assert_hidden(raw);
    for forbidden in ["00-0000001", "00-0000002", "000-00-0001"] {
        assert!(
            !raw.contains(forbidden),
            "unexpected synthetic TIN leaked in wire response"
        );
    }
}

// ---------------------------------------------------------------------------
// Deterministic projection transforms (MODELED, never modifying live behavior)
// ---------------------------------------------------------------------------

/// P1: Drop the duplicated JSON string in `result.content` when `result.structuredContent`
/// is present (modeling single-channel delivery of structured JSON on `tools/call`).
fn project_single_channel_wire(reply: &Value) -> Value {
    let mut v = reply.clone();
    if let Some(res) = v.get_mut("result").and_then(Value::as_object_mut)
        && res.contains_key("structuredContent")
        && res.contains_key("content")
    {
        res.insert("content".into(), json!([]));
    }
    v
}

/// P2: Replace duplicated JSON string in `result.content[0].text` with a fixed
/// 80-byte deterministic 1-line summary, keeping `structuredContent` intact.
fn project_structured_plus_summary_wire(reply: &Value) -> Value {
    let mut v = reply.clone();
    if let Some(res) = v.get_mut("result").and_then(Value::as_object_mut)
        && res.contains_key("structuredContent")
        && res.contains_key("content")
    {
        let summary =
            "ok: structuredContent returned (80-byte deterministic summary placeholder......)";
        assert_eq!(summary.len(), 80);
        res.insert("content".into(), json!([{"type": "text", "text": summary}]));
    }
    v
}

/// P3: On `books.handbook({section: "<id>"})`, omit the repeated 24-section `sections`
/// index array when `section` is already populated.
fn project_handbook_selected_omit_index(structured: &Value) -> Value {
    let mut v = structured.clone();
    if let Some(obj) = v.as_object_mut()
        && obj.get("section").is_some_and(|s| !s.is_null())
    {
        obj.remove("sections");
        obj.remove("read_first");
    }
    v
}

/// P4: On `books.start`, omit discoverable catalogs (`handbook_sections`, `prompts`)
/// already served by `books.handbook` and `prompts/list`, and prune empty arrays/nulls.
fn project_start_trim_catalogs(structured: &Value) -> Value {
    let mut v = structured.clone();
    if let Some(obj) = v.as_object_mut() {
        obj.remove("handbook_sections");
        obj.remove("prompts");
    }
    strip_null_empty_defaults(&v)
}

/// P5: Recursively strip `null`, empty arrays `[]`, empty objects `{}`, and `false` booleans
/// from a structured JSON value (modeling aggressive `skip_serializing_if` defaults).
fn strip_null_empty_defaults(v: &Value) -> Value {
    match v {
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, val) in map {
                let cleaned = strip_null_empty_defaults(val);
                let skip = match &cleaned {
                    Value::Null | Value::Bool(false) => true,
                    Value::Array(a) => a.is_empty(),
                    Value::Object(o) => o.is_empty(),
                    _ => false,
                };
                if !skip {
                    out.insert(k.clone(), cleaned);
                }
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(strip_null_empty_defaults).collect()),
        other => other.clone(),
    }
}

/// P6: Replace a homogeneous array of JSON objects at `array_key` with columnar
/// `{columns: [...], rows: [[...], ...]}` encoding, eliminating repeated keys per row.
fn project_tabular_array(structured: &Value, array_key: &str) -> Value {
    let mut v = structured.clone();
    let Some(obj) = v.as_object_mut() else {
        return v;
    };
    let Some(arr) = obj.get(array_key).and_then(Value::as_array) else {
        return v;
    };
    if arr.is_empty() {
        return v;
    }
    let mut cols: Vec<String> = Vec::new();
    for item in arr {
        if let Some(m) = item.as_object() {
            for k in m.keys() {
                if !cols.contains(k) {
                    cols.push(k.clone());
                }
            }
        }
    }
    if cols.is_empty() {
        return v;
    }
    let rows: Vec<Value> = arr
        .iter()
        .map(|item| {
            let row: Vec<Value> = cols
                .iter()
                .map(|c| item.get(c).cloned().unwrap_or(Value::Null))
                .collect();
            Value::Array(row)
        })
        .collect();
    obj.insert(
        array_key.to_string(),
        json!({"columns": cols, "rows": rows}),
    );
    v
}

/// First sentence helper for deterministic schema description compaction.
fn first_sentence(s: &str) -> String {
    let trimmed = s.trim();
    if let Some(idx) = trimmed.find(". ") {
        trimmed[..=idx].to_string()
    } else if trimmed.len() > 120 {
        let mut end = 120;
        while !trimmed.is_char_boundary(end) {
            end -= 1;
        }
        trimmed[..end].to_string()
    } else {
        trimmed.to_string()
    }
}

fn strip_schema_descriptions(v: &Value) -> Value {
    match v {
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, val) in map {
                if k == "description" || k == "title" {
                    continue;
                }
                out.insert(k.clone(), strip_schema_descriptions(val));
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(strip_schema_descriptions).collect()),
        other => other.clone(),
    }
}

/// P7a/b/c: Compact `tools/list` JSON-RPC reply deterministically.
fn project_tools_list(
    reply: &Value,
    strip_output_schema: bool,
    compact_desc: bool,
    strip_prop_desc: bool,
) -> Value {
    let mut v = reply.clone();
    let Some(tools) = v.pointer_mut("/result/tools").and_then(Value::as_array_mut) else {
        return v;
    };
    for t in tools {
        let Some(obj) = t.as_object_mut() else {
            continue;
        };
        if strip_output_schema {
            obj.remove("outputSchema");
        }
        if compact_desc && let Some(d) = obj.get("description").and_then(Value::as_str) {
            obj.insert("description".into(), Value::String(first_sentence(d)));
        }
        if strip_prop_desc && let Some(schema) = obj.get("inputSchema") {
            let compact = strip_schema_descriptions(schema);
            obj.insert("inputSchema".into(), compact);
        }
    }
    v
}

/// P9: Strip `next_steps` boilerplate from write acknowledgements and model single-channel.
fn project_write_ack_compact(reply: &Value) -> Value {
    let mut v = project_single_channel_wire(reply);
    if let Some(sc) = v
        .pointer_mut("/result/structuredContent")
        .and_then(Value::as_object_mut)
    {
        sc.remove("next_steps");
    }
    v
}

/// P10: Summary-only projection on list responses where detail tools already exist.
fn project_list_summary_only(structured: &Value, array_key: &str, keep_fields: &[&str]) -> Value {
    let mut v = structured.clone();
    let Some(arr) = v.get_mut(array_key).and_then(Value::as_array_mut) else {
        return v;
    };
    for item in arr {
        if let Some(obj) = item.as_object_mut() {
            obj.retain(|k, _| keep_fields.contains(&k.as_str()));
        }
    }
    v
}

// ---------------------------------------------------------------------------
// Synthetic populated studio fixture (headless, deterministic, disposable)
// ---------------------------------------------------------------------------

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn amount(&mut self, lo: u64, hi: u64) -> Decimal {
        let cents = lo * 100 + self.next() % ((hi - lo) * 100 + 1);
        Decimal::new(cents as i64, 2)
    }
    fn pick(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn usd(d: Decimal) -> Money {
    Money::new(d, Currency::USD)
}

fn dec(n: i64) -> Decimal {
    Decimal::from(n)
}

fn to_step(amount: Decimal, step: Decimal) -> Decimal {
    let steps = Amount::checked_div(amount, step)
        .and_then(|q| round_places(q, 0, Rounding::HalfToEven))
        .expect("step rounds");
    Amount::checked_mul(steps, step).expect("step fits")
}

fn month_day(month_start: NaiveDate, d: u32) -> NaiveDate {
    let last = (month_start + Months::new(1) - Days::new(1)).day();
    NaiveDate::from_ymd_opt(month_start.year(), month_start.month(), d.min(last)).expect("date")
}

/// Minimal valid one-page Helvetica PDF with extractable text.
fn synthetic_pdf(title: &str, lines: &[String]) -> Vec<u8> {
    let esc = |s: &str| {
        s.replace('\\', "\\\\")
            .replace('(', "\\(")
            .replace(')', "\\)")
    };
    let mut content = String::new();
    content.push_str("BT /F2 18 Tf 56 760 Td (");
    content.push_str(&esc(title));
    content.push_str(") Tj ET\n");
    let mut y = 732i32;
    for l in lines {
        content.push_str(&format!("BT /F1 10 Tf 56 {y} Td ({}) Tj ET\n", esc(l)));
        y = (y - 14).max(40);
    }
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R /F2 5 0 R >> >> /Contents 6 0 R >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>".to_string(),
        format!("<< /Length {} >>\nstream\n{content}endstream", content.len()),
    ];
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = pdf.len();
    pdf.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for off in offsets {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    pdf
}

fn synthetic_receipt_pdf(
    vendor: &str,
    date: NaiveDate,
    item: &str,
    amount: Decimal,
    paid: &str,
) -> Vec<u8> {
    synthetic_pdf(
        vendor,
        &[
            format!("Date: {date}"),
            format!("Item: {item}"),
            format!("Paid via: {paid}"),
            format!("TOTAL ${amount}"),
        ],
    )
}

/// Synthetic PDF with > 68 KiB of extractable text (exercises `books.get_receipt`
/// `view="text"` overflow to a handed-over text file past the 64 KiB cap).
fn synthetic_large_text_pdf() -> Vec<u8> {
    let mut lines = Vec::with_capacity(950);
    for i in 1..=950 {
        lines.push(format!(
            "Synthetic statement line {i:04}: quarterly architecture review deliverable item #{i:04} ref SYN-{i:05}"
        ));
    }
    synthetic_pdf("Large Synthetic Agreement", &lines)
}

struct BuiltFixture {
    place: Place,
    sample_entry_id: u64,
    sample_party_name: String,
    sample_invoice_ref: String,
    sample_bill_ref: String,
    sample_receipt_id: u64,
    large_text_attachment_id: Option<u64>,
    sample_asset_id: u64,
    sample_project_name: String,
    closed_date: String,
}

/// Build a deterministic 15-month synthetic studio book directly through `ledger_store::Store`
/// (works with `--no-default-features`, zero live data/home/config).
fn build_synthetic_studio(today: NaiveDate) -> Result<BuiltFixture, StoreError> {
    let place = Place::new("mcp-eff-synth");
    let source = tempfile::Builder::new()
        .prefix("wb-mcp-eff-src-")
        .tempdir()
        .unwrap();
    let mut s = Store::create(&source.path().join("books-data"), Currency::USD)?;
    let import =
        ledger_config::codec::import(SYNTHETIC_STUDIO_TOML, None, s.ledger().settings(), "USD")
            .map_err(|e| StoreError::Io(std::io::Error::other(e)))?;
    s.adopt_settings(
        &import.changes,
        &ledger_core::settings::Source {
            decided_by: "fixture".into(),
            decided_on: NaiveDate::from_ymd_opt(2025, 3, 1).unwrap(),
            citation: None,
            note: None,
        },
    )?;

    let mut rng = Rng(0x5eed_9876);
    let start = NaiveDate::from_ymd_opt(today.year(), today.month(), 1).unwrap() - Months::new(15);
    let this_month = NaiveDate::from_ymd_opt(today.year(), today.month(), 1).unwrap();

    let acct = |s: &mut Store,
                code: &str,
                name: &str,
                t: AccountType,
                tax: Option<&str>|
     -> Result<u64, StoreError> {
        let id = s.add_account(code, name, t, None, false)?;
        if let Some(c) = tax {
            s.set_account_tax(id, Some(c), None)?;
        }
        Ok(id)
    };

    use AccountType::*;
    let checking = acct(&mut s, "1000", "Operating Checking", Asset, None)?;
    let savings = acct(&mut s, "1010", "Savings", Asset, None)?;
    let prepaid = acct(&mut s, "1300", "Prepaid Insurance", Asset, None)?;
    let equipment = acct(&mut s, "1500", "Computer Equipment", Asset, None)?;
    let accum = acct(&mut s, "1510", "Accumulated Depreciation", Asset, None)?;
    let card = acct(&mut s, "2100", "Business Credit Card", Liability, None)?;
    let capital = acct(&mut s, "3000", "Owner's Capital", Equity, None)?;
    let draws = acct(&mut s, "3100", "Owner's Draws", Equity, None)?;
    let _services = acct(
        &mut s,
        "4000",
        "Design Services",
        Revenue,
        Some("gross_receipts"),
    )?;
    let templates = acct(
        &mut s,
        "4100",
        "Template Sales",
        Revenue,
        Some("gross_receipts"),
    )?;
    let fees = acct(
        &mut s,
        "6000",
        "Platform Fees",
        Expense,
        Some("commissions_fees"),
    )?;
    let contract = acct(
        &mut s,
        "6050",
        "Contract Labor",
        Expense,
        Some("contract_labor"),
    )?;
    let software = acct(
        &mut s,
        "6100",
        "Software & Subscriptions",
        Expense,
        Some("office_expense"),
    )?;
    let rent = acct(
        &mut s,
        "6200",
        "Studio Rent",
        Expense,
        Some("rent_property"),
    )?;
    let insurance = acct(&mut s, "6300", "Insurance", Expense, Some("insurance"))?;
    let advertising = acct(&mut s, "6400", "Advertising", Expense, Some("advertising"))?;
    let meals = acct(&mut s, "6500", "Meals", Expense, Some("meals"))?;
    let travel = acct(&mut s, "6600", "Travel", Expense, Some("travel"))?;
    let supplies = acct(&mut s, "6700", "Office Supplies", Expense, Some("supplies"))?;
    let depreciation = acct(
        &mut s,
        "6800",
        "Depreciation",
        Expense,
        Some("depreciation"),
    )?;
    let bank_fees = acct(&mut s, "6900", "Bank Fees", Expense, None)?;

    // Projects / classes.
    let client_class = s.add_project(
        "Client work",
        &ProjectFacts {
            description: Some("Design engagements for studio clients".into()),
            kind: Some(ProjectKind::Client),
            ..Default::default()
        },
    )?;
    let template_class = s.add_project(
        "Templates",
        &ProjectFacts {
            description: Some("Digital template catalog sold via platform".into()),
            kind: Some(ProjectKind::Internal),
            started_on: Some(start),
            ..Default::default()
        },
    )?;

    let decided = |form| {
        Dated1099::from_beginning(
            Decision1099::Files(form),
            Some(ledger_core::settings::Source {
                decided_by: "Alex Mercer".into(),
                decided_on: start,
                citation: None,
                note: None,
            }),
        )
    };
    let sam = s.add_vendor("Sam Okafor")?;
    s.set_vendor_1099(sam, &decided(Form1099::Nec), Some(true))?;
    let riley = s.add_vendor("Riley Chen")?;
    s.set_vendor_1099(riley, &decided(Form1099::Nec), Some(false))?;
    let landlord = s.add_vendor("Everett Lofts LLC")?;
    s.set_vendor_1099(landlord, &decided(Form1099::Misc), Some(true))?;
    let host_vendor = s.add_vendor("Cascade Cloud Services")?;

    s.add_instrument(
        InstrumentKind::BusinessCard,
        "Business credit card",
        Some("4242"),
        None,
        card,
    )?;

    let customers: Vec<u64> = [
        "Fern & Field Coffee",
        "Bramble Outdoor Co.",
        "Pacific Clinics",
        "Harbor Records",
        "Larkspur Bakery",
    ]
    .iter()
    .map(|n| s.add_customer(n))
    .collect::<Result<_, _>>()?;

    let harbor_started = start + Months::new(12);
    let harbor_project = s.add_project(
        "Harbor app",
        &ProjectFacts {
            description: Some("Speculative events app for Harbor Records".into()),
            kind: Some(ProjectKind::OnSpec),
            party: s.ledger().party_of_customer(customers[3]),
            started_on: Some(harbor_started),
            ..Default::default()
        },
    )?;

    // Enrich parties with roles, W-9 metadata (last4 only), notes.
    let sam_party = s.ledger().party_of_vendor(sam).expect("sam party");
    s.set_party_role(sam_party, Role::Contractor, true)?;
    s.set_party_w9(
        sam_party,
        Some(W9Facts {
            received: start + Days::new(15),
            entity_type: "Individual/sole proprietor".into(),
            exempt_payee_code: None,
            fatca_code: None,
            tin_last4: "4821".into(),
            kept_at: "wanderbooks vault".into(),
            vault_record: None,
        }),
    )?;
    s.update_party(
        sam_party,
        PartyField::Notes(Some("Synthetic illustration contractor.".into())),
    )?;
    let riley_party = s.ledger().party_of_vendor(riley).expect("riley party");
    s.set_party_role(riley_party, Role::Contractor, true)?;
    let alex = s.add_party("Alex Mercer", &[Role::Member])?;
    let card_issuer = s.add_party("Synthetic Card Bank", &[Role::FinancialInstitution])?;
    let platform_party = s.add_party("Template Platform Co", &[Role::PayoutPlatform])?;

    // Helper to post a 2-line entry with optional receipt, vendor, and class.
    let post = |s: &mut Store,
                date: NaiveDate,
                desc: &str,
                dr: u64,
                cr: u64,
                amt: Decimal,
                rec: Option<(&str, Vec<u8>)>,
                vendor: Option<u64>,
                class: Option<u32>|
     -> Result<(u64, Option<u64>), StoreError> {
        let id = s.create_entry(date, desc)?;
        s.add_line(id, dr, Side::Debit, usd(amt))?;
        s.add_line(id, cr, Side::Credit, usd(amt))?;
        if let Some(c) = class {
            s.set_line_class(id, 0, Some(c))?;
        }
        let att_id = if let Some((name, bytes)) = rec {
            let (aid, _, _) = s.attach_receipt(Some(id), name, "application/pdf", &bytes, None)?;
            Some(aid)
        } else {
            None
        };
        s.post_entry(id)?;
        if let Some(v) = vendor {
            s.set_entry_vendor(id, Some(v))?;
        }
        Ok((id, att_id))
    };

    // Opening contribution.
    let (open_id, _) = post(
        &mut s,
        start,
        "Owner initial capital contribution",
        checking,
        capital,
        dec(18_000),
        None,
        None,
        None,
    )?;
    s.set_entry_party(open_id, Some(alex))?;

    // Company documents + large-text PDF (> 64 KiB text).
    let (articles, _, _) = s.file_document(
        "other",
        "articles-of-organization.pdf",
        "application/pdf",
        &synthetic_pdf(
            "Articles of Organization",
            &[
                "Northwind Design Studio LLC".into(),
                "Synthetic synthetic-only fixture company document".into(),
            ],
        ),
        Some("Company formation filing"),
    )?;
    s.link_attachment(articles, Subject::Company)?;
    let (large_doc, _, _) = s.file_document(
        "contract",
        "master-services-handbook.pdf",
        "application/pdf",
        &synthetic_large_text_pdf(),
        Some("Large text document for >64 KiB extraction test"),
    )?;
    s.link_attachment(large_doc, Subject::Company)?;

    // Fixed asset: laptop purchased in month 2, depreciated monthly.
    let laptop_date = month_day(start + Months::new(1), 12);
    let (laptop_entry, laptop_rec) = post(
        &mut s,
        laptop_date,
        "Workstation laptop purchase",
        equipment,
        checking,
        dec(3600),
        Some((
            "laptop-invoice.pdf",
            synthetic_receipt_pdf(
                "Hardware Depot",
                laptop_date,
                "14-inch Studio Laptop",
                dec(3600),
                "ACH",
            ),
        )),
        None,
        None,
    )?;
    let asset = s.register_asset(NewAsset {
        description: "Studio Laptop 14-inch".into(),
        in_service_date: laptop_date,
        cost: usd(dec(3600)),
        salvage_value: usd(dec(0)),
        useful_life_months: 36,
        cost_account: equipment,
        accum_depr_account: accum,
        expense_account: depreciation,
    })?;
    s.set_asset_tag(asset, "NW-0001")?;
    s.set_asset_basis(asset, ledger_core::AssetBasis::purchase())?;
    let (warranty, _, _) = s.file_document(
        "warranty",
        "laptop-applecare.pdf",
        "application/pdf",
        &synthetic_pdf(
            "AppleCare Warranty",
            &["Three-year hardware coverage for Studio Laptop".into()],
        ),
        Some("Hardware warranty"),
    )?;
    s.link_attachment(warranty, Subject::Asset(asset))?;

    // Prepaid insurance schedule (12 months).
    let ins_date = month_day(start + Months::new(2), 5);
    let _ = post(
        &mut s,
        ins_date,
        "Annual business liability insurance",
        prepaid,
        checking,
        dec(1200),
        Some((
            "insurance-policy.pdf",
            synthetic_receipt_pdf(
                "Pacific Mutual",
                ins_date,
                "12-month policy",
                dec(1200),
                "ACH",
            ),
        )),
        None,
        None,
    )?;
    s.register_schedule(NewSchedule {
        description: "Annual liability insurance".into(),
        kind: ScheduleKind::PrepaidExpense,
        total: usd(dec(1200)),
        start: ins_date,
        months: 12,
        balance_account: prepaid,
        pl_account: insurance,
        convention: ledger_core::ScheduleConvention::Daily,
    })?;

    // Recurring studio rent.
    s.register_recurring(NewRecurring {
        description: "Studio 4B monthly rent".into(),
        lines: vec![
            (rent, Side::Debit, usd(dec(1800))),
            (checking, Side::Credit, usd(dec(1800))),
        ],
        frequency: Frequency::Monthly,
        start: month_day(start, 1),
        end: None,
    })?;

    // Monthly operating loop across 15 months.
    let mut m = start;
    let mut month_index = 0u32;
    let mut open_invoices: Vec<(u64, NaiveDate, Decimal)> = Vec::new();
    let mut sample_invoice_id = 0u64;
    let mut sample_bill_id = 0u64;
    let mut sample_entry_id = laptop_entry;
    let sample_receipt_id = laptop_rec.unwrap();

    while m <= this_month {
        let current = m == this_month;
        let in_range = |d: NaiveDate| d <= today;
        let mut card_balance = Decimal::ZERO;

        for (vendor, item, lo, hi, d) in [
            ("Figma", "Organization Plan", 45u64, 45u64, 3u32),
            ("Adobe", "Creative Cloud All Apps", 59, 60, 7),
            ("Google Workspace", "Business Starter", 28, 28, 11),
        ] {
            let date = month_day(m, d);
            if !in_range(date) {
                continue;
            }
            let amt = rng.amount(lo, hi);
            post(
                &mut s,
                date,
                &format!("{vendor} — {item}"),
                software,
                card,
                amt,
                Some((
                    &format!("{}-{date}.pdf", vendor.to_lowercase().replace(' ', "-")),
                    synthetic_receipt_pdf(vendor, date, item, amt, "Visa ending 4242"),
                )),
                None,
                None,
            )?;
            card_balance = add_in_range(card_balance, amt);
        }

        if month_index.is_multiple_of(3) {
            let date = month_day(m, 14);
            if in_range(date) {
                let amt = rng.amount(150, 380);
                post(
                    &mut s,
                    date,
                    "Portfolio ad campaign",
                    advertising,
                    card,
                    amt,
                    Some((
                        "ads.pdf",
                        synthetic_receipt_pdf(
                            "Ad Network",
                            date,
                            "Sponsored posts",
                            amt,
                            "Visa ending 4242",
                        ),
                    )),
                    None,
                    None,
                )?;
                card_balance = add_in_range(card_balance, amt);
            }
        }

        let meal_date = month_day(m, 17);
        if in_range(meal_date) {
            let amt = rng.amount(28, 85);
            post(
                &mut s,
                meal_date,
                "Client lunch — project kickoff",
                meals,
                card,
                amt,
                Some((
                    "lunch.pdf",
                    synthetic_receipt_pdf(
                        "Local Bistro",
                        meal_date,
                        "Lunch for 2",
                        amt,
                        "Visa ending 4242",
                    ),
                )),
                None,
                None,
            )?;
            card_balance = add_in_range(card_balance, amt);
        }

        if month_index == 7 {
            let tdate = month_day(m, 9);
            if in_range(tdate) {
                let amt = dec(1220);
                post(
                    &mut s,
                    tdate,
                    "Client workshop flights and hotel",
                    travel,
                    card,
                    amt,
                    Some((
                        "travel.pdf",
                        synthetic_receipt_pdf(
                            "Regional Air",
                            tdate,
                            "Round trip + hotel",
                            amt,
                            "Visa ending 4242",
                        ),
                    )),
                    None,
                    None,
                )?;
                card_balance = add_in_range(card_balance, amt);
            }
        }

        if month_index % 4 == 2 {
            let sdate = month_day(m, 21);
            if in_range(sdate) {
                let amt = rng.amount(45, 160);
                post(
                    &mut s,
                    sdate,
                    "Studio paper, ink, and supplies",
                    supplies,
                    card,
                    amt,
                    Some((
                        "supplies.pdf",
                        synthetic_receipt_pdf(
                            "Art Supply Co",
                            sdate,
                            "Supplies",
                            amt,
                            "Visa ending 4242",
                        ),
                    )),
                    None,
                    None,
                )?;
                card_balance = add_in_range(card_balance, amt);
            }
        }

        // Card payment.
        let pay_date = month_day(m, 25);
        if in_range(pay_date) && card_balance > Decimal::ZERO {
            let (paid, _) = post(
                &mut s,
                pay_date,
                "Credit card statement payment",
                card,
                checking,
                card_balance,
                Some((
                    "card-payment.pdf",
                    synthetic_receipt_pdf(
                        "Synthetic Card Bank",
                        pay_date,
                        "Statement balance",
                        card_balance,
                        "ACH",
                    ),
                )),
                None,
                None,
            )?;
            s.set_entry_party(paid, Some(card_issuer))?;
        }

        // Client invoices: 2 per month.
        for k in 0..2u32 {
            let date = month_day(m, 5 + 10 * k);
            if !in_range(date) {
                continue;
            }
            let cust = customers[rng.pick(customers.len() as u64) as usize];
            let amt = to_step(rng.amount(2000, 7000), dec(50));
            let inv = s.create_invoice(
                cust,
                date,
                date + Days::new(30),
                vec![DocumentLine {
                    description: [
                        "Brand identity",
                        "Website design",
                        "Packaging",
                        "Design retainer",
                    ][rng.pick(4) as usize]
                        .into(),
                    amount: amt,
                    class_id: Some(client_class),
                    account: None,
                    quantity: None,
                    unit_price: None,
                }],
            )?;
            sample_invoice_id = inv;
            open_invoices.push((inv, date, amt));
        }

        // Settle older invoices; leave recent ones open and one overdue.
        let mut still_open = Vec::new();
        for (inv, date, amt) in open_invoices.drain(..) {
            let paid_on = (date + Days::new(22)).max(month_day(m, 2));
            let keep_overdue = month_index == 12 && inv % 2 == 0;
            if paid_on <= today && paid_on < m + Months::new(1) && !keep_overdue {
                s.receive_payment(inv, paid_on, amt, checking)?;
            } else {
                still_open.push((inv, date, amt));
            }
        }
        open_invoices = still_open;

        // Vendor bills (every 3 months: some paid, latest open/overdue).
        if month_index % 3 == 1 {
            let bdate = month_day(m, 8);
            if in_range(bdate) {
                let bamt = dec(320);
                let bill = s.create_bill(
                    host_vendor,
                    bdate,
                    bdate + Days::new(30),
                    vec![DocumentLine {
                        description: "Managed cloud hosting & CDN".into(),
                        amount: bamt,
                        class_id: Some(template_class),
                        account: Some(software),
                        quantity: None,
                        unit_price: None,
                    }],
                )?;
                sample_bill_id = bill;
                if month_index < 12 {
                    s.pay_bill(bill, bdate + Days::new(15), bamt, checking)?;
                }
            }
        }

        // Template platform payout (3-line split entry).
        if month_index > 0 {
            let date = month_day(m, 1);
            if in_range(date) {
                let gross = rng.amount(500, 1500);
                let fee = add_in_range(
                    round_places(
                        Amount::checked_mul(gross, Decimal::new(10, 2)).unwrap(),
                        2,
                        Rounding::HalfToEven,
                    )
                    .unwrap(),
                    Decimal::new(30, 2),
                );
                let net = sub_in_range(gross, fee);
                let e = s.create_entry(date, "Platform payout — template sales")?;
                s.add_line(e, checking, Side::Debit, usd(net))?;
                s.add_line(e, fees, Side::Debit, usd(fee))?;
                s.add_line(e, templates, Side::Credit, usd(gross))?;
                for i in 0..3 {
                    s.set_line_class(e, i, Some(template_class))?;
                }
                s.attach_receipt(
                    Some(e),
                    "platform-payout.pdf",
                    "application/pdf",
                    &synthetic_receipt_pdf(
                        "Template Platform Co",
                        date,
                        "Monthly template payout",
                        net,
                        "ACH",
                    ),
                    None,
                )?;
                s.post_entry(e)?;
                s.set_entry_party(e, Some(platform_party))?;
                sample_entry_id = e;
            }
        }

        // Contractors.
        if month_index.is_multiple_of(2) && month_index > 0 {
            let date = month_day(m, 27);
            if in_range(date) {
                let amt = to_step(rng.amount(900, 2000), dec(25));
                post(
                    &mut s,
                    date,
                    "Sam Okafor — client illustration",
                    contract,
                    checking,
                    amt,
                    Some((
                        "sam-invoice.pdf",
                        synthetic_receipt_pdf("Sam Okafor", date, "Illustration", amt, "ACH"),
                    )),
                    Some(sam),
                    Some(client_class),
                )?;
            }
        }
        if month_index == 10 || month_index == 13 {
            let date = month_day(m, 19);
            if in_range(date) {
                post(
                    &mut s,
                    date,
                    "Riley Chen — front-end milestone",
                    contract,
                    checking,
                    dec(1400),
                    Some((
                        "riley-invoice.pdf",
                        synthetic_receipt_pdf(
                            "Riley Chen",
                            date,
                            "Front-end build",
                            dec(1400),
                            "ACH",
                        ),
                    )),
                    Some(riley),
                    Some(if month_index == 13 {
                        harbor_project
                    } else {
                        client_class
                    }),
                )?;
            }
        }

        // Owner draw, savings transfer, bank fee.
        if month_index >= 3 {
            let date = month_day(m, 28);
            if in_range(date) {
                let (d_id, _) = post(
                    &mut s,
                    date,
                    "Owner draw",
                    draws,
                    checking,
                    dec(3200),
                    None,
                    None,
                    None,
                )?;
                s.set_entry_party(d_id, Some(alex))?;
            }
        }
        if month_index % 3 == 2 {
            let date = month_day(m, 26);
            if in_range(date) {
                post(
                    &mut s,
                    date,
                    "Transfer to savings",
                    savings,
                    checking,
                    dec(3500),
                    None,
                    None,
                    None,
                )?;
            }
        }
        if month_index % 5 == 4 {
            let date = month_day(m, 29);
            if in_range(date) {
                post(
                    &mut s,
                    date,
                    "Monthly wire fee",
                    bank_fees,
                    checking,
                    dec(25),
                    None,
                    None,
                    None,
                )?;
            }
        }

        // Month-end recurring rent, depreciation, prepaid amortization.
        let m_end = m + Months::new(1) - Days::new(1);
        let through = if current { today } else { m_end };
        for (_, date, entry) in s.run_recurring(through)? {
            if current {
                continue; // leave current month's rent as an open draft
            }
            s.attach_receipt(
                Some(entry),
                &format!("rent-{date}.pdf"),
                "application/pdf",
                &synthetic_receipt_pdf(
                    "Everett Lofts LLC",
                    date,
                    "Studio 4B rent",
                    dec(1800),
                    "ACH",
                ),
                None,
            )?;
            s.post_entry(entry)?;
            s.set_entry_vendor(entry, Some(landlord))?;
        }
        if !current {
            if m >= laptop_date.with_day(1).unwrap() {
                s.run_depreciation(asset, &m.format("%Y-%m").to_string())?;
            }
            s.run_schedules(m_end)?;
        }

        // Close calendar year 2025.
        if m.month() == 12 && !current {
            let ys = NaiveDate::from_ymd_opt(m.year(), 1, 1).unwrap();
            let p = s.create_period(&m.year().to_string(), ys.max(start), m_end)?;
            s.close_period_to(
                p,
                &CloseTo::Account {
                    into: capital,
                    sweep: vec![draws],
                },
            )?;
        }

        m = m + Months::new(1);
        month_index += 1;
    }

    // Add one extra open draft (building) so list_drafts has multiple states.
    let extra_draft = s.create_entry(today, "Pending conference booth deposit")?;
    s.add_line(extra_draft, advertising, Side::Debit, usd(dec(450)))?;
    s.add_line(extra_draft, checking, Side::Credit, usd(dec(450)))?;

    // Conventions, decisions, open items.
    s.set_convention(&ledger_core::conventions::NewConvention {
        id: "close-checklist".into(),
        kind: ledger_core::conventions::ConventionKind::CloseStep,
        title: "Month-end close checklist".into(),
        body_md:
            "Reconcile checking and savings, post recurring rent, run depreciation and schedules."
                .into(),
        structured: None,
        source: ledger_core::settings::Source {
            decided_by: "Alex Mercer".into(),
            decided_on: start,
            citation: None,
            note: None,
        },
    })?;
    s.record_decision(&ledger_core::conventions::NewDecision {
        subject: "Harbor app on spec".into(),
        decision_md: "Expense development costs immediately; invoice only upon signed adoption."
            .into(),
        decided_by: vec!["Alex Mercer".into()],
        decided_on: harbor_started,
        evidence_attachment: None,
        supersedes: None,
        citation: None,
        projects: vec![harbor_project],
    })?;
    s.raise_open_item(&ledger_core::conventions::NewOpenItem {
        title: "Collect W-9 from Riley Chen before year-end".into(),
        detail_md: Some("Contractor paid > $600; missing W-9 on file.".into()),
        due: Some(today + Days::new(30)),
        source: ledger_core::settings::Source {
            decided_by: "Alex Mercer".into(),
            decided_on: today - Days::new(10),
            citation: None,
            note: None,
        },
    })?;

    // Statements & reconciliations (including one voided + reissued).
    let month_end_fn = |d: NaiveDate| d + Months::new(1) - Days::new(1);
    let uncleared = |s: &Store, account: u64, through: NaiveDate| -> Vec<(u64, usize, NaiveDate)> {
        let mut out = Vec::new();
        for e in s.ledger().posted_entries() {
            if e.date() <= through {
                for (i, l) in e.lines().iter().enumerate() {
                    if l.account == account && !s.ledger().is_cleared(e.id(), i) {
                        out.push((e.id(), i, e.date()));
                    }
                }
            }
        }
        out.sort_by_key(|x| (x.2, x.0, x.1));
        out
    };
    let record_stmt = |s: &mut Store,
                       account: u64,
                       name: &str,
                       month: NaiveDate,
                       opening: Option<Decimal>|
     -> Result<u64, StoreError> {
        let end = month_end_fn(month);
        let opening = match opening {
            Some(o) => o,
            None => {
                s.ledger()
                    .reconciliation_report(account, month - Days::new(1), Decimal::ZERO)?
                    .cleared_balance
            }
        };
        let closing = s
            .ledger()
            .reconciliation_report(account, end, Decimal::ZERO)?
            .cleared_balance;
        let (att, _, _) = s.file_document(
            "statement",
            &format!("{name}-{}.pdf", month.format("%Y-%m")),
            "application/pdf",
            &synthetic_pdf(
                &format!("{name} statement"),
                &[
                    format!("Period {} to {}", month, end),
                    format!("Opening ${opening} / Closing ${closing}"),
                ],
            ),
            Some(&format!("{name} {}", month.format("%Y-%m"))),
        )?;
        s.record_statement(Statement {
            attachment_id: att,
            account_id: account,
            period_start: month,
            period_end: end,
            opening_balance: opening,
            closing_balance: closing,
        })?;
        Ok(att)
    };

    let last_month = this_month - Months::new(1);
    for (e, i, _) in uncleared(&s, savings, month_end_fn(last_month)) {
        s.mark_cleared(e, i, true)?;
    }
    let sav_stmt = record_stmt(&mut s, savings, "Savings", last_month, None)?;
    s.complete_reconciliation(sav_stmt)?;

    let m1 = this_month - Months::new(3);
    for (e, i, _) in uncleared(&s, checking, month_end_fn(m1)) {
        s.mark_cleared(e, i, true)?;
    }
    let chk_s1 = record_stmt(&mut s, checking, "Checking", m1, None)?;
    let rec1 = s.complete_reconciliation(chk_s1)?;
    s.void_reconciliation(rec1.id, "Synthetic reissued statement reconciliation test")?;
    let chk_s1_re = record_stmt(&mut s, checking, "Checking-Reissued", m1, None)?;
    let m1_close = s
        .ledger()
        .reconciliation_report(checking, month_end_fn(m1), Decimal::ZERO)?
        .cleared_balance;
    s.complete_reconciliation(chk_s1_re)?;

    let m2 = this_month - Months::new(2);
    for (e, i, _) in uncleared(&s, checking, month_end_fn(m2)) {
        s.mark_cleared(e, i, true)?;
    }
    let chk_s2 = record_stmt(&mut s, checking, "Checking", m2, Some(m1_close))?;
    s.complete_reconciliation(chk_s2)?;

    drop(s);

    std::fs::create_dir_all(place.books_data().parent().unwrap()).unwrap();
    std::fs::rename(source.path().join("books-data"), place.books_data()).unwrap();

    Ok(BuiltFixture {
        place,
        sample_entry_id,
        sample_party_name: "Sam Okafor".into(),
        sample_invoice_ref: format!("invoice:{sample_invoice_id}"),
        sample_bill_ref: format!("bill:{sample_bill_id}"),
        sample_receipt_id,
        large_text_attachment_id: Some(large_doc),
        sample_asset_id: asset,
        sample_project_name: "Client work".into(),
        closed_date: "2025-12-15".into(),
    })
}

// ---------------------------------------------------------------------------
// Core measurement & deterministic projection suite
// ---------------------------------------------------------------------------

struct SuiteReport {
    fixture_name: String,
    measurements: Vec<Measurement>,
    projections: Vec<ModeledProjection>,
    workflow_entry_write_wire: usize,
    workflow_entry_write_structured: usize,
    workflow_entry_write_text: usize,
    workflow_entry_write_compact_modeled: usize,
}

fn run_measurement_suite(
    fixture_name: &str,
    home: &Home,
    book_id: &str,
    ctx: &SuiteContext,
) -> SuiteReport {
    let mut sess = RawSession::new(home, book_id);
    let mut measurements: Vec<Measurement> = Vec::new();
    let mut projections: Vec<ModeledProjection> = Vec::new();

    let mut record = |family: &'static str,
                      label: &str,
                      method: &str,
                      reply: &RawReply,
                      handed: usize,
                      note: String| {
        assert_safe_wire(home, &reply.wire_raw);
        let m = analyze_reply(family, label, method, reply, handed, note);
        measurements.push(m);
    };

    let call_ok = |sess: &mut RawSession, tool: &str, args: Value| -> RawReply {
        let r = sess.call_raw(tool, args);
        assert!(
            r.parsed.get("error").is_none(),
            "{tool} returned JSON-RPC error: {}",
            r.parsed["error"]
        );
        assert_ne!(
            r.parsed.pointer("/result/isError"),
            Some(&json!(true)),
            "{tool} returned tool error: {}",
            r.parsed
                .pointer("/result/content/0/text")
                .and_then(Value::as_str)
                .unwrap_or_default()
        );
        r
    };

    let rpc_ok = |sess: &mut RawSession, method: &str, params: Value| -> RawReply {
        let r = sess.rpc(method, params);
        assert!(
            r.parsed.get("error").is_none(),
            "{method} returned JSON-RPC error: {}",
            r.parsed["error"]
        );
        r
    };

    // -----------------------------------------------------------------------
    // 1. Session & Discovery
    // -----------------------------------------------------------------------
    let init_r = sess.initialize("mcp-efficiency");
    record(
        "session_discovery",
        "initialize",
        "initialize",
        &init_r,
        0,
        "handshake + instructions".into(),
    );

    let tools_r = rpc_ok(&mut sess, "tools/list", json!({}));
    let tool_count = tools_r
        .parsed
        .pointer("/result/tools")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    assert!(
        tool_count >= 90,
        "expected full tool surface, got {tool_count}"
    );
    record(
        "session_discovery",
        "tools/list",
        "tools/list",
        &tools_r,
        0,
        format!("{tool_count} tools"),
    );

    // Deterministic projections P7a/b/c on actual tools/list reply.
    let tl_no_out = project_tools_list(&tools_r.parsed, true, false, false);
    projections.push(ModeledProjection::new(
        "P7a",
        format!("tools/list ({tool_count} tools)"),
        "omit outputSchema",
        "wire",
        tools_r.wire_raw.len(),
        serde_json::to_string(&tl_no_out).unwrap().len(),
    ));
    let tl_compact = project_tools_list(&tools_r.parsed, true, true, false);
    projections.push(ModeledProjection::new(
        "P7b",
        format!("tools/list ({tool_count} tools)"),
        "omit outputSchema + 1-sentence tool description",
        "wire",
        tools_r.wire_raw.len(),
        serde_json::to_string(&tl_compact).unwrap().len(),
    ));
    let tl_min = project_tools_list(&tools_r.parsed, true, true, true);
    projections.push(ModeledProjection::new(
        "P7c",
        format!("tools/list ({tool_count} tools)"),
        "omit outputSchema + 1-sentence tool desc + strip inputSchema descriptions",
        "wire",
        tools_r.wire_raw.len(),
        serde_json::to_string(&tl_min).unwrap().len(),
    ));

    let prompts_r = rpc_ok(&mut sess, "prompts/list", json!({}));
    let prompt_count = prompts_r
        .parsed
        .pointer("/result/prompts")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    record(
        "session_discovery",
        "prompts/list",
        "prompts/list",
        &prompts_r,
        0,
        format!("{prompt_count} prompts"),
    );

    for (name, args) in [
        ("month_end_close", json!({"month": "2026-05"})),
        ("cpa_handoff", json!({"year": "2025"})),
        ("audit", json!({"scope": "full"})),
    ] {
        let pr = rpc_ok(
            &mut sess,
            "prompts/get",
            json!({"name": name, "arguments": args}),
        );
        record(
            "session_discovery",
            &format!("prompts/get ({name})"),
            "prompts/get",
            &pr,
            0,
            "rendered prompt".into(),
        );
    }

    let res_list = rpc_ok(&mut sess, "resources/list", json!({}));
    let res_count = res_list
        .parsed
        .pointer("/result/resources")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    record(
        "session_discovery",
        "resources/list",
        "resources/list",
        &res_list,
        0,
        format!("{res_count} resources"),
    );

    let res_tpl = rpc_ok(&mut sess, "resources/templates/list", json!({}));
    record(
        "session_discovery",
        "resources/templates/list",
        "resources/templates/list",
        &res_tpl,
        0,
        "URI templates".into(),
    );

    for (lbl, uri) in [
        ("resources/read (books://start)", "books://start"),
        (
            "resources/read (books://handbook/entries)",
            "books://handbook/entries",
        ),
        (
            "resources/read (books://reports/trial-balance)",
            &format!("books://reports/trial-balance?as_of={}", ctx.as_of),
        ),
    ] {
        let rr = rpc_ok(&mut sess, "resources/read", json!({"uri": uri}));
        let pretty = rr
            .parsed
            .pointer("/result/contents/0/text")
            .and_then(Value::as_str)
            .is_some_and(|t| t.contains("\n  "));
        let note = if pretty {
            "resource read (pretty-printed JSON, no structuredContent)"
        } else {
            "resource read (plain text, no structuredContent)"
        };
        record(
            "session_discovery",
            lbl,
            "resources/read",
            &rr,
            0,
            note.into(),
        );
    }

    // -----------------------------------------------------------------------
    // 2. books.start & Handbook (including selected sections + all)
    // -----------------------------------------------------------------------
    let start_r = call_ok(&mut sess, "books.start", json!({}));
    let start_sc = start_r.parsed["result"]["structuredContent"].clone();
    let attn_count = start_sc["needs_attention"]["items"]
        .as_array()
        .map_or(0, Vec::len);
    record(
        "start_handbook",
        "books.start (populated)",
        "books.start",
        &start_r,
        0,
        format!(
            "state={}, attention={attn_count}",
            start_sc["state"].as_str().unwrap_or("?")
        ),
    );
    projections.push(ModeledProjection::new(
        "P4",
        "books.start (populated)",
        "omit handbook_sections & prompts + strip empty/null",
        "structuredContent",
        serde_json::to_string(&start_sc).unwrap().len(),
        serde_json::to_string(&project_start_trim_catalogs(&start_sc))
            .unwrap()
            .len(),
    ));

    let hb_index = call_ok(&mut sess, "books.handbook", json!({}));
    let hb_sections = hb_index.parsed["result"]["structuredContent"]["sections"]
        .as_array()
        .map_or(0, Vec::len);
    record(
        "start_handbook",
        "books.handbook (index)",
        "books.handbook",
        &hb_index,
        0,
        format!("{hb_sections} sections listed"),
    );

    for sec in [
        "contract",
        "entries",
        "invoices-and-bills",
        "reconciliation",
        "cpa-handoff",
    ] {
        let r = call_ok(&mut sess, "books.handbook", json!({"section": sec}));
        let sc = &r.parsed["result"]["structuredContent"];
        let sec_chars = sc["section"]["text"].as_str().map_or(0, str::len);
        record(
            "start_handbook",
            &format!("books.handbook (section={sec})"),
            "books.handbook",
            &r,
            0,
            format!("section_text={sec_chars}B + repeated {hb_sections}-section index"),
        );
        if sec == "entries" || sec == "contract" {
            let trimmed = project_handbook_selected_omit_index(sc);
            projections.push(ModeledProjection::new(
                "P3",
                format!("books.handbook (section={sec})"),
                "omit repeated 24-section index & read_first on selected read",
                "structuredContent",
                serde_json::to_string(sc).unwrap().len(),
                serde_json::to_string(&trimmed).unwrap().len(),
            ));
        }
    }

    let hb_all = call_ok(&mut sess, "books.handbook", json!({"section": "all"}));
    record(
        "start_handbook",
        "books.handbook (section=all)",
        "books.handbook",
        &hb_all,
        0,
        "full handbook text".into(),
    );

    // -----------------------------------------------------------------------
    // 3. Searches & Pagination
    // -----------------------------------------------------------------------
    for (lbl, args) in [
        ("books.search_entries (limit=10)", json!({"limit": 10})),
        ("books.search_entries (limit=25)", json!({"limit": 25})),
        ("books.search_entries (default limit=50)", json!({})),
        (
            "books.search_entries (limit=50, offset=50)",
            json!({"limit": 50, "offset": 50}),
        ),
        ("books.search_entries (limit=200)", json!({"limit": 200})),
        (
            "books.search_entries (text filter)",
            json!({"text": ctx.search_text}),
        ),
        (
            "books.search_entries (1-month window)",
            json!({"date_from": ctx.month_start, "date_to": ctx.as_of}),
        ),
    ] {
        let r = call_ok(&mut sess, "books.search_entries", args);
        let sc = &r.parsed["result"]["structuredContent"];
        let n = sc["entries"].as_array().map_or(0, Vec::len);
        let fam = if lbl.contains("limit=") || lbl.contains("offset=") {
            "search_pagination"
        } else {
            "searches"
        };
        record(
            fam,
            lbl,
            "books.search_entries",
            &r,
            0,
            format!("{n} entries"),
        );
        if lbl == "books.search_entries (limit=200)" {
            projections.push(ModeledProjection::new(
                "P6",
                format!("books.search_entries (limit=200, {n} rows)"),
                "columnar {columns, rows} array encoding",
                "structuredContent",
                serde_json::to_string(sc).unwrap().len(),
                serde_json::to_string(&project_tabular_array(sc, "entries"))
                    .unwrap()
                    .len(),
            ));
        }
    }

    let fa_broad = call_ok(
        &mut sess,
        "books.find_attachment",
        json!({"text": ctx.attachment_query_broad}),
    );
    let fa_broad_n = fa_broad.parsed["result"]["structuredContent"]["attachments"]
        .as_array()
        .map_or(0, Vec::len);
    record(
        "searches",
        "books.find_attachment (broad text)",
        "books.find_attachment",
        &fa_broad,
        0,
        format!("{fa_broad_n} matches"),
    );

    let fa_narrow = call_ok(
        &mut sess,
        "books.find_attachment",
        json!({"text": ctx.attachment_query_narrow}),
    );
    let fa_narrow_n = fa_narrow.parsed["result"]["structuredContent"]["attachments"]
        .as_array()
        .map_or(0, Vec::len);
    record(
        "searches",
        "books.find_attachment (narrow text)",
        "books.find_attachment",
        &fa_narrow,
        0,
        format!("{fa_narrow_n} matches"),
    );

    // Journal history & access log pagination.
    let mut after_seq = 0u64;
    for (lbl, args) in [
        ("books.journal_history (limit=10)", json!({"limit": 10})),
        ("books.journal_history (default limit=50)", json!({})),
        ("books.journal_history (limit=200)", json!({"limit": 200})),
    ] {
        let r = call_ok(&mut sess, "books.journal_history", args);
        let sc = &r.parsed["result"]["structuredContent"];
        let lines = sc["lines"].as_array().unwrap();
        if lbl.contains("default") && !lines.is_empty() {
            after_seq = lines.last().unwrap()["seq"].as_u64().unwrap();
        }
        record(
            "search_pagination",
            lbl,
            "books.journal_history",
            &r,
            0,
            format!("{} lines, more={}", lines.len(), sc["more"]),
        );
        if lbl.contains("limit=200") {
            projections.push(ModeledProjection::new(
                "P6",
                format!("books.journal_history (limit=200, {} lines)", lines.len()),
                "columnar {columns, rows} array encoding",
                "structuredContent",
                serde_json::to_string(sc).unwrap().len(),
                serde_json::to_string(&project_tabular_array(sc, "lines"))
                    .unwrap()
                    .len(),
            ));
        }
    }
    if after_seq > 0 {
        let r = call_ok(
            &mut sess,
            "books.journal_history",
            json!({"after_seq": after_seq, "limit": 50}),
        );
        let n = r.parsed["result"]["structuredContent"]["lines"]
            .as_array()
            .map_or(0, Vec::len);
        record(
            "search_pagination",
            "books.journal_history (page 2 via after_seq)",
            "books.journal_history",
            &r,
            0,
            format!("{n} lines"),
        );
    }

    let al_10 = call_ok(&mut sess, "books.access_log", json!({"limit": 10}));
    let al_10_recs = al_10.parsed["result"]["structuredContent"]["records"]
        .as_array()
        .unwrap();
    let al_10_n = al_10_recs.len();
    record(
        "search_pagination",
        "books.access_log (limit=10)",
        "books.access_log",
        &al_10,
        0,
        format!("{al_10_n} records"),
    );
    if let Some(before_seq) = al_10_recs.last().and_then(|r| r["seq"].as_u64()) {
        let al_p2 = call_ok(
            &mut sess,
            "books.access_log",
            json!({"limit": 10, "before": before_seq}),
        );
        let p2_n = al_p2.parsed["result"]["structuredContent"]["records"]
            .as_array()
            .map_or(0, Vec::len);
        record(
            "search_pagination",
            "books.access_log (page 2 via before, limit=10)",
            "books.access_log",
            &al_p2,
            0,
            format!("{p2_n} records"),
        );
    }
    let al_50 = call_ok(&mut sess, "books.access_log", json!({"limit": 50}));
    let al_50_recs = al_50.parsed["result"]["structuredContent"]["records"]
        .as_array()
        .unwrap();
    record(
        "search_pagination",
        "books.access_log (default limit=50)",
        "books.access_log",
        &al_50,
        0,
        format!("{} records", al_50_recs.len()),
    );

    // -----------------------------------------------------------------------
    // 4. Financial Reports
    // -----------------------------------------------------------------------
    let tb = call_ok(
        &mut sess,
        "books.trial_balance",
        json!({"as_of": ctx.as_of}),
    );
    let tb_sc = &tb.parsed["result"]["structuredContent"];
    let tb_lines = tb_sc["lines"].as_array().map_or(0, Vec::len);
    record(
        "financial_reports",
        "books.trial_balance",
        "books.trial_balance",
        &tb,
        0,
        format!("{tb_lines} accounts"),
    );
    projections.push(ModeledProjection::new(
        "P6",
        format!("books.trial_balance ({tb_lines} lines)"),
        "columnar {columns, rows} array encoding",
        "structuredContent",
        serde_json::to_string(tb_sc).unwrap().len(),
        serde_json::to_string(&project_tabular_array(tb_sc, "lines"))
            .unwrap()
            .len(),
    ));

    let pl_fy = call_ok(
        &mut sess,
        "books.profit_and_loss",
        json!({"start": ctx.prior_year_start, "end": ctx.prior_year_end}),
    );
    record(
        "financial_reports",
        "books.profit_and_loss (prior FY)",
        "books.profit_and_loss",
        &pl_fy,
        0,
        "full prior year".into(),
    );

    let pl_ytd = call_ok(
        &mut sess,
        "books.profit_and_loss",
        json!({"start": ctx.ytd_start, "end": ctx.as_of}),
    );
    record(
        "financial_reports",
        "books.profit_and_loss (YTD)",
        "books.profit_and_loss",
        &pl_ytd,
        0,
        "year to date".into(),
    );

    let pl_class = call_ok(
        &mut sess,
        "books.profit_and_loss_by_class",
        json!({"start": ctx.ytd_start, "end": ctx.as_of}),
    );
    record(
        "financial_reports",
        "books.profit_and_loss_by_class",
        "books.profit_and_loss_by_class",
        &pl_class,
        0,
        "class columns".into(),
    );

    let bs = call_ok(
        &mut sess,
        "books.balance_sheet",
        json!({"as_of": ctx.as_of}),
    );
    record(
        "financial_reports",
        "books.balance_sheet",
        "books.balance_sheet",
        &bs,
        0,
        format!("as_of={}", ctx.as_of),
    );

    let cf = call_ok(
        &mut sess,
        "books.cash_flow",
        json!({"start": ctx.ytd_start, "end": ctx.as_of}),
    );
    let cf_sc = &cf.parsed["result"]["structuredContent"];
    record(
        "financial_reports",
        "books.cash_flow (YTD)",
        "books.cash_flow",
        &cf,
        0,
        "operating/investing/financing + reconciliation".into(),
    );
    projections.push(ModeledProjection::new(
        "P5",
        "books.cash_flow (YTD)",
        "strip null/empty/false defaults",
        "structuredContent",
        serde_json::to_string(cf_sc).unwrap().len(),
        serde_json::to_string(&strip_null_empty_defaults(cf_sc))
            .unwrap()
            .len(),
    ));

    let dig_30 = call_ok(
        &mut sess,
        "books.digest",
        json!({"since": ctx.month_start, "as_of": ctx.as_of}),
    );
    record(
        "financial_reports",
        "books.digest (1 month)",
        "books.digest",
        &dig_30,
        0,
        "recent activity".into(),
    );

    let dig_all = call_ok(
        &mut sess,
        "books.digest",
        json!({"since": ctx.history_start, "as_of": ctx.as_of}),
    );
    record(
        "financial_reports",
        "books.digest (full history)",
        "books.digest",
        &dig_all,
        0,
        "full history window".into(),
    );

    let ar_sum = call_ok(
        &mut sess,
        "books.ar_aging",
        json!({"as_of": ctx.as_of, "detail": false}),
    );
    record(
        "financial_reports",
        "books.ar_aging (summary)",
        "books.ar_aging",
        &ar_sum,
        0,
        "detail=false".into(),
    );
    let ar_det = call_ok(
        &mut sess,
        "books.ar_aging",
        json!({"as_of": ctx.as_of, "detail": true}),
    );
    record(
        "financial_reports",
        "books.ar_aging (detail)",
        "books.ar_aging",
        &ar_det,
        0,
        "detail=true".into(),
    );

    let ap_det = call_ok(
        &mut sess,
        "books.ap_aging",
        json!({"as_of": ctx.as_of, "detail": true}),
    );
    record(
        "financial_reports",
        "books.ap_aging (detail)",
        "books.ap_aging",
        &ap_det,
        0,
        "detail=true".into(),
    );

    let bills_due = call_ok(
        &mut sess,
        "books.bills_due",
        json!({"as_of": ctx.as_of, "through": ctx.due_through}),
    );
    record(
        "financial_reports",
        "books.bills_due",
        "books.bills_due",
        &bills_due,
        0,
        "due schedule".into(),
    );

    let v1099 = call_ok(
        &mut sess,
        "books.vendor_1099",
        json!({"year": ctx.report_year}),
    );
    record(
        "financial_reports",
        "books.vendor_1099 (masked)",
        "books.vendor_1099",
        &v1099,
        0,
        format!("year={}, include_tins=false", ctx.report_year),
    );

    let ctrl = call_ok(
        &mut sess,
        "books.control_check",
        json!({"as_of": ctx.as_of}),
    );
    record(
        "financial_reports",
        "books.control_check",
        "books.control_check",
        &ctrl,
        0,
        "AR/AP tie-out".into(),
    );

    let ver_r = sess.call_raw("books.verify", json!({"check_blobs": true}));
    if ctx.read_only_legacy {
        assert_eq!(ver_r.parsed.pointer("/result/isError"), Some(&json!(true)));
        assert!(ver_r.wire_raw.contains("format_upgrade_pending"));
        record(
            "error_recovery",
            "error: format_upgrade_pending (verify)",
            "books.verify",
            &ver_r,
            0,
            "legacy journal read-only guard".into(),
        );
    } else {
        assert_ne!(ver_r.parsed.pointer("/result/isError"), Some(&json!(true)));
        record(
            "financial_reports",
            "books.verify (with blobs)",
            "books.verify",
            &ver_r,
            0,
            "full hash chain + DB + blob check".into(),
        );

        // Audit preview -> confirmed run -> workpaper (with handed-over PDF).
        let audit_prev = call_ok(
            &mut sess,
            "books.audit",
            json!({"scope": "full", "through": ctx.as_of, "confirmed": false}),
        );
        let audit_digest = audit_prev.parsed["result"]["structuredContent"]["preview"]
            .as_str()
            .expect("audit preview digest")
            .to_string();
        record(
            "financial_reports",
            "books.audit (preview)",
            "books.audit",
            &audit_prev,
            0,
            "scope=full, confirmed=false".into(),
        );

        let audit_run = call_ok(
            &mut sess,
            "books.audit",
            json!({"scope": "full", "through": ctx.as_of, "confirmed": true, "preview": audit_digest}),
        );
        let run_id = audit_run.parsed["result"]["structuredContent"]["run"]["id"]
            .as_u64()
            .expect("audit run.id");
        record(
            "financial_reports",
            "books.audit (confirmed)",
            "books.audit",
            &audit_run,
            0,
            format!("run_id={run_id}"),
        );

        let wp = call_ok(&mut sess, "books.workpaper", json!({"id": run_id}));
        let wp_pdf_bytes = wp.parsed["result"]["structuredContent"]
            .get("pdf")
            .filter(|v| v.is_object())
            .map(|f| sess.verify_handed_file(f))
            .unwrap_or(0);
        record(
            "financial_reports",
            "books.workpaper",
            "books.workpaper",
            &wp,
            wp_pdf_bytes,
            format!("workpaper JSON + handed PDF ({wp_pdf_bytes}B)"),
        );
    }

    // -----------------------------------------------------------------------
    // 5. List / Detail pairs
    // -----------------------------------------------------------------------
    for (lbl, tool, args) in [
        ("books.chart", "books.chart", json!({})),
        ("books.settings", "books.settings", json!({})),
        ("books.roles", "books.roles", json!({})),
        ("books.tax_categories", "books.tax_categories", json!({})),
        ("books.instruments", "books.instruments", json!({})),
        ("books.list_periods", "books.list_periods", json!({})),
        ("books.list_vendors", "books.list_vendors", json!({})),
        ("books.list_drafts", "books.list_drafts", json!({})),
        ("books.list_assets", "books.list_assets", json!({})),
        ("books.list_schedules", "books.list_schedules", json!({})),
        ("books.list_recurring", "books.list_recurring", json!({})),
        ("books.projects", "books.projects", json!({})),
        ("books.statements", "books.statements", json!({})),
        ("books.reconciliations", "books.reconciliations", json!({})),
        ("books.conventions", "books.conventions", json!({})),
        ("books.decisions", "books.decisions", json!({})),
        ("books.open_items", "books.open_items", json!({})),
        ("books.attestations", "books.attestations", json!({})),
    ] {
        let r = call_ok(&mut sess, tool, args);
        record("list_detail", lbl, tool, &r, 0, "list/catalog".into());
    }

    let parties = call_ok(&mut sess, "books.parties", json!({}));
    let parties_sc = &parties.parsed["result"]["structuredContent"];
    let parties_n = parties_sc["parties"].as_array().map_or(0, Vec::len);
    record(
        "list_detail",
        "books.parties (list)",
        "books.parties",
        &parties,
        0,
        format!("{parties_n} parties"),
    );
    if parties_n > 0 {
        projections.push(ModeledProjection::new(
            "P10",
            format!("books.parties ({parties_n} items)"),
            "summary-only fields (id, name, roles, 1099)",
            "structuredContent",
            serde_json::to_string(parties_sc).unwrap().len(),
            serde_json::to_string(&project_list_summary_only(
                parties_sc,
                "parties",
                &["id", "name", "roles"],
            ))
            .unwrap()
            .len(),
        ));
    }

    if let Some(p_name) = &ctx.sample_party_name {
        let party = call_ok(
            &mut sess,
            "books.party",
            json!({"party": p_name, "year": ctx.report_year}),
        );
        record(
            "list_detail",
            "books.party (detail)",
            "books.party",
            &party,
            0,
            "single party detail".into(),
        );
    }

    let inv_all = call_ok(
        &mut sess,
        "books.documents",
        json!({"kind": "invoices", "status": "all", "as_of": ctx.as_of}),
    );
    let inv_n = inv_all.parsed["result"]["structuredContent"]["documents"]
        .as_array()
        .map_or(0, Vec::len);
    record(
        "list_detail",
        "books.documents (invoices, all)",
        "books.documents",
        &inv_all,
        0,
        format!("{inv_n} invoices"),
    );

    let inv_open = call_ok(
        &mut sess,
        "books.documents",
        json!({"kind": "invoices", "status": "open", "as_of": ctx.as_of}),
    );
    let inv_open_n = inv_open.parsed["result"]["structuredContent"]["documents"]
        .as_array()
        .map_or(0, Vec::len);
    record(
        "list_detail",
        "books.documents (invoices, open)",
        "books.documents",
        &inv_open,
        0,
        format!("{inv_open_n} open invoices"),
    );

    let bills_all = call_ok(
        &mut sess,
        "books.documents",
        json!({"kind": "bills", "status": "all", "as_of": ctx.as_of}),
    );
    let bills_n = bills_all.parsed["result"]["structuredContent"]["documents"]
        .as_array()
        .map_or(0, Vec::len);
    record(
        "list_detail",
        "books.documents (bills, all)",
        "books.documents",
        &bills_all,
        0,
        format!("{bills_n} bills"),
    );

    if let Some(inv_ref) = &ctx.sample_invoice_ref {
        let doc_det = call_ok(
            &mut sess,
            "books.document",
            json!({"ref": inv_ref, "as_of": ctx.as_of, "pdf": false}),
        );
        record(
            "list_detail",
            "books.document (invoice detail)",
            "books.document",
            &doc_det,
            0,
            "pdf=false".into(),
        );
    }
    if let Some(bill_ref) = &ctx.sample_bill_ref {
        let doc_det = call_ok(
            &mut sess,
            "books.document",
            json!({"ref": bill_ref, "as_of": ctx.as_of, "pdf": false}),
        );
        record(
            "list_detail",
            "books.document (bill detail)",
            "books.document",
            &doc_det,
            0,
            "pdf=false".into(),
        );
    }

    let get_e = call_ok(
        &mut sess,
        "books.get_entry",
        json!({"entry_id": ctx.sample_entry_id}),
    );
    record(
        "list_detail",
        "books.get_entry (posted detail)",
        "books.get_entry",
        &get_e,
        0,
        "single entry detail".into(),
    );

    let list_rec = call_ok(&mut sess, "books.list_receipts", json!({}));
    let list_rec_sc = &list_rec.parsed["result"]["structuredContent"];
    let rec_n = list_rec_sc["receipts"].as_array().map_or(0, Vec::len);
    record(
        "list_detail",
        "books.list_receipts (all)",
        "books.list_receipts",
        &list_rec,
        0,
        format!("{rec_n} receipts"),
    );
    if rec_n > 0 {
        projections.push(ModeledProjection::new(
            "P10",
            format!("books.list_receipts ({rec_n} items)"),
            "summary-only fields (attachment_id, entry_id, file_name, category, size_bytes)",
            "structuredContent",
            serde_json::to_string(list_rec_sc).unwrap().len(),
            serde_json::to_string(&project_list_summary_only(
                list_rec_sc,
                "receipts",
                &[
                    "attachment_id",
                    "entry_id",
                    "file_name",
                    "category",
                    "size_bytes",
                ],
            ))
            .unwrap()
            .len(),
        ));
        projections.push(ModeledProjection::new(
            "P6",
            format!("books.list_receipts ({rec_n} items)"),
            "columnar {columns, rows} array encoding",
            "structuredContent",
            serde_json::to_string(list_rec_sc).unwrap().len(),
            serde_json::to_string(&project_tabular_array(list_rec_sc, "receipts"))
                .unwrap()
                .len(),
        ));
    }

    let comp_att = call_ok(
        &mut sess,
        "books.attachments",
        json!({"subject": {"kind": "company"}}),
    );
    let comp_att_n = comp_att.parsed["result"]["structuredContent"]["attachments"]
        .as_array()
        .map_or(0, Vec::len);
    record(
        "list_detail",
        "books.attachments (company)",
        "books.attachments",
        &comp_att,
        0,
        format!("{comp_att_n} linked files"),
    );

    let rec_meta = call_ok(
        &mut sess,
        "books.get_receipt",
        json!({"attachment_id": ctx.sample_receipt_id, "view": "meta"}),
    );
    record(
        "list_detail",
        "books.get_receipt (view=meta)",
        "books.get_receipt",
        &rec_meta,
        0,
        "metadata + <=8 KiB preview".into(),
    );

    let rec_text = sess.call_raw(
        "books.get_receipt",
        json!({"attachment_id": ctx.sample_receipt_id, "view": "text"}),
    );
    if ctx.read_only_legacy && rec_text.parsed.pointer("/result/isError") == Some(&json!(true)) {
        assert!(rec_text.wire_raw.contains("not_extracted"));
        record(
            "error_recovery",
            "error: get_receipt view=text (not_extracted)",
            "books.get_receipt",
            &rec_text,
            0,
            "legacy fixture unextracted".into(),
        );
    } else {
        assert_ne!(
            rec_text.parsed.pointer("/result/isError"),
            Some(&json!(true))
        );
        record(
            "list_detail",
            "books.get_receipt (view=text, small)",
            "books.get_receipt",
            &rec_text,
            0,
            "inline text <=64 KiB".into(),
        );
    }

    if let Some(asset_id) = ctx.sample_asset_id {
        let asched = call_ok(
            &mut sess,
            "books.asset_schedule",
            json!({"asset_id": asset_id}),
        );
        record(
            "list_detail",
            "books.asset_schedule (detail)",
            "books.asset_schedule",
            &asched,
            0,
            "monthly depreciation schedule".into(),
        );
    }
    if let Some(proj) = &ctx.sample_project_name {
        let pdet = call_ok(
            &mut sess,
            "books.project",
            json!({"project": proj, "start": ctx.ytd_start, "end": ctx.as_of}),
        );
        record(
            "list_detail",
            "books.project (detail)",
            "books.project",
            &pdet,
            0,
            "project snapshot".into(),
        );
    }

    // -----------------------------------------------------------------------
    // 6. Binary & Handed-Over Outputs (safe synthetic files only)
    // -----------------------------------------------------------------------
    let rec_bytes = call_ok(
        &mut sess,
        "books.get_receipt",
        json!({"attachment_id": ctx.sample_receipt_id, "view": "bytes"}),
    );
    let pdf_file_sz =
        sess.verify_handed_file(&rec_bytes.parsed["result"]["structuredContent"]["file"]);
    record(
        "binary_outputs",
        "books.get_receipt (view=bytes)",
        "books.get_receipt",
        &rec_bytes,
        pdf_file_sz,
        format!("handed PDF={pdf_file_sz}B"),
    );

    let rec_png = sess.call_raw(
        "books.get_receipt",
        json!({"attachment_id": ctx.sample_receipt_id, "view": "page_image", "page": 1}),
    );
    if ctx.has_renderable_pdf {
        assert_ne!(
            rec_png.parsed.pointer("/result/isError"),
            Some(&json!(true)),
            "expected renderable PDF for page_image"
        );
        let png_file_sz =
            sess.verify_handed_file(&rec_png.parsed["result"]["structuredContent"]["file"]);
        record(
            "binary_outputs",
            "books.get_receipt (view=page_image)",
            "books.get_receipt",
            &rec_png,
            png_file_sz,
            format!("handed PNG={png_file_sz}B"),
        );

        // Compare against INLINE base64 PNG resource read!
        let res_png = rpc_ok(
            &mut sess,
            "resources/read",
            json!({"uri": format!("books://attachments/{}/page/1", ctx.sample_receipt_id)}),
        );
        let blob_len = res_png
            .parsed
            .pointer("/result/contents/0/blob")
            .and_then(Value::as_str)
            .map_or(0, str::len);
        assert!(blob_len > 0, "expected inline base64 PNG blob");
        record(
            "binary_outputs",
            "resources/read (attachment page PNG inline blob)",
            "resources/read",
            &res_png,
            0,
            format!("INLINE base64 blob={blob_len}B"),
        );
        // Deterministic projection P8: pointer instead of inline base64 PNG blob.
        let pointer_reply = json!({
            "jsonrpc": "2.0",
            "id": res_png.parsed["id"],
            "result": {
                "contents": [{
                    "uri": format!("books://attachments/{}/page/1", ctx.sample_receipt_id),
                    "mimeType": "application/json",
                    "text": serde_json::to_string(&rec_png.parsed["result"]["structuredContent"]["file"]).unwrap()
                }]
            }
        });
        projections.push(ModeledProjection::new(
            "P8",
            "resources/read (attachment page PNG)",
            "replace inline base64 PNG blob with HandedFile pointer",
            "wire",
            res_png.wire_raw.len(),
            serde_json::to_string(&pointer_reply).unwrap().len(),
        ));
    } else {
        assert_eq!(
            rec_png.parsed.pointer("/result/isError"),
            Some(&json!(true))
        );
        record(
            "error_recovery",
            "error: get_receipt view=page_image (stub PDF)",
            "books.get_receipt",
            &rec_png,
            0,
            "legacy fixture stub PDF".into(),
        );
    }

    if let Some(large_id) = ctx.large_text_attachment_id {
        let big_text = call_ok(
            &mut sess,
            "books.get_receipt",
            json!({"attachment_id": large_id, "view": "text"}),
        );
        let txt_file_sz =
            sess.verify_handed_file(&big_text.parsed["result"]["structuredContent"]["file"]);
        assert!(
            txt_file_sz > 64 * 1024,
            "expected >64 KiB handed text file, got {txt_file_sz}"
        );
        record(
            "binary_outputs",
            "books.get_receipt (view=text, >64 KiB handed)",
            "books.get_receipt",
            &big_text,
            txt_file_sz,
            format!("handed text={txt_file_sz}B"),
        );
    }

    if let Some(inv_ref) = &ctx.sample_invoice_ref {
        let inv_pdf = call_ok(
            &mut sess,
            "books.document",
            json!({"ref": inv_ref, "as_of": ctx.as_of, "pdf": true}),
        );
        let inv_pdf_sz =
            sess.verify_handed_file(&inv_pdf.parsed["result"]["structuredContent"]["pdf"]);
        record(
            "binary_outputs",
            "books.document (invoice pdf=true)",
            "books.document",
            &inv_pdf,
            inv_pdf_sz,
            format!("handed PDF={inv_pdf_sz}B"),
        );
    }

    for (lbl, args) in [
        (
            "books.export (trial_balance CSV)",
            json!({"format": "csv", "report": "trial_balance", "as_of": ctx.as_of}),
        ),
        (
            "books.export (general_journal JSON)",
            json!({"format": "json", "report": "general_journal", "start": ctx.history_start, "end": ctx.as_of}),
        ),
        (
            "books.export (profit_and_loss PDF)",
            json!({"format": "pdf", "report": "profit_and_loss", "start": ctx.ytd_start, "end": ctx.as_of}),
        ),
        (
            "books.export (general_journal IIF)",
            json!({"format": "iif", "report": "general_journal", "as_of": ctx.as_of}),
        ),
    ] {
        let r = call_ok(&mut sess, "books.export", args);
        let sz = sess.verify_handed_file(&r.parsed["result"]["structuredContent"]["file"]);
        record(
            "binary_outputs",
            lbl,
            "books.export",
            &r,
            sz,
            format!("handed file={sz}B"),
        );
    }

    if !ctx.read_only_legacy {
        let cpa_r = call_ok(
            &mut sess,
            "books.export_cpa_package",
            json!({
                "as_of": ctx.prior_year_end,
                "without_audit_reason": "synthetic efficiency measurement run"
            }),
        );
        let cpa_zip_sz =
            sess.verify_handed_file(&cpa_r.parsed["result"]["structuredContent"]["file"]);
        record(
            "binary_outputs",
            "books.export_cpa_package (ZIP)",
            "books.export_cpa_package",
            &cpa_r,
            cpa_zip_sz,
            format!("handed ZIP={cpa_zip_sz}B"),
        );
    }

    // -----------------------------------------------------------------------
    // 7. Entry Writes (full lifecycle + batch CSV import)
    // -----------------------------------------------------------------------
    let mut wf_wire = 0usize;
    let mut wf_struct = 0usize;
    let mut wf_text = 0usize;
    let mut wf_compact = 0usize;

    if !ctx.read_only_legacy {
        let draft_r = call_ok(
            &mut sess,
            "books.draft_entry",
            json!({"date": ctx.as_of, "description": "Synthetic postage stamp purchase", "no_party_reason": "petty cash"}),
        );
        let new_entry_id = draft_r.parsed["result"]["structuredContent"]["entry_id"]
            .as_u64()
            .unwrap();
        record(
            "entry_writes",
            "books.draft_entry",
            "books.draft_entry",
            &draft_r,
            0,
            "create draft".into(),
        );
        wf_wire += draft_r.wire_raw.len();
        wf_struct += serde_json::to_string(&draft_r.parsed["result"]["structuredContent"])
            .unwrap()
            .len();
        wf_text += draft_r.parsed["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .len();
        wf_compact += serde_json::to_string(&project_write_ack_compact(&draft_r.parsed))
            .unwrap()
            .len();

        for (side, acct, lbl) in [
            (
                "debit",
                ctx.expense_account.as_str(),
                "books.add_line (debit)",
            ),
            (
                "credit",
                ctx.cash_account.as_str(),
                "books.add_line (credit)",
            ),
        ] {
            let r = call_ok(
                &mut sess,
                "books.add_line",
                json!({"entry_id": new_entry_id, "account": acct, "side": side, "amount": "12.50"}),
            );
            record(
                "entry_writes",
                lbl,
                "books.add_line",
                &r,
                0,
                format!("{side} {acct}"),
            );
            wf_wire += r.wire_raw.len();
            wf_struct += serde_json::to_string(&r.parsed["result"]["structuredContent"])
                .unwrap()
                .len();
            wf_text += r.parsed["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .len();
            wf_compact += serde_json::to_string(&project_write_ack_compact(&r.parsed))
                .unwrap()
                .len();
        }

        let prev_entry = call_ok(
            &mut sess,
            "books.preview_entry",
            json!({"entry_id": new_entry_id}),
        );
        record(
            "entry_writes",
            "books.preview_entry",
            "books.preview_entry",
            &prev_entry,
            0,
            "draft readiness".into(),
        );

        let post_prev = call_ok(
            &mut sess,
            "books.post_entry",
            json!({"entry_id": new_entry_id, "confirmed": false}),
        );
        let post_digest = post_prev.parsed["result"]["structuredContent"]["preview"]
            .as_str()
            .unwrap()
            .to_string();
        record(
            "entry_writes",
            "books.post_entry (preview)",
            "books.post_entry",
            &post_prev,
            0,
            "confirmed=false".into(),
        );
        wf_wire += post_prev.wire_raw.len();
        wf_struct += serde_json::to_string(&post_prev.parsed["result"]["structuredContent"])
            .unwrap()
            .len();
        wf_text += post_prev.parsed["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .len();
        wf_compact += serde_json::to_string(&project_write_ack_compact(&post_prev.parsed))
            .unwrap()
            .len();

        let post_conf = call_ok(
            &mut sess,
            "books.post_entry",
            json!({"entry_id": new_entry_id, "confirmed": true, "preview": post_digest}),
        );
        record(
            "entry_writes",
            "books.post_entry (confirmed)",
            "books.post_entry",
            &post_conf,
            0,
            "confirmed=true".into(),
        );
        wf_wire += post_conf.wire_raw.len();
        wf_struct += serde_json::to_string(&post_conf.parsed["result"]["structuredContent"])
            .unwrap()
            .len();
        wf_text += post_conf.parsed["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .len();
        wf_compact += serde_json::to_string(&project_write_ack_compact(&post_conf.parsed))
            .unwrap()
            .len();

        projections.push(ModeledProjection::new(
            "P9",
            "5-call entry post workflow (draft + 2x add_line + preview + post)",
            "single-channel wire + omit next_steps boilerplate",
            "wire",
            wf_wire,
            wf_compact,
        ));

        let rev_prev = call_ok(
            &mut sess,
            "books.reverse_entry",
            json!({"entry_id": new_entry_id, "date": ctx.as_of, "description": "efficiency test cleanup", "confirmed": false}),
        );
        let rev_digest = rev_prev.parsed["result"]["structuredContent"]["preview"]
            .as_str()
            .unwrap()
            .to_string();
        record(
            "entry_writes",
            "books.reverse_entry (preview)",
            "books.reverse_entry",
            &rev_prev,
            0,
            "confirmed=false".into(),
        );

        let rev_conf = call_ok(
            &mut sess,
            "books.reverse_entry",
            json!({"entry_id": new_entry_id, "date": ctx.as_of, "description": "efficiency test cleanup", "confirmed": true, "preview": rev_digest}),
        );
        record(
            "entry_writes",
            "books.reverse_entry (confirmed)",
            "books.reverse_entry",
            &rev_conf,
            0,
            "confirmed=true".into(),
        );

        // Batch bank CSV upload + import (20 synthetic rows).
        let mut csv_buf = String::from("Date,Description,Amount\n");
        for i in 1..=20 {
            csv_buf.push_str(&format!(
                "2026-06-{:02},Synthetic Bank Feed Txn #{i:02},-{:.2}\n",
                (i % 14) + 1,
                10.0 + (i as f64) * 1.25
            ));
        }
        let csv_bytes = csv_buf.as_bytes();
        let up_r = call_ok(
            &mut sess,
            "books.begin_upload",
            common::upload_args(csv_bytes, "bank-feed-20.csv", "text/csv", "import"),
        );
        let upload_id = up_r.parsed["result"]["structuredContent"]["upload_id"]
            .as_str()
            .unwrap()
            .to_string();
        record(
            "entry_writes",
            "books.begin_upload (20-row CSV)",
            "books.begin_upload",
            &up_r,
            0,
            format!("upload={}B", csv_bytes.len()),
        );
        sess.put_upload(&upload_id, csv_bytes);

        let imp_r = call_ok(
            &mut sess,
            "books.import_bank_csv",
            json!({
                "upload_id": upload_id,
                "bank_account_code": ctx.cash_account,
                "default_offset_code": ctx.expense_account
            }),
        );
        let imp_n = imp_r.parsed["result"]["structuredContent"]["imported"]
            .as_array()
            .map_or(0, Vec::len);
        assert_eq!(imp_n, 20, "expected 20 imported bank CSV drafts");
        record(
            "entry_writes",
            "books.import_bank_csv (20 rows)",
            "books.import_bank_csv",
            &imp_r,
            0,
            format!("{imp_n} drafts created"),
        );
    }

    // -----------------------------------------------------------------------
    // 8. Error / Recovery (explicitly asserted — zero silent errors)
    // -----------------------------------------------------------------------
    if !ctx.read_only_legacy {
        let err_draft = call_ok(
            &mut sess,
            "books.draft_entry",
            json!({"date": ctx.as_of, "description": "Synthetic error-probe draft", "no_party_reason": "test"}),
        )
        .parsed["result"]["structuredContent"]["entry_id"]
            .as_u64()
            .unwrap();

        // 8a. Unbalanced entry refusal.
        let _ = call_ok(
            &mut sess,
            "books.add_line",
            json!({"entry_id": err_draft, "account": ctx.expense_account, "side": "debit", "amount": "150.00"}),
        );
        let err_unbal = sess.call_raw(
            "books.post_entry",
            json!({"entry_id": err_draft, "confirmed": false}),
        );
        assert_eq!(
            err_unbal.parsed.pointer("/result/isError"),
            Some(&json!(true)),
            "expected unbalanced error"
        );
        record(
            "error_recovery",
            "error: post_entry unbalanced",
            "books.post_entry",
            &err_unbal,
            0,
            "tool isError=true".into(),
        );

        // Balance it above the $25 receipt threshold.
        let _ = call_ok(
            &mut sess,
            "books.add_line",
            json!({"entry_id": err_draft, "account": ctx.cash_account, "side": "credit", "amount": "150.00"}),
        );

        // 8b. Stale / missing preview guard refusal (structured guards!).
        let err_stale = sess.call_raw(
            "books.post_entry",
            json!({"entry_id": err_draft, "confirmed": true}),
        );
        assert_eq!(
            err_stale.parsed.pointer("/result/isError"),
            Some(&json!(true))
        );
        assert_eq!(
            err_stale
                .parsed
                .pointer("/result/structuredContent/guards/0/code"),
            Some(&json!("stale_preview")),
            "expected stale_preview guard"
        );
        record(
            "error_recovery",
            "error: post_entry stale_preview guard",
            "books.post_entry",
            &err_stale,
            0,
            "structured guard + remedy_tool".into(),
        );

        // 8c. Receipt required guard refusal (preview then confirm without receipt).
        let rec_prev = call_ok(
            &mut sess,
            "books.post_entry",
            json!({"entry_id": err_draft, "confirmed": false}),
        );
        let rec_prev_digest = rec_prev.parsed["result"]["structuredContent"]["preview"]
            .as_str()
            .unwrap()
            .to_string();
        let err_receipt = sess.call_raw(
            "books.post_entry",
            json!({"entry_id": err_draft, "confirmed": true, "preview": rec_prev_digest}),
        );
        assert_eq!(
            err_receipt.parsed.pointer("/result/isError"),
            Some(&json!(true))
        );
        assert!(
            err_receipt.wire_raw.contains("receipt_required"),
            "expected receipt_required error"
        );
        record(
            "error_recovery",
            "error: post_entry receipt_required",
            "books.post_entry",
            &err_receipt,
            0,
            "JSON refusal in text".into(),
        );

        // 8d. Closed period refusal (rejected immediately at draft_entry).
        if let Some(closed_date) = &ctx.closed_date {
            let err_closed = sess.call_raw(
                "books.draft_entry",
                json!({"date": closed_date, "description": "Closed period probe", "no_party_reason": "test"}),
            );
            assert_eq!(
                err_closed.parsed.pointer("/result/isError"),
                Some(&json!(true))
            );
            assert!(
                err_closed.wire_raw.contains("closed"),
                "expected closed period refusal"
            );
            record(
                "error_recovery",
                "error: draft_entry closed period",
                "books.draft_entry",
                &err_closed,
                0,
                "closed period refusal".into(),
            );
        }
    }

    // 8e. Handbook unknown section (lists all valid sections).
    let err_hb = sess.call_raw("books.handbook", json!({"section": "nonexistent"}));
    assert_eq!(err_hb.parsed.pointer("/result/isError"), Some(&json!(true)));
    record(
        "error_recovery",
        "error: handbook unknown section",
        "books.handbook",
        &err_hb,
        0,
        "lists valid section ids".into(),
    );

    // 8f. journal_history bad subject (shows valid subject shapes).
    let err_jh = sess.call_raw("books.journal_history", json!({"subject": "nonsense"}));
    assert_eq!(err_jh.parsed.pointer("/result/isError"), Some(&json!(true)));
    record(
        "error_recovery",
        "error: journal_history bad subject",
        "books.journal_history",
        &err_jh,
        0,
        "lists valid subject shapes".into(),
    );

    // 8g. get_entry missing id.
    let err_ge = sess.call_raw("books.get_entry", json!({"entry_id": 999_999}));
    assert_eq!(err_ge.parsed.pointer("/result/isError"), Some(&json!(true)));
    record(
        "error_recovery",
        "error: get_entry missing id",
        "books.get_entry",
        &err_ge,
        0,
        "not-found refusal".into(),
    );

    // 8h. Deserialization error (bad param type), unknown tool, and JSON-RPC protocol error.
    let err_params = sess.call_raw("books.get_entry", json!({"entry_id": "not-a-number"}));
    assert!(
        err_params.parsed.get("error").is_some()
            || err_params.parsed.pointer("/result/isError") == Some(&json!(true)),
        "expected invalid-params error"
    );
    let params_kind = if let Some(c) = err_params.parsed.pointer("/error/code") {
        format!("rpc error code={c}")
    } else {
        "tool isError=true (bad param type)".into()
    };
    record(
        "error_recovery",
        "error: get_entry invalid param type",
        "books.get_entry",
        &err_params,
        0,
        params_kind,
    );

    let err_unknown = sess.call_raw("books.no_such_tool", json!({}));
    assert!(
        err_unknown.parsed.get("error").is_some()
            || err_unknown.parsed.pointer("/result/isError") == Some(&json!(true)),
        "expected unknown tool error"
    );
    let unk_kind = if let Some(c) = err_unknown.parsed.pointer("/error/code") {
        format!("rpc error code={c}")
    } else {
        "tool isError=true (unknown tool)".into()
    };
    record(
        "error_recovery",
        "error: unknown tool",
        "books.no_such_tool",
        &err_unknown,
        0,
        unk_kind,
    );

    let err_res = sess.rpc("resources/read", json!({"uri": "books://journal/999999"}));
    assert!(
        err_res.parsed.get("error").is_some(),
        "expected JSON-RPC error on missing resource"
    );
    record(
        "error_recovery",
        "error: JSON-RPC resources/read missing seq",
        "resources/read",
        &err_res,
        0,
        format!("rpc error code={}", err_res.parsed["error"]["code"]),
    );

    // -----------------------------------------------------------------------
    // Aggregate P1 & P2 projections across ALL dual-channel tools/call replies
    // -----------------------------------------------------------------------
    let dual_replies: Vec<&Measurement> = measurements
        .iter()
        .filter(|m| m.structured_bytes > 0 && m.text_bytes > 0 && !m.is_error)
        .collect();
    assert!(
        !dual_replies.is_empty(),
        "expected dual-channel tools/call responses"
    );

    // Re-compute exact aggregate wire savings for P1 & P2 across measured replies.
    // For each dual-channel tool reply, wire = envelope + wire_content_bytes + structured_bytes.
    // P1 replaces `content` with `[]` (2 bytes); P2 replaces `content` with 108-byte `[{"type":"text","text":"<80B>"}]`.
    let total_dual_wire: usize = dual_replies.iter().map(|m| m.wire_bytes).sum();
    let total_dual_p1: usize = dual_replies
        .iter()
        .map(|m| m.wire_bytes - m.wire_content_bytes + 2)
        .sum();
    let p2_content_len = serde_json::to_string(&json!([{
        "type": "text",
        "text": "ok: structuredContent returned (80-byte deterministic summary placeholder......)"
    }]))
    .unwrap()
    .len();
    let total_dual_p2: usize = dual_replies
        .iter()
        .map(|m| {
            if m.wire_content_bytes > p2_content_len {
                m.wire_bytes - m.wire_content_bytes + p2_content_len
            } else {
                m.wire_bytes
            }
        })
        .sum();

    projections.insert(
        0,
        ModeledProjection::new(
            "P2",
            format!("All {} dual-channel tools/call replies", dual_replies.len()),
            "keep structuredContent + replace JSON text mirror with 80B summary",
            "wire",
            total_dual_wire,
            total_dual_p2,
        ),
    );
    projections.insert(
        0,
        ModeledProjection::new(
            "P1",
            format!("All {} dual-channel tools/call replies", dual_replies.len()),
            "single-channel wire (drop stringified JSON mirror in content[0].text)",
            "wire",
            total_dual_wire,
            total_dual_p1,
        ),
    );

    // Spot-check P1/P2 directly on a real reply (`books.start`) to verify the arithmetic matches exact serde_json output.
    let exact_p1_start = serde_json::to_string(&project_single_channel_wire(&start_r.parsed))
        .unwrap()
        .len();
    let exact_p2_start =
        serde_json::to_string(&project_structured_plus_summary_wire(&start_r.parsed))
            .unwrap()
            .len();
    let start_m = measurements
        .iter()
        .find(|m| m.label == "books.start (populated)")
        .unwrap();
    assert_eq!(
        exact_p1_start,
        start_m.wire_bytes - start_m.wire_content_bytes + 2,
        "P1 formula must match exact serialized JSON-RPC value"
    );
    assert_eq!(
        exact_p2_start,
        start_m.wire_bytes - start_m.wire_content_bytes + p2_content_len,
        "P2 formula must match exact serialized JSON-RPC value"
    );

    sess.end();

    SuiteReport {
        fixture_name: fixture_name.to_string(),
        measurements,
        projections,
        workflow_entry_write_wire: wf_wire,
        workflow_entry_write_structured: wf_struct,
        workflow_entry_write_text: wf_text,
        workflow_entry_write_compact_modeled: wf_compact,
    }
}

struct SuiteContext {
    as_of: String,
    ytd_start: String,
    month_start: String,
    history_start: String,
    prior_year_start: String,
    prior_year_end: String,
    due_through: String,
    report_year: i32,
    search_text: String,
    attachment_query_broad: String,
    attachment_query_narrow: String,
    sample_entry_id: u64,
    sample_party_name: Option<String>,
    sample_invoice_ref: Option<String>,
    sample_bill_ref: Option<String>,
    sample_receipt_id: u64,
    large_text_attachment_id: Option<u64>,
    sample_asset_id: Option<u64>,
    sample_project_name: Option<String>,
    closed_date: Option<String>,
    cash_account: String,
    expense_account: String,
    read_only_legacy: bool,
    has_renderable_pdf: bool,
}

fn print_suite_report(report: &SuiteReport) {
    let total_calls = report.measurements.len();
    let sse_calls = report.measurements.iter().filter(|m| m.is_sse).count();
    let ok_http = report
        .measurements
        .iter()
        .filter(|m| m.http_status == 200)
        .count();
    let exact_reparse = report
        .measurements
        .iter()
        .filter(|m| m.reparsed_wire_bytes == m.wire_bytes)
        .count();
    let distinct_methods: std::collections::BTreeSet<&str> = report
        .measurements
        .iter()
        .map(|m| m.method_or_tool.as_str())
        .collect();
    assert_eq!(ok_http, total_calls);
    assert_eq!(exact_reparse, total_calls);

    println!("\n======================================================================");
    println!(
        "MCP RESPONSE EFFICIENCY REPORT — FIXTURE: {}",
        report.fixture_name
    );
    println!(
        "Calls: {total_calls} ({} distinct methods/tools) | HTTP 200: {ok_http}/{total_calls} | SSE framed: {sse_calls}/{total_calls} | Exact wire==reparse: {exact_reparse}/{total_calls}",
        distinct_methods.len()
    );
    println!("Token estimate formula: est_tokens = floor(UTF-8 bytes / 4)");
    println!("======================================================================\n");

    println!("### MEASURED (actual JSON-RPC replies over local MCP HTTP/Unix socket)");
    println!(
        "| Family | Call | Wire B | Wire tok~ | Struct B | Text B | Blob B | HTTP B | Handed B | Err | Note |"
    );
    println!("|---|---|---:|---:|---:|---:|---:|---:|---:|:---:|---|");
    for m in &report.measurements {
        println!(
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            m.family,
            m.label,
            m.wire_bytes,
            est_tokens(m.wire_bytes),
            m.structured_bytes,
            m.text_bytes,
            m.inline_blob_bytes,
            m.http_body_bytes,
            m.handed_file_bytes,
            if m.is_error { "yes" } else { "no" },
            m.note,
        );
    }

    // Per-family rollups (measured).
    let mut by_fam: BTreeMap<&str, (usize, usize, usize, usize, usize)> = BTreeMap::new();
    for m in &report.measurements {
        let e = by_fam.entry(m.family).or_default();
        e.0 += 1;
        e.1 += m.wire_bytes;
        e.2 += m.structured_bytes;
        e.3 += m.text_bytes;
        e.4 += m.handed_file_bytes;
    }
    println!("\n### MEASURED FAMILY TOTALS");
    println!(
        "| Family | Calls | Total Wire B | Wire tok~ | Total Struct B | Total Text B | Total Handed B |"
    );
    println!("|---|---:|---:|---:|---:|---:|---:|");
    for (fam, (cnt, w, s, t, h)) in &by_fam {
        println!(
            "| {fam} | {cnt} | {w} | {} | {s} | {t} | {h} |",
            est_tokens(*w)
        );
    }

    println!("\n### MEASURED MULTI-TURN WORKFLOW: Create & Post 2-line Entry (5 calls)");
    println!(
        "- Measured total wire: {} B (~{} tok) | structuredContent: {} B (~{} tok) | text: {} B (~{} tok)",
        report.workflow_entry_write_wire,
        est_tokens(report.workflow_entry_write_wire),
        report.workflow_entry_write_structured,
        est_tokens(report.workflow_entry_write_structured),
        report.workflow_entry_write_text,
        est_tokens(report.workflow_entry_write_text),
    );
    println!(
        "- Modeled compact (P9): {} B (~{} tok, -{:.1}%)",
        report.workflow_entry_write_compact_modeled,
        est_tokens(report.workflow_entry_write_compact_modeled),
        pct_reduction(
            report.workflow_entry_write_wire,
            report.workflow_entry_write_compact_modeled
        ),
    );

    println!(
        "\n### MODELED REDUCTIONS (deterministic projections on measured JSON — NOT live behavior)"
    );
    println!(
        "| ID | Target | Basis | Mechanism | Measured B | Modeled B | Saved B | Saved % | Est. tok saved~ |"
    );
    println!("|---|---|---|---|---:|---:|---:|---:|---:|");
    for p in &report.projections {
        let saved = p.baseline_bytes - p.projected_bytes;
        println!(
            "| {} | {} | {} | {} | {} | {} | {} | {:.1}% | {} |",
            p.id,
            p.target,
            p.baseline_kind,
            p.mechanism,
            p.baseline_bytes,
            p.projected_bytes,
            saved,
            pct_reduction(p.baseline_bytes, p.projected_bytes),
            est_tokens(saved),
        );
    }

    // Top 15 heaviest individual replies by wire bytes (measured).
    let mut ranked: Vec<&Measurement> = report.measurements.iter().collect();
    ranked.sort_by_key(|a| std::cmp::Reverse(a.wire_bytes));
    println!("\n### TOP 15 HEAVIEST MEASURED RESPONSES (by JSON-RPC wire bytes)");
    println!("| Rank | Call | Wire B | Wire tok~ | Struct B | Text B | Wire/Struct |");
    println!("|---:|---|---:|---:|---:|---:|---:|");
    for (idx, m) in ranked.iter().take(15).enumerate() {
        let ratio = if m.structured_bytes > 0 {
            format!("{:.2}x", m.wire_bytes as f64 / m.structured_bytes as f64)
        } else {
            "n/a".into()
        };
        println!(
            "| {} | {} | {} | {} | {} | {} | {} |",
            idx + 1,
            m.label,
            m.wire_bytes,
            est_tokens(m.wire_bytes),
            m.structured_bytes,
            m.text_bytes,
            ratio,
        );
    }
}

// ---------------------------------------------------------------------------
// Fast non-ignored self-tests (run in normal `cargo test`)
// ---------------------------------------------------------------------------

#[test]
fn token_estimate_and_projections_are_deterministic() {
    assert_eq!(est_tokens(0), 0);
    assert_eq!(est_tokens(3), 0);
    assert_eq!(est_tokens(4), 1);
    assert_eq!(est_tokens(1000), 250);

    let sample_structured = json!({
        "entries": [
            {"entry_id": 1, "date": "2026-01-01", "description": "Rent", "total": "$100.00", "reversal_of": null},
            {"entry_id": 2, "date": "2026-01-02", "description": "Ads", "total": "$50.00", "reversal_of": null}
        ]
    });
    let sc_text = serde_json::to_string(&sample_structured).unwrap();
    let wire = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "result": {
            "content": [{"type": "text", "text": sc_text}],
            "structuredContent": sample_structured,
            "isError": false
        }
    });
    let wire_s = serde_json::to_string(&wire).unwrap();
    let p1 = serde_json::to_string(&project_single_channel_wire(&wire)).unwrap();
    assert!(p1.len() < wire_s.len() / 2 + 64);

    let stripped = serde_json::to_string(&strip_null_empty_defaults(&sample_structured)).unwrap();
    assert!(stripped.len() < sc_text.len());

    let tabular =
        serde_json::to_string(&project_tabular_array(&sample_structured, "entries")).unwrap();
    assert!(tabular.len() < sc_text.len());

    let hb = json!({
        "read_first": "Read contract first.",
        "sections": [
            {"id": "contract", "title": "Contract", "uri": "books://handbook/contract", "chars": 1000},
            {"id": "entries", "title": "Entries", "uri": "books://handbook/entries", "chars": 2000}
        ],
        "section": {"id": "entries", "title": "Entries", "text": "# Entries\nBody"}
    });
    let hb_proj = project_handbook_selected_omit_index(&hb);
    assert!(hb_proj.get("sections").is_none());
    assert!(hb_proj.get("section").is_some());
}

// ---------------------------------------------------------------------------
// Opt-in live-server analysis tests (run with `--ignored --nocapture`)
// ---------------------------------------------------------------------------

#[test]
#[ignore = "opt-in MCP response efficiency measurement; run with --ignored --nocapture"]
fn measure_mcp_responses_synthetic_populated() {
    let built = build_synthetic_studio(FIXED_TODAY).expect("build synthetic studio");
    let _seed_wire = built.place.start(None);
    let ctx = SuiteContext {
        as_of: FIXED_TODAY.to_string(),
        ytd_start: "2026-01-01".into(),
        month_start: "2026-05-15".into(),
        history_start: "2025-03-01".into(),
        prior_year_start: "2025-01-01".into(),
        prior_year_end: "2025-12-31".into(),
        due_through: "2026-07-31".into(),
        report_year: 2025,
        search_text: "Adobe".into(),
        attachment_query_broad: "Visa".into(),
        attachment_query_narrow: "AppleCare".into(),
        sample_entry_id: built.sample_entry_id,
        sample_party_name: Some(built.sample_party_name.clone()),
        sample_invoice_ref: Some(built.sample_invoice_ref.clone()),
        sample_bill_ref: Some(built.sample_bill_ref.clone()),
        sample_receipt_id: built.sample_receipt_id,
        large_text_attachment_id: built.large_text_attachment_id,
        sample_asset_id: Some(built.sample_asset_id),
        sample_project_name: Some(built.sample_project_name.clone()),
        closed_date: Some(built.closed_date.clone()),
        cash_account: "1000".into(),
        expense_account: "6700".into(),
        read_only_legacy: false,
        has_renderable_pdf: true,
    };

    let report = run_measurement_suite(
        "synthetic-studio (15mo, headless)",
        &built.place.home,
        common::BOOK,
        &ctx,
    );

    // Also measure onboarding `books.start` on a fresh empty book for contrast.
    let empty_books = Books::new("mcp-eff-empty");
    let mut empty_sess = RawSession::new(&empty_books.home, &empty_books.id);
    let _ = empty_sess.initialize("mcp-eff-empty");
    let empty_start = empty_sess.call_raw("books.start", json!({}));
    assert_safe_wire(&empty_books.home, &empty_start.wire_raw);
    let empty_m = analyze_reply(
        "start_handbook",
        "books.start (empty/onboarding)",
        "books.start",
        &empty_start,
        0,
        "needs_onboarding",
    );
    empty_sess.end();

    print_suite_report(&report);
    println!(
        "\nContrast — empty onboarding books.start: wire={} B (~{} tok), structured={} B, text={} B",
        empty_m.wire_bytes,
        est_tokens(empty_m.wire_bytes),
        empty_m.structured_bytes,
        empty_m.text_bytes
    );

    assert!(
        report.measurements.len() >= 60,
        "expected broad family coverage"
    );
}

#[test]
#[ignore = "opt-in MCP response efficiency measurement; run with --ignored --nocapture"]
fn measure_mcp_responses_p2_served_fixture() {
    let fixture_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/p2-served");
    let books = Books::placed("mcp-eff-p2", &fixture_dir);

    // Discover valid sample ids directly through the real MCP surface (no live/external data).
    let mut probe = RawSession::new(&books.home, &books.id);
    let _ = probe.initialize("mcp-eff-p2-probe");
    let entries = probe.call_raw("books.search_entries", json!({"limit": 5}));
    let sample_entry_id = entries.parsed["result"]["structuredContent"]["entries"][0]["entry_id"]
        .as_u64()
        .expect("p2-served has posted entries");
    let receipts = probe.call_raw("books.list_receipts", json!({}));
    let sample_receipt_id = receipts.parsed["result"]["structuredContent"]["receipts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["mime_type"] == "application/pdf")
        .or_else(|| {
            receipts.parsed["result"]["structuredContent"]["receipts"]
                .as_array()
                .unwrap()
                .first()
        })
        .expect("p2-served has receipts")["attachment_id"]
        .as_u64()
        .unwrap();
    let assets = probe.call_raw("books.list_assets", json!({}));
    let sample_asset_id = assets.parsed["result"]["structuredContent"]["assets"]
        .as_array()
        .and_then(|a| a.first())
        .and_then(|a| a["id"].as_u64());
    let parties = probe.call_raw("books.parties", json!({}));
    let sample_party_name = parties.parsed["result"]["structuredContent"]["parties"]
        .as_array()
        .and_then(|a| a.first())
        .and_then(|p| p["name"].as_str())
        .map(str::to_string);
    let chart = probe.call_raw("books.chart", json!({}));
    let accts = chart.parsed["result"]["structuredContent"]["accounts"]
        .as_array()
        .unwrap();
    let expense_account = accts
        .iter()
        .find(|a| a["account_type"] == "expense")
        .expect("expense account")["code"]
        .as_str()
        .unwrap()
        .to_string();
    let settings = probe.call_raw("books.settings", json!({}));
    let cash_account = settings.parsed["result"]["structuredContent"]["cash_accounts"]
        .as_array()
        .and_then(|a| a.first())
        .and_then(Value::as_str)
        .unwrap_or("1000")
        .to_string();
    probe.end();

    let ctx = SuiteContext {
        as_of: "2026-06-15".into(),
        ytd_start: "2026-01-01".into(),
        month_start: "2026-05-15".into(),
        history_start: "2025-01-01".into(),
        prior_year_start: "2025-01-01".into(),
        prior_year_end: "2025-12-31".into(),
        due_through: "2026-07-31".into(),
        report_year: 2025,
        search_text: "in".into(),
        attachment_query_broad: "20".into(),
        attachment_query_narrow: "zz_no_match_probe".into(),
        sample_entry_id,
        sample_party_name,
        sample_invoice_ref: None,
        sample_bill_ref: None,
        sample_receipt_id,
        large_text_attachment_id: None,
        sample_asset_id,
        sample_project_name: None,
        closed_date: None,
        cash_account,
        expense_account,
        read_only_legacy: true,
        has_renderable_pdf: false,
    };

    let report = run_measurement_suite(
        "p2-served (repo fixture, legacy read-only)",
        &books.home,
        &books.id,
        &ctx,
    );
    print_suite_report(&report);
    assert!(
        report.measurements.len() >= 45,
        "expected broad read+error coverage on p2-served"
    );
}

#[cfg(feature = "gui")]
#[test]
#[ignore = "opt-in MCP response efficiency measurement on demo books (requires gui feature); run with --ignored --nocapture"]
fn measure_mcp_responses_demo_books() {
    let place = Place::new("mcp-eff-demo");
    let source = tempfile::Builder::new()
        .prefix("wb-mcp-eff-demo-")
        .tempdir()
        .unwrap();
    ledger_gui::demo::build(source.path(), FIXED_TODAY).unwrap();
    std::fs::create_dir_all(place.books_data().parent().unwrap()).unwrap();
    std::fs::rename(source.path().join("books-data"), place.books_data()).unwrap();
    let _seed_wire = place.start(None);

    let mut probe = RawSession::new(&place.home, common::BOOK);
    let _ = probe.initialize("mcp-eff-demo-probe");
    let entries = probe.call_raw("books.search_entries", json!({"limit": 5}));
    let sample_entry_id = entries.parsed["result"]["structuredContent"]["entries"][0]["entry_id"]
        .as_u64()
        .unwrap();
    let receipts = probe.call_raw("books.list_receipts", json!({}));
    let sample_receipt_id = receipts.parsed["result"]["structuredContent"]["receipts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["mime_type"] == "application/pdf")
        .unwrap()["attachment_id"]
        .as_u64()
        .unwrap();
    let invs = probe.call_raw(
        "books.documents",
        json!({"kind": "invoices", "status": "all", "as_of": "2026-06-15"}),
    );
    let sample_invoice_ref = invs.parsed["result"]["structuredContent"]["documents"]
        .as_array()
        .and_then(|a| a.first())
        .and_then(|d| d["ref"].as_str())
        .map(str::to_string);
    let assets = probe.call_raw("books.list_assets", json!({}));
    let sample_asset_id = assets.parsed["result"]["structuredContent"]["assets"]
        .as_array()
        .and_then(|a| a.first())
        .and_then(|a| a["id"].as_u64());
    probe.end();

    let ctx = SuiteContext {
        as_of: FIXED_TODAY.to_string(),
        ytd_start: "2026-01-01".into(),
        month_start: "2026-05-15".into(),
        history_start: "2025-03-01".into(),
        prior_year_start: "2025-01-01".into(),
        prior_year_end: "2025-12-31".into(),
        due_through: "2026-07-31".into(),
        report_year: 2025,
        search_text: "Adobe".into(),
        attachment_query_broad: "Visa".into(),
        attachment_query_narrow: "AppleCare".into(),
        sample_entry_id,
        sample_party_name: Some("Sam Okafor".into()),
        sample_invoice_ref,
        sample_bill_ref: None,
        sample_receipt_id,
        large_text_attachment_id: None,
        sample_asset_id,
        sample_project_name: Some("Client work".into()),
        closed_date: Some("2025-12-15".into()),
        cash_account: "1000".into(),
        expense_account: "6700".into(),
        read_only_legacy: false,
        has_renderable_pdf: true,
    };

    let report = run_measurement_suite(
        "demo-books (Juniper Studio LLC, 15mo)",
        &place.home,
        common::BOOK,
        &ctx,
    );
    print_suite_report(&report);
    assert!(report.measurements.len() >= 60);
}
