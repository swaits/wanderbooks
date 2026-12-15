# Wanderbooks MCP `tools/list` Census

Static and live-wire structural census of the actual serialized MCP `tools/list` payload served by `wanderbooks mcp` over stdio. Generated deterministically by `scripts/mcp-census.py`.

> **Token count caveat:** All projected token counts in this report use the deterministic heuristic **`ceil(UTF-8 bytes / 4)`** (`UTF-8/4 est.`). This is an estimate for relative sizing and budget planning, not an exact model-specific BPE tokenizer count.

## 1. Capture Methodology & Provenance

| Parameter | Value |
|---|---|
| Server | `wanderbooks` `0.1.0` |
| MCP protocol version | `2025-06-18` (requested `2025-06-18`) |
| Transport | Existing `wanderbooks mcp` CLI over stdio JSON-RPC 2.0 (Unix domain sockets only, no TCP/HTTP, no GUI) |
| Synthetic fixture | Fresh isolated temp `HOME` + `--root`, synthetic empty book `census`, default unnamed company (`"a new company"`) |
| Full-surface token | `read,write,post,admin` (plus live scope-filtered captures for `read`, `read,write`, `read,write,post`) |
| Canonical `tools/list` SHA-256 | `1f8285f07c0fb5315e2a763d46c5f571113cfc544eb79ffa5a29e78a5648a245` |
| Regenerate | `scripts/mcp-census.py --bin <wanderbooks> --write` |
| Regression check | `scripts/mcp-census.py --bin <wanderbooks> --check` |

## 2. Grand Totals & Payload Breakdown

| Surface Component | Serialized UTF-8 Bytes | Projected Tokens (`UTF-8/4 est.`) | Share of Tool Sum |
|---|---:|---:|---:|
| Full JSON-RPC `tools/list` wire line (140 tools) | 561,849 | ~140,463 | — |
| Sum of all 140 tool objects | 561,664 | ~140,416 | 100.0% |
| `outputSchema` (all 140 tools) | 321,068 | ~80,267 | 57.2% |
| `inputSchema` (all 140 tools, incl. `request_key`) | 157,218 | ~39,305 | 28.0% |
| `description` (JSON string; 57,969 raw UTF-8 B) | 58,275 | ~14,569 | 10.4% |
| `annotations` (all 140 tools) | 8,357 | ~2,090 | 1.5% |
| `name` (JSON strings) | 2,828 | ~707 | 0.5% |
| `title` (JSON strings) | 2,820 | ~705 | 0.5% |
| `_meta` (1 tool: `books.start`) | 29 | ~8 | 0.0% |
| Tool object JSON keys & punctuation framing | 11,069 | ~2,768 | 2.0% |
| Companion `initialize` wire response | 1,569 | ~393 | — |
| ↳ `initialize.result.instructions` (connect text, 1,353 chars) | 1,353 | ~339 | — |
| **Eager session start (`tools/list` + `instructions`)** | **563,202** | **~140,801** | — |

### Per-Tool Size Distribution

| Metric | Bytes | Projected Tokens (`UTF-8/4 est.`) | Notes |
|---|---:|---:|---|
| Min | 675 | ~169 | `books.export_settings` |
| P25 | 2,124 | ~531 | 25th percentile |
| Median (P50) | 3,188 | ~797 | Typical tool |
| Mean | 4,012 | ~1,003 | Arithmetic mean across 140 tools |
| P75 | 5,058 | ~1,265 | 75th percentile |
| P90 | 7,470 | ~1,868 | 90th percentile |
| P95 | 9,097 | ~2,275 | 95th percentile |
| Max | 14,852 | ~3,713 | `books.party` |
| Top 10 tools combined | 108,163 | ~27,041 | 19.3% of all tool bytes |
| Top 20 tools combined | 183,133 | ~45,784 | 32.6% of all tool bytes |
| Top 35 tools (top quartile) | 271,957 | ~67,990 | 48.4% of all tool bytes |

## 3. Code-vs-Wire Coverage & Drift Check

| Authoritative Source | Count | Match vs. Wire | Status |
|---|---:|---|---|
| Live stdio wire `tools/list` (`read,write,post,admin`) | 140 | baseline | PASS |
| `#[tool(...)]` definitions in `crates/ledger-mcp/src/tools/*.rs` | 140 | 140/140 (100.0%) | PASS |
| `crates/ledger-mcp/src/server.rs::tool_router()` groups | 27 | 27/27 (100.0%) | PASS |
| `crates/ledger-mcp/src/scopes.rs::TABLE` | 140 | 140/140 (100.0%) | PASS |
| `crates/ledger-mcp/src/server_tests.rs::annotations_complete` | 140 | 140/140 (100.0%) | PASS |
| `docs/mcp-interface.md` documented tools | 140 | 140/140 (100.0%) | PASS |

**Dynamic `list_tools` transformations observed on the wire (`crates/ledger-mcp/src/server.rs:2129-2165`):**

1. **`calls::add_key_to_schema` (`crates/ledger-mcp/src/calls.rs:153-181`):** Injects a required `request_key` property into **83 write tools**, adding **31,374 B (~7,844 est. tokens)** to `inputSchema` (20.0% of all `inputSchema` bytes). The 3 `calls::READS_THAT_SEAL` tools (`books.vendor_1099`, `books.get_w9`, `books.export_cpa_package`) have `readOnlyHint: false` but take no `request_key`.
2. **`handbook::first_tools_lead` (`crates/ledger-mcp/src/handbook.rs:49-71`):** Prepends `"For the books of <name>: call books.start first in every session. "` (**73 B** on default unnamed company `"a new company"`, up to **116 B** on a max-56-char company name) to all **8 `FIRST_TOOLS`** (+584 B on default fixture; up to +928 B with a 56-char name). Because `server_tests.rs::tool_descriptions_fit_700_characters` checks `tool_router().list_all()` *before* this prepend, wire descriptions for `FIRST_TOOLS` carry 73–116 extra characters beyond the static check.
3. **`scopes::shown` (`crates/ledger-mcp/src/scopes.rs:267-278`):** Filters `tools/list` per caller token scopes (verified live across all 4 scope tiers below).

## 4. Eager vs. Deferred Loading & Scope Matrix

Only **`books.start`** sets `_meta: {"anthropic/alwaysLoad": true}` (`crates/ledger-mcp/src/tools/kept.rs:878-883`). All other 139 tools are deferrable by MCP clients supporting tool search / deferred loading.

| Loading Strategy | Tools Loaded | Serialized Bytes | Projected Tokens (`UTF-8/4 est.`) | Savings vs. Eager (140) |
|---|---:|---:|---:|---:|
| **Eager (all tools, full scopes)** | 140 | 561,664 | ~140,416 | 0.0% (baseline) |
| **Deferred: `alwaysLoad` only (`books.start`)** | 1 | 13,527 | ~3,382 | **97.6%** |
| Deferred: `alwaysLoad` + 139 deferred tool names index | 1 full + 139 names | 16,482 | ~4,121 | 97.1% |
| Deferred: `alwaysLoad` + 139 name+title stubs | 1 full + 139 stubs | 21,792 | ~5,448 | 96.1% |
| Hypothetical eager `FIRST_TOOLS` subset (8 tools) | 8 | 44,026 | ~11,007 | 92.2% |
| Deferred session: `books.start` + 5 median tools | 6 | 29,467 | ~7,367 | 94.8% |
| Deferred session: `books.start` + 10 median tools | 11 | 45,407 | ~11,352 | 91.9% |
| Deferred session: `books.start` + 20 median tools | 21 | 77,287 | ~19,322 | 86.2% |
| Deferred worst-case: `books.start` + 10 largest deferred tools | 11 | 116,329 | ~29,083 | 79.3% |

> **Deferred-mode bottleneck:** Even under pure `alwaysLoad` deferral, `books.start` alone costs **13,527 B (~3,382 est. tokens)** because it is the **#2 largest tool in the server**, and **11,763 B (87.0%)** of `books.start` is its `outputSchema` (`StartOut`, 20 nested `$defs`).

### Scope-Filtered `tools/list` on the Live Wire

| Token Tier | Granted Scopes | Visible Tools | Wire `tools/list` Bytes | Projected Tokens (`UTF-8/4 est.`) | Share of Full Surface |
|---|---|---:|---:|---:|---:|
| `read` | `read` | 53 | 215,954 | ~53,989 | 38.4% |
| `read-write` | `read,write` | 119 | 487,459 | ~121,865 | 86.8% |
| `read-write-post` | `read,write,post` | 135 | 539,759 | ~134,940 | 96.1% |
| `full` | `read,write,post,admin` | 140 | 561,849 | ~140,463 | 100.0% |

## 5. Breakdown by Router Group, Annotations & Scope

### By Router Group (27 Domain Modules)

| Router | Source File | Tools | Total Bytes | Share | Est. Tokens (`UTF-8/4`) | `inputSchema` B | `outputSchema` B | `desc` B | Largest Tool |
|---|---|---:|---:|---:|---:|---:|---:|---:|---|
| `parties_router` | `crates/ledger-mcp/src/tools/parties.rs` | 17 | 103,537 | 18.4% | ~25,885 | 21,144 | 70,657 | 8,600 | `books.party` (14,852 B) |
| `reports_router` | `crates/ledger-mcp/src/tools/reports.rs` | 10 | 55,539 | 9.9% | ~13,885 | 12,694 | 36,769 | 4,381 | `books.cash_flow` (13,196 B) |
| `assets_router` | `crates/ledger-mcp/src/tools/assets.rs` | 9 | 46,258 | 8.2% | ~11,565 | 13,614 | 26,087 | 4,873 | `books.register_asset` (9,087 B) |
| `kept_router` | `crates/ledger-mcp/src/tools/kept.rs` | 13 | 40,075 | 7.1% | ~10,019 | 13,449 | 20,458 | 3,805 | `books.start` (13,527 B) |
| `entries_router` | `crates/ledger-mcp/src/tools/entries.rs` | 7 | 31,610 | 5.6% | ~7,903 | 9,508 | 18,627 | 2,217 | `books.post_entry` (9,066 B) |
| `attachments_router` | `crates/ledger-mcp/src/tools/attachments.rs` | 10 | 31,433 | 5.6% | ~7,859 | 12,479 | 13,158 | 3,925 | `books.get_receipt` (5,883 B) |
| `documents_router` | `crates/ledger-mcp/src/tools/documents.rs` | 6 | 30,783 | 5.5% | ~7,696 | 11,146 | 15,349 | 3,195 | `books.create_invoice` (9,322 B) |
| `audit_router` | `crates/ledger-mcp/src/tools/audit.rs` | 6 | 27,699 | 4.9% | ~6,925 | 7,202 | 16,926 | 2,509 | `books.attest_receipt` (5,448 B) |
| `settlements_router` | `crates/ledger-mcp/src/tools/settlements.rs` | 5 | 25,870 | 4.6% | ~6,468 | 9,849 | 12,539 | 2,649 | `books.pay_bill` (6,927 B) |
| `projects_router` | `crates/ledger-mcp/src/tools/projects.rs` | 6 | 25,162 | 4.5% | ~6,291 | 4,491 | 17,321 | 2,313 | `books.project` (11,545 B) |
| `reconciliation_router` | `crates/ledger-mcp/src/tools/reconciliation.rs` | 7 | 19,798 | 3.5% | ~4,950 | 5,637 | 10,514 | 2,363 | `books.reconcile` (6,369 B) |
| `chart_router` | `crates/ledger-mcp/src/tools/chart.rs` | 8 | 17,219 | 3.1% | ~4,305 | 5,457 | 6,796 | 3,520 | `books.assign_role` (2,783 B) |
| `schedules_router` | `crates/ledger-mcp/src/tools/schedules.rs` | 6 | 16,770 | 3.0% | ~4,193 | 4,636 | 8,946 | 2,003 | `books.create_schedule` (4,589 B) |
| `drafts_router` | `crates/ledger-mcp/src/tools/drafts.rs` | 4 | 14,239 | 2.5% | ~3,560 | 2,622 | 9,523 | 1,380 | `books.preview_entry` (8,166 B) |
| `instruments_router` | `crates/ledger-mcp/src/tools/instruments.rs` | 3 | 12,711 | 2.3% | ~3,178 | 2,255 | 8,325 | 1,548 | `books.set_entry_instrument` (7,572 B) |
| `evidence_router` | `crates/ledger-mcp/src/tools/evidence.rs` | 4 | 12,111 | 2.2% | ~3,028 | 4,173 | 5,782 | 1,379 | `books.annotate_attachment` (4,054 B) |
| `settings_router` | `crates/ledger-mcp/src/tools/settings.rs` | 3 | 8,717 | 1.6% | ~2,180 | 1,416 | 5,894 | 894 | `books.settings` (5,036 B) |
| `periods_router` | `crates/ledger-mcp/src/tools/periods.rs` | 3 | 7,405 | 1.3% | ~1,852 | 1,853 | 4,127 | 896 | `books.close_period` (4,603 B) |
| `backup_router` | `crates/ledger-mcp/src/tools/backup.rs` | 2 | 6,822 | 1.2% | ~1,706 | 1,067 | 4,460 | 946 | `books.back_up_now` (3,843 B) |
| `payroll_router` | `crates/ledger-mcp/src/tools/payroll.rs` | 3 | 6,399 | 1.1% | ~1,600 | 3,064 | 1,830 | 959 | `books.run_payroll` (3,642 B) |
| `write_offs_router` | `crates/ledger-mcp/src/tools/write_offs.rs` | 1 | 4,155 | 0.7% | ~1,039 | 2,081 | 1,216 | 663 | `books.write_off_invoice` (4,155 B) |
| `payouts_router` | `crates/ledger-mcp/src/tools/payouts.rs` | 1 | 3,825 | 0.7% | ~957 | 2,218 | 937 | 474 | `books.record_payout` (3,825 B) |
| `sent_router` | `crates/ledger-mcp/src/tools/sent.rs` | 1 | 3,389 | 0.6% | ~848 | 1,699 | 994 | 506 | `books.mark_sent` (3,389 B) |
| `journal_router` | `crates/ledger-mcp/src/tools/journal.rs` | 1 | 3,002 | 0.5% | ~751 | 742 | 1,585 | 511 | `books.journal_history` (3,002 B) |
| `tax_router` | `crates/ledger-mcp/src/tools/tax.rs` | 2 | 2,888 | 0.5% | ~722 | 902 | 1,023 | 597 | `books.set_tax_category` (1,522 B) |
| `files_router` | `crates/ledger-mcp/src/tools/files.rs` | 1 | 2,478 | 0.4% | ~620 | 1,023 | 732 | 537 | `books.begin_upload` (2,478 B) |
| `access_router` | `crates/ledger-mcp/src/tools/access.rs` | 1 | 1,770 | 0.3% | ~443 | 797 | 493 | 326 | `books.access_log` (1,770 B) |

### By Annotation Class & Scope Policy

| Annotation Class | Meaning | Tools | Total Bytes | Est. Tokens (`UTF-8/4`) | Share |
|---|---|---:|---:|---:|---:|
| `R` | Read-only (`readOnlyHint: true`, `openWorldHint: false`) | 54 | 217,626 | ~54,407 | 38.7% |
| `W` | Additive write (`readOnlyHint: false`, `destructiveHint: false`) | 48 | 181,600 | ~45,400 | 32.3% |
| `D` | Destructive (`readOnlyHint: false`, `destructiveHint: true`) | 28 | 120,365 | ~30,092 | 21.4% |
| `WI` | Idempotent write (`readOnlyHint: false`, `destructiveHint: false`, `idempotentHint: true`) | 5 | 26,099 | ~6,525 | 4.6% |
| `DI` | Destructive + idempotent (`readOnlyHint: false`, `destructiveHint: true`, `idempotentHint: true`) | 4 | 12,131 | ~3,033 | 2.2% |
| `WI+OW` | Idempotent write + open world (`books.back_up_now` only) | 1 | 3,843 | ~961 | 0.7% |

| Scope Policy (`scopes::Needs`) | Tools | Total Bytes | Est. Tokens (`UTF-8/4`) | Share |
|---|---:|---:|---:|---:|
| `read` | 53 | 215,856 | ~53,964 | 38.4% |
| `write` | 50 | 186,461 | ~46,616 | 33.2% |
| `write/post(confirm)` | 15 | 80,797 | ~20,200 | 14.4% |
| `post` | 15 | 49,435 | ~12,359 | 8.8% |
| `admin` | 5 | 22,085 | ~5,522 | 3.9% |
| `write/post(approval)` | 1 | 4,181 | ~1,046 | 0.7% |
| `post/admin(backup)` | 1 | 2,849 | ~713 | 0.5% |

## 6. Actionable Structural Flags & Redundancy Findings

### Structural Flag Legend & Counts

| Flag | Trigger Condition | Flagged Tools |
|---|---|---:|
| `LARGE_TOTAL` | Total serialized tool >= 6,000 B (~1,500 est. tokens) | 28 |
| `LARGE_INPUT` | `inputSchema` >= 2,500 B | 11 |
| `LARGE_OUTPUT` | `outputSchema` >= 4,000 B | 24 |
| `OUTPUT_HEAVY` | `outputSchema` >= 3x `inputSchema` and >= 2,000 B | 35 |
| `DUP_OUTPUT` | `outputSchema` is byte-for-byte identical to >= 1 other tool | 39 |
| `DUP_INPUT` | Non-trivial `inputSchema` (> 50 B) is byte-for-byte identical to >= 1 other tool | 13 |
| `DUP_DEFS` | Re-emits >= 1 `$defs` sub-schema verbatim shared with >= 1 other tool | 77 |
| `REQ_KEY` | Carries dynamically injected `request_key` property (`calls::add_key_to_schema`) | 83 |
| `DEEP_SCHEMA` | JSON Schema max nesting depth >= 6 | 82 |
| `WIDE_SCHEMA` | Top-level properties >= 12 on input or output schema | 28 |
| `DESC_NEAR_CAP` | Wire description >= 650 chars (approaching 700-char cap) | 14 |
| `INTERNAL_REF` | Wire text/schema contains internal plan/decision/spec IDs (`D-xx`, `A-xx`, `P*`, `BS-*`) | 38 |
| `FIRST_TOOL` | Decorated dynamically with `handbook::first_tools_lead` in `list_tools` | 8 |
| `ALWAYS_LOAD` | Carries `_meta["anthropic/alwaysLoad"] == true` | 1 |
| `SEAL_READ` | In `calls::READS_THAT_SEAL` (`readOnlyHint: false`, no `request_key`) | 3 |

### Quantified Redundancy & Context-Cost Drivers

| Driver | Occurrences | Measured Bytes | Projected Tokens (`UTF-8/4 est.`) | Share of Tool Sum | Structural Note |
|---|---:|---:|---:|---:|---|
| `outputSchema` payload (all tools) | 140 tools | 321,068 | ~80,267 | 57.2% | Largest single cost; most MCP clients only need `inputSchema` to invoke tools |
| Verbatim duplicate `outputSchema` copies | 16 groups | 61,750 redundant (96,373 total) | ~15,438 | 11.0% | Identical output structs re-serialized across 2–6 tools each |
| Duplicated `$defs` sub-schemas across tools | 53 shared defs | 102,249 redundant (144,295 total) | ~25,563 | 18.2% | MCP `tools/list` has no cross-tool `$defs` registry |
| Dynamic `request_key` injection (`calls.rs`) | 83 write tools | 31,374 (23,738 desc) | ~7,844 | 5.6% | Same 286-byte prose repeated 83 times (20.0% of all `inputSchema` bytes) |
| Repeated `"$schema"` draft-2020-12 URI | 269 schemas | 15,333 | ~3,834 | 2.7% | Emitted by `schemars` on every non-empty `inputSchema` and `outputSchema` |
| `schemars` `format` + `minimum:0` pairs | 450 fields | ~13,466 | ~3,367 | 2.4% | Unsigned integer boilerplate (`uint64`/`uint32`/`uint`) |
| Verbatim duplicate `inputSchema` copies (> 50 B) | 6 groups | 6,914 redundant (13,472 total) | ~1,729 | 1.2% | Led by `books.pay_bill` / `books.receive_payment` (4,387 B each) |
| Explicit `"default":null` on optional fields | 223 fields | ~3,345 | ~837 | 0.6% | Redundant alongside nullable type `["string","null"]` + omitted from `required` |
| Embedded `\n` line wraps in schema descriptions | 735 fields | 2,488 | ~622 | 0.4% | Rust `///` doc-comment line wrapping serialized literally into JSON strings |
| Internal plan/decision IDs in wire schemas | 38 tools (117 hits) | — | — | — | Top refs: `D-55` (41), `D-46` (11), `A-13` (10), `D-29` (9), `P4b` (8), `P4` (5), `A-4` (4), `D-45` (4) |

> *Note:* Redundancy drivers above are measured independently and overlap (for example, verbatim duplicate `outputSchema` copies also contain duplicated `$defs` and `$schema` URIs), so rows are not strictly additive.

### Verbatim Duplicate `outputSchema` Groups

| Each (B) | Copies | Total (B) | Redundant (B) | Tools |
|---:|---:|---:|---:|---|
| 4,607 | 6 | 27,642 | 23,035 | `books.add_party`, `books.set_party_roles`, `books.set_tin`, `books.set_w4`, `books.set_w9`, `books.update_party` |
| 5,737 | 3 | 17,211 | 11,474 | `books.get_entry`, `books.set_entry_party`, `books.set_entry_vendor` |
| 7,465 | 2 | 14,930 | 7,465 | `books.post_entry`, `books.preview_entry` |
| 2,802 | 3 | 8,406 | 5,604 | `books.attest_period`, `books.attest_receipt`, `books.review_entry` |
| 3,728 | 2 | 7,456 | 3,728 | `books.ap_aging`, `books.ar_aging` |
| 2,230 | 2 | 4,460 | 2,230 | `books.back_up_now`, `books.backup` |
| 1,663 | 2 | 3,326 | 1,663 | `books.pay_bill`, `books.receive_payment` |
| 1,352 | 2 | 2,704 | 1,352 | `books.add_project`, `books.update_project` |
| 1,168 | 2 | 2,336 | 1,168 | `books.assign_role`, `books.roles` |
| 1,060 | 2 | 2,120 | 1,060 | `books.attach_receipt`, `books.file_document` |
| 1,018 | 2 | 2,036 | 1,018 | `books.record_statement`, `books.void_statement` |
| 853 | 2 | 1,706 | 853 | `books.link_attachment`, `books.unlink_attachment` |
| 424 | 2 | 848 | 424 | `books.add_customer`, `books.add_vendor` |
| 160 | 3 | 480 | 320 | `books.approve_entry`, `books.resolve_item`, `books.retire_convention` |
| 185 | 2 | 370 | 185 | `books.raise_item`, `books.record_decision` |
| 171 | 2 | 342 | 171 | `books.mark_cleared`, `books.set_fx_rate` |

### Verbatim Duplicate Non-Empty `inputSchema` Groups (> 50 B)

| Each (B) | Copies | Total (B) | Redundant (B) | Tools |
|---:|---:|---:|---:|---|
| 4,388 | 2 | 8,776 | 4,388 | `books.pay_bill`, `books.receive_payment` |
| 839 | 2 | 1,678 | 839 | `books.profit_and_loss`, `books.profit_and_loss_by_class` |
| 701 | 2 | 1,402 | 701 | `books.add_customer`, `books.add_vendor` |
| 356 | 3 | 1,068 | 712 | `books.ap_aging`, `books.ar_aging`, `books.control_check` |
| 200 | 2 | 400 | 200 | `books.reconciliations`, `books.statements` |
| 74 | 2 | 148 | 74 | `books.backup`, `books.instruments` |

### Top 15 Most Duplicated `$defs` Sub-Schemas

| `$defs` Type | Occurrences | Each (B) | Total (B) | Redundant (B) | Tools |
|---|---:|---:|---:|---:|---|
| `EntryPartyOut` | 6 | 2,311 | 13,866 | 11,555 | `books.get_entry`, `books.post_entry`, `books.preview_entry`, `books.set_entry_instrument`, `books.set_entry_party`, `books.set_entry_vendor` |
| `AssetBasisOut` | 4 | 2,203 | 8,812 | 6,609 | `books.correct_asset`, `books.list_assets`, `books.register_asset`, `books.set_asset_tax_basis` |
| `HandedFile` | 9 | 730 | 6,570 | 5,840 | `books.asset_labels`, `books.create_invoice`, `books.document`, `books.export`, `books.export_cpa_package`, `books.get_receipt` (+3 more) |
| `W9Out` | 7 | 825 | 5,775 | 4,950 | `books.add_party`, `books.party`, `books.set_party_roles`, `books.set_tin`, `books.set_w4`, `books.set_w9` (+1 more) |
| `AttestationOut` | 4 | 1,560 | 6,240 | 4,680 | `books.attest_period`, `books.attest_receipt`, `books.attestations`, `books.review_entry` |
| `SubjectOut` | 10 | 475 | 4,750 | 4,275 | `books.attach_receipt`, `books.attachments`, `books.consolidate_duplicates`, `books.file_document`, `books.find_attachment`, `books.get_receipt` (+4 more) |
| `ReceiptOut` | 4 | 1,343 | 5,372 | 4,029 | `books.attachments`, `books.find_attachment`, `books.list_receipts`, `books.project` |
| `DraftOut` | 6 | 797 | 4,782 | 3,985 | `books.balance_sheet`, `books.cash_flow`, `books.list_drafts`, `books.profit_and_loss`, `books.profit_and_loss_by_class`, `books.trial_balance` |
| `AsOfStatusOut` | 5 | 815 | 4,075 | 3,260 | `books.balance_sheet`, `books.cash_flow`, `books.profit_and_loss`, `books.profit_and_loss_by_class`, `books.trial_balance` |
| `TinOut` | 7 | 541 | 3,787 | 3,246 | `books.add_party`, `books.party`, `books.set_party_roles`, `books.set_tin`, `books.set_w4`, `books.set_w9` (+1 more) |
| `UnreconciledAccountOut` | 6 | 618 | 3,708 | 3,090 | `books.balance_sheet`, `books.cash_flow`, `books.digest`, `books.profit_and_loss`, `books.profit_and_loss_by_class`, `books.trial_balance` |
| `AttestMethodParam` | 4 | 851 | 3,404 | 2,553 | `books.attest_period`, `books.attest_receipt`, `books.attestations`, `books.review_entry` |
| `Decision1099Out` | 3 | 1,252 | 3,756 | 2,504 | `books.list_vendors`, `books.set_vendor_1099`, `books.vendor_1099` |
| `EntryLineOut` | 4 | 752 | 3,008 | 2,256 | `books.get_entry`, `books.set_entry_instrument`, `books.set_entry_party`, `books.set_entry_vendor` |
| `SubjectParam` | 5 | 549 | 2,745 | 2,196 | `books.attach_receipt`, `books.attachments`, `books.file_document`, `books.link_attachment`, `books.unlink_attachment` |

### Top 12 Most Duplicated Top-Level Property Descriptions

| Property | Occurrences | Each (B) | Total (B) | Redundant (B) | Sample |
|---|---:|---:|---:|---:|---|
| `request_key` | 83 | 286 | 23,738 | 23,452 | `request_key: any text you make up, 8 to 128 characters (a UUID is fine),` |
| `preview` | 13 | 190 | 2,470 | 2,280 | `` The `preview` the call without `confirmed` returned: the digest of what  `` |
| `preview` | 12 | 112 | 1,344 | 1,232 | `The digest of what this shows (SHA-256 of its canonical preview): pass i` |
| `strict` | 5 | 245 | 1,225 | 980 | `True: refuse the report, naming what is open, while a draft dated on or ` |
| `creditor_of` | 6 | 161 | 966 | 805 | `The liability accounts the company owes this party itself on (its card, ` |
| `as_of` | 11 | 70 | 770 | 700 | `As of this day, YYYY-MM-DD. Omitted: today in the company's time zone.` |
| `roles` | 6 | 98 | 588 | 490 | `Roles, in display order: the ones set by hand, plus vendor and customer ` |
| `total` | 4 | 159 | 636 | 477 | `Total debits, decimal string. Null when they are past exact arithmetic (` |
| `as_of_status` | 5 | 108 | 540 | 432 | `What is open as of the report's end: drafts dated in it, unreconciled ac` |
| `start` | 4 | 142 | 568 | 426 | `First day, YYYY-MM-DD. Omitted: the first day of the fiscal year that ho` |
| `billing_address` | 6 | 81 | 486 | 405 | `` Where its bills go (D-55): an invoice's bill-to address when set, else ` `` |
| `billing_email` | 6 | 77 | 462 | 385 | `` Where its bills are emailed (D-55): the bill-to email when set, else `em `` |

## 7. Rankings

### Top 20 Largest Tools (Total Serialized Bytes)

| Rank | Tool | Total B | Est. Tok (`UTF-8/4`) | `desc` B | `in` B | `out` B | `out/in` | Load | Flags |
|---:|---|---:|---:|---:|---:|---:|---:|---|---|
| 1 | `books.party` | 14,852 | ~3,713 | 679 | 578 | 13,445 | 23.3x | deferred | LARGE_TOTAL, LARGE_OUTPUT, OUTPUT_HEAVY, DUP_DEFS, DEEP_SCHEMA, DESC_NEAR_CAP, INTERNAL_REF |
| 2 | `books.start` | 13,527 | ~3,382 | 603 | 974 | 11,763 | 12.1x | always | ALWAYS_LOAD, FIRST_TOOL, LARGE_TOTAL, LARGE_OUTPUT, OUTPUT_HEAVY, DEEP_SCHEMA, WIDE_SCHEMA, INTERNAL_REF |
| 3 | `books.cash_flow` | 13,196 | ~3,299 | 696 | 1,649 | 10,689 | 6.5x | deferred | LARGE_TOTAL, LARGE_OUTPUT, OUTPUT_HEAVY, DUP_DEFS, DEEP_SCHEMA, WIDE_SCHEMA, DESC_NEAR_CAP, INTERNAL_REF |
| 4 | `books.project` | 11,545 | ~2,887 | 670 | 489 | 10,232 | 20.9x | deferred | LARGE_TOTAL, LARGE_OUTPUT, OUTPUT_HEAVY, DUP_DEFS, DEEP_SCHEMA, DESC_NEAR_CAP |
| 5 | `books.vendor_1099` | 9,902 | ~2,476 | 550 | 1,463 | 7,705 | 5.3x | deferred | LARGE_TOTAL, LARGE_OUTPUT, OUTPUT_HEAVY, DUP_DEFS, DEEP_SCHEMA, WIDE_SCHEMA, INTERNAL_REF, SEAL_READ |
| 6 | `books.create_invoice` | 9,322 | ~2,331 | 612 | 4,523 | 3,985 | 0.9x | deferred | LARGE_TOTAL, LARGE_INPUT, DUP_DEFS, REQ_KEY, DEEP_SCHEMA, WIDE_SCHEMA, INTERNAL_REF |
| 7 | `books.set_entry_party` | 9,285 | ~2,322 | 619 | 2,733 | 5,737 | 2.1x | deferred | LARGE_TOTAL, LARGE_INPUT, LARGE_OUTPUT, DUP_OUTPUT, DUP_DEFS, REQ_KEY, DEEP_SCHEMA, WIDE_SCHEMA |
| 8 | `books.register_asset` | 9,087 | ~2,272 | 563 | 4,326 | 4,003 | 0.9x | deferred | LARGE_TOTAL, LARGE_INPUT, LARGE_OUTPUT, DUP_DEFS, REQ_KEY, DEEP_SCHEMA, WIDE_SCHEMA |
| 9 | `books.post_entry` | 9,066 | ~2,267 | 269 | 1,151 | 7,465 | 6.5x | deferred | FIRST_TOOL, LARGE_TOTAL, LARGE_OUTPUT, OUTPUT_HEAVY, DUP_OUTPUT, DUP_DEFS, REQ_KEY, DEEP_SCHEMA, WIDE_SCHEMA |
| 10 | `books.update_party` | 8,381 | ~2,096 | 568 | 3,017 | 4,607 | 1.5x | deferred | LARGE_TOTAL, LARGE_INPUT, LARGE_OUTPUT, DUP_OUTPUT, DUP_DEFS, REQ_KEY, DEEP_SCHEMA, WIDE_SCHEMA, INTERNAL_REF |
| 11 | `books.preview_entry` | 8,166 | ~2,042 | 297 | 234 | 7,465 | 31.9x | deferred | LARGE_TOTAL, LARGE_OUTPUT, OUTPUT_HEAVY, DUP_OUTPUT, DUP_DEFS, DEEP_SCHEMA, WIDE_SCHEMA |
| 12 | `books.digest` | 8,059 | ~2,015 | 545 | 694 | 6,665 | 9.6x | deferred | FIRST_TOOL, LARGE_TOTAL, LARGE_OUTPUT, OUTPUT_HEAVY, DUP_DEFS, DEEP_SCHEMA, WIDE_SCHEMA |
| 13 | `books.set_w9` | 8,012 | ~2,003 | 562 | 2,663 | 4,607 | 1.7x | deferred | LARGE_TOTAL, LARGE_INPUT, LARGE_OUTPUT, DUP_OUTPUT, DUP_DEFS, REQ_KEY, DEEP_SCHEMA, WIDE_SCHEMA, INTERNAL_REF |
| 14 | `books.set_entry_instrument` | 7,572 | ~1,893 | 562 | 720 | 6,060 | 8.4x | deferred | LARGE_TOTAL, LARGE_OUTPUT, OUTPUT_HEAVY, DUP_DEFS, REQ_KEY, DEEP_SCHEMA, WIDE_SCHEMA |
| 15 | `books.create_bill` | 7,459 | ~1,865 | 590 | 4,005 | 2,673 | 0.7x | deferred | LARGE_TOTAL, LARGE_INPUT, DUP_DEFS, REQ_KEY, DEEP_SCHEMA, WIDE_SCHEMA, INTERNAL_REF |
| 16 | `books.set_asset_tax_basis` | 7,320 | ~1,830 | 701 | 2,784 | 3,633 | 1.3x | deferred | LARGE_TOTAL, LARGE_INPUT, DUP_DEFS, REQ_KEY, DEEP_SCHEMA, DESC_NEAR_CAP |
| 17 | `books.set_entry_vendor` | 7,290 | ~1,823 | 667 | 690 | 5,737 | 8.3x | deferred | LARGE_TOTAL, LARGE_OUTPUT, OUTPUT_HEAVY, DUP_OUTPUT, DUP_DEFS, REQ_KEY, DEEP_SCHEMA, WIDE_SCHEMA, DESC_NEAR_CAP |
| 18 | `books.list_assets` | 7,262 | ~1,816 | 672 | 242 | 6,186 | 25.6x | deferred | LARGE_TOTAL, LARGE_OUTPUT, OUTPUT_HEAVY, DUP_DEFS, DEEP_SCHEMA, DESC_NEAR_CAP |
| 19 | `books.pay_bill` | 6,927 | ~1,732 | 700 | 4,388 | 1,663 | 0.4x | deferred | LARGE_TOTAL, LARGE_INPUT, DUP_OUTPUT, DUP_INPUT, DUP_DEFS, REQ_KEY, DEEP_SCHEMA, WIDE_SCHEMA, DESC_NEAR_CAP, INTERNAL_REF |
| 20 | `books.receive_payment` | 6,903 | ~1,726 | 662 | 4,388 | 1,663 | 0.4x | deferred | LARGE_TOTAL, LARGE_INPUT, DUP_OUTPUT, DUP_INPUT, DUP_DEFS, REQ_KEY, DEEP_SCHEMA, WIDE_SCHEMA, DESC_NEAR_CAP, INTERNAL_REF |

### Top 15 Tools by `inputSchema` Size

| Rank | Tool | `inputSchema` B | Est. Tok (`UTF-8/4`) | Props (Req) | `$defs` | Depth | `request_key` B | Implementation |
|---:|---|---:|---:|---|---:|---:|---:|---|
| 1 | `books.create_invoice` | 4,523 | ~1,131 | 11 (4) | 2 | 6 | 378 | `CreateInvoiceParams` (`crates/ledger-mcp/src/types.rs:3283`) |
| 2 | `books.pay_bill` | 4,388 | ~1,097 | 14 (2) | 2 | 6 | 378 | `PaymentParams` (`crates/ledger-mcp/src/types.rs:3393`) |
| 3 | `books.receive_payment` | 4,388 | ~1,097 | 14 (2) | 2 | 6 | 378 | `PaymentParams` (`crates/ledger-mcp/src/types.rs:3393`) |
| 4 | `books.register_asset` | 4,326 | ~1,082 | 20 (7) | 1 | 6 | 378 | `RegisterAssetParams` (`crates/ledger-mcp/src/types.rs:2367`) |
| 5 | `books.create_bill` | 4,005 | ~1,002 | 14 (4) | 1 | 6 | 378 | `CreateBillParams` (`crates/ledger-mcp/src/types.rs:3315`) |
| 6 | `books.update_party` | 3,017 | ~755 | 17 (2) | 0 | 4 | 378 | `UpdatePartyParams` (`crates/ledger-mcp/src/types.rs:4437`) |
| 7 | `books.set_asset_tax_basis` | 2,784 | ~696 | 8 (3) | 1 | 6 | 378 | `SetAssetTaxBasisParams` (`crates/ledger-mcp/src/types.rs:2499`) |
| 8 | `books.draft_entry` | 2,735 | ~684 | 8 (3) | 1 | 6 | 378 | `DraftEntryParams` (`crates/ledger-mcp/src/types.rs:1467`) |
| 9 | `books.set_entry_party` | 2,733 | ~684 | 5 (2) | 1 | 6 | 378 | `SetEntryPartyParams` (`crates/ledger-mcp/src/types.rs:4750`) |
| 10 | `books.set_w9` | 2,663 | ~666 | 13 (2) | 1 | 5 | 378 | `SetW9Params` (`crates/ledger-mcp/src/types.rs:4507`) |
| 11 | `books.export_cpa_package` | 2,575 | ~644 | 8 (0) | 1 | 5 | 0 | `ExportCpaPackageParams` (`crates/ledger-mcp/src/types.rs:4342`) |
| 12 | `books.set_vendor_1099` | 2,424 | ~606 | 11 (2) | 0 | 4 | 378 | `SetVendor1099Params` (`crates/ledger-mcp/src/types.rs:468`) |
| 13 | `books.attach_receipt` | 2,354 | ~589 | 7 (2) | 2 | 7 | 378 | `AttachReceiptParams` (`crates/ledger-mcp/src/types.rs:1776`) |
| 14 | `books.show` | 2,335 | ~584 | 14 (0) | 0 | 4 | 0 | `ShowParams` (`crates/ledger-mcp/src/types.rs:708`) |
| 15 | `books.file_document` | 2,291 | ~573 | 7 (3) | 2 | 7 | 378 | `FileDocumentParams` (`crates/ledger-mcp/src/types.rs:1816`) |

### Top 15 Tools by `outputSchema` Size

| Rank | Tool | `outputSchema` B | Est. Tok (`UTF-8/4`) | Props | `$defs` | Depth | `out/in` | Output Type |
|---:|---|---:|---:|---:|---:|---:|---:|---|
| 1 | `books.party` | 13,445 | ~3,362 | 8 | 9 | 7 | 23.3x | `PartyDetailOut` (`crates/ledger-mcp/src/types.rs:5055`) |
| 2 | `books.start` | 11,763 | ~2,941 | 20 | 20 | 6 | 12.1x | `StartOut` (`crates/ledger-mcp/src/tools/kept.rs:373`) |
| 3 | `books.cash_flow` | 10,689 | ~2,673 | 20 | 10 | 6 | 6.5x | `CashFlowOut` (`crates/ledger-mcp/src/types.rs:1266`) |
| 4 | `books.project` | 10,232 | ~2,558 | 6 | 11 | 7 | 20.9x | `ProjectDetailOut` (`crates/ledger-mcp/src/tools/projects.rs:31`) |
| 5 | `books.vendor_1099` | 7,705 | ~1,927 | 12 | 4 | 6 | 5.3x | `Vendor1099Out` (`crates/ledger-mcp/src/types.rs:636`) |
| 6 | `books.post_entry` | 7,465 | ~1,867 | 20 | 5 | 6 | 6.5x | `PostEntryOut` (`crates/ledger-mcp/src/types.rs:1653`) |
| 7 | `books.preview_entry` | 7,465 | ~1,867 | 20 | 5 | 6 | 31.9x | `PostEntryOut` (`crates/ledger-mcp/src/types.rs:1653`) |
| 8 | `books.digest` | 6,665 | ~1,667 | 15 | 5 | 6 | 9.6x | `DigestOut` (`crates/ledger-mcp/src/types.rs:2183`) |
| 9 | `books.list_assets` | 6,186 | ~1,547 | 2 | 4 | 7 | 25.6x | `ListAssetsOut` (`crates/ledger-mcp/src/types.rs:2790`) |
| 10 | `books.set_entry_instrument` | 6,060 | ~1,515 | 19 | 3 | 6 | 8.4x | `SetEntryInstrumentOut` (`crates/ledger-mcp/src/tools/instruments.rs:113`) |
| 11 | `books.get_entry` | 5,737 | ~1,435 | 17 | 3 | 6 | 28.8x | `GetEntryOut` (`crates/ledger-mcp/src/types.rs:2043`) |
| 12 | `books.set_entry_party` | 5,737 | ~1,435 | 17 | 3 | 6 | 2.1x | `GetEntryOut` (`crates/ledger-mcp/src/types.rs:2043`) |
| 13 | `books.set_entry_vendor` | 5,737 | ~1,435 | 17 | 3 | 6 | 8.3x | `GetEntryOut` (`crates/ledger-mcp/src/types.rs:2043`) |
| 14 | `books.add_party` | 4,607 | ~1,152 | 23 | 3 | 6 | 4.5x | `PartyOut` (`crates/ledger-mcp/src/types.rs:4807`) |
| 15 | `books.set_party_roles` | 4,607 | ~1,152 | 23 | 3 | 6 | 4.8x | `PartyOut` (`crates/ledger-mcp/src/types.rs:4807`) |

### Top 15 Tools by Wire `description` Length

| Rank | Tool | Chars | UTF-8 Bytes | Est. Tok (`UTF-8/4`) | `FIRST_TOOL` Lead? | Headroom to 700-char Cap |
|---:|---|---:|---:|---:|---|---:|
| 1 | `books.pay_bill` | 700 | 700 | ~175 | no | +0 |
| 2 | `books.set_vendor_1099` | 700 | 700 | ~175 | no | +0 |
| 3 | `books.cash_flow` | 696 | 696 | ~174 | no | +4 |
| 4 | `books.audit` | 694 | 694 | ~174 | no | +6 |
| 5 | `books.set_asset_tax_basis` | 693 | 701 | ~176 | no | +7 |
| 6 | `books.close_period` | 687 | 687 | ~172 | no | +13 |
| 7 | `books.set_tin` | 682 | 682 | ~171 | no | +18 |
| 8 | `books.party` | 679 | 679 | ~170 | no | +21 |
| 9 | `books.add_instrument` | 673 | 673 | ~169 | no | +27 |
| 10 | `books.list_assets` | 672 | 672 | ~168 | no | +28 |
| 11 | `books.project` | 670 | 670 | ~168 | no | +30 |
| 12 | `books.set_entry_vendor` | 667 | 667 | ~167 | no | +33 |
| 13 | `books.write_off_invoice` | 663 | 663 | ~166 | no | +37 |
| 14 | `books.receive_payment` | 662 | 662 | ~166 | no | +38 |
| 15 | `books.import_bank_csv` | 644 | 644 | ~161 | no | +56 |

## 8. Complete Per-Tool Census (All 140 Tools, Ranked by Total Bytes)

Implementation references point to the exact `#[tool]` attribute line in `crates/ledger-mcp/src/tools/*.rs`, the Rust handler function, and the `Params` → `Out` schema types. Sizes are compact UTF-8 wire bytes; `Est. Tok` is `ceil(total_bytes / 4)`.

| # | Tool | Implementation (`tools/*.rs:line`, `fn`, `Params -> Out`) | Scope | Ann | Load | `desc` B (ch) | `in` B (p/r) | `out` B (p) | `ann` B | `meta` B | Total B | Est. Tok | Flags |
|---:|---|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---|
| 1 | `books.party` | `parties.rs:1358` `party` (`PartyParams` -> `PartyDetailOut`) | `read` | `R` | defer | 679 (679) | 578 (3/1) | 13,445 (8) | 43 | 0 | 14,852 | ~3,713 | LARGE_TOTAL,LARGE_OUTPUT,OUTPUT_HEAVY,DUP_DEFS,DEEP_SCHEMA,DESC_NEAR_CAP,INTERNAL_REF |
| 2 | `books.start` | `kept.rs:1371` `start` (`StartParams` -> `StartOut`) | `read` | `R` | always | 603 (603) | 974 (2/0) | 11,763 (20) | 43 | 29 | 13,527 | ~3,382 | ALWAYS_LOAD,FIRST_TOOL,LARGE_TOTAL,LARGE_OUTPUT,OUTPUT_HEAVY,DEEP_SCHEMA,WIDE_SCHEMA,INTERNAL_REF |
| 3 | `books.cash_flow` | `reports.rs:386` `cash_flow` (`CashFlowParams` -> `CashFlowOut`) | `read` | `R` | defer | 696 (696) | 1,649 (6/0) | 10,689 (20) | 43 | 0 | 13,196 | ~3,299 | LARGE_TOTAL,LARGE_OUTPUT,OUTPUT_HEAVY,DUP_DEFS,DEEP_SCHEMA,WIDE_SCHEMA,DESC_NEAR_CAP,INTERNAL_REF |
| 4 | `books.project` | `projects.rs:327` `project` (`ProjectParams` -> `ProjectDetailOut`) | `read` | `R` | defer | 670 (670) | 489 (3/1) | 10,232 (6) | 43 | 0 | 11,545 | ~2,887 | LARGE_TOTAL,LARGE_OUTPUT,OUTPUT_HEAVY,DUP_DEFS,DEEP_SCHEMA,DESC_NEAR_CAP |
| 5 | `books.vendor_1099` | `parties.rs:341` `vendor_1099` (`Vendor1099Params` -> `Vendor1099Out`) | `admin` | `W` | defer | 550 (550) | 1,463 (7/1) | 7,705 (12) | 68 | 0 | 9,902 | ~2,476 | LARGE_TOTAL,LARGE_OUTPUT,OUTPUT_HEAVY,DUP_DEFS,DEEP_SCHEMA,WIDE_SCHEMA,INTERNAL_REF,SEAL_READ |
| 6 | `books.create_invoice` | `documents.rs:445` `create_invoice` (`CreateInvoiceParams` -> `InvoiceOut`) | `write/post(confirm)` | `D` | defer | 612 (612) | 4,523 (11/4) | 3,985 (12) | 67 | 0 | 9,322 | ~2,331 | LARGE_TOTAL,LARGE_INPUT,DUP_DEFS,REQ_KEY,DEEP_SCHEMA,WIDE_SCHEMA,INTERNAL_REF |
| 7 | `books.set_entry_party` | `parties.rs:1501` `set_entry_party` (`SetEntryPartyParams` -> `GetEntryOut`) | `write` | `W` | defer | 619 (619) | 2,733 (5/2) | 5,737 (17) | 68 | 0 | 9,285 | ~2,322 | LARGE_TOTAL,LARGE_INPUT,LARGE_OUTPUT,DUP_OUTPUT,DUP_DEFS,REQ_KEY,DEEP_SCHEMA,WIDE_SCHEMA |
| 8 | `books.register_asset` | `assets.rs:461` `register_asset` (`RegisterAssetParams` -> `RegisterAssetOut`) | `write` | `W` | defer | 563 (561) | 4,326 (20/7) | 4,003 (6) | 68 | 0 | 9,087 | ~2,272 | LARGE_TOTAL,LARGE_INPUT,LARGE_OUTPUT,DUP_DEFS,REQ_KEY,DEEP_SCHEMA,WIDE_SCHEMA |
| 9 | `books.post_entry` | `entries.rs:336` `post_entry` (`PostEntryParams` -> `PostEntryOut`) | `write/post(confirm)` | `D` | defer | 269 (269) | 1,151 (5/2) | 7,465 (20) | 67 | 0 | 9,066 | ~2,267 | FIRST_TOOL,LARGE_TOTAL,LARGE_OUTPUT,OUTPUT_HEAVY,DUP_OUTPUT,DUP_DEFS,REQ_KEY,DEEP_SCHEMA,WIDE_SCHEMA |
| 10 | `books.update_party` | `parties.rs:554` `update_party` (`UpdatePartyParams` -> `PartyOut`) | `write` | `W` | defer | 568 (568) | 3,017 (17/2) | 4,607 (23) | 68 | 0 | 8,381 | ~2,096 | LARGE_TOTAL,LARGE_INPUT,LARGE_OUTPUT,DUP_OUTPUT,DUP_DEFS,REQ_KEY,DEEP_SCHEMA,WIDE_SCHEMA,INTERNAL_REF |
| 11 | `books.preview_entry` | `drafts.rs:258` `preview_entry` (`PreviewEntryParams` -> `PostEntryOut`) | `read` | `R` | defer | 297 (297) | 234 (1/1) | 7,465 (20) | 43 | 0 | 8,166 | ~2,042 | LARGE_TOTAL,LARGE_OUTPUT,OUTPUT_HEAVY,DUP_OUTPUT,DUP_DEFS,DEEP_SCHEMA,WIDE_SCHEMA |
| 12 | `books.digest` | `reports.rs:780` `digest` (`DigestParams` -> `DigestOut`) | `read` | `R` | defer | 545 (545) | 694 (3/0) | 6,665 (15) | 43 | 0 | 8,059 | ~2,015 | FIRST_TOOL,LARGE_TOTAL,LARGE_OUTPUT,OUTPUT_HEAVY,DUP_DEFS,DEEP_SCHEMA,WIDE_SCHEMA |
| 13 | `books.set_w9` | `parties.rs:775` `set_w9` (`SetW9Params` -> `PartyOut`) | `post` | `D` | defer | 562 (562) | 2,663 (13/2) | 4,607 (23) | 67 | 0 | 8,012 | ~2,003 | LARGE_TOTAL,LARGE_INPUT,LARGE_OUTPUT,DUP_OUTPUT,DUP_DEFS,REQ_KEY,DEEP_SCHEMA,WIDE_SCHEMA,INTERNAL_REF |
| 14 | `books.set_entry_instrument` | `instruments.rs:427` `set_entry_instrument` (`SetEntryInstrumentParams` -> `SetEntryInstrumentOut`) | `write` | `WI` | defer | 562 (562) | 720 (3/2) | 6,060 (19) | 90 | 0 | 7,572 | ~1,893 | LARGE_TOTAL,LARGE_OUTPUT,OUTPUT_HEAVY,DUP_DEFS,REQ_KEY,DEEP_SCHEMA,WIDE_SCHEMA |
| 15 | `books.create_bill` | `documents.rs:586` `create_bill` (`CreateBillParams` -> `BillOut`) | `write/post(confirm)` | `D` | defer | 590 (590) | 4,005 (14/4) | 2,673 (12) | 67 | 0 | 7,459 | ~1,865 | LARGE_TOTAL,LARGE_INPUT,DUP_DEFS,REQ_KEY,DEEP_SCHEMA,WIDE_SCHEMA,INTERNAL_REF |
| 16 | `books.set_asset_tax_basis` | `assets.rs:356` `set_asset_tax_basis` (`SetAssetTaxBasisParams` -> `SetAssetTaxBasisOut`) | `write` | `W` | defer | 701 (693) | 2,784 (8/3) | 3,633 (3) | 68 | 0 | 7,320 | ~1,830 | LARGE_TOTAL,LARGE_INPUT,DUP_DEFS,REQ_KEY,DEEP_SCHEMA,DESC_NEAR_CAP |
| 17 | `books.set_entry_vendor` | `parties.rs:309` `set_entry_vendor` (`SetEntryVendorParams` -> `GetEntryOut`) | `write` | `W` | defer | 667 (667) | 690 (3/2) | 5,737 (17) | 68 | 0 | 7,290 | ~1,823 | LARGE_TOTAL,LARGE_OUTPUT,OUTPUT_HEAVY,DUP_OUTPUT,DUP_DEFS,REQ_KEY,DEEP_SCHEMA,WIDE_SCHEMA,DESC_NEAR_CAP |
| 18 | `books.list_assets` | `assets.rs:694` `list_assets` (`ListAssetsParams` -> `ListAssetsOut`) | `read` | `R` | defer | 672 (672) | 242 (1/0) | 6,186 (2) | 43 | 0 | 7,262 | ~1,816 | LARGE_TOTAL,LARGE_OUTPUT,OUTPUT_HEAVY,DUP_DEFS,DEEP_SCHEMA,DESC_NEAR_CAP |
| 19 | `books.pay_bill` | `settlements.rs:345` `pay_bill` (`PaymentParams` -> `PaymentOut`) | `write/post(confirm)` | `D` | defer | 700 (700) | 4,388 (14/2) | 1,663 (7) | 67 | 0 | 6,927 | ~1,732 | LARGE_TOTAL,LARGE_INPUT,DUP_OUTPUT,DUP_INPUT,DUP_DEFS,REQ_KEY,DEEP_SCHEMA,WIDE_SCHEMA,DESC_NEAR_CAP,INTERNAL_REF |
| 20 | `books.receive_payment` | `settlements.rs:306` `receive_payment` (`PaymentParams` -> `PaymentOut`) | `write/post(confirm)` | `D` | defer | 662 (662) | 4,388 (14/2) | 1,663 (7) | 67 | 0 | 6,903 | ~1,726 | LARGE_TOTAL,LARGE_INPUT,DUP_OUTPUT,DUP_INPUT,DUP_DEFS,REQ_KEY,DEEP_SCHEMA,WIDE_SCHEMA,DESC_NEAR_CAP,INTERNAL_REF |
| 21 | `books.set_tin` | `parties.rs:1014` `set_tin` (`SetTinParams` -> `PartyOut`) | `post` | `D` | defer | 682 (682) | 1,100 (4/4) | 4,607 (23) | 67 | 0 | 6,578 | ~1,645 | LARGE_TOTAL,LARGE_OUTPUT,OUTPUT_HEAVY,DUP_OUTPUT,DUP_DEFS,REQ_KEY,DEEP_SCHEMA,WIDE_SCHEMA,DESC_NEAR_CAP,INTERNAL_REF |
| 22 | `books.correct_asset` | `assets.rs:284` `correct_asset` (`CorrectAssetParams` -> `AssetSummaryOne`) | `post` | `D` | defer | 629 (629) | 1,304 (8/3) | 4,374 (9) | 67 | 0 | 6,499 | ~1,625 | LARGE_TOTAL,LARGE_OUTPUT,OUTPUT_HEAVY,DUP_DEFS,REQ_KEY,DEEP_SCHEMA,INTERNAL_REF |
| 23 | `books.add_party` | `parties.rs:528` `add_party` (`AddPartyParams` -> `PartyOut`) | `write` | `W` | defer | 641 (641) | 1,018 (3/2) | 4,607 (23) | 68 | 0 | 6,445 | ~1,612 | LARGE_TOTAL,LARGE_OUTPUT,OUTPUT_HEAVY,DUP_OUTPUT,DUP_DEFS,REQ_KEY,DEEP_SCHEMA,WIDE_SCHEMA,INTERNAL_REF |
| 24 | `books.reconcile` | `reconciliation.rs:122` `reconcile` (`ReconcileParams` -> `ReconcileOut`) | `write/post(confirm)` | `D` | defer | 559 (559) | 1,658 (7/1) | 3,965 (13) | 67 | 0 | 6,369 | ~1,593 | LARGE_TOTAL,DUP_DEFS,REQ_KEY,DEEP_SCHEMA,WIDE_SCHEMA |
| 25 | `books.set_party_roles` | `parties.rs:681` `set_party_roles` (`SetPartyRolesParams` -> `PartyOut`) | `write` | `WI` | defer | 561 (561) | 970 (4/2) | 4,607 (23) | 90 | 0 | 6,353 | ~1,589 | LARGE_TOTAL,LARGE_OUTPUT,OUTPUT_HEAVY,DUP_OUTPUT,DUP_DEFS,REQ_KEY,DEEP_SCHEMA,WIDE_SCHEMA,INTERNAL_REF |
| 26 | `books.get_entry` | `entries.rs:579` `get_entry` (`GetEntryParams` -> `GetEntryOut`) | `read` | `R` | defer | 71 (71) | 199 (1/1) | 5,737 (17) | 43 | 0 | 6,162 | ~1,541 | LARGE_TOTAL,LARGE_OUTPUT,OUTPUT_HEAVY,DUP_OUTPUT,DUP_DEFS,DEEP_SCHEMA,WIDE_SCHEMA |
| 27 | `books.set_w4` | `parties.rs:1268` `set_w4` (`SetW4Params` -> `PartyOut`) | `write` | `W` | defer | 293 (293) | 1,046 (6/2) | 4,607 (23) | 68 | 0 | 6,127 | ~1,532 | LARGE_TOTAL,LARGE_OUTPUT,OUTPUT_HEAVY,DUP_OUTPUT,DUP_DEFS,REQ_KEY,DEEP_SCHEMA,WIDE_SCHEMA,INTERNAL_REF |
| 28 | `books.set_vendor_1099` | `parties.rs:258` `set_vendor_1099` (`SetVendor1099Params` -> `SetVendor1099Out`) | `write` | `WI` | defer | 700 (700) | 2,424 (11/2) | 2,755 (9) | 90 | 0 | 6,106 | ~1,527 | LARGE_TOTAL,DUP_DEFS,REQ_KEY,DEEP_SCHEMA,DESC_NEAR_CAP |
| 29 | `books.get_receipt` | `attachments.rs:465` `get_receipt` (`GetReceiptParams` -> `GetReceiptOut`) | `read` | `R` | defer | 429 (429) | 978 (4/1) | 4,318 (16) | 43 | 0 | 5,883 | ~1,471 | LARGE_OUTPUT,OUTPUT_HEAVY,DUP_DEFS,DEEP_SCHEMA,WIDE_SCHEMA,INTERNAL_REF |
| 30 | `books.dispose_asset` | `assets.rs:861` `dispose_asset` (`DisposeAssetParams` -> `DisposeAssetOut`) | `write/post(confirm)` | `D` | defer | 594 (594) | 2,073 (11/5) | 2,736 (13) | 67 | 0 | 5,600 | ~1,400 | DUP_DEFS,REQ_KEY,WIDE_SCHEMA |
| 31 | `books.document` | `documents.rs:967` `document` (`DocumentParams` -> `DocumentOut`) | `read` | `R` | defer | 543 (543) | 497 (3/1) | 4,386 (16) | 43 | 0 | 5,590 | ~1,398 | LARGE_OUTPUT,OUTPUT_HEAVY,DUP_DEFS,DEEP_SCHEMA,WIDE_SCHEMA,INTERNAL_REF |
| 32 | `books.attest_receipt` | `audit.rs:590` `attest_receipt` (`AttestReceiptParams` -> `AttestOut`) | `write` | `W` | defer | 475 (475) | 1,982 (7/5) | 2,802 (3) | 68 | 0 | 5,448 | ~1,362 | DUP_OUTPUT,DUP_DEFS,REQ_KEY,DEEP_SCHEMA |
| 33 | `books.audit` | `audit.rs:372` `audit` (`AuditParams` -> `AuditOut`) | `write/post(confirm)` | `W` | defer | 694 (694) | 1,286 (5/2) | 3,220 (7) | 68 | 0 | 5,379 | ~1,345 | DUP_DEFS,REQ_KEY,DEEP_SCHEMA,DESC_NEAR_CAP |
| 34 | `books.attest_period` | `audit.rs:657` `attest_period` (`AttestPeriodParams` -> `AttestOut`) | `write` | `W` | defer | 506 (506) | 1,664 (4/2) | 2,802 (3) | 68 | 0 | 5,159 | ~1,290 | DUP_OUTPUT,DUP_DEFS,REQ_KEY,DEEP_SCHEMA |
| 35 | `books.import_bank_csv` | `entries.rs:709` `import_bank_csv` (`ImportBankCsvParams` -> `ImportBankCsvOut`) | `write` | `W` | defer | 644 (644) | 1,901 (7/4) | 2,380 (7) | 68 | 0 | 5,126 | ~1,282 | REQ_KEY,INTERNAL_REF |
| 36 | `books.settings` | `settings.rs:66` `settings_tool` (`()` -> `SettingsOut`) | `read` | `R` | defer | 374 (374) | 33 (0/0) | 4,470 (19) | 43 | 0 | 5,036 | ~1,259 | LARGE_OUTPUT,OUTPUT_HEAVY,DUP_DEFS,DEEP_SCHEMA,WIDE_SCHEMA |
| 37 | `books.profit_and_loss` | `reports.rs:317` `profit_and_loss` (`ProfitAndLossParams` -> `ProfitAndLossOut`) | `read` | `R` | defer | 354 (354) | 839 (4/0) | 3,653 (8) | 43 | 0 | 5,010 | ~1,253 | OUTPUT_HEAVY,DUP_INPUT,DUP_DEFS,DEEP_SCHEMA,INTERNAL_REF |
| 38 | `books.export_cpa_package` | `reports.rs:1172` `export_cpa_package` (`ExportCpaPackageParams` -> `ExportCpaPackageOut`) | `admin` | `W` | defer | 545 (545) | 2,575 (8/0) | 1,650 (5) | 68 | 0 | 4,966 | ~1,242 | LARGE_INPUT,DUP_DEFS,INTERNAL_REF,SEAL_READ |
| 39 | `books.review_entry` | `audit.rs:624` `review_entry` (`ReviewEntryParams` -> `AttestOut`) | `write` | `W` | defer | 181 (181) | 1,647 (4/2) | 2,802 (3) | 68 | 0 | 4,816 | ~1,204 | DUP_OUTPUT,DUP_DEFS,REQ_KEY,DEEP_SCHEMA |
| 40 | `books.balance_sheet` | `reports.rs:355` `balance_sheet` (`BalanceSheetParams` -> `BalanceSheetOut`) | `read` | `R` | defer | 153 (153) | 528 (2/0) | 3,972 (10) | 43 | 0 | 4,813 | ~1,204 | OUTPUT_HEAVY,DUP_DEFS,DEEP_SCHEMA,INTERNAL_REF |
| 41 | `books.profit_and_loss_by_class` | `reports.rs:1030` `profit_and_loss_by_class` (`ProfitAndLossParams` -> `ProfitAndLossByClassOut`) | `read` | `R` | defer | 328 (328) | 839 (4/0) | 3,306 (4) | 43 | 0 | 4,655 | ~1,164 | OUTPUT_HEAVY,DUP_INPUT,DUP_DEFS,DEEP_SCHEMA,INTERNAL_REF |
| 42 | `books.ar_aging` | `settlements.rs:461` `ar_aging` (`AgingParams` -> `AgingOut`) | `read` | `R` | defer | 393 (393) | 356 (2/0) | 3,728 (4) | 43 | 0 | 4,636 | ~1,159 | OUTPUT_HEAVY,DUP_OUTPUT,DUP_INPUT,DUP_DEFS,DEEP_SCHEMA,INTERNAL_REF |
| 43 | `books.ap_aging` | `settlements.rs:474` `ap_aging` (`AgingParams` -> `AgingOut`) | `read` | `R` | defer | 379 (379) | 356 (2/0) | 3,728 (4) | 43 | 0 | 4,619 | ~1,155 | OUTPUT_HEAVY,DUP_OUTPUT,DUP_INPUT,DUP_DEFS,DEEP_SCHEMA,INTERNAL_REF |
| 44 | `books.close_period` | `periods.rs:31` `close_period` (`ClosePeriodParams` -> `ClosePeriodOut`) | `write/post(confirm)` | `D` | defer | 687 (687) | 1,051 (4/2) | 2,681 (6) | 67 | 0 | 4,603 | ~1,151 | REQ_KEY,DEEP_SCHEMA,DESC_NEAR_CAP |
| 45 | `books.create_schedule` | `schedules.rs:67` `create_schedule` (`CreateScheduleParams` -> `ScheduleOut`) | `write` | `W` | defer | 639 (639) | 1,624 (9/8) | 2,121 (13) | 68 | 0 | 4,589 | ~1,148 | DUP_DEFS,REQ_KEY,WIDE_SCHEMA |
| 46 | `books.export` | `reports.rs:946` `export` (`ExportParams` -> `ExportOut`) | `read` | `R` | defer | 560 (560) | 2,090 (8/2) | 1,745 (4) | 43 | 0 | 4,550 | ~1,138 | DUP_DEFS,INTERNAL_REF |
| 47 | `books.projects` | `projects.rs:295` `projects` (`ProjectsParams` -> `ProjectsOut`) | `read` | `R` | defer | 343 (343) | 225 (1/0) | 3,722 (2) | 43 | 0 | 4,440 | ~1,110 | OUTPUT_HEAVY,DUP_DEFS,DEEP_SCHEMA |
| 48 | `books.trial_balance` | `reports.rs:281` `trial_balance` (`TrialBalanceParams` -> `TrialBalanceOut`) | `read` | `R` | defer | 198 (198) | 543 (2/0) | 3,491 (6) | 43 | 0 | 4,392 | ~1,098 | OUTPUT_HEAVY,DUP_DEFS,DEEP_SCHEMA,INTERNAL_REF |
| 49 | `books.attach_receipt` | `attachments.rs:85` `attach_receipt` (`AttachReceiptParams` -> `AttachReceiptOut`) | `write` | `W` | defer | 619 (619) | 2,354 (7/2) | 1,060 (4) | 68 | 0 | 4,222 | ~1,056 | DUP_OUTPUT,DUP_DEFS,REQ_KEY,DEEP_SCHEMA,INTERNAL_REF |
| 50 | `books.set_convention` | `kept.rs:1495` `set_convention` (`SetConventionParams` -> `ConventionSetOut`) | `write/post(approval)` | `W` | defer | 469 (469) | 2,015 (11/6) | 1,508 (1) | 68 | 0 | 4,181 | ~1,046 | DUP_DEFS,REQ_KEY,DEEP_SCHEMA |
| 51 | `books.write_off_invoice` | `write_offs.rs:35` `write_off_invoice` (`WriteOffInvoiceParams` -> `WriteOffInvoiceOut`) | `write/post(confirm)` | `D` | defer | 663 (663) | 2,081 (9/4) | 1,216 (3) | 67 | 0 | 4,155 | ~1,039 | REQ_KEY,DESC_NEAR_CAP |
| 52 | `books.file_document` | `attachments.rs:143` `file_document` (`FileDocumentParams` -> `AttachReceiptOut`) | `write` | `W` | defer | 551 (551) | 2,291 (7/3) | 1,060 (4) | 68 | 0 | 4,089 | ~1,023 | DUP_OUTPUT,DUP_DEFS,REQ_KEY,DEEP_SCHEMA,INTERNAL_REF |
| 53 | `books.annotate_attachment` | `evidence.rs:113` `annotate_attachment` (`AnnotateAttachmentParams` -> `AnnotateAttachmentOut`) | `write` | `W` | defer | 393 (393) | 1,947 (4/3) | 1,515 (3) | 68 | 0 | 4,054 | ~1,014 | DUP_DEFS,REQ_KEY,DEEP_SCHEMA,INTERNAL_REF |
| 54 | `books.draft_entry` | `entries.rs:167` `draft_entry` (`DraftEntryParams` -> `DraftEntryOut`) | `write` | `W` | defer | 604 (604) | 2,735 (8/3) | 353 (2) | 68 | 0 | 3,876 | ~969 | FIRST_TOOL,LARGE_INPUT,DUP_DEFS,REQ_KEY,DEEP_SCHEMA |
| 55 | `books.back_up_now` | `backup.rs:120` `back_up_now` (`BackUpNowParams` -> `BackupOut`) | `admin` | `WI+OW` | defer | 418 (418) | 993 (3/1) | 2,230 (3) | 89 | 0 | 3,843 | ~961 | DUP_OUTPUT,DUP_DEFS,REQ_KEY,DEEP_SCHEMA |
| 56 | `books.record_payout` | `payouts.rs:8` `record_payout` (`RecordPayoutParams` -> `RecordPayoutOut`) | `write` | `W` | defer | 474 (474) | 2,218 (8/6) | 937 (9) | 68 | 0 | 3,825 | ~957 | REQ_KEY,DEEP_SCHEMA |
| 57 | `books.attestations` | `audit.rs:704` `attestations` (`AttestationsParams` -> `AttestationsOut`) | `read` | `R` | defer | 400 (400) | 372 (2/0) | 2,863 (3) | 43 | 0 | 3,793 | ~949 | OUTPUT_HEAVY,DUP_DEFS,DEEP_SCHEMA |
| 58 | `books.attachments` | `attachments.rs:418` `attachments` (`AttachmentsParams` -> `AttachmentsOut`) | `read` | `R` | defer | 235 (235) | 1,063 (1/1) | 2,213 (2) | 43 | 0 | 3,681 | ~921 | DUP_DEFS,DEEP_SCHEMA |
| 59 | `books.add_project` | `projects.rs:181` `add_project` (`AddProjectParams` -> `ProjectOut`) | `write` | `W` | defer | 553 (553) | 1,567 (10/2) | 1,352 (10) | 68 | 0 | 3,655 | ~914 | DUP_OUTPUT,DUP_DEFS,REQ_KEY |
| 60 | `books.run_payroll` | `payroll.rs:9` `run_payroll` (`RunPayrollParams` -> `RunPayrollOut`) | `post` | `D` | defer | 595 (593) | 2,158 (4/4) | 709 (5) | 67 | 0 | 3,642 | ~911 | REQ_KEY,DEEP_SCHEMA |
| 61 | `books.update_project` | `projects.rs:224` `update_project` (`UpdateProjectParams` -> `ProjectOut`) | `write` | `WI` | defer | 446 (446) | 1,620 (11/2) | 1,352 (10) | 90 | 0 | 3,631 | ~908 | DUP_OUTPUT,DUP_DEFS,REQ_KEY |
| 62 | `books.control_check` | `documents.rs:1090` `control_check` (`AgingParams` -> `ControlCheckOut`) | `read` | `R` | defer | 503 (503) | 356 (2/0) | 2,494 (3) | 43 | 0 | 3,530 | ~883 | OUTPUT_HEAVY,DUP_INPUT,DUP_DEFS,DEEP_SCHEMA |
| 63 | `books.parties` | `parties.rs:1304` `parties` (`ListPartiesParams` -> `ListPartiesOut`) | `read` | `R` | defer | 584 (584) | 727 (4/0) | 2,015 (3) | 43 | 0 | 3,479 | ~870 | DEEP_SCHEMA |
| 64 | `books.run_depreciation` | `assets.rs:767` `run_depreciation` (`RunDepreciationParams` -> `RunDepreciationOut`) | `post` | `DI` | defer | 584 (584) | 706 (3/2) | 1,974 (2) | 89 | 0 | 3,477 | ~870 | REQ_KEY |
| 65 | `books.show` | `reports.rs:416` `show` (`ShowParams` -> `ShowOut`) | `read` | `R` | defer | 583 (583) | 2,335 (14/0) | 385 (3) | 43 | 0 | 3,461 | ~866 | FIRST_TOOL,WIDE_SCHEMA |
| 66 | `books.add_instrument` | `instruments.rs:332` `add_instrument` (`AddInstrumentParams` -> `AddInstrumentOut`) | `write` | `W` | defer | 673 (673) | 1,461 (6/4) | 1,067 (9) | 68 | 0 | 3,394 | ~849 | REQ_KEY,DESC_NEAR_CAP |
| 67 | `books.mark_sent` | `sent.rs:42` `mark_sent` (`MarkSentParams` -> `MarkSentOut`) | `write` | `W` | defer | 506 (506) | 1,699 (9/2) | 994 (2) | 68 | 0 | 3,389 | ~848 | DUP_DEFS,REQ_KEY,DEEP_SCHEMA,INTERNAL_REF |
| 68 | `books.run_schedules` | `schedules.rs:136` `run_schedules` (`RunSchedulesParams` -> `RunSchedulesOut`) | `write/post(confirm)` | `DI` | defer | 446 (446) | 957 (4/1) | 1,760 (4) | 89 | 0 | 3,383 | ~846 | REQ_KEY,DEEP_SCHEMA |
| 69 | `books.link_attachment` | `attachments.rs:309` `link_attachment` (`LinkAttachmentParams` -> `AttachmentLinksOut`) | `write` | `W` | defer | 625 (625) | 1,584 (3/3) | 853 (2) | 68 | 0 | 3,260 | ~815 | DUP_OUTPUT,DUP_DEFS,REQ_KEY,DEEP_SCHEMA |
| 70 | `books.consolidate_duplicates` | `evidence.rs:225` `consolidate_duplicates` (`ConsolidateDuplicatesParams` -> `ConsolidateDuplicatesOut`) | `write/post(confirm)` | `D` | defer | 370 (370) | 890 (3/1) | 1,762 (4) | 67 | 0 | 3,229 | ~808 | DUP_DEFS,REQ_KEY,DEEP_SCHEMA,INTERNAL_REF |
| 71 | `books.unlink_attachment` | `attachments.rs:354` `unlink_attachment` (`UnlinkAttachmentParams` -> `AttachmentLinksOut`) | `write` | `D` | defer | 459 (459) | 1,632 (4/4) | 853 (2) | 67 | 0 | 3,147 | ~787 | DUP_OUTPUT,DUP_DEFS,REQ_KEY,DEEP_SCHEMA |
| 72 | `books.purge_tin` | `parties.rs:1151` `purge_tin` (`PurgeTinParams` -> `PurgeTinOut`) | `write/post(confirm)` | `D` | defer | 589 (589) | 1,105 (5/3) | 1,238 (9) | 67 | 0 | 3,125 | ~782 | REQ_KEY |
| 73 | `books.workpaper` | `audit.rs:536` `workpaper` (`WorkpaperParams` -> `WorkpaperOut`) | `read` | `R` | defer | 253 (253) | 251 (1/1) | 2,437 (3) | 43 | 0 | 3,104 | ~776 | OUTPUT_HEAVY,DUP_DEFS,DEEP_SCHEMA,INTERNAL_REF |
| 74 | `books.find_attachment` | `evidence.rs:37` `find_attachment` (`FindAttachmentParams` -> `FindAttachmentOut`) | `read` | `R` | defer | 329 (329) | 502 (3/0) | 2,092 (1) | 43 | 0 | 3,089 | ~773 | OUTPUT_HEAVY,DUP_DEFS,DEEP_SCHEMA |
| 75 | `books.record_statement` | `reconciliation.rs:300` `record_statement` (`RecordStatementParams` -> `StatementOut`) | `write` | `W` | defer | 530 (530) | 1,323 (7/7) | 1,018 (9) | 68 | 0 | 3,064 | ~766 | DUP_OUTPUT,REQ_KEY |
| 76 | `books.journal_history` | `journal.rs:90` `journal_history` (`JournalHistoryParams` -> `JournalHistoryOut`) | `read` | `R` | defer | 511 (511) | 742 (4/0) | 1,585 (4) | 43 | 0 | 3,002 | ~751 | DEEP_SCHEMA |
| 77 | `books.list_vendors` | `parties.rs:240` `list_vendors` (`()` -> `ListVendorsOut`) | `read` | `R` | defer | 312 (312) | 33 (0/0) | 2,493 (1) | 43 | 0 | 2,996 | ~749 | OUTPUT_HEAVY,DUP_DEFS,DEEP_SCHEMA |
| 78 | `books.backup` | `backup.rs:110` `backup` (`BackupParams` -> `BackupOut`) | `read` | `R` | defer | 528 (528) | 74 (0/0) | 2,230 (3) | 43 | 0 | 2,979 | ~745 | OUTPUT_HEAVY,DUP_OUTPUT,DUP_INPUT,DUP_DEFS,DEEP_SCHEMA |
| 79 | `books.documents` | `documents.rs:834` `documents` (`DocumentsParams` -> `DocumentsOut`) | `read` | `R` | defer | 500 (500) | 799 (5/1) | 1,498 (4) | 43 | 0 | 2,962 | ~741 | DEEP_SCHEMA,INTERNAL_REF |
| 80 | `books.reverse_entry` | `entries.rs:512` `reverse_entry` (`ReverseEntryParams` -> `ReverseEntryOut`) | `write/post(confirm)` | `D` | defer | 136 (136) | 1,162 (6/4) | 1,445 (5) | 67 | 0 | 2,930 | ~733 | DUP_DEFS,REQ_KEY |
| 81 | `books.set_setting` | `kept.rs:1402` `set_setting` (`SetSettingParams` -> `SetSettingOut`) | `post/admin(backup)` | `DI` | defer | 328 (328) | 1,458 (6/3) | 857 (2) | 89 | 0 | 2,849 | ~713 | REQ_KEY,DEEP_SCHEMA |
| 82 | `books.list_receipts` | `attachments.rs:442` `list_receipts` (`ListReceiptsParams` -> `ListReceiptsOut`) | `read` | `R` | defer | 258 (258) | 334 (2/0) | 2,038 (1) | 43 | 0 | 2,804 | ~701 | OUTPUT_HEAVY,DUP_DEFS,DEEP_SCHEMA |
| 83 | `books.bills_due` | `settlements.rs:375` `bills_due` (`BillsDueParams` -> `BillsDueOut`) | `read` | `R` | defer | 515 (515) | 361 (2/0) | 1,757 (4) | 43 | 0 | 2,785 | ~697 | DEEP_SCHEMA,INTERNAL_REF |
| 84 | `books.assign_role` | `chart.rs:343` `assign_role` (`AssignRoleParams` -> `RolesOut`) | `post` | `D` | defer | 506 (506) | 919 (3/2) | 1,168 (1) | 67 | 0 | 2,783 | ~696 | DUP_OUTPUT,DUP_DEFS,REQ_KEY,DEEP_SCHEMA |
| 85 | `books.list_schedules` | `schedules.rs:119` `list_schedules` (`()` -> `ListSchedulesOut`) | `read` | `R` | defer | 221 (221) | 33 (0/0) | 2,330 (1) | 43 | 0 | 2,759 | ~690 | OUTPUT_HEAVY,DUP_DEFS,DEEP_SCHEMA |
| 86 | `books.draft_from_template` | `kept.rs:1749` `draft_from_template` (`DraftFromTemplateParams` -> `DraftFromTemplateOut`) | `write` | `W` | defer | 368 (368) | 1,430 (8/4) | 724 (3) | 68 | 0 | 2,721 | ~681 | REQ_KEY |
| 87 | `books.record_decision` | `kept.rs:1571` `record_decision` (`RecordDecisionParams` -> `IdOut`) | `write` | `W` | defer | 415 (415) | 1,900 (11/3) | 185 (1) | 68 | 0 | 2,691 | ~673 | DUP_OUTPUT,REQ_KEY |
| 88 | `books.add_account` | `chart.rs:92` `add_account` (`AddAccountParams` -> `AddAccountOut`) | `write` | `W` | defer | 427 (427) | 1,599 (8/4) | 433 (2) | 68 | 0 | 2,643 | ~661 | REQ_KEY |
| 89 | `books.void_reconciliation` | `reconciliation.rs:431` `void_reconciliation` (`VoidReconciliationParams` -> `ReconciliationOut`) | `post` | `D` | defer | 273 (273) | 693 (3/3) | 1,398 (9) | 67 | 0 | 2,562 | ~641 | DUP_DEFS,REQ_KEY |
| 90 | `books.create_recurring` | `schedules.rs:239` `create_recurring` (`CreateRecurringParams` -> `RecurringOut`) | `write` | `W` | defer | 304 (304) | 1,394 (6/5) | 620 (6) | 68 | 0 | 2,517 | ~630 | REQ_KEY |
| 91 | `books.rename_account` | `chart.rs:225` `rename_account` (`RenameAccountParams` -> `RenameAccountOut`) | `post` | `D` | defer | 614 (614) | 953 (4/3) | 761 (5) | 67 | 0 | 2,517 | ~630 | REQ_KEY |
| 92 | `books.add_line` | `entries.rs:270` `add_line` (`AddLineParams` -> `AddLineOut`) | `write` | `W` | defer | 339 (339) | 1,646 (9/5) | 311 (2) | 68 | 0 | 2,484 | ~621 | REQ_KEY |
| 93 | `books.label_asset` | `assets.rs:198` `label_asset` (`LabelAssetParams` -> `LabelAssetOut`) | `write` | `W` | defer | 391 (391) | 1,312 (7/2) | 587 (5) | 68 | 0 | 2,479 | ~620 | REQ_KEY |
| 94 | `books.begin_upload` | `files.rs:254` `begin_upload` (`BeginUploadParams` -> `BeginUploadOut`) | `write` | `W` | defer | 537 (537) | 1,023 (6/6) | 732 (5) | 68 | 0 | 2,478 | ~620 | REQ_KEY |
| 95 | `books.verify` | `reports.rs:708` `verify` (`VerifyParams` -> `VerifyOut`) | `write` | `WI` | defer | 419 (419) | 602 (2/1) | 1,213 (8) | 90 | 0 | 2,437 | ~610 | REQ_KEY |
| 96 | `books.run_recurring` | `schedules.rs:310` `run_recurring` (`RunRecurringParams` -> `RunRecurringOut`) | `post` | `DI` | defer | 338 (338) | 595 (2/1) | 1,273 (2) | 89 | 0 | 2,422 | ~606 | REQ_KEY |
| 97 | `books.handbook` | `settings.rs:9` `handbook` (`HandbookParams` -> `HandbookOut`) | `read` | `R` | defer | 355 (355) | 619 (1/0) | 1,253 (3) | 43 | 0 | 2,391 | ~598 | FIRST_TOOL |
| 98 | `books.asset_schedule` | `assets.rs:646` `asset_schedule` (`AssetScheduleParams` -> `AssetScheduleOut`) | `read` | `R` | defer | 359 (359) | 440 (3/0) | 1,421 (7) | 43 | 0 | 2,389 | ~598 | — |
| 99 | `books.void_statement` | `reconciliation.rs:394` `void_statement` (`VoidStatementParams` -> `StatementOut`) | `post` | `D` | defer | 414 (414) | 735 (3/3) | 1,018 (9) | 67 | 0 | 2,355 | ~589 | DUP_OUTPUT,REQ_KEY |
| 100 | `books.discard_draft` | `drafts.rs:187` `discard_draft` (`DiscardDraftParams` -> `DiscardDraftOut`) | `write/post(confirm)` | `D` | defer | 382 (382) | 1,080 (5/3) | 699 (6) | 67 | 0 | 2,347 | ~587 | REQ_KEY |
| 101 | `books.conventions` | `kept.rs:1462` `conventions` (`ConventionsParams` -> `ConventionsOut`) | `read` | `R` | defer | 301 (301) | 350 (2/0) | 1,531 (1) | 43 | 0 | 2,338 | ~585 | DUP_DEFS,DEEP_SCHEMA |
| 102 | `books.raise_item` | `kept.rs:1662` `raise_item` (`RaiseItemParams` -> `IdOut`) | `write` | `W` | defer | 300 (300) | 1,648 (10/2) | 185 (1) | 68 | 0 | 2,320 | ~580 | DUP_OUTPUT,REQ_KEY |
| 103 | `books.decisions` | `kept.rs:1633` `decisions` (`DecisionsParams` -> `DecisionsOut`) | `read` | `R` | defer | 192 (192) | 322 (2/0) | 1,633 (1) | 43 | 0 | 2,299 | ~575 | DUP_DEFS,DEEP_SCHEMA |
| 104 | `books.reconciliations` | `reconciliation.rs:357` `reconciliations` (`AccountFilterParams` -> `ReconciliationsOut`) | `read` | `R` | defer | 249 (249) | 200 (1/0) | 1,678 (1) | 43 | 0 | 2,296 | ~574 | DUP_INPUT,DUP_DEFS,DEEP_SCHEMA |
| 105 | `books.asset_labels` | `assets.rs:401` `asset_labels` (`AssetLabelsParams` -> `AssetLabelsOut`) | `read` | `R` | defer | 380 (380) | 427 (2/0) | 1,173 (2) | 43 | 0 | 2,145 | ~537 | DUP_DEFS,INTERNAL_REF |
| 106 | `books.chart_template` | `chart.rs:144` `chart_template` (`ChartTemplateParams` -> `ChartTemplateOut`) | `read` | `R` | defer | 543 (543) | 492 (2/1) | 854 (3) | 43 | 0 | 2,062 | ~516 | — |
| 107 | `books.import_chart_csv` | `chart.rs:371` `import_chart_csv` (`ImportChartCsvParams` -> `ImportChartCsvOut`) | `write` | `W` | defer | 580 (580) | 769 (2/2) | 480 (3) | 68 | 0 | 2,030 | ~508 | REQ_KEY,INTERNAL_REF |
| 108 | `books.search_entries` | `entries.rs:664` `search_entries` (`SearchEntriesParams` -> `SearchEntriesOut`) | `read` | `R` | defer | 154 (154) | 714 (6/0) | 936 (1) | 43 | 0 | 1,966 | ~492 | FIRST_TOOL,DEEP_SCHEMA |
| 109 | `books.list_drafts` | `drafts.rs:114` `list_drafts` (`ListDraftsParams` -> `ListDraftsOut`) | `read` | `R` | defer | 382 (382) | 383 (2/0) | 1,027 (1) | 43 | 0 | 1,955 | ~489 | DUP_DEFS |
| 110 | `books.void_document` | `documents.rs:802` `void_document` (`VoidDocumentParams` -> `VoidDocumentOut`) | `post` | `D` | defer | 447 (447) | 966 (5/5) | 313 (2) | 67 | 0 | 1,920 | ~480 | REQ_KEY |
| 111 | `books.renumber_account` | `chart.rs:186` `renumber_account` (`RenumberAccountParams` -> `RenumberAccountOut`) | `post` | `D` | defer | 373 (373) | 659 (3/3) | 636 (4) | 67 | 0 | 1,861 | ~466 | REQ_KEY |
| 112 | `books.statements` | `reconciliation.rs:331` `statements` (`AccountFilterParams` -> `StatementsOut`) | `read` | `R` | defer | 228 (228) | 200 (1/0) | 1,266 (1) | 43 | 0 | 1,853 | ~464 | DUP_INPUT,DEEP_SCHEMA |
| 113 | `books.set_draft_state` | `drafts.rs:151` `set_draft_state` (`SetDraftStateParams` -> `SetDraftStateOut`) | `write` | `W` | defer | 319 (319) | 925 (4/3) | 332 (3) | 68 | 0 | 1,771 | ~443 | REQ_KEY |
| 114 | `books.access_log` | `access.rs:58` `access_log` (`AccessLogParams` -> `AccessLogOut`) | `admin` | `R` | defer | 326 (326) | 797 (5/0) | 493 (4) | 43 | 0 | 1,770 | ~443 | — |
| 115 | `books.instruments` | `instruments.rs:407` `instruments` (`InstrumentsParams` -> `InstrumentsOut`) | `read` | `R` | defer | 313 (313) | 74 (0/0) | 1,198 (1) | 43 | 0 | 1,745 | ~437 | DUP_INPUT,DEEP_SCHEMA |
| 116 | `books.set_entry_settles` | `evidence.rs:179` `set_entry_settles` (`SetEntrySettlesParams` -> `SetEntrySettlesOut`) | `write` | `W` | defer | 287 (287) | 834 (3/3) | 413 (3) | 68 | 0 | 1,739 | ~435 | REQ_KEY |
| 117 | `books.open_items` | `kept.rs:1727` `open_items` (`OpenItemsParams` -> `OpenItemsOut`) | `read` | `R` | defer | 102 (102) | 183 (1/0) | 1,291 (1) | 43 | 0 | 1,730 | ~433 | DUP_DEFS,DEEP_SCHEMA |
| 118 | `books.unlink_receipt` | `attachments.rs:228` `unlink_receipt` (`UnlinkReceiptParams` -> `UnlinkReceiptOut`) | `write` | `D` | defer | 334 (334) | 771 (3/3) | 430 (3) | 67 | 0 | 1,723 | ~431 | REQ_KEY |
| 119 | `books.chart` | `chart.rs:56` `chart` (`()` -> `ChartOut`) | `read` | `R` | defer | 195 (195) | 33 (0/0) | 1,296 (2) | 43 | 0 | 1,680 | ~420 | FIRST_TOOL,DEEP_SCHEMA |
| 120 | `books.remit_payroll_taxes` | `payroll.rs:91` `remit_payroll_taxes` (`RemitPayrollTaxesParams` -> `RemitPayrollTaxesOut`) | `post` | `D` | defer | 279 (279) | 873 (4/3) | 300 (2) | 67 | 0 | 1,650 | ~413 | REQ_KEY |
| 121 | `books.roles` | `chart.rs:330` `roles` (`()` -> `RolesOut`) | `read` | `R` | defer | 282 (282) | 33 (0/0) | 1,168 (1) | 43 | 0 | 1,643 | ~411 | DUP_OUTPUT,DUP_DEFS,DEEP_SCHEMA |
| 122 | `books.retire_convention` | `kept.rs:1548` `retire_convention` (`RetireConventionParams` -> `DoneOut`) | `post` | `D` | defer | 153 (153) | 1,099 (7/4) | 160 (1) | 67 | 0 | 1,606 | ~402 | DUP_OUTPUT,REQ_KEY |
| 123 | `books.get_w9` | `parties.rs:1096` `get_w9` (`GetW9Params` -> `GetW9Out`) | `admin` | `W` | defer | 207 (207) | 175 (1/1) | 1,042 (2) | 68 | 0 | 1,604 | ~401 | DUP_DEFS,INTERNAL_REF,SEAL_READ |
| 124 | `books.resolve_item` | `kept.rs:1704` `resolve_item` (`ResolveItemParams` -> `DoneOut`) | `write` | `W` | defer | 109 (109) | 1,127 (7/4) | 160 (1) | 68 | 0 | 1,587 | ~397 | DUP_OUTPUT,REQ_KEY |
| 125 | `books.approve_entry` | `kept.rs:1829` `approve_entry` (`ApproveEntryParams` -> `DoneOut`) | `post` | `W` | defer | 291 (291) | 910 (5/3) | 160 (1) | 68 | 0 | 1,551 | ~388 | DUP_OUTPUT,REQ_KEY |
| 126 | `books.list_periods` | `periods.rs:133` `list_periods` (`()` -> `ListPeriodsOut`) | `read` | `R` | defer | 125 (125) | 33 (0/0) | 1,234 (1) | 43 | 0 | 1,550 | ~388 | DEEP_SCHEMA,INTERNAL_REF |
| 127 | `books.set_tax_category` | `tax.rs:39` `set_tax_category` (`SetTaxCategoryParams` -> `SetTaxCategoryOut`) | `write` | `W` | defer | 287 (287) | 869 (4/2) | 162 (1) | 68 | 0 | 1,522 | ~381 | REQ_KEY |
| 128 | `books.add_customer` | `parties.rs:480` `add_customer` (`AddRecordParams` -> `AddRecordOut`) | `write` | `W` | defer | 193 (193) | 701 (2/2) | 424 (2) | 68 | 0 | 1,503 | ~376 | DUP_OUTPUT,DUP_INPUT,REQ_KEY |
| 129 | `books.add_vendor` | `parties.rs:504` `add_vendor` (`AddRecordParams` -> `AddRecordOut`) | `write` | `W` | defer | 193 (193) | 701 (2/2) | 424 (2) | 68 | 0 | 1,499 | ~375 | DUP_OUTPUT,DUP_INPUT,REQ_KEY |
| 130 | `books.withdraw_attachment` | `attachments.rs:274` `withdraw_attachment` (`WithdrawAttachmentParams` -> `WithdrawAttachmentOut`) | `write` | `D` | defer | 360 (360) | 740 (3/3) | 168 (1) | 67 | 0 | 1,475 | ~369 | REQ_KEY |
| 131 | `books.tax_categories` | `tax.rs:9` `tax_categories` (`()` -> `TaxCategoriesOut`) | `read` | `R` | defer | 310 (310) | 33 (0/0) | 861 (2) | 43 | 0 | 1,366 | ~342 | — |
| 132 | `books.mark_cleared` | `reconciliation.rs:78` `mark_cleared` (`MarkClearedParams` -> `MarkClearedOut`) | `write` | `W` | defer | 110 (110) | 828 (4/4) | 171 (1) | 68 | 0 | 1,299 | ~325 | DUP_OUTPUT,REQ_KEY |
| 133 | `books.set_fx_rate` | `settings.rs:115` `set_fx_rate` (`SetFxRateParams` -> `SetFxRateOut`) | `write` | `W` | defer | 165 (165) | 764 (4/4) | 171 (1) | 68 | 0 | 1,290 | ~323 | DUP_OUTPUT,REQ_KEY |
| 134 | `books.create_period` | `periods.rs:9` `create_period` (`CreatePeriodParams` -> `CreatePeriodOut`) | `write` | `W` | defer | 84 (84) | 769 (4/4) | 212 (1) | 68 | 0 | 1,252 | ~313 | REQ_KEY |
| 135 | `books.link_receipt` | `attachments.rs:206` `link_receipt` (`LinkReceiptParams` -> `LinkReceiptOut`) | `write` | `W` | defer | 55 (55) | 732 (3/3) | 165 (1) | 68 | 0 | 1,149 | ~288 | REQ_KEY |
| 136 | `books.add_class` | `projects.rs:423` `add_class` (`AddClassParams` -> `AddClassOut`) | `write` | `W` | defer | 219 (219) | 557 (2/2) | 187 (1) | 68 | 0 | 1,142 | ~286 | REQ_KEY |
| 137 | `books.list_payroll_runs` | `payroll.rs:137` `list_payroll_runs` (`()` -> `ListPayrollRunsOut`) | `read` | `R` | defer | 85 (85) | 33 (0/0) | 821 (1) | 43 | 0 | 1,107 | ~277 | — |
| 138 | `books.list_recurring` | `schedules.rs:293` `list_recurring` (`()` -> `ListRecurringOut`) | `read` | `R` | defer | 55 (55) | 33 (0/0) | 842 (1) | 43 | 0 | 1,100 | ~275 | DEEP_SCHEMA |
| 139 | `books.list_classes` | `projects.rs:443` `list_classes` (`()` -> `ListClassesOut`) | `read` | `R` | defer | 82 (82) | 33 (0/0) | 476 (1) | 43 | 0 | 749 | ~188 | — |
| 140 | `books.export_settings` | `kept.rs:1447` `export_settings` (`()` -> `ExportSettingsOut`) | `read` | `R` | defer | 174 (174) | 33 (0/0) | 301 (1) | 43 | 0 | 675 | ~169 | — |

## 9. Regression Check & Reproducibility

`scripts/mcp-census.py --check` enforces all of the following on every run:

1. **100% code-vs-wire tool-name coverage (zero drift):** exact set equality across live stdio `tools/list`, `#[tool(...)]` attributes in `crates/ledger-mcp/src/tools/*.rs`, `server.rs::tool_router()` groups, `scopes.rs::TABLE`, `server_tests.rs::annotations_complete`, and `docs/mcp-interface.md`.
2. **100% scope-tier wire agreement:** live `tools/list` under `read`, `read,write`, `read,write,post`, and `read,write,post,admin` tokens matches `scopes.rs::shown()` with zero drift.
3. **100% implementation reference resolution:** every tool resolves to its source file, line number, handler function, parameter/output types, and scope entry.
4. **Byte-for-byte report repeatability:** the newly generated report matches `docs/mcp-census.md` exactly (including canonical `tools/list` SHA-256). Any added/removed/renamed tool or schema/description/annotation/metadata change fails `--check` with a unified diff until `docs/mcp-census.md` is intentionally regenerated via `--write`.

```json
{
  "always_load_bytes": 13527,
  "always_load_tools": [
    "books.start"
  ],
  "annotations_bytes": 8357,
  "description_json_bytes": 58275,
  "input_schema_bytes": 157218,
  "meta_bytes": 29,
  "output_schema_bytes": 321068,
  "request_key_bytes": 31374,
  "request_key_tools": 83,
  "router_count": 27,
  "tool_count": 140,
  "tools_sum_bytes": 561664,
  "tools_sum_est_tokens_utf8_div_4": 140416,
  "wire_sha256": "1f8285f07c0fb5315e2a763d46c5f571113cfc544eb79ffa5a29e78a5648a245",
  "wire_tools_list_bytes": 561849
}
```
