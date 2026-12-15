# MCP Response Efficiency Analysis (Measured & Modeled)

This report measures **actual JSON-RPC 2.0 responses** produced by `wanderbooks server` over its local MCP HTTP/Unix-socket transport against **disposable populated fixtures only** — never live books, user `$HOME`, user configuration, MCP apps, external agents, or external services.

Every **Measured** figure in Section 4 comes directly from verbatim wire captures in [`crates/ledger-cli/tests/mcp_efficiency.rs`](../crates/ledger-cli/tests/mcp_efficiency.rs). Every **Modeled** reduction in Section 5 is a deterministic offline projection applied to those captured JSON-RPC values and is kept strictly separate from live behavior. No server behavior was changed and Code Mode is out of scope.

---

## 1. Reproducible Commands

The measurement harness lives in [`crates/ledger-cli/tests/mcp_efficiency.rs`](../crates/ledger-cli/tests/mcp_efficiency.rs) using existing CLI test support (`crates/ledger-cli/tests/common/mod.rs`). Heavy live-server suites are opt-in (`#[ignore]`) so normal CI stays fast; a pure deterministic unit test runs by default.

### Fast default self-check (no server spawned)

```bash
CARGO_TARGET_DIR=/tmp/wb-mcp-fixture-target \
CARGO_PROFILE_DEV_DEBUG=0 CARGO_BUILD_JOBS=4 \
  prlimit --core=1:1 -- rustup run 1.100.1 cargo test \
  -p ledger-cli --no-default-features --test mcp_efficiency
```

### Full headless measurement run (`synthetic-studio` + `p2-served`)

```bash
env -u DISPLAY -u WAYLAND_DISPLAY \
CARGO_TARGET_DIR=/tmp/wb-mcp-fixture-target \
CARGO_PROFILE_DEV_DEBUG=0 CARGO_BUILD_JOBS=4 \
  prlimit --core=1:1 -- rustup run 1.100.1 cargo test \
  -p ledger-cli --no-default-features --test mcp_efficiency \
  -- --include-ignored --nocapture --test-threads=1
```

### Optional viewer demo books run (`gui` feature, Juniper Studio LLC)

```bash
env -u DISPLAY -u WAYLAND_DISPLAY \
CARGO_TARGET_DIR=/tmp/wb-mcp-fixture-target \
CARGO_PROFILE_DEV_DEBUG=0 CARGO_BUILD_JOBS=4 \
  prlimit --core=1:1 -- rustup run 1.100.1 cargo test \
  -p ledger-cli --test mcp_efficiency measure_mcp_responses_demo_books \
  -- --ignored --exact --nocapture
```

### Viewer demo verification

The default-feature rerun included all three disposable suites and the
projection self-check. All four tests passed. The Juniper Studio LLC demo
added 112 measured responses across 64 distinct methods/tools to the
115 synthetic and 90 historical responses below. All 317 were HTTP 200,
including expected application-level refusals. Each JSON-RPC line had
the same byte length as its compact reserialization. This checks length,
not byte-for-byte equivalence. Setup probes are outside those counts.

| Juniper request | Measured JSON-RPC response bytes |
|---|---:|
| Full catalog | 561,893 |
| Populated start | 16,852 |
| Entries handbook tool / section resource | 9,916 / 2,088 |
| Entry search, 10 / 50 / 200 rows | 3,064 / 14,702 / 58,300 |
| Digest, one month / full history | 12,446 / 103,324 |
| All 139 receipts, metadata | 109,064 |
| Five calls to create and post a two-line entry, responses only | 8,058 |
| CPA package response / separately transferred ZIP | 3,702 / 362,738 |

Catalog totals depend on the company-specific introduction and RPC
envelope. The [catalog regression baseline](mcp-census.md) fixes both
using an unnamed company over stdio. For relative comparisons this
response harness rounds four-byte token estimates down, while the
census rounds up. Use the byte columns to compare or aggregate.

---

## 2. Fixtures, Methodology & Variability

### Fixtures (100% disposable, isolated `tempfile::TempDir`)

1. **`synthetic-studio` (15 months, headless, full read/write)** — Deterministic synthetic studio book ("Northwind Design Studio LLC", fixed reference date `2026-06-15`, covering `2025-03` through `2026-06`):
   - 21 accounts (checking, savings, prepaid, equipment, accumulated depreciation, credit card, capital, draws, 2 revenue, 11 expenses with tax categories), 3 projects/classes, 12 parties (contractors with 1099 decisions & W-9 last-4 metadata, 5 customers, owner, bank, platform), 1 business card instrument.
   - 15 months of operating entries (>200 posted entries), 2 open drafts, 32 client invoices (paid, open, overdue), 5 vendor bills, 139 PDF receipts/documents including 1 synthetic >64 KiB extractable-text PDF (92,226 B extracted text), 1 fixed asset with monthly depreciation, 1 prepaid insurance schedule, 1 recurring rent schedule, closed FY 2025 period, bank statements & reconciliations (including 1 voided and reissued), conventions, decisions, open items, plus a full audit run & workpaper.
   - **Coverage:** 115 actual JSON-RPC calls across 65 distinct MCP methods/tools (`HTTP 200: 115/115`, `SSE framed: 115/115`, `exact wire == compact reparse: 115/115`).
2. **`p2-served` (repo fixture, legacy read-only journal format)** — Disposable copy of `crates/ledger-cli/tests/fixtures/p2-served`:
   - 17 accounts, 74 posted entries, 64 stub PDF receipts (`text_status: not_extracted`), 1 asset with 10 depreciation postings, 1 schedule, 1 closed period, legacy journal format (`format_upgrade_pending` on writes).
   - **Coverage:** 90 actual JSON-RPC calls across 52 distinct MCP methods/tools (`HTTP 200: 90/90`, `SSE framed: 90/90`, `exact wire == compact reparse: 90/90`).
3. **Empty onboarding contrast book** — Fresh empty book created via `common::Books::new` to contrast `books.start` (`needs_onboarding`) against populated books.

### Safety & Integrity Checks

- Every server runs with a cleared environment (`common::clean_env`), isolated `HOME` and `XDG_CONFIG_HOME` inside a fresh temp directory.
- Every raw JSON-RPC wire response is checked with `home.assert_hidden` (zero temp/host path leaks) and scanned for synthetic dummy TIN patterns.
- Every expected-success call asserts HTTP 200, no JSON-RPC `error`, and `result.isError != true`. Every expected-error call asserts the exact refusal or JSON-RPC error code. Every `HandedFile` is downloaded over `/b/{book}/x/ex_...` and verified against HTTP 200, `size_bytes`, and SHA-256.
- No raw payloads, secrets, or TINs are written to this document.

### Metric Definitions

- **Wire B:** Exact UTF-8 byte length of the verbatim JSON-RPC 2.0 message line extracted from the MCP HTTP response before parsing (verified equal in byte length to compact `serde_json::to_string` on 100% of replies).
- **HTTP B:** Exact raw HTTP response body bytes. Every reply from `wanderbooks server` was SSE-framed (`text/event-stream`), adding a fixed **34–48 bytes** of SSE framing (`data: ...\n\n`) per reply.
- **Struct B:** Compact JSON UTF-8 bytes of `result.structuredContent` (`0` when absent, e.g. discovery methods, `resources/read`, `prompts/get`, and plain-text tool errors).
- **Text B:** Unescaped UTF-8 bytes of text content (`result.content[*].text`, `result.contents[*].text`, or `result.messages[*].content.text`). Note that inside the JSON-RPC wire payload, `content[0].text` is JSON-string-escaped (`\"`, `\n`, `\\`), making its wire footprint larger than `Text B`.
- **Blob B:** UTF-8 bytes of inline base64 `result.contents[*].blob` (used by `resources/read` on rendered receipt pages).
- **Handed B:** Exact out-of-band file bytes fetched over `/b/{book}/x/ex_...` (strictly excluded from JSON-RPC `Wire B`).
- **Est. tokens (`tok~`):** Explicitly labeled approximation `floor(UTF-8 bytes / 4)`. This is **not** a provider BPE tokenizer count; JSON punctuation, hex digests, decimals, and base64 typically tokenize at higher tokens-per-byte than English prose.

### Measured Run Environment & Variability

- **Host load (`uptime`):** `load average: 2.41, 1.90, 5.02` (4 days uptime, Linux x86_64, Rust `1.100.1`).
- **Measured timings:** Cold `--no-default-features` build + single smoke test: `2m 03.4s`; incremental rebuild of `mcp_efficiency`: `1.75s`; default opt-in run (`1 passed, 2 ignored`): `0.00s`; full 2-fixture measurement run (`synthetic-studio` + `p2-served`, 205 total MCP calls): `43.3s` (`real 43.56s`).
- **Sources of variability across books and runs:**
  - **Ledger scale:** Unbounded lists (`books.list_receipts`, `books.find_attachment`, `books.documents(status="all")`, `books.reconciliations`) and full-history reports (`books.digest`) scale linearly with history length.
  - **Session history:** `books.access_log` grows as calls accumulate within a session (measured at 10 records, page 2, and 26–31 records at default `limit=50`).
  - **Book features & settings:** `books.handbook` text varies slightly with `document_line_projects`, `documents_v2`, and receipt threshold (`p2-served` vs `synthetic-studio` differ by ~452 B on `section=all`). `books.start` enforces an 8 KiB cap on `text` (`<= 8192 B`), truncating lists when populated.
  - **Host client ingestion:** Whether an MCP host feeds `content[0].text`, `structuredContent`, or the full JSON-RPC result into LLM context determines whether a client pays `Text B`, `Struct B`, or full `Wire B`.

---

## 3. Key Findings (Measured)

1. **`tools/list` dominates session startup at 561,965 B wire (~140,491 est. tokens) for 140 tools.** Over half a megabyte is transmitted at discovery before the first accounting call; `outputSchema` alone accounts for 57.5% of those bytes (Section 5, P7a).
2. **Every `Json<T>` tool reply pays a >2x dual-channel wire tax.** `rmcp`'s `Json<T>` wrapper emits identical compact JSON in both `result.structuredContent` and as an escaped JSON string inside `result.content[0].text`. Across all 93 dual-channel `tools/call` replies on `synthetic-studio`, `Wire B / Struct B` ranged from **2.01x to 2.17x** (1,048,022 B wire for 493,421 B of unique `structuredContent` — **52.1% pure wire duplication**). Even `books.start`, capped at 8,105 B (`<= 8 KiB`) in `text`, is **17,464 B (~4,366 est. tokens)** on the wire.
3. **Unbounded lists and broad searches spike past 50–107 KiB wire on a 15-month small studio.** `books.list_receipts` (139 items, no pagination) is **107,484 B wire (~26,871 tok~)**; `books.digest` (full 15-month window) is **103,822 B wire (~25,955 tok~)**; `books.find_attachment` (broad query, 74 matches, no `limit`) is **56,902 B wire (~14,225 tok~)**.
4. **`books.handbook` repeats its entire 24-section index on every selected-section read.** Fetching `books.handbook({section: "entries"})` returns **9,916 B wire** (`4,717 B` structured), of which `2,697 B` (57.2% of `structuredContent`) is the repeated index. Reading the same section via `resources/read` (`books://handbook/entries`) costs only **2,088 B wire** (**4.75x smaller**).
5. **`resources/read` pretty-prints JSON resources while `tools/call` compacts them.** `books://start` returns `11,682 B` of pretty-printed JSON text (`13,436 B` wire) vs `8,105 B` compact JSON in `books.start` (`17,464 B` wire due to dual-channel duplication).
6. **Out-of-band `HandedFile` keeps binary tool calls tiny (~0.9–3.4 KiB wire), whereas `resources/read` on a receipt page inlines base64 PNG.** `books.export_cpa_package` delivers a **362,981 B** ZIP for just **3,366 B wire**, and `books.get_receipt(view="page_image")` delivers a **29,727 B** PNG for **1,734 B wire**. By contrast, `resources/read` (`books://attachments/{id}/page/1`) sends the same PNG inline as a **39,636 B base64 blob** (**39,760 B wire, ~9,940 tok~** — **22.9x larger** on the JSON-RPC wire).
7. **Error and recovery responses are concise (104–1,486 B wire).** Guard refusals (`stale_preview` at 612 B, `receipt_required` at 912 B, `format_upgrade_pending` at 1,486 B) include structured remedies without payload bloat.

---

## 4. Measured Results (Actual JSON-RPC Replies)

*Every number in this section is directly measured from verbatim JSON-RPC 2.0 responses on the local MCP socket.*

### 4.1 Top 15 Heaviest Measured Responses (`synthetic-studio`, 15mo)

| Rank | Call | Wire B | Wire tok~ | Struct B | Text B | Wire / Struct |
|---:|---|---:|---:|---:|---:|---:|
| 1 | `tools/list` (140 tools) | 561,965 | 140,491 | 0 | 0 | n/a |
| 2 | `books.handbook` (`section=all`) | 154,462 | 38,615 | 76,669 | 76,669 | 2.01x |
| 3 | `books.list_receipts` (all, 139 items) | 107,484 | 26,871 | 50,885 | 50,885 | 2.11x |
| 4 | `books.digest` (full 15mo history) | 103,822 | 25,955 | 48,920 | 48,920 | 2.12x |
| 5 | `books.journal_history` (`limit=200`) | 59,972 | 14,993 | 28,100 | 28,100 | 2.13x |
| 6 | `books.search_entries` (`limit=200`) | 57,668 | 14,417 | 26,976 | 26,976 | 2.14x |
| 7 | `books.find_attachment` (broad text, 74 hits) | 56,902 | 14,225 | 26,913 | 26,913 | 2.11x |
| 8 | `resources/read` (`books://attachments/{id}/page/1` inline PNG) | 39,760 | 9,940 | 0 | 0 (39,636 B blob) | n/a |
| 9 | `books.handbook` (`section=invoices-and-bills`) | 28,716 | 7,179 | 14,014 | 14,014 | 2.05x |
| 10 | `books.settings` | 23,222 | 5,805 | 11,120 | 11,120 | 2.09x |
| 11 | `books.cash_flow` (YTD) | 21,470 | 5,367 | 10,027 | 10,027 | 2.14x |
| 12 | `books.reconciliations` | 21,448 | 5,362 | 10,035 | 10,035 | 2.14x |
| 13 | `books.workpaper` (JSON + 80,869 B handed PDF) | 18,544 | 4,636 | 8,809 | 8,809 | 2.11x |
| 14 | `books.audit` (confirmed, `scope=full`) | 18,524 | 4,631 | 8,799 | 8,799 | 2.11x |
| 15 | `books.access_log` (default `limit=50`, 26 records) | 18,242 | 4,560 | 8,413 | 8,413 | 2.17x |

### 4.2 Per-Family Measured Totals (`synthetic-studio` vs `p2-served`)

| Family | `synthetic-studio` Calls | `synthetic-studio` Wire B (tok~) | `synthetic-studio` Struct B | `synthetic-studio` Handed B | `p2-served` Calls | `p2-served` Wire B (tok~) |
|---|---:|---:|---:|---:|---:|---:|
| `session_discovery` | 11 | 597,110 (149,277) | 0 | 0 | 11 | 594,536 (148,634) |
| `list_detail` | 32 | 252,348 (63,087) | 117,042 | 0 | 27 | 111,590 (27,897) |
| `start_handbook` | 8 | 250,386 (62,596) | 122,447 | 0 | 8 | 250,146 (62,536) |
| `search_pagination` | 12 | 221,630 (55,407) | 103,162 | 0 | 12 | 182,064 (45,516) |
| `financial_reports` | 18 | 219,704 (54,926) | 102,770 | 80,869 | 14 | 58,166 (14,541) |
| `searches` | 4 | 68,316 (17,079) | 32,110 | 0 | 4 | 4,432 (1,108) |
| `binary_outputs` | 10 | 54,510 (13,627) | 6,596 | 744,410 | 5 | 5,196 (1,299) |
| `entry_writes` | 10 | 20,888 (5,222) | 9,294 | 0 | 0 *(legacy RO)* | — |
| `error_recovery` | 10 | 3,089 (772) | 533 | 0 | 9 | 3,066 (766) |
| **Total (suite)** | **115** | **1,687,981 (421,995)** | **493,954** | **825,279** | **90** | **1,209,196 (302,299)** |

### 4.3 Session & Discovery (`synthetic-studio`)

| Call | Wire B | Wire tok~ | Struct B | Text B | HTTP B | Notes |
|---|---:|---:|---:|---:|---:|---|
| `initialize` | 1,569 | 392 | 0 | 0 | 1,603 | Handshake + connect instructions |
| `tools/list` | 561,965 | 140,491 | 0 | 0 | 562,009 | 140 tools with full input + output schemas |
| `prompts/list` | 1,402 | 350 | 0 | 0 | 1,446 | 6 prompts |
| `prompts/get` (`month_end_close`) | 1,365 | 341 | 0 | 1,157 | 1,409 | Rendered workflow prompt |
| `prompts/get` (`cpa_handoff`) | 990 | 247 | 0 | 817 | 1,034 | Rendered workflow prompt |
| `prompts/get` (`audit`) | 2,039 | 509 | 0 | 1,793 | 2,083 | Rendered workflow prompt |
| `resources/list` | 6,304 | 1,576 | 0 | 0 | 6,348 | 33 resources |
| `resources/templates/list` | 1,223 | 305 | 0 | 0 | 1,267 | 5 URI templates |
| `resources/read` (`books://start`) | 13,436 | 3,359 | 0 | 11,682 | 13,480 | Pretty-printed JSON, no `structuredContent` |
| `resources/read` (`books://handbook/entries`) | 2,088 | 522 | 0 | 1,956 | 2,132 | Plain markdown text, no `structuredContent` |
| `resources/read` (`books://reports/trial-balance`) | 4,729 | 1,182 | 0 | 3,962 | 4,773 | Pretty-printed JSON, no `structuredContent` |

### 4.4 `books.start` & `books.handbook` (Including Selected Sections)

| Call | Wire B | Wire tok~ | Struct B | Text B | Notes |
|---|---:|---:|---:|---:|---|
| `books.start` (empty / onboarding) | 8,280 | 2,070 | 3,833 | 3,833 | `state=needs_onboarding` |
| `books.start` (`synthetic-studio`) | 17,464 | 4,366 | 8,105 | 8,105 | `state=active`, 12 attention items (capped <=8 KiB text) |
| `books.start` (`p2-served`, legacy) | 17,354 | 4,338 | 8,159 | 8,159 | `state=active`, 8 attention items + `format_upgrade` |
| `books.handbook` (index only) | 5,888 | 1,472 | 2,713 | 2,713 | 24 sections listed |
| `books.handbook` (`section=contract`) | 10,939 | 2,734 | 5,222 | 5,222 | 2,444 B section text + repeated 24-section index |
| `books.handbook` (`section=entries`) | 9,916 | 2,479 | 4,717 | 4,717 | 1,956 B section text + repeated 24-section index |
| `books.handbook` (`section=invoices-and-bills`) | 28,716 | 7,179 | 14,014 | 14,014 | 11,035 B section text + repeated 24-section index |
| `books.handbook` (`section=reconciliation`) | 9,108 | 2,277 | 4,312 | 4,312 | 1,535 B section text + repeated 24-section index |
| `books.handbook` (`section=cpa-handoff`) | 13,893 | 3,473 | 6,695 | 6,695 | 3,913 B section text + repeated 24-section index |
| `books.handbook` (`section=all`) | 154,462 | 38,615 | 76,669 | 76,669 | Full handbook text (`p2-served`: 154,010 B) |

### 4.5 Searches & Pagination (`synthetic-studio`)

| Call | Wire B | Wire tok~ | Struct B | Text B | Rows / Items |
|---|---:|---:|---:|---:|---|
| `books.search_entries` (`limit=10`) | 3,072 | 768 | 1,388 | 1,388 | 10 entries (~307 B wire/row) |
| `books.search_entries` (`limit=25`) | 7,288 | 1,822 | 3,361 | 3,361 | 25 entries (~292 B wire/row) |
| `books.search_entries` (default `limit=50`) | 14,578 | 3,644 | 6,781 | 6,781 | 50 entries (~292 B wire/row) |
| `books.search_entries` (`limit=50, offset=50`) | 14,548 | 3,637 | 6,766 | 6,766 | 50 entries (page 2) |
| `books.search_entries` (`limit=200`) | 57,668 | 14,417 | 26,976 | 26,976 | 200 entries (~288 B wire/row) |
| `books.search_entries` (text filter `"Adobe"`) | 4,894 | 1,223 | 2,245 | 2,245 | 16 entries |
| `books.search_entries` (1-month date window) | 5,584 | 1,396 | 2,563 | 2,563 | 19 entries |
| `books.find_attachment` (broad text `"Visa"`) | 56,902 | 14,225 | 26,913 | 26,913 | 74 matches (no pagination param) |
| `books.find_attachment` (narrow `"AppleCare"`) | 936 | 234 | 389 | 389 | 1 match |
| `books.journal_history` (`limit=10`) | 3,114 | 778 | 1,412 | 1,412 | 10 lines, `more=true` |
| `books.journal_history` (default `limit=50`) | 13,598 | 3,399 | 6,316 | 6,316 | 50 lines, `more=true` |
| `books.journal_history` (`after_seq`, page 2) | 14,704 | 3,676 | 6,854 | 6,854 | 50 lines |
| `books.journal_history` (`limit=200`) | 59,972 | 14,993 | 28,100 | 28,100 | 200 lines, `more=true` |
| `books.access_log` (`limit=10`) | 7,476 | 1,869 | 3,424 | 3,424 | 10 records (~748 B wire/rec) |
| `books.access_log` (page 2 via `before`, `limit=10`) | 7,370 | 1,842 | 3,371 | 3,371 | 10 records |
| `books.access_log` (default `limit=50`) | 18,242 | 4,560 | 8,413 | 8,413 | 26 records (~702 B wire/rec) |

### 4.6 Financial Reports (`synthetic-studio`)

| Call | Wire B | Wire tok~ | Struct B | Text B | Handed B | Notes |
|---|---:|---:|---:|---:|---:|---|
| `books.trial_balance` | 6,010 | 1,502 | 2,725 | 2,725 | 0 | 21 accounts |
| `books.profit_and_loss` (prior FY 2025) | 2,946 | 736 | 1,313 | 1,313 | 0 | Full prior fiscal year |
| `books.profit_and_loss` (YTD 2026) | 4,176 | 1,044 | 1,900 | 1,900 | 0 | Year to date |
| `books.profit_and_loss_by_class` (YTD) | 3,196 | 799 | 1,458 | 1,458 | 0 | Multi-project columns |
| `books.balance_sheet` | 3,978 | 994 | 1,817 | 1,817 | 0 | As of `2026-06-15` |
| `books.cash_flow` (YTD) | 21,470 | 5,367 | 10,027 | 10,027 | 0 | Operating/investing/financing + tie-out |
| `books.digest` (1-month window) | 13,730 | 3,432 | 6,435 | 6,435 | 0 | Recent 30-day activity |
| `books.digest` (full 15mo history) | 103,822 | 25,955 | 48,920 | 48,920 | 0 | Full 15-month history |
| `books.ar_aging` (`detail=false`) | 1,070 | 267 | 437 | 437 | 0 | Customer summary buckets |
| `books.ar_aging` (`detail=true`) | 1,994 | 498 | 860 | 860 | 0 | Per-invoice rows added |
| `books.ap_aging` (`detail=true`) | 1,244 | 311 | 518 | 518 | 0 | Per-bill rows added |
| `books.bills_due` | 560 | 140 | 205 | 205 | 0 | Open bills due schedule |
| `books.vendor_1099` (`year=2025`, masked) | 7,672 | 1,918 | 3,570 | 3,570 | 0 | `include_tins=false` |
| `books.control_check` | 920 | 230 | 371 | 371 | 0 | AR/AP tie-out |
| `books.verify` (`check_blobs=true`) | 1,436 | 359 | 640 | 640 | 0 | Full chain + SQLite + blob check |
| `books.audit` (preview, `scope=full`) | 8,412 | 2,103 | 3,966 | 3,966 | 0 | `confirmed=false` |
| `books.audit` (confirmed, `scope=full`) | 18,524 | 4,631 | 8,799 | 8,799 | 0 | `confirmed=true`, `run_id=1` |
| `books.workpaper` (`id=1`) | 18,544 | 4,636 | 8,809 | 8,809 | 80,869 | Workpaper JSON + handed PDF |

### 4.7 List vs Detail & Catalogs (`synthetic-studio`)

| Call | Wire B | Wire tok~ | Struct B | Text B | Notes |
|---|---:|---:|---:|---:|---|
| `books.list_receipts` (all, 139 items) | 107,484 | 26,871 | 50,885 | 50,885 | Unbounded (~773 B wire/receipt) |
| `books.attachments` (`company`, 2 files) | 1,886 | 471 | 837 | 837 | Subject-scoped |
| `books.get_receipt` (`view=meta`) | 1,088 | 272 | 461 | 461 | Metadata + <=8 KiB preview |
| `books.get_receipt` (`view=text`, small) | 1,088 | 272 | 461 | 461 | Inline text <=64 KiB |
| `books.settings` | 23,222 | 5,805 | 11,120 | 11,120 | All keys + source attribution |
| `books.reconciliations` | 21,448 | 5,362 | 10,035 | 10,035 | Includes cleared-line history |
| `books.statements` | 2,268 | 567 | 1,012 | 1,012 | 4 recorded statements |
| `books.project` (detail, `"Client work"`) | 16,490 | 4,122 | 7,546 | 7,546 | Full project snapshot + lines |
| `books.projects` (list, 3 projects) | 2,446 | 611 | 1,080 | 1,080 | List summary |
| `books.documents` (`invoices`, `all`, 32) | 11,790 | 2,947 | 5,351 | 5,351 | All invoices (~368 B wire/doc) |
| `books.documents` (`invoices`, `open`, 2) | 1,026 | 256 | 419 | 419 | Filtered to open |
| `books.documents` (`bills`, `all`, 5) | 2,094 | 523 | 908 | 908 | All bills |
| `books.document` (invoice detail, `pdf=false`) | 1,064 | 266 | 436 | 436 | Single invoice |
| `books.document` (bill detail, `pdf=false`) | 1,088 | 272 | 448 | 448 | Single bill |
| `books.tax_categories` | 11,312 | 2,828 | 5,326 | 5,326 | Full Schedule C catalog |
| `books.chart` (21 accounts) | 9,316 | 2,329 | 4,274 | 4,274 | Full chart of accounts |
| `books.asset_schedule` (detail, 36mo) | 7,332 | 1,833 | 3,302 | 3,302 | Monthly depreciation rows |
| `books.list_assets` (1 asset) | 1,554 | 388 | 677 | 677 | Asset list |
| `books.parties` (list, 12 parties) | 6,206 | 1,551 | 2,835 | 2,835 | Full party rows |
| `books.party` (detail, `"Sam Okafor"`) | 4,290 | 1,072 | 1,947 | 1,947 | Single party + year totals |
| `books.list_vendors` | 3,646 | 911 | 1,648 | 1,648 | Legacy vendor list |
| `books.roles` | 4,896 | 1,224 | 2,237 | 2,237 | Account roles catalog |
| `books.get_entry` (posted 3-line detail) | 2,300 | 575 | 1,015 | 1,015 | Single entry + lines + receipt |
| `books.list_schedules` | 2,260 | 565 | 985 | 985 | 1 prepaid schedule |
| `books.list_recurring` | 864 | 216 | 349 | 349 | 1 recurring template |
| `books.list_drafts` (2 drafts) | 794 | 198 | 315 | 315 | Open drafts |
| `books.conventions` / `decisions` / `open_items` | 712 / 650 / 572 | 178 / 162 / 143 | 283 / 253 / 216 | 283 / 253 / 216 | 1 item each |
| `books.instruments` / `list_periods` / `attestations` | 478 / 402 / 282 | 119 / 100 / 70 | 169 / 132 / 80 | 169 / 132 / 80 | Small catalogs |

### 4.8 Entry Writes & Multi-Turn Workflow (`synthetic-studio`)

| Call | Wire B | Wire tok~ | Struct B | Text B | Notes |
|---|---:|---:|---:|---:|---|
| `books.draft_entry` | 760 | 190 | 308 | 308 | Create draft |
| `books.add_line` (debit) | 1,142 | 285 | 487 | 487 | Add line 1 |
| `books.add_line` (credit) | 1,142 | 285 | 487 | 487 | Add line 2 |
| `books.preview_entry` | 2,320 | 580 | 1,040 | 1,040 | Optional draft readiness check |
| `books.post_entry` (preview, `confirmed=false`) | 2,510 | 627 | 1,131 | 1,131 | Returns preview digest |
| `books.post_entry` (confirmed, `confirmed=true`) | 2,504 | 626 | 1,124 | 1,124 | Posts entry |
| **5-call create & post total** (`draft` + 2× `add_line` + `preview` + `post`) | **8,058** | **2,014** | **3,537** | **3,537** | Excludes optional `preview_entry` |
| `books.reverse_entry` (preview) | 1,974 | 493 | 878 | 878 | `confirmed=false` |
| `books.reverse_entry` (confirmed) | 1,504 | 376 | 650 | 650 | `confirmed=true` |
| `books.begin_upload` (20-row CSV) | 994 | 248 | 423 | 423 | Returns `upload_id` for 944 B CSV |
| `books.import_bank_csv` (20 rows) | 6,038 | 1,509 | 2,766 | 2,766 | 20 drafts created (~302 B wire/row) |

### 4.9 Error & Recovery Responses (`synthetic-studio` + `p2-served`)

| Call / Error Case | Wire B | Wire tok~ | Struct B | Text B | Kind |
|---|---:|---:|---:|---:|---|
| `books.verify` (`format_upgrade_pending`, `p2-served`) | 1,486 | 371 | 730 | 643 | Structured guard refusal (`isError=true`) |
| `books.post_entry` (`receipt_required`) | 912 | 228 | 283 | 488 | Guard + JSON refusal in text (`isError=true`) |
| `books.post_entry` (`stale_preview` guard) | 612 | 153 | 250 | 237 | Structured `guards` + `remedy_tool` (`isError=true`) |
| `books.handbook` (unknown section) | 549 | 137 | 0 | 453 | Lists all 24 valid section ids (`isError=true`) |
| `books.journal_history` (bad subject) | 192 | 48 | 0 | 98 | Lists valid subject shapes (`isError=true`) |
| `books.get_receipt` (`view=text`, `not_extracted`, `p2-served`) | 189 | 47 | 0 | 97 | Suggests `view=page_image` (`isError=true`) |
| `books.get_entry` (invalid param type) | 177 | 44 | 0 | 83 | Deserialization error (`isError=true`) |
| `books.draft_entry` (closed period) | 163 | 40 | 0 | 71 | Closed period refusal (`isError=true`) |
| `resources/read` (missing journal seq) | 138 | 34 | 0 | 0 | JSON-RPC error `-32002` |
| `books.post_entry` (unbalanced draft) | 130 | 32 | 0 | 38 | Tool refusal (`isError=true`) |
| `books.get_receipt` (`view=page_image`, stub PDF, `p2-served`) | 119 | 29 | 0 | 27 | Invalid PDF refusal (`isError=true`) |
| `books.get_entry` (nonexistent id) | 112 | 28 | 0 | 20 | Not-found refusal (`isError=true`) |
| `books.no_such_tool` | 104 | 26 | 0 | 0 | JSON-RPC error `-32602` |

### 4.10 Binary & Handed-Over Outputs (`synthetic-studio`)

| Call | Wire B | Wire tok~ | Struct B | Blob B (Inline) | Handed B (Out-of-Band) | Transport |
|---|---:|---:|---:|---:|---:|---|
| `books.get_receipt` (`view=bytes`) | 1,736 | 434 | 773 | 0 | 890 | `HandedFile` PDF |
| `books.get_receipt` (`view=page_image`, page 1) | 1,734 | 433 | 772 | 0 | 29,727 | `HandedFile` PNG |
| `resources/read` (`books://attachments/{id}/page/1`) | **39,760** | **9,940** | 0 | **39,636** | 0 | **Inline base64 PNG** |
| `books.get_receipt` (`view=text`, >64 KiB PDF) | 1,638 | 409 | 727 | 0 | 92,226 | `HandedFile` text (>64 KiB cap) |
| `books.document` (invoice `pdf=true`) | 1,706 | 426 | 745 | 0 | 38,376 | `HandedFile` PDF |
| `books.export` (`trial_balance`, CSV) | 858 | 214 | 356 | 0 | 745 | `HandedFile` CSV |
| `books.export` (`general_journal`, JSON) | 892 | 223 | 373 | 0 | 129,541 | `HandedFile` JSON |
| `books.export` (`profit_and_loss`, PDF) | 884 | 221 | 369 | 0 | 39,463 | `HandedFile` PDF |
| `books.export` (`general_journal`, IIF) | 1,936 | 484 | 889 | 0 | 50,461 | `HandedFile` IIF + warnings |
| `books.export_cpa_package` (FY 2025 ZIP) | 3,366 | 841 | 1,592 | 0 | 362,981 | `HandedFile` ZIP |

---

## 5. Modeled Reductions (Deterministic Projections — Not Live Behavior)

> **STRICT SEPARATION:** All figures below are **modeled** by applying deterministic JSON transforms offline to the actual measured responses from `synthetic-studio` (Section 4). None of these transforms are active in `wanderbooks server`.

| ID | Target (Measured Baseline) | Basis | Deterministic Transform | Measured B | Modeled B | Saved B | Saved % | Est. tok~ Saved |
|---|---|---|---|---:|---:|---:|---:|---:|
| **P1** | All 93 dual-channel `tools/call` replies | Wire | Drop stringified JSON mirror in `content[0].text` (`content: []`) | 1,048,022 | 501,698 | 546,324 | **52.1%** | 136,581 |
| **P2** | All 93 dual-channel `tools/call` replies | Wire | Keep `structuredContent` + 80 B summary string in `content[0].text` | 1,048,022 | 511,463 | 536,559 | **51.2%** | 134,139 |
| **P7a** | `tools/list` (140 tools) | Wire | Omit `outputSchema` from tool definitions | 561,965 | 238,657 | 323,308 | **57.5%** | 80,827 |
| **P7b** | `tools/list` (140 tools) | Wire | P7a + truncate each tool `description` to first sentence | 561,965 | 203,544 | 358,421 | **63.8%** | 89,605 |
| **P7c** | `tools/list` (140 tools) | Wire | P7b + strip nested `inputSchema` property descriptions/titles | 561,965 | 102,244 | 459,721 | **81.8%** | 114,930 |
| **P3** | `books.handbook` (`section=entries`) | `structuredContent` | Omit repeated 24-section `sections` index & `read_first` | 4,717 | 2,020 | 2,697 | **57.2%** | 674 |
| **P3** | `books.handbook` (`section=contract`) | `structuredContent` | Omit repeated 24-section `sections` index & `read_first` | 5,222 | 2,525 | 2,697 | **51.6%** | 674 |
| **P4** | `books.start` (populated) | `structuredContent` | Omit `handbook_sections` & `prompts` + prune empty/null defaults | 8,105 | 6,266 | 1,839 | **22.7%** | 459 |
| **P5** | `books.cash_flow` (YTD) | `structuredContent` | Strip `null`, `false`, empty `[]`/`{}` recursively | 10,027 | 9,849 | 178 | **1.8%** | 44 |
| **P6** | `books.search_entries` (`limit=200`, 200 rows) | `structuredContent` | Columnar `{columns, rows}` array encoding | 26,976 | 13,067 | 13,909 | **51.6%** | 3,477 |
| **P6** | `books.list_receipts` (139 items) | `structuredContent` | Columnar `{columns, rows}` array encoding | 50,885 | 32,000 | 18,885 | **37.1%** | 4,721 |
| **P6** | `books.journal_history` (`limit=200`, 200 lines) | `structuredContent` | Columnar `{columns, rows}` array encoding | 28,100 | 20,456 | 7,644 | **27.2%** | 1,911 |
| **P6** | `books.trial_balance` (21 lines) | `structuredContent` | Columnar `{columns, rows}` array encoding | 2,725 | 2,126 | 599 | **22.0%** | 149 |
| **P8** | `resources/read` (attachment page PNG) | Wire | Replace inline base64 PNG blob with `HandedFile` pointer | 39,760 | 456 | 39,304 | **98.9%** | 9,826 |
| **P9** | 5-call entry post workflow | Wire | Single-channel wire + omit `next_steps` boilerplate | 8,058 | 2,451 | 5,607 | **69.6%** | 1,401 |
| **P10** | `books.parties` (12 items) | `structuredContent` | Summary-only fields (`id`, `name`, `roles`) | 2,835 | 663 | 2,172 | **76.6%** | 543 |
| **P10** | `books.list_receipts` (139 items) | `structuredContent` | Summary-only fields (`attachment_id`, `entry_id`, `file_name`, `category`, `size_bytes`) | 50,885 | 15,102 | 35,783 | **70.3%** | 8,945 |

*Cross-check on `p2-served` (70 dual-channel calls): P1 saves **51.7%** (316,490 B / ~79,122 tok~); P2 saves **50.7%** (309,874 B / ~77,468 tok~); P7a–c match `synthetic-studio` identically (57.5% / 63.8% / 81.8%); P10 on `books.list_receipts` (64 items) saves **71.4%** (15,153 B); P6 on `books.search_entries` (75 rows) saves **55.6%**.*

### Structural Priority Summary (from Measured + Modeled Evidence)

1. **Discovery (`tools/list`):** Single largest payload (562 KiB wire / ~140k tok~). `outputSchema` alone is 323 KiB (57.5%); schema descriptions add another 136 KiB.
2. **Dual-channel wire mirroring (`structuredContent` + escaped `content[0].text`):** Cuts >51% of wire volume across every `tools/call` response if clients consume `structuredContent` (or a short text summary). Note that any reduction applied to `structuredContent` (P3–P6, P10) effectively saves **~2.1x** as many bytes on the current dual-channel wire.
3. **Unbounded list/search endpoints (`books.list_receipts`, `books.find_attachment`, `books.digest`, `books.reconciliations`):** High growth with book age; adding pagination + summary-only defaults (P10: 70–77% smaller) or columnar encoding (P6: 22–52% smaller) bounds worst-case context spikes.
4. **Redundant catalog embedding (`books.handbook` selected section, `books.start`):** Removing the repeated 24-section index from selected `books.handbook` calls cuts 52–57% of `structuredContent` immediately without changing discoverability.
5. **Inline binary resource (`books://attachments/{id}/page/1`):** Already solved on the tool surface (`books.get_receipt(view="page_image")` uses `HandedFile`, 98.9% smaller on wire), leaving only the resource URI returning inline base64 PNGs.

---

## 6. Limits & What Was Not Run

- **Token estimates are `floor(UTF-8 bytes / 4)`:** No external tokenizer or LLM API was invoked. Actual token counts vary by model tokenizer (JSON keys/punctuation and base64 generally expand slightly above `bytes / 4`).
- **Single-book local transport only:** Measurements reflect local Unix-socket HTTP SSE transport (`wanderbooks server`), not remote relay latency or HTTP compression (`gzip`/`zstd`).
- **Write subset:** `entry_writes` measured the core entry lifecycle (`draft_entry`, `add_line`, `preview_entry`, `post_entry` preview+confirm, `reverse_entry` preview+confirm) plus 20-row `import_bank_csv`; bulk payroll/asset/invoice write chains were not separately timed.
