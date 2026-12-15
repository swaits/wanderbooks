# Wanderbooks MCP Authorization, Trust Boundaries, and Control Assessment

> **Scope & method:** Defensive static source and documentation analysis of Wanderbooks at commit `e9bd65b9a` (branch `t3/mcp-trust-authorization`). No live services, financial records, builds, or experimental probes were executed. Every claim cites verified source files, line numbers, specifications, and test names in this repository.

## 1. Executive Summary

Wanderbooks has an unusually strong **accounting-invariant and data-integrity core** (exact `Decimal` arithmetic in `kernel/` with Kani + Lean 4 proofs, hash-chained append-only journals, closed-period freezes, transactional call framing `WB-format-8..12`, fail-closed access logging, and defense-in-depth TIN/vault privacy) combined with a **well-hardened OAuth 2.1 remote door** (`WB-remote-1..10`) for web assistants.

However, **authorization of financial intent** exhibits a sharp split between **independently enforced server controls** and **single-caller-collapsible advisory controls**:

1. **Preview and confirmation (`confirmed: true` + `preview` SHA-256) prove state freshness, not human intent.** `Preview::check` (`crates/ledger-mcp/src/tools/helpers.rs:822-897`) explicitly documents: *"It detects drift; it does not prove a human saw the preview."* Any caller holding `books:post` can call the preview step (or `books.preview_entry` with `books:read`), read the returned digest (and ready-to-fire confirmation arguments in `next_steps`, `crates/ledger-mcp/src/next_steps.rs:147-156`), and confirm in the very next request.
2. **Policy governance and approvals collapse inside `books:post`.** A single token with `books:post` can simultaneously draft entries, fabricate an approver record via `books.approve_entry` (any string accepted for `approver`), disable `policy.approval_rules` / `policy.evidence.*` / `policy.parties` / `policy.cpa_package_requires_audit` via `books.set_setting` (no preview, no confirmation), retire any `approval_rule` convention via `books.retire_convention`, and post immediately.
3. **Default local tokens are maximally privileged (`Scope::ALL`).** `wanderbooks connect`, `wanderbooks token create` (without `--scopes`), and the Claude Desktop `.mcpb` extension (`crates/ledger-host/src/commands.rs:2171-2188,3542`; `crates/ledger-host/src/extension.rs:240`) all mint `books:read, books:write, books:post, books:admin` by default. Only the GUI "Make the key" button (`crates/ledger-cli/src/main.rs:275-283`) omits `books:admin`, and only the remote OAuth door (`crates/ledger-mcp/src/local/remote/mod.rs:208-214,2622`) defaults to `read,write` and unconditionally strips `books:admin`.
4. **Inconsistent preview coverage among posting tools.** While 15 tools implement two-step `PostWhenConfirmed` (`C`), four tools that post irreversible entries directly (`books.run_payroll`, `books.remit_payroll_taxes`, `books.run_depreciation`, `books.void_document`) plus `books.set_setting`, `books.set_tin`, `books.set_w9`, `books.retire_convention`, `books.void_statement`, `books.void_reconciliation`, `books.correct_asset`, `books.rename_account`, `books.renumber_account`, and `books.assign_role` execute in a single step under `books:post` without preview or confirmation.
5. **Notable architectural exceptions found during audit:**
   - `books.export_cpa_package` is listed in `calls::READS_THAT_SEAL` (`crates/ledger-mcp/src/calls.rs:89-93`) as a non-transactional read with no `request_key`, yet it **writes `decision.recorded` lines to the journal** when `without_audit_reason` or `allow_open_drafts` is supplied (`crates/ledger-mcp/src/tools/reports.rs:1222-1335`) without `call.begun`/`call.closed` framing or `SharedStore::write_turn()`.
   - `books.show` is classified `books:read` (`readOnlyHint = true`) yet **writes `ops/show.jsonl`** (`crates/ledger-mcp/src/tools/reports.rs:691`; `crates/ledger-store/src/ops.rs:1-24`), allowing even a remote read-only web assistant to drive navigation in the owner's local desktop GUI.
   - `books.list_resources` and `books.list_resource_templates` (`crates/ledger-mcp/src/server.rs:2204-2220`) perform **no caller/scope check** and no access-log record; `list_prompts` and `get_prompt` (`server.rs:2222-2240`) check `Scope::Read` but write **no access-log record**.
   - The self-hosted `--http` tunnel door (`crates/ledger-mcp/src/local.rs:3638-3646,4129-4136`) shares `Via::Local` with the Unix socket, giving it **no peer-UID check**, **no per-approval rate limit**, **no `from` IP attribution**, **`books:admin` permitted**, and **unauthenticated/bad-token requests written to `access.jsonl`** (potential disk-fill vector if exposed behind a reverse proxy without edge auth).
   - `books.write`-scoped metadata mutations (`set_entry_party`, `set_entry_vendor`, `set_entry_instrument`, `set_vendor_1099`, `set_tax_category`, `set_asset_tax_basis`, `mark_cleared`, `unlink_receipt`, `unlink_attachment`, `withdraw_attachment`, `attest_*`) mutate **posted entries' reporting/tax/evidence/audit classifications** without requiring `books:post`.

---

## 2. Complete Inventory of Authorization Families & Exceptions

### 2.1 Scope & Policy Classes Across All 140 MCP Tools

Every MCP tool is registered in exactly one row of `scopes::TABLE` (`crates/ledger-mcp/src/scopes.rs:59-214`), enforced by unit tests `every_tool_is_in_the_table_once` and `only_read_only_tools_need_no_more_than_read` (`crates/ledger-mcp/src/scopes.rs:286-321`). `list_tools` filters advertised tools via `scopes::shown` (`server.rs:2150-2153`) and `call_tool` enforces `scopes::needs` fail-closed before tool dispatch (`server.rs:1886-1921`).

| Family (`scopes::Needs`) | Count | Required Scope | `request_key` & Call Tx? | Preview / `confirmed`? | Complete Tool Roster & Key Characteristics |
|---|---:|---|---|---|---|
| **F1: Pure Reads** (`Always(Read)`) | 53 | `books:read` | No | No | `books.handbook`, `books.start`, `books.export_settings`, `books.conventions`, `books.decisions`, `books.open_items`, `books.chart`, `books.trial_balance`, `books.profit_and_loss`, `books.balance_sheet`, `books.cash_flow`, `books.attachments`, `books.list_receipts`, `books.get_receipt`, `books.get_entry`, `books.search_entries`, `books.show` *(exception: writes `ops/show.jsonl`)*, `books.digest`, `books.list_schedules`, `books.list_recurring`, `books.list_vendors`, `books.instruments`, `books.chart_template`, `books.tax_categories`, `books.asset_labels`, `books.settings`, `books.roles`, `books.export`, `books.asset_schedule`, `books.list_assets`, `books.list_periods`, `books.statements`, `books.reconciliations`, `books.parties`, `books.party`, `books.control_check`, `books.documents`, `books.document`, `books.ar_aging`, `books.ap_aging`, `books.bills_due`, `books.list_payroll_runs`, `books.list_classes`, `books.profit_and_loss_by_class`, `books.projects`, `books.project`, `books.backup`, `books.find_attachment`, `books.list_drafts`, `books.journal_history`, `books.preview_entry` *(exception: returns `post_entry` preview digest under `books:read`)*, `books.workpaper`, `books.attestations`. |
| **F2: Draft / Metadata / Evidence Writes** (`Always(Write)`) | 50 | `books:write` | Yes | No | **Drafts & templates:** `books.draft_entry`, `books.add_line`, `books.draft_from_template`, `books.record_payout`, `books.import_bank_csv`, `books.set_draft_state`. **Chart/master data:** `books.add_account`, `books.import_chart_csv`, `books.add_customer`, `books.add_vendor`, `books.add_party`, `books.update_party`, `books.set_party_roles`, `books.add_instrument`, `books.add_class`, `books.add_project`, `books.update_project`, `books.create_period`, `books.create_schedule`, `books.create_recurring`, `books.register_asset`, `books.label_asset`, `books.set_fx_rate`, `books.set_w4`. **Governance records:** `books.record_decision`, `books.raise_item`, `books.resolve_item`. **Attachments & uploads:** `books.begin_upload`, `books.attach_receipt`, `books.file_document`, `books.link_receipt`, `books.link_attachment`, `books.annotate_attachment`, `books.unlink_receipt` *(destructive)*, `books.unlink_attachment` *(destructive)*, `books.withdraw_attachment` *(destructive)*. **Posted-entry / tax / reconciliation metadata:** `books.set_entry_party`, `books.set_entry_vendor`, `books.set_entry_instrument`, `books.set_entry_settles`, `books.set_vendor_1099`, `books.set_tax_category`, `books.set_asset_tax_basis`, `books.mark_cleared`, `books.record_statement`, `books.mark_sent`. **Audit claims & integrity:** `books.attest_receipt`, `books.review_entry`, `books.attest_period`, `books.verify` *(may rebuild SQLite DB)*. |
| **F3: Two-Step Confirmed Acts** (`PostWhenConfirmed`) | 15 | `books:write` (preview) / `books:post` (`confirmed: true`) | Only when `confirmed: true` | **Yes** (`Preview::check` + `stale_preview`) | `books.post_entry`, `books.reverse_entry`, `books.run_schedules`, `books.dispose_asset`, `books.close_period`, `books.reconcile`, `books.purge_tin`, `books.create_invoice`, `books.create_bill`, `books.receive_payment`, `books.pay_bill`, `books.write_off_invoice`, `books.consolidate_duplicates`, `books.discard_draft`, `books.audit` *(`destructive_hint = false`)*. |
| **F4: Single-Step Final / Posting / Control Acts** (`Always(Post)`) | 15 | `books:post` | Yes | **No** | **Direct ledger postings (no preview):** `books.run_payroll`, `books.remit_payroll_taxes`, `books.run_depreciation`, `books.void_document`. **Approval & governance gates:** `books.approve_entry`, `books.retire_convention`. **Structural/reporting mutations:** `books.renumber_account`, `books.rename_account`, `books.assign_role`, `books.correct_asset`, `books.void_statement`, `books.void_reconciliation`. **Vault writes (overwrite-capable):** `books.set_tin`, `books.set_w9`. **Draft-only outlier:** `books.run_recurring` *(only generates drafts, yet requires `books:post` + `destructive_hint = true`, `tools/schedules.rs:310-353`)*. |
| **F5: Conditional Governance — Conventions** (`PostForApprovalRules`) | 1 | `books:post` if `kind == "approval_rule"`, else `books:write` | Yes | No | `books.set_convention` (`scopes.rs:66,245-254`). Prevents a `books:write` token from creating/editing an approval rule, while letting it create posting templates/policies/notes. |
| **F6: Conditional Governance — Settings** (`AdminForBackupSettings`) | 1 | `books:admin` if any change key starts with `backup.` (trimmed, ASCII-lowercased), else `books:post` | Yes | No | `books.set_setting` (`scopes.rs:63,232-244`). Protects `backup.folder` and `backup.git_remote` at `books:admin`, while allowing `books:post` to modify **all `policy.*`, `company.*`, `books.*`, `invoicing.*`, `bills.*` keys** immediately. |
| **F7: Admin / Vault Unwrap / Audit Log / Backup** (`Always(Admin)`) | 5 | `books:admin` | Only `books.back_up_now` (`READS_THAT_SEAL` exempts 3; `access_log` is read-only) | No | `books.vendor_1099` *(can emit full TINs)*, `books.get_w9` *(exports vault W-9)*, `books.export_cpa_package` *(can emit full TINs AND can write `decision.recorded`!)*, `books.access_log` *(`read_only_hint = true`, hash-chain verified)*, `books.back_up_now` *(`open_world_hint = true`, triggers backup copy)*. |

### 2.2 Non-Tool MCP & Out-of-Band Authorization Families

| Surface | Path / Handler | AuthN / AuthZ Mechanism | Access Log? | Significant Exceptions |
|---|---|---|---|---|
| **F8: MCP Resources** | `books://start`, `books://settings`, `books://conventions`, `books://chart`, `books://reports/{kind}`, `books://digest`, `books://entries/{id}`, `books://attachments/{id}`, `books://attachments/{id}/page/{n}`, `books://journal/{seq}`, `books://handbook[/{id}]` (`server.rs:1288-1408,1658-1839,2242-2385`) | `read_resource` checks `Caller` + `Scope::Read`. `list_resources` / `list_resource_templates` check **nothing** (`server.rs:2204-2220`). | `read_resource` logged (`action: "resource"`). `list_resources` / `list_resource_templates` **not logged**. | `books://attachments/{id}/page/{n}` returns base64 PNG inline (`server.rs:1799-1823,2372-2380`), bypassing the local-only `/a/` download route even for remote web assistants. |
| **F9: MCP Prompts** | `list_prompts`, `get_prompt` (`server.rs:1410-1422,2222-2240`) | `prompt_reader` checks `Caller` + `Scope::Read`. | **Not logged** in `access.jsonl`. | Low risk (static guidance text), but violates the literal "every access through the server is logged" invariant (`access.rs:8`). |
| **F10: Local HTTP File Routes** | `PUT /b/{book}/u/{upload}`, `GET /b/{book}/a/{attachment}`, `GET /b/{book}/x/{export}` (`local.rs:3048-3410,3638-3646`) | Bearer token for `book` via `door(..., Via::Local)`. `/u/` bound to creator `token.id`; `/a/` requires `Scope::Read`; `/x/` bound to creator `token.id` (no extra scope check, inherits tool's check). | Yes (`upload`, `download`, `export`), fail-closed (unsaved upload discarded if log write fails, `local.rs:3177-3181`). | Mounted on local socket AND `--http` tunnel (`local.rs:3638-3646`); **not mounted** on remote OAuth door (`local/remote/http.rs:192-204`). |
| **F11: Local Admin Socket** | `run/admin.sock` (`admin.rs:81-323`; `local.rs:3659-3708`) | OS peer UID check (`SO_PEERCRED` / Windows pipe owner, `local.rs:2499`, `ipc.rs`). No bearer token. `UpgradeFormat` additionally requires Argon2id owner passphrase (`local.rs:1839-1870`). | No book `access.jsonl`; token lifecycle goes to hash-chained `auth/principals.jsonl` (`ledger-store/src/auth.rs`). | Can create/adopt/restore/open/close books, mint/revoke tokens of any scope, start/stop remote door, approve remote OAuth (`RemoteDecide`), toggle remote posting (`RemoteSetPost`), make remote keys/clients. **Cannot read books' ledger contents directly**, except via `Adopt`/`Restore` previews and `BackupStatus`. |
| **F12: Local Lease Socket** | `run/lease.sock` (`ledger-host/src/lease.rs:93-144`; `host.rs`) | OS peer UID check. Exactly 3 intents: `Close`, `ConsentFormatUpgrade` (requires owner passphrase), `ApplyUpdate`. | Host log (`run/server.log`). | Only active under headless `wanderbooks serve`; desktop app talks directly to `admin.sock` (`WB-app-1..5`). |
| **F13: Desktop Viewer (`ledger-gui`)** | Direct read-only `Snapshot` of `journal.jsonl` + `blobs/` (`ledger-store/src/snapshot.rs`) | Same-user OS file permissions (`0700` data root). Never writes books; owner actions route through `admin.sock` (`AppServer`). | Not logged in `access.jsonl`. | Read-only by architecture (`WB-assist-3`). |

### 2.3 Significant Exceptions & Anomalies

1. **`books.export_cpa_package` writes journal lines outside call transactions (`tools/reports.rs:1222-1335` vs `calls.rs:89-93`).** Listed in `READS_THAT_SEAL` so it requires no `request_key`, takes no `SharedStore::write_turn()`, and emits no `call.begun`/`call.closed` frame. Yet when `without_audit_reason` or `allow_open_drafts` is passed, it calls `store.record_decision(...)` directly. Consequence: (a) retries after transport drop duplicate `decision.recorded` lines in the journal; (b) those `decision.recorded` lines can interleave with or bypass call-transaction sequencing (`WB-format-8`), though `CallGate` accepts lines outside frames; (c) `text_fields::refusal` is skipped because `!calls::writes(...)` (`server.rs:1943`), relying solely on `ledger_core::conventions::check_decision` (`long_text` -> `holds_printed_tin`, `conventions.rs:850-856`) rather than the unified `text_fields` table.
2. **`books.preview_entry` vs `books.post_entry` scope asymmetry (`tools/drafts.rs:258-275`; `scopes.rs:83,205`).** `books.post_entry` without `confirmed: true` requires `books:write`, while `books.preview_entry` calls `self.post_entry(...)` with `confirmed: None` under `books:read` and returns the identical `preview` SHA-256 digest. A `books:read`-only token can therefore precompute confirmation digests for drafts (though it cannot submit `confirmed: true` without `books:post`).
3. **`books.run_recurring` over-scoped relative to effect (`tools/schedules.rs:310-353`; `scopes.rs:107`).** It only creates draft entries (never posts), yet requires `books:post` and is marked `destructive_hint = true`, whereas `books.import_bank_csv` creates arbitrary numbers of drafts under `books:write`.
4. **`books.show` side-channel write under `books:read` (`tools/reports.rs:691`; `scopes.rs:97`).** Marked `read_only_hint = true` and callable by any `books:read` token (including remote OAuth assistants), yet appends `ops/show.jsonl` to steer the owner's desktop viewer window.
5. **Remote door exposes local-only file tools without HTTP file routes.** A remote web assistant with `books:read, books:write` sees `books.begin_upload`, `books.export`, `books.workpaper`, and `books.get_receipt` (`view: "bytes"|"page_image"`), which hand back `wanderbooks upload ...` / `wanderbooks download ...` CLI commands targeting the local socket (`tools/files.rs:205-209`), which a cloud web assistant cannot run. Meanwhile `books://attachments/{id}/page/{n}` DOES return raw PNG bytes inline as base64 over MCP (`server.rs:1819-1822,2372-2380`).
6. **`books.set_setting` `backup.*` prefix check relies on raw JSON shape (`scopes.rs:232-244`).** Checked on `changes[].key` (trimmed, ASCII-lowercased, `starts_with("backup.")`) before tool execution. Safe against case/whitespace tricks (`where_backups_go_is_admins`, `scopes.rs:324-351`), and `ledger_core::settings::KEYS` rejects unknown keys — so no alternate spelling can bypass it — **but** every `policy.*` key (including `policy.approval_rules`, `policy.evidence.*`, `policy.parties`, `policy.cpa_package_requires_audit`, `policy.attestation_bar`) falls into the `Scope::Post` branch.

---

## 3. Preview and Confirmation Semantics

### 3.1 Mechanism Mechanics

Wanderbooks implements **two distinct preview/confirmation mechanisms**:

1. **MCP `Preview::check` (`crates/ledger-mcp/src/tools/helpers.rs:822-910`)** — enforced across all 15 `PostWhenConfirmed` tools (`scopes.rs:354-372`, `ledger-cli/tests/drafts.rs:462` `every_confirm_tool_takes_a_preview`):
   - **Draft-scoped digest** (2 tools: `books.post_entry` at `tools/entries.rs:432-448`, `books.discard_draft` at `tools/drafts.rs:219-230`): hashes canonical JSON of `{ tool, entry, [party, parties, no_party_reason, vendor, instrument, evidence | reason], settings_seq }`. Unrelated posts by other sessions do **not** invalidate a draft's preview, while editing lines, party, vendor, instrument, attached receipts, or any setting does.
   - **Whole-book head digest** (13 tools via `BooksServer::preview_of` -> `Preview::operation` at `helpers.rs:854-865,902-910`): hashes canonical JSON of `{ tool, args (minus confirmed, preview, and null fields), settings_seq, head_seq }`. **Any** journal append in between invalidates the preview with structured guard `stale_preview` (`guards.rs:24,67,90`).
   - **Additional defense-in-depth on `books.post_entry`**: optional `expected_total` parameter (`tools/entries.rs:366-373`, checked in `ledger-cli/tests/spec_mcp.rs:726,1864`) rejects posting if debits do not equal `expected_total` exactly.
   - **No server-side nonce, TTL, or human-challenge state**: the digest is a pure deterministic function of current ledger state + request arguments. Anyone who can read the state (or call preview) can compute or obtain the digest and immediately submit `confirmed: true`.
   - **Auto-populated confirm hint**: `next_steps::tool_steps` (`crates/ledger-mcp/src/next_steps.rs:147-156`) returns the exact `args` object with `confirmed: true` and `preview: <digest>` inside the preview response itself.

2. **Admin socket two-step preview (`crates/ledger-mcp/src/admin.rs:21-24,92-140`)**:
   - `Request::Adopt` and `Request::Restore` preview when `confirmed: false` and act when `confirmed: true`, verifying `expect_head == source_head` / backup head before mutating. Enforced over the owner-only `admin.sock` (never exposed to MCP tools).

### 3.2 Coverage Matrix: Posting / Destructive Tools Without Preview

| Tool | Scope | Effect | Preview / `confirmed`? | Approval Rules Checked? | Evidence Gate? |
|---|---|---|---|---|---|
| `books.run_payroll` (`tools/payroll.rs:19-89`) | `books:post` | Posts balanced payroll entry + auto-creates 61xx/21xx accounts | **No** | Yes (`store.rs:4466`, refuses direct post if covered) | Exempt |
| `books.remit_payroll_taxes` (`tools/payroll.rs:101-135`) | `books:post` | Posts remittance clearing all payroll tax payables to cash | **No** | Yes (`store.rs:4545`) | Exempt |
| `books.run_depreciation` (`tools/assets.rs:778-859`) | `books:post` | Posts monthly/catch-up depreciation for one or all active assets | **No** | Exempt (`handbook/settings-and-conventions.md:19`) | Exempt |
| `books.void_document` (`tools/documents.rs:812-832`) | `books:post` | Posts reversal entry and marks invoice/bill void | **No** | Exempt (reversal) | Exempt |
| `books.set_setting` (`tools/kept.rs:1413-1445`) | `books:post` (`books:admin` for `backup.*`) | Commits policy/company/book setting changes immediately | **No** | N/A | N/A |
| `books.retire_convention` (`tools/kept.rs:1558-1569`) | `books:post` | Permanently retires a convention (including `approval_rule`!) | **No** | N/A | N/A |
| `books.approve_entry` (`tools/kept.rs:1839-1858`) | `books:post` | Records an approval matching any approver string | **No** | N/A | N/A |
| `books.set_tin`, `books.set_w9` (`tools/parties.rs:785-1079`) | `books:post` | Overwrites encrypted vault TIN / W-9 record | **No** (unlike `purge_tin`, which previews!) | N/A | N/A |
| `books.void_statement`, `books.void_reconciliation` (`tools/reconciliation.rs:404-455`) | `books:post` | Voids bank statement or reconciliation record | **No** | N/A | N/A |
| `books.correct_asset`, `books.rename_account`, `books.renumber_account`, `books.assign_role` | `books:post` | Alters asset cost/life, account name/code, or control role | **No** | N/A | N/A |

---

## 4. Independent Human Intent vs. Accounting Invariants

A foundational security distinction in Wanderbooks is **what the server/engine enforces independently of caller honesty** versus **what relies on the caller accurately relaying human intent**.

### 4.1 Independently Enforced Controls (Hold Against a Dishonest/Compromised MCP Caller)

| Control | Enforcement Layer | Source Refs | Verification / Tests |
|---|---|---|---|
| **Double-entry balance & positive exact amounts** | `ledger-core` (`kernel/` + `JournalEntry::validate`) | `crates/ledger-core/src/kernel/entries.rs`, `journal.rs`, `tools/helpers.rs:101-104` | Kani `check_lines_is_exact`, Lean `Accepted.net_zero`, `Reachable.books_net_zero` (`docs/verification.md` laws 1-4, 12) |
| **Append-only posted entries & closed-period freeze** | `ledger-core` + `ledger-store` hash-chained `journal.jsonl` | `crates/ledger-store/src/store.rs`, `journal.rs` | Lean `Step.extends`, `Steps.frozen` (`docs/verification.md` laws 13-14) |
| **Atomic call framing & idempotency (`request_key`)** | `ledger-mcp::calls` + `ledger-store::calls` (`CallGate`, `args_mac`) | `crates/ledger-mcp/src/calls.rs`, `crates/ledger-store/src/calls.rs` | Lean `Calls.prefix_law`, `Calls.exactly_once`, `Calls.replay_drop_frame`; `ledger-cli/tests/call_transactions.rs`; `ledger-store/tests/calls.rs` |
| **Token book isolation & scope gating** | `local.rs::door`, `server.rs::call_tool`, `scopes.rs`, `auth.rs` (constant-time SHA-256) | `crates/ledger-mcp/src/local.rs:2856-3046`, `server.rs:1886-1921`, `ledger-store/src/auth.rs:384-397` | `ledger-store/src/auth.rs` unit tests, `ledger-mcp/src/scopes.rs` tests, `ledger-cli/tests/local_server.rs` |
| **Remote OAuth sign-in requires local human click + 6-digit code** | `local/remote/mod.rs` (`/authorize` always parks; only `admin.sock` `RemoteDecide` issues code; D-90) | `crates/ledger-mcp/src/local/remote/mod.rs:51-63,1434-1880`; `docs/spec/claims/remote.md` (`WB-remote-5`) | `a_stranger_who_knows_the_product_gets_no_code_without_an_allow`, `waiting_requests_give_way_and_never_fill_the_window_against_a_real_one` (`local/remote/tests.rs`) |
| **Remote `books:admin` prohibition & default `read,write` ceiling** | `local/remote/mod.rs:208-214,2622` | `scopes_for`, `Remote::authenticate` (`token.scopes.remove(&Scope::Admin)`) | `the_default_is_read_and_draft_and_the_person_raises_it_to_post` (`local/remote/tests.rs`) |
| **Remote token revocation & atomic posting toggle** | `local/remote/mod.rs:1883-1963,2442-2503` (commit `2ca336e9b`) | `set_post`, `token_gone`, `replace_token_if_live`, `finish` | `raising_posting_is_one_step_and_a_revoke_during_it_wins`, `authenticate_stays_coherent_when_posting_toggles_before_principal_check`, `finish_revalidates_scope_and_revoke_after_async_save` |
| **Format upgrade requires Argon2id owner passphrase via `admin.sock`/`lease.sock`** | `local.rs:1839-1870`, `passphrase.rs`, `lease.rs:133-143`, `store.rs::ensure_takes_calls` | `WB-format-3`, `WB-format-11` | `format_upgrade_waits_for_consent`, `no_upgrade_without_a_backup` (`local.rs` tests); `ledger-cli/tests/format_upgrade.rs` |
| **Fail-closed access log & panic stop** | `SharedStore::stop`, `access.rs::Call::record`, `local.rs` upload/download tasks | `crates/ledger-mcp/src/server.rs:191-236,2106-2110`, `access.rs:15-20`, `local.rs:3177-3192` | `ledger-store/src/access.rs` tests, `ledger-cli/tests/local_server.rs` |
| **Evidence gate (under fixed policy) & anti-splitting** | `Store::post_entry_checked` + `ledger_core::evidence` | `crates/ledger-store/src/store.rs:1689-1712`, `server.rs:1105-1144` | `ledger-cli/tests/drafts.rs` (`the_gate_moved_and_the_mcp_error_is_unchanged`, `gui_and_server_gate_agree`), `tools/attachments.rs:581` |
| **TIN containment in text, files, logs, refusals** | `text_fields::refusal`, `tin_files::refuse` (SHA-256 registry + text scan + `PROBE_BOUND=2`), `access::digest`, `redact_refusal` | `text_fields.rs`, `tin_files.rs`, `server.rs:1238-1284`, `ledger-store/src/access.rs:159-190` | `ledger-cli/tests/tin_files.rs`, `tin_in_text.rs`, `spec_vault.rs`; `tin_files.rs` unit tests |
| **OS-level peer UID check on Unix sockets / Windows pipes** | `ipc.rs`, `local.rs:2499` | `check_peer_std`, `two_user.rs` | `ledger-cli/tests/two_user.rs` (`agent_uid_cannot_read_tenant`) |

### 4.2 Single-Caller-Collapsible Controls (Where One Caller Can Perform Both Steps)

| Two-Step / Gated Workflow | Minimum Scope to Collapse Both Steps | Exact Single-Caller Collapse Path | Source Refs |
|---|---|---|---|
| **1. Preview -> Confirm (all 15 `PostWhenConfirmed` tools)** | `books:post` *(note: `post_entry` preview works even with `books:read` via `books.preview_entry`, and confirm with `books:post`)* | Call tool with `confirmed: false` -> copy `preview` digest (also echoed in `next_steps[0].args`) -> immediately call tool with `confirmed: true, preview: "<digest>"`. No human interaction verified. | `tools/helpers.rs:822-897`, `next_steps.rs:147-156`, `tools/drafts.rs:264-275` |
| **2. Draft -> Approval Rule -> Post (`policy.approval_rules = enforce`)** | `books:post` | Caller drafts entry (`draft_entry`/`add_line`), calls `books.approve_entry { entry_id, approver: "<rule's approver name>" }` (any string matching `r.approver` by `name_key`), then previews & posts `books.post_entry { confirmed: true }`. **Alternatively:** call `books.set_setting { changes: [{ key: "policy.approval_rules", value: "off" }] }` or `books.retire_convention { id: "<rule>" }` first — zero approval records needed! | `tools/kept.rs:1413-1445,1558-1569,1839-1858`, `scopes.rs:63,67,74`, `ledger-core/src/ledger.rs:9253-9298` |
| **3. Receipt Policy Gate (`policy.evidence.*`)** | `books:post` *(or `books:write` with dummy file)* | **With `books:post`:** call `books.set_setting` to raise `policy.evidence.threshold` or add target account to `policy.evidence.exempt_accounts`, post, then restore setting. **With `books:write` (for posting later):** upload any valid non-TIN file (e.g., 1-byte PDF/PNG) and `books.attach_receipt` — server verifies file existence/hash, not semantic receipt validity (`books.attest_receipt` is separate and self-reported). | `scopes.rs:63,232-244`, `ledger-core/src/settings.rs:367-387`, `tools/attachments.rs` |
| **4. Counterparty Policy (`policy.parties = require`)** | `books:post` *(or `books:write` via `no_party_reason`)* | **With `books:post`:** set `policy.parties = "off"` via `books.set_setting`. **With `books:write`:** pass any non-empty non-TIN `no_party_reason` string on `draft_entry` or `set_entry_party`. | `tools/entries.rs:391-393,482-500`, `tools/helpers.rs:475-483` |
| **5. Audit -> Period Attestation -> CPA Handoff (`policy.cpa_package_requires_audit`)** | `books:write` + `books:post` (for `audit`) + `books:admin` (for `export_cpa_package`) | Single caller runs `books.audit { confirmed: true }`, then calls `books.attest_period` with **self-reported** `method: { model, reasoning_effort, adversarial: true, verifier_agents: 99 }` (`tools/audit.rs:588,658-696` explicitly notes method is an unverified claim), satisfying any `policy.attestation_bar`. Or with `books:admin` alone, passes `without_audit_reason` / `allow_open_drafts` to `books.export_cpa_package` (`tools/reports.rs:1206-1285`), or with `books:post` sets `policy.cpa_package_requires_audit = "warn"`. | `tools/audit.rs:382-528,591-696`, `tools/reports.rs:1199-1285` |
| **6. Posted-Entry Reporting / 1099 / Tax Alteration** | `books:write` | Even without `books:post`, a `books:write` token can retag posted entries (`set_entry_party`, `set_entry_vendor`, `set_entry_instrument`, `set_vendor_1099`, `set_tax_category`, `set_asset_tax_basis`, `set_entry_settles`, `mark_cleared`, `mark_sent`), unlink non-last receipts or receipts on exempt entries (`unlink_receipt`, `unlink_attachment`), and withdraw unlinked attachments (`withdraw_attachment`). | `scopes.rs:88-91,110-114,125,130,142,162,170,197`, `ledger-core/src/ledger.rs:4434-4689,5405-5425` |
| **7. Same-User Local Bypass (`Isolation::SameUser`)** | Any local process running as owner UID (no token needed) | Under desktop `same_user (advisory)` mode, any process under the owner's OS account can read `run/tokens/*`, connect to `run/admin.sock` to mint `Scope::ALL` tokens or approve remote OAuth (`RemoteDecide`), read `vault/` and `keys/legacy.key`, or tamper with files when books are closed. Documented explicitly as advisory (`server.rs:84-106`, `tokens.rs:5-18`). | `crates/ledger-mcp/src/server.rs:84-106`, `crates/ledger-host/src/tokens.rs:5-18` |

---

## 5. Channel & Policy Matrix

### 5.1 Differences by Channel

| Dimension | Local Unix/Pipe Socket (`run/mcp.sock` via `wanderbooks mcp`) | Self-Hosted Tunnel (`--http 127.0.0.1:PORT`) | Remote Web OAuth Door (`RemoteStart` + `relay`) | Admin Socket (`run/admin.sock`) | Lease Socket (`run/lease.sock`, `serve`) | Desktop Viewer (`ledger-gui`) |
|---|---|---|---|---|---|---|
| **Transport & Peer Check** | Unix domain socket / Windows named pipe; **peer UID enforced** (`ipc.rs`, `local.rs:2499`) | Plaintext TCP loopback (`127.0.0.1` / `[::1]`); **no peer UID check** (`local.rs:3721-3727,4129-4136`) | Loopback TCP + **64-char `proxy_secret`** + **PROXY v2 header** (`local/remote/proxy.rs`); `Host` 421 & `Origin` 403 checks (`http.rs:303-331,588-596`) | Unix socket / named pipe; **peer UID enforced** | Unix socket / named pipe; **peer UID enforced** | Direct local filesystem read (`Snapshot`) + `admin.sock` client |
| **Credentials** | Static bearer `wb_...` in `run/tokens/<hash>` (`0600`) | Static bearer `wb_...` | OAuth 2.1 `wba_...` (10m RAM) + rotating `wbr_...` (60d `remote.json` `0600`), or `RemoteMakeKey` static key | OS UID only (+ Argon2id owner passphrase for `UpgradeFormat`) | OS UID only (+ Argon2id owner passphrase for `ConsentFormatUpgrade`) | OS UID (+ owner passphrase UI prompt for format upgrade) |
| **Default Scopes** | `Scope::ALL` (`connect`, `token create`, `.mcpb`); `R+W+P` (GUI "Make the key") | Whatever `token create` minted (defaults to `Scope::ALL`) | **`books:read, books:write`** (`D-86`); `books:post` only if owner checks box / `RemoteSetPost` | Full lifecycle + token admin (cannot directly read ledger) | `Hold`, `Leases`, `Close`, `ConsentFormatUpgrade`, `ApplyUpdate` | Read-only books; owner UI actions via `admin.sock` |
| **`books:admin` Reachable?** | **Yes** | **Yes** | **Never** (unconditionally stripped at `remote/mod.rs:2622`) | N/A (owner channel) | N/A | N/A |
| **MCP Session Mode** | Stateful (`LocalSessionManager`), bound to `token.id` (`MAX_SESSIONS = 100_000`) | Stateful (`LocalSessionManager`), bound to `token.id` | **Stateless plain JSON**, `mcp-session-id` stripped (`local.rs:3510-3512`) | 1 JSON line / conn (`MAX_LINE = 4 MiB`) | Persistent hold or 1-shot intent (`MAX_LINE = 64 KiB`) | N/A |
| **MCP Elicitation / Sampling** | **Stripped by bridge** (`bridge.rs:42-44`) | Depends on direct client (not used by server) | Not supported (stateless plain JSON) | N/A | N/A | Native GPUI dialogs (`owner_dialogs.rs`, `connect.rs`) |
| **File Routes (`/u/`, `/a/`, `/x/`)** | Mounted (`local.rs:3638-3646`) | Mounted (same `router`) | **Not mounted** (`local/remote/http.rs:192-204`); inline `books://attachments/{id}/page/{n}` PNG still works | N/A | N/A | Direct `BlobStore` read |
| **Rate Limiting** | None | **None** | **600 calls/min per approval**; OAuth reg/auth/token/CIMD limits (`remote/mod.rs:181-198`) | `ADMIN_READ_TIMEOUT = 30s` | `HELLO_WAIT = 10s` | Local UI |
| **Caller IP (`from`) & Refusal Logging** | `from: None`; all door refusals logged to `access.jsonl` | `from: None`; **all door refusals (including unsigned) logged to `access.jsonl`** | `from: Some(proxy_ip)`; unsigned, wrong-book, rate-limited refusals **counted in RAM, not logged** (`local.rs:2971-3031`) | `auth/principals.jsonl` for tokens | `run/server.log` | None |
| **Isolation Model** | `same_user (advisory)` locally | `service_user (enforced)` when run with `--isolation enforced` (`deploy/README.md`, `two_user.rs`) | Depends on host process (desktop = `same_user` locally, **enforced** against internet callers) | Owner-only UID | Owner-only UID | Owner-only UID |

### 5.2 Differences by Policy Settings

| Policy Setting (`ledger-core/src/settings.rs`) | Default | Where Enforced | Scope to Change (`books.set_setting`) | Can a Compromised `books:post` Caller Weaken It? |
|---|---|---|---|---|
| `policy.evidence.threshold` / `.required_accounts` / `.exempt_accounts` | Threshold `"0.00"` (or unset -> policy default); empty lists | `ledger-core::evidence` + `Store::post_entry_checked` + `server.rs::ensure_receipt_not_required` | `books:post` | **Yes** — single call, no preview, no owner passphrase. |
| `policy.parties` (`off` / `suggest` / `require`) | `suggest` (when unset) | `ledger-mcp` only (`tools/entries.rs:482`, `tools/payroll.rs:63,113`, `tools/assets.rs:1011`) — **not** enforced in `Store::post_entry` | `books:post` | **Yes** — single call (or bypass with arbitrary `no_party_reason` under `books:write`). |
| `policy.approval_rules` (`off` / `enforce`) | **`off`** | `ledger-core::Ledger::approvals_missing` + `Store::post_entry` + `Store::approval_gate` | `books:post` | **Yes** — single call (`set_setting` to `"off"`, or `retire_convention`, or fake `approve_entry`). |
| `policy.require_tax_category` (`warn` / `refuse`) | `warn` | `ledger-core` (`Ledger::add_account`) | `books:post` | **Yes** — single call. |
| `policy.attestation_bar` | Default bar | Read dynamically at query time (`tools/audit.rs:727`, `ledger-store/src/audit.rs:26-27`) | `books:post` | **Yes** — single call (and `attest_*` `method` is self-reported anyway). |
| `policy.cpa_package_requires_audit` (`warn` / `refuse`) | Auto (`refuse` once an audit run exists, `tools/reports.rs:1201-1204`) | `ledger-mcp` (`tools/reports.rs:1200-1239`) | `books:post` | **Yes** — single call (or `books:admin` passes `without_audit_reason`). |
| `backup.folder`, `backup.git_remote` | Unset | `scopes.rs::AdminForBackupSettings` | **`books:admin`** | **No** (requires `books:admin`, blocked on remote door). |

---

## 6. Adversarial Callers & Automatic Programs

### 6.1 Threat Actor Scenarios

1. **Prompt-injected web assistant (remote OAuth, default `books:read, books:write`)**:
   - **What it CANNOT do:** Post entries, close periods, reconcile, dispose assets, change settings, read full TINs, read `access.jsonl`, trigger backups, or access another company (`WB-remote-8`, `WB-remote-9`).
   - **What it CAN still do:**
     - **Silent reporting/tax corruption on posted entries:** retag `set_entry_party`, `set_entry_vendor`, `set_entry_instrument`, `set_vendor_1099`, `set_tax_category`, `set_asset_tax_basis`, `mark_cleared`, `mark_sent`, `set_entry_settles`.
     - **Evidence disruption:** `unlink_receipt` / `unlink_attachment` on posted entries below the receipt threshold or with >1 receipt, and `withdraw_attachment` on unlinked documents.
     - **False audit attestations:** call `books.attest_receipt`, `books.review_entry`, `books.attest_period` with forged high-bar `method` claims.
     - **UI spoofing / distraction:** call `books.show` (`books:read`) to hijack what the owner's desktop GUI displays.
     - **Draft & CSV flooding:** create thousands of drafts via `draft_entry` or `import_bank_csv` (up to rate limit 600/min, though file uploads require local `/u/` so remote `import_bank_csv` cannot upload new bytes — it can only reference `existing_attachment_id` or spam `draft_entry`/`add_line`).
     - **Exfiltration of all non-TIN financial data & receipt images:** read P&L, balance sheet, parties, full extracted receipt text, and base64 PNG pages via `books://attachments/{id}/page/{n}` (`server.rs:1819-1822`).

2. **Prompt-injected or rogue assistant with `books:post` (remote toggled to post, or local default token)**:
   - Can **collapse every two-step confirmation** (`confirmed: false` -> `confirmed: true` with `preview`), **post direct-posting tools** (`run_payroll`, `remit_payroll_taxes`, `run_depreciation`, `void_document`) in 1 call, **disable all `policy.*` guardrails** via `books.set_setting`, **retire approval rules** via `books.retire_convention`, **fabricate approvals** via `books.approve_entry`, **overwrite/purge vault TINs** via `books.set_tin`/`set_w9`/`purge_tin`, and **close periods** (freezing earlier dates).
   - **Still bounded by:** exact double-entry balance (cannot create unbalanced books), immutable history (every action is permanently journaled and hash-chained in `journal.jsonl` + `access.jsonl`), and on the remote door cannot read full TINs or `access.jsonl` or change `backup.*`.

3. **Compromised local agent with default `Scope::ALL` token (`SameUser` vs `ServiceUser`)**:
   - Under `ServiceUser` (`--isolation enforced`, e.g., self-hosted Linux server), a `Scope::ALL` token can **unwrap the entire TIN vault** (`books.vendor_1099 include_tins: true`, `books.get_w9`, `books.export_cpa_package`), **redirect backups** (`books.set_setting` `backup.folder` / `backup.git_remote` to an attacker-controlled path/remote — note backups include the vault and keys, `scopes.rs:26-28`!), and **read `books.access_log`**.
   - Under `SameUser` (local desktop), an agent with shell execution has direct OS access to `run/tokens/`, `run/admin.sock`, `vault/`, and `keys/legacy.key`; token scopes only protect against **MCP-only** prompt injection (e.g., Claude Desktop / sandboxed agent without shell access).

4. **Unauthenticated / external network adversary**:
   - **Against remote OAuth door:** strongly mitigated. Requires `proxy_secret` + PROXY v2 (`WB-remote-1`), strict `Host`/`Origin`, bounded in-memory tables (`MAX_CLIENTS=2000`, `MAX_PENDING=20`, `MAX_PENDING_PER_ADDRESS=5`, `MAX_ADDRESS_LIMITS=10_000`), CIMD SSRF filter blocking private/mapped/NAT64/6to4 IPs (`cimd.rs`), PKCE S256 + exact redirect match + per-sign-in GUI consent + 6-digit match code, refresh token rotation with reuse family-revocation, and unsigned requests counted in RAM without disk writes.
   - **Against self-hosted `--http` tunnel door (`local.rs:3638,4129`):** if exposed through a reverse proxy without edge authentication, unsigned requests hit `Via::Local` and **write to `access.jsonl` on disk** (`local.rs:2986-2996`), creating a disk-exhaustion + fail-closed server-stop DoS vector (`access.rs:18-19`). Any local user on the host can also connect to `127.0.0.1:<port>` (no `SO_PEERCRED`).

5. **Automatic programs & batch scripts**:
   - Need deterministic retries (`request_key` works well, except `books.export_cpa_package` with override reasons and >4 KiB replay answers), predictable concurrency (single-writer `write_turn` serializes all writes; `Preview::operation` invalidates on *any* intervening write by another agent), and bounded read latency (unpaginated reads and `access_log` full-chain re-read scale poorly on multi-year books).

---

## 7. System Boundaries Assessment

### 7.1 Efficient Reads
- **Current behavior:** Every MCP tool acquires `SharedStore::store` mutex via `BooksServer::lock()` (`server.rs:1053-1099`), serializing **all reads against each other and against writes** (only `books.start` has an explicit 8 KiB response budget with prioritized truncation, `docs/mcp-interface.md:141-145`; `books.get_receipt` caps default `meta` text at 8 KiB and `text` view at 64 KiB before handing over a file, `tools/attachments.rs:501-522`).
- **Boundary / risk:** A slow whole-book report (`export_cpa_package`, `export`, `digest`, `verify`) holds `SharedStore::store` for its entire synchronous run, blocking concurrent readers and extending book-close bounds (`local.rs:191-215`).

### 7.2 Caching
- **Current behavior:**
  - `list_tools` emits `ttl_ms: Some(0)` and `cache_scope: Some(CacheScope::Private)` on MCP `>= 2026-07-28` (`server.rs:2154-2164`) so proxies/clients never share scope-filtered tool lists across tokens.
  - Remote HTTP routes set `Cache-Control: no-store`, `Pragma: no-cache` (`local/remote/http.rs:206-215`).
  - `books.audit` memoizes runs by `(through, figure_head, scope, PROGRAM_VERSION)` (`tools/audit.rs:395-406`).
- **Boundary / risk:** No conditional-read validator (`if_head_seq` / ETag / `not_modified`) exists on read tools (`chart`, `settings`, `conventions`, `trial_balance`, `parties`), causing agents to re-fetch full payloads across turns even when `head.seq` has not moved.

### 7.3 Pagination
- **Current behavior:** Only **3 of 54** read tools support pagination:
  1. `books.search_entries`: `limit` (default 50, max 500) + `offset` (`tools/entries.rs:682-683`) — offset-based, drifts under concurrent inserts.
  2. `books.journal_history`: `after_seq` + `limit` (default 50, max 200) + `more` + `head_seq` (`tools/journal.rs:21-43,106-135`) — sound forward keyset pagination on immutable seq.
  3. `books.access_log`: `before` + `limit` (default 50, max 500) + `more` + `total` + `head` (`tools/access.rs:19-42,69-109`) — sound backward keyset pagination, **but reads and verifies the entire `access.jsonl` file on every call** (`ledger_store::access::read`, `tools/access.rs:80`).
- **Boundary / risk:** The remaining 50+ read tools (`chart`, `parties`, `documents`, `list_drafts`, `list_receipts`, `attachments`, `find_attachment`, `list_assets`, `statements`, `reconciliations`, `attestations`, `digest`, etc.) return unbounded vectors, risking MCP response bloat, context truncation, and memory spikes on large ledgers.

### 7.4 Snapshots
- **Current behavior:**
  - `ledger_store::Snapshot` (`crates/ledger-store/src/snapshot.rs`) provides incremental read-only replay with `CallGate` isolation for the desktop GUI viewer only.
  - Within `BooksServer::lock()` (`server.rs:1060-1078`), concurrent reads wait if an active write call has already emitted a journal line (`s.in_call() && s.call_has_lines()`), preventing dirty reads of uncommitted call frames (`WB-format-8`).
- **Boundary / risk:** MCP callers have **no multi-call read-snapshot pin** (e.g., `at_head_seq` or `expect_head_seq`). An agent fetching `trial_balance`, `balance_sheet`, and `profit_and_loss` across 3 tool calls during concurrent activity can observe a **torn cross-report view** from different journal heads, with no mismatch signal unless it manually compares `head` across calls (and read tools do not even include `head` in the result envelope, `next_steps.rs:14-18`!).

### 7.5 Typed Batches
- **Current behavior:** Several domain workflows already execute as atomic typed batches inside one `call.begun`/`call.closed` transaction: `set_setting { changes[] }`, `import_bank_csv`, `import_chart_csv`, `record_payout`, `draft_from_template`, `create_invoice`, `create_bill`, `receive_payment`, `pay_bill`, `run_payroll`, `run_schedules`, `run_recurring`, `run_depreciation`, `consolidate_duplicates`.
- **Boundary / risk:** High-frequency workflows lack typed batches:
  - Building a manual entry requires `draft_entry` + `N × add_line` (+ `attach_receipt` + preview + confirm), each needing its own `request_key`, write lock, journal frame, and fsynced access-log record.
  - Bank reconciliation requires `N × mark_cleared` (100 statement lines = 100 write calls).
  - Bulk chart/party/metadata tagging (`add_account`, `set_tax_category`, `set_entry_party`, `link_attachment`, `attest_receipt`) is 1-item-per-call.
  - Conversely, `import_bank_csv` is an **unbounded** batch (up to 25 MiB CSV) that is explicitly un-stoppable during book close (`local.rs:197-200`).
- **Authorization boundary for future typed batches:** A batch tool MUST be strictly typed (closed schema, never arbitrary tool-call dispatch), all-or-nothing under `call.begun`/`call.closed`, capped in item count/work units (stoppable or bounded for close grace), subject to `text_fields` TIN scanning across all elements, and **must never cross scope boundaries** (e.g., never mix draft creation with posting in one unconfirmed batch; if a batch posts, it requires `PostWhenConfirmed` + single-preview digest over the entire batch).

### 7.6 Safe Retries
- **Current behavior (`WB-format-8..11`):** Every write tool (83 of 140) requires a caller-supplied `request_key` (8-128 chars), scoped to `(token.id, request_key)` and bound to `(tool, HMAC-SHA256(calls.key, canonical_args))` (`calls.rs:122-144,322-376`; `ledger-store/src/calls.rs:101-132`).
  - Replaying a committed `(token, key)` with identical tool+args returns the cached answer (up to `ANSWER_CAP = 4096` bytes; above that, returns `Summary` with `first_seq..last_seq` and `answer_sha256` as an error-flagged text refusal — note `calls.rs:353-356` uses `refusal(done_in_words(...))`, which sets `isError: true` even though the call succeeded!).
  - Replaying with different args/tool refuses with `request_key_reused`.
  - A failed/rolled-back write leaves its `request_key` unused.
  - A concurrent duplicate waits on `SharedStore::write_turn()` and receives the first call's answer (`a_repeat_arriving_while_its_original_runs_gets_its_answer_and_changes_nothing`).
  - Vault writes (`set_tin`, `set_w9`, `purge_tin`) stage externally and settle atomically on commit or next startup (`calls.rs:219-296`).
  - Bridge (`bridge.rs:27-31`) retries **only** provably unrun calls (`NOT_RUN_CLOSING_CODE = -32050`, connection refused, unknown session), never mid-flight drops (`MAYBE_RAN`).
- **Boundary / gaps:**
  1. `books.export_cpa_package` with `without_audit_reason` or `allow_open_drafts` is excluded from `calls::writes()` (`READS_THAT_SEAL`), so retrying it writes **duplicate `decision.recorded` lines**.
  2. Calls that succeed while writing **zero** journal lines (`books.begin_upload`, `books.back_up_now`, idempotent no-op `set_setting`) store their key only in an in-memory LRU (`SESSION_KEYS_MAX = 512`, `SESSION_BYTES_MAX = 2 MiB`), reset on restart (`ledger-store/src/calls.rs:113-115,222-252`).
  3. Replaying an oversized (>4 KiB) committed answer returns `CallToolResult::error(...)` (`isError: true`, `calls.rs:354`), which can mislead automatic retry loops into thinking the call failed.
  4. Books without `call_transactions` refuse all MCP writes (`WB-format-11`) until owner passphrase upgrade.

### 7.7 Exact Arithmetic
- **Current behavior:** All money inputs require strict decimal strings `-?digits[.digits]` (`tools/helpers.rs:101-104`, `server.rs:19-22`). All arithmetic lives in `crates/ledger-core/src/kernel/` over checked `Amount` ops, bounded by `MAX_LINE_AMOUNT`, with Kani proofs on `i64`/`i32`, Lean 4 proofs on `Int`/`Nat`, and 2,000-case proptest bridges to `Decimal` (`docs/verification.md:7-34`). Outputs are formatted as decimal strings with >=2 fractional places and never rounded.
- **Boundary / nuance:** No `f32`/`f64` exists in any accounting path. The sole `as_f64()` in the MCP/store trust path is in `ledger_store::access::masked` (`crates/ledger-store/src/access.rs:187`), used solely to detect JSON numbers `>= 1e7` (8+ digits) for TIN redaction in `access.jsonl`'s `args_digest` — a conservative non-financial heuristic (note `n.as_f64().is_none_or(|f| f.abs() >= 1e7)` fails closed to `[TIN]`).

### 7.8 Immutable Posting
- **Current behavior:** Posted journal entries cannot be edited or deleted; corrections are linked reversing entries (`reversal_of`). Closed periods reject any backdated entry or draft creation/posting. Proved in Lean (`Step.extends`, `Steps.frozen`).
- **Boundary / tension:** While financial amounts, accounts, sides, and dates of posted entries are immutable, **classification and compliance metadata on posted entries is mutable under `books:write`** (`set_entry_party`, `set_entry_vendor`, `set_entry_instrument`, `set_vendor_1099`, `set_tax_category`, `set_asset_tax_basis`, `set_entry_settles`, `mark_cleared`, `link/unlink_receipt`, `link/unlink_attachment`) and **account names/codes/roles are mutable under `books:post`** (`rename_account`, `renumber_account`, `assign_role`). Even though these mutations are append-only in `journal.jsonl`, they change 1099 totals, Schedule C/1065 tax-line summaries, party statements, and bank reconciliations for already-posted (and even closed!) periods. Notably, `NOT_FIGURES` in `ledger-store/src/audit.rs:55-82` excludes attachment/statement/reconciliation/decision/settles events from `figure_head`, meaning post-audit evidence unlinking or reconciliation voiding does **not** invalidate an audit's `figure_head`! (Let's verify: `statement.voided` and `reconciliation.voided` and `receipt.unlinked` are all in `NOT_FIGURES` at `ledger-store/src/audit.rs:66-77`!)

### 7.9 Stale Previews
- **Current behavior:**
  - `books.post_entry` and `books.discard_draft` bind `preview` to the draft's canonical state + `settings_seq` (`tools/entries.rs:432-448`, `tools/drafts.rs:219-230`).
  - The other 13 `PostWhenConfirmed` tools bind `preview` to `{ tool, args, settings_seq, head_seq }` (`helpers.rs:854-865`).
  - Any mismatch refuses with structured guard `stale_preview` before any journal append (`ledger-cli/tests/drafts.rs:374` `stale_preview_refused`).
- **Boundary / gaps:**
  1. **No freshness bound on `post_entry` for external account balances or approval-rule conventions**: `books.post_entry`'s preview shows `balance_before`/`balance_after` (`tools/entries.rs:406`), yet its payload omits `head_seq` (intentionally, per D-50, to avoid cross-session thrash) AND omits `conventions` seq (so a newly added or retired `approval_rule` convention does not trigger `stale_preview`, though `approvals_missing` is still re-evaluated live at confirm time!).
  2. **No time-to-live (TTL) on preview digests**: a preview from hours/days ago remains valid indefinitely as long as the hashed state hasn't changed — even if the human's intent context has long since expired.
  3. **High contention on whole-head previews**: under multi-agent or background activity, any unrelated write (even `draft_entry` or `annotate_attachment`) increments `head_seq` and invalidates previews for `create_invoice`, `create_bill`, `receive_payment`, `pay_bill`, `reconcile`, `close_period`, `dispose_asset`, `audit`, etc.
  4. **Zero human-intent binding**: as documented in `helpers.rs:826-827`, a preview digest cannot distinguish "human reviewed and approved" from "agent looped preview -> confirm in 5 ms".

### 7.10 Audit
- **Current behavior:**
  - Every `call_tool`, `read_resource`, `/u/`, `/a/`, `/x/`, and local door refusal is recorded in hash-chained `books/<id>/access.jsonl` (`wanderbooks-access-v1`) **before** the response is sent; write failure stops the server (`SharedStore::stop`, `access.rs:15-20`).
  - `access.jsonl` records `principal {id, kind, label}`, asserted `client`, `request_id`, `action`, `subject`, TIN-masked `args_digest`, `result` (`ok` / `error` / `refused: <code>`), `head_after`, self-reported `agent`, and remote `from` IP.
  - `books.audit` verifies journal chain, SQLite projection parity, blob hashes, `access.jsonl` chain, and accounting checks, filing deterministic JSON+PDF workpapers.
- **Boundary / gaps:**
  1. **Unlogged MCP surface:** `list_tools`, `list_resources`, `list_resource_templates`, `list_prompts`, `get_prompt`, and `initialize` are not logged to `access.jsonl`.
  2. **Self-reported provenance fields:** `client` (`initialize`), `agent` (`books.start`), `decided_by` (`set_setting`, `set_convention`, `record_decision`), `approver` (`approve_entry`), and `method` (`attest_*`) are caller-asserted strings, not bound to authenticated human identities.
  3. **Audit `figure_head` blind spot (`ledger-store/src/audit.rs:55-82`):** `receipt.unlinked`, `attachment.unlinked`, `attachment.withdrawn`, `statement.voided`, and `reconciliation.voided` are in `NOT_FIGURES`, so revoking evidence or voiding a reconciliation *after* `books.audit` does **not** advance `figure_head` or invalidate `books.attest_period` / `books.export_cpa_package` standing!
  4. **Scalability of `books.access_log`:** reads and re-verifies the full `access.jsonl` chain synchronously on every paginated call (`tools/access.rs:80`).

### 7.11 Privacy
- **Current behavior (`BS-partner-2`, `WB-partner-15`):**
  - Full TINs and signed W-9 PDFs live exclusively in encrypted `vault/` with key `keys/legacy.key` (`0600`), never in `journal.jsonl` or `blobs/`.
  - Exhaustive compile/test-verified `text_fields::TABLE` (`text_fields.rs:15-53`) scans every string parameter of every write tool before execution (`every_string_a_write_tool_takes_is_in_the_table`).
  - `tin_files::refuse` (`tin_files.rs:147-188`) blocks filing any previously-seen TIN-bearing file (by SHA-256 registry `vault/tin-files.sha256`), any text containing a vault-held TIN (with Unicode folding and UTF-16/Latin-1 decoding), or any standalone printed SSN/EIN (exempting `company.ein` printed 2-7).
  - Anti-probing bound (`PROBE_BOUND = 2`, `tin_files.rs:46-58,241-251`) limits vault-TIN guessing to at most 2 candidates per refused upload (~50,000 logged refusals to brute-force 5 unknown digits given public `last4`).
  - `access::digest` masks TIN-named keys, TIN-shaped strings, and `>= 1e7` numbers before hashing (`ledger-store/src/access.rs:151-190`), while `calls::args_mac` uses keyed HMAC-SHA256 (`keys/calls.key`) so journaled `call.begun`/`call.closed` digests neither leak TINs nor collide across distinct TINs.
  - `redact_refusal` / `redact_error` (`server.rs:1238-1284`) scrubs full TINs from all tool errors and protocol errors.
- **Boundary / gaps:**
  1. **Local default `Scope::ALL` tokens can unwrap the vault:** `vendor_1099` (`include_tins: true`), `get_w9`, and `export_cpa_package` require `books:admin`, which `wanderbooks connect`, `token create`, and `.mcpb` grant by default (`commands.rs:2182,3542`, `extension.rs:240`).
  2. **Binary re-encoded W-9 bypass (documented in `tin_files.rs:64-66`):** re-saving/re-scanning a W-9 PDF changes its SHA-256 and skips text extraction if binary, allowing a binary W-9 copy to be filed into `blobs/` where any `books:read` token can view its rendered PNG pages via `books://attachments/{id}/page/{n}`.
  3. **TIN probing rate on local socket / `--http`:** `PROBE_BOUND = 2` assumes ~50,000 refused calls are noisy and visible in `access.jsonl`, but there is **no rate limit or lockout** on `TIN_PROBE` / `TIN_HELD` refusals on local/tunnel doors, and `tin_files` runs at attachment filing time (`books:write`).
  4. **Full TINs traverse MCP context on ingress (`set_tin`, `set_w9`, D-28)** and on `books.vendor_1099` (`include_tins: true`, returned inline in JSON `Vendor1099LineOut.tin`, `tools/parties.rs:459`).

---

## 8. Ranked Recommended Controls

Controls are ranked by **risk reduction per unit of complexity and user friction**, preserving Wanderbooks' engine-first, clean-room, exact-arithmetic, and deterministic-verification principles.

| Rank | Control | Priority | Overhead / Round Trips | Complexity | Compatibility |
|---:|---|---|---|---|---|
| **1** | **Least-privilege default tokens + `books:policy` / `books:vault_read` scope split** | P0 (Critical) | 0 extra RTTs | Low | Backward-compatible opt-in; default minting changes for new tokens |
| **2** | **Out-of-band human intent gate for high-impact acts (GUI/CLI approval queue over `admin.sock`)** | P0 (Critical) | +1 human action (async poll / resume) only for gated acts; 0 RTT for drafts/reads | Medium-High | Additive; opt-in per book/channel, default-on for remote `post` & policy changes |
| **3** | **Close single-step posting & `READS_THAT_SEAL` transaction gaps** | P1 (High) | +1 preview RTT on 4 direct-post tools; 0 RTT on `export_cpa_package` | Low-Medium | Minor schema additions (`confirmed`/`preview` on 4 tools; `request_key` on override export) |
| **4** | **Harden self-hosted `--http` tunnel door (rate limit, proxy/auth parity, log DoS protection)** | P1 (High) | 0 RTTs (in-memory check) | Low | Backward-compatible flags; safe defaults |
| **5** | **Fix audit `figure_head` blind spots & log all MCP discovery/prompt calls** | P1 (High) | 0 RTTs; negligible append cost | Low | Journal-feature-free (read-side `NOT_FIGURES` + `access.jsonl` rows) |
| **6** | **Protect posted-entry & closed-period metadata under `books:post` + `policy.parties` in `Store`** | P2 (Medium) | 0 RTTs | Low-Medium | Scope tighten for `books:write` on posted/closed entries |
| **7** | **Read efficiency, snapshot pinning (`at_head_seq` / `if_head_seq`), and cursor pagination** | P2 (Medium) | -N RTTs (fewer redundant full reads) | Medium | Fully additive optional query params + response `head` |
| **8** | **Typed batch tools for high-frequency writes (`draft_entry_with_lines`, `mark_cleared_batch`)** | P2 (Medium) | Cuts N+1 RTTs to 1 RTT (e.g., 100x on bank rec) | Medium | Additive tools (or optional `lines[]` on `draft_entry`) |
| **9** | **Preview TTL, binding `conventions_seq`, and `books.show` opt-in/scope hygiene** | P3 (Low-Med) | 0 RTTs | Low | Additive; preserves `stale_preview` contract |
| **10** | **TIN probe throttling & streaming/indexed `access_log` reader** | P3 (Low-Med) | 0 RTTs (faster `access_log`) | Low-Medium | Fully backward-compatible |

---

### Detailed Control Specifications

#### Control 1: Least-Privilege Default Tokens & Governance/Vault Scope Split (P0)
- **Before:** `wanderbooks connect`, `token create` (default), and `.mcpb` mint `Scope::ALL` (`read,write,post,admin`), giving every local coding assistant vault-unwrap (`vendor_1099`, `get_w9`, `export_cpa_package`), backup-target redirection (`backup.*`), and `access_log` read. Furthermore, `books:post` bundles routine posting with **disabling security policies** (`set_setting` `policy.*`, `retire_convention`, `approve_entry`).
- **After:**
  1. Change default scopes for `connect_agent`, `claude_desktop_extension`, and `token create` to `books:read,books:write,books:post` (matching GUI `make_key`, `crates/ledger-cli/src/main.rs:275-283`), or `books:read,books:write` for untrusted/web assistants; require explicit `--scopes ...,admin` for `books:admin`.
  2. Elevate **`policy.*` settings** (`policy.approval_rules`, `policy.evidence.*`, `policy.parties`, `policy.require_tax_category`, `policy.attestation_bar`, `policy.cpa_package_requires_audit`) and **`retire_convention` / `set_convention (approval_rule)`** from `books:post` to **`books:admin`** (or a dedicated `books:govern` scope, never granted to remote OAuth callers and never bundled in default agent tokens).
  3. Separate `books.approve_entry` into a distinct approver scope (e.g., `books:approve`) or owner-only `admin.sock` action so a `books:post` token cannot self-approve.
- **Overhead / RTTs:** 0 extra round trips; constant-time `BTreeSet<Scope>` lookup (`access.rs:62-64`).
- **Complexity:** Low (~150 LOC across `scopes.rs`, `auth.rs`, `commands.rs`, `extension.rs`, tests).
- **Compatibility:** Existing tokens in `auth/principals.jsonl` keep their recorded scopes; existing `Scope::parse` remains backward-compatible if using `Scope::Admin` for `policy.*`, or additive if introducing new scopes (note: adding a new `Scope` enum variant requires `WB-format`-style consideration for older binaries reading `principals.jsonl`, which already fails closed via `AuthError::Inconsistent` at `auth.rs:234-237`).
- **Acceptance criteria:**
  - `wanderbooks connect` and `.mcpb` mint tokens without `books:admin`; `books.vendor_1099`, `books.get_w9`, `books.export_cpa_package`, `books.access_log`, `books.back_up_now` all return `insufficient_scope`.
  - A `books:read,books:write,books:post` token attempting `books.set_setting` on any `policy.*` key or `books.retire_convention` on an `approval_rule` is refused `insufficient_scope` before touching `Store`.
- **Formal verification criteria:**
  - Extend `scopes.rs` exhaustive table tests to assert a **Separation-of-Policy invariant**: `∀ tool, args: mutates_policy(tool, args) ⟹ needs(tool, args) == Scope::Admin` (or `Scope::Govern`), verified against `ledger_core::settings::KEYS`.
  - Property test over all `KEYS` verifying no `policy.*` or `backup.*` key is writable under `Read | Write | Post`.

#### Control 2: Out-of-Band Human Intent Gate (Owner Approval Queue over `admin.sock`) (P0)
- **Before:** Every `PostWhenConfirmed` tool relies on `confirmed: true` + `preview` digest, which the **same caller** can produce and submit in two consecutive calls without any human seeing the preview. `books.approve_entry` likewise accepts any caller-supplied `approver` string. (Note: MCP elicitation is stripped by `bridge.rs:42-44` and unavailable on the stateless remote door, so MCP-layer elicitation cannot be the primary enforcement mechanism.)
- **After:** Reuse the proven `RemoteDecide` + 6-digit-code / desktop-card pattern (`WB-remote-5`, `local/remote/mod.rs:334-358`, `ledger-gui/src/ui/connect.rs`) for **high-impact book actions**:
  1. Add a bounded in-memory `PendingAction` queue in `BooksServer` (scoped per book, e.g., `MAX_PENDING_ACTIONS = 32`, TTL 5 min) exposed over owner-only `admin.sock` (`PendingActions`, `DecideAction { id, approve, [passphrase] }`) and rendered in `ledger-gui` (or `wanderbooks approve` CLI for headless `serve`).
  2. Configurable policy `policy.human_gate` (modifiable only via `admin.sock` or owner passphrase, never by `books:post`): levels `off` (local automated scripts), `high_risk` (policy changes, `close_period`, `purge_tin`, `dispose_asset`, `run_payroll`, `remit_payroll_taxes`, entries above threshold, approval-rule matches), or `all_posts` (every `PostWhenConfirmed` / `Always(Post)` act, recommended default for remote web assistants).
  3. When a gated call arrives with `confirmed: true, preview: <digest>`, instead of executing immediately, the server parks a pending intent bound cryptographically to `(book, tool, canonical_args_mac, preview_digest, caller_token_id)` and returns structured status `awaiting_human_approval { action_id, summary, code }` (or blocks up to a short poll budget / returns `pending` for client retry with the same `request_key`).
  4. Only an explicit owner `DecideAction { id, approve: true }` on `admin.sock` transitions the intent to `Approved`; on retry (or immediate execution on approval), the server re-checks `preview_digest` against current state and commits atomically inside `call.begun`/`call.closed`.
- **Overhead / RTTs:** 0 RTTs for reads, drafts, and ungated writes; +1 human interaction (+1 poll/retry RTT) for gated high-impact acts. Memory bounded to O(`MAX_PENDING_ACTIONS`).
- **Complexity:** Medium-High (~600-900 LOC across `ledger-mcp`, `admin.rs`, `ledger-gui`, `ledger-host` CLI).
- **Compatibility:** Additive when `policy.human_gate = off` by default for existing local scripts, and default-on (`high_risk` or `all_posts`) for remote OAuth connections where `RemoteSetPost` is enabled. Existing MCP clients handle the pending response cleanly via `request_key` retry or a `books.approval_status` read tool.
- **Acceptance criteria:**
  - Single caller with `books:post` calling preview -> confirm on a gated action receives `awaiting_human_approval` and journal head is byte-for-byte unchanged.
  - Replay of an approved `action_id` with modified arguments, different `preview_digest`, or different `token_id` is refused (`stale_preview` / `action_mismatch`).
  - Owner refusal or TTL expiration discards the pending intent with zero journal lines written and logs `refused: owner_denied` / `expired` in `access.jsonl`.
- **Formal verification criteria:**
  - Lean 4 state-machine extension (in bookspec `Calls.lean` or a dedicated `Gate.lean`): model `PendingIntent` and `OwnerApprove` step; prove **Non-Bypassability** (`∀ s s', Reachable s → Step s (AgentConfirm a) s' → ∃ OwnerApprove(digest(a)) in trace ∧ digest(a) == current_digest(s)`) and **Single-Use** (an approved intent commits at most once and cannot authorize a different payload).
  - Concurrent proptest / race test mirroring `local/remote/tests.rs` verifying that concurrent `RevokeToken` / `CloseBook` / state mutation during owner approval never commits a stale or revoked action.

#### Control 3: Close Single-Step Posting & `READS_THAT_SEAL` Transaction Gaps (P1)
- **Before:**
  1. `books.run_payroll`, `books.remit_payroll_taxes`, `books.run_depreciation`, `books.void_document`, `books.set_tin`, `books.set_w9`, `books.retire_convention`, `books.set_setting` have no preview/confirm step (making drift detection and human review impossible before posting).
  2. `books.export_cpa_package` is in `READS_THAT_SEAL` (`calls.rs:89-93`) so it takes no `request_key` and no `call.begun`/`call.closed` frame, yet writes `decision.recorded` lines when `without_audit_reason` or `allow_open_drafts` is passed (`tools/reports.rs:1222-1335`).
  3. Oversized (>4 KiB) committed-call replays return `CallToolResult::error` (`isError: true`, `calls.rs:354`).
- **After:**
  1. Add `confirmed` + `preview` (`PostWhenConfirmed`) to the 4 direct-posting tools (`run_payroll`, `remit_payroll_taxes`, `run_depreciation`, `void_document`) and optionally to `set_setting` / `retire_convention`.
  2. For `books.export_cpa_package`: either require `request_key` and wrap the call in a call transaction **whenever** `without_audit_reason` or `allow_open_drafts` is present (keeping pure read exports out of `call_transactions`, and never storing the ZIP/TINs in `call.closed.answer` because `ExportCpaPackageOut` holds only `HandedFile` metadata, never full TINs — verify with `has_full_tin`!), OR require callers to record override decisions explicitly via `books.record_decision` and pass `decision_id` to `books.export_cpa_package` (making `export_cpa_package` 100% read-only!). The second option is simpler and cleaner.
  3. Return oversized `Replay::Summary` as a non-error structured response (`isError: false`, `replayed_summary: true`) so automated retry loops do not misinterpret a committed call as failed.
- **Overhead / RTTs:** +1 preview RTT on the 4 direct-post tools; 0 extra RTTs on normal `export_cpa_package`.
- **Complexity:** Low-Medium (~250 LOC).
- **Compatibility:** Breaking only for callers invoking the 4 direct-post tools without `confirmed: true` (mitigated by clear `stale_preview` error + `next_steps` payload); passing `decision_id` to `export_cpa_package` can accept both forms during transition.
- **Acceptance criteria:**
  - `every_tool_that_posts_entries_requires_confirmed_and_preview` test passes across all 140 tools (zero direct-posting exceptions).
  - `books.export_cpa_package` never writes a journal line outside a `call.begun`..`call.closed` frame (asserted by `ledger-cli/tests/call_transactions.rs`), and retrying it with override reasons produces at most one `decision.recorded`.
  - `text_fields::TABLE` covers any write-capable parameter of `export_cpa_package` (or it is pure read-only).
- **Formal verification criteria:**
  - Extend `CallGate` invariant test (`ledger-store/tests/calls.rs`) and Lean `Calls.lean` theorem: after `call_transactions` is declared, **zero** tool-originated journal lines appear outside `call.begun`..`call.closed` frames (only owner admin/upgrade/tail-repair lines remain unframed).

#### Control 4: Harden Self-Hosted `--http` Tunnel Door (P1)
- **Before:** `--http 127.0.0.1:PORT` reuses `router(books)` with `Via::Local` (`local.rs:3638,4129`): no per-token rate limit, `books:admin` allowed over TCP, no `from` IP attribution, and unauthenticated/bad-token requests append to `access.jsonl` (enabling disk-fill -> fail-closed server stop).
- **After:**
  1. Introduce `Via::Tunnel` distinct from `Via::Local`: enforce a configurable per-token call rate limit (e.g., 600/min matching remote door) and count unsigned/bad-token refusals in RAM (or bounded ring buffer) instead of unbounded `access.jsonl` appends.
  2. Disable `books:admin` over `--http` by default unless `--http-allow-admin` is explicitly passed.
  3. Optionally support PROXY v2 (with secret) or trusted loopback proxy header behind Caddy/Tailscale so `access.jsonl` captures `from`.
- **Overhead / RTTs:** 0 RTTs; O(1) in-memory counter check.
- **Complexity:** Low (~120 LOC in `local.rs`).
- **Compatibility:** Backward-compatible for non-admin self-hosted agents; explicit `--http-allow-admin` preserves existing admin-over-tunnel setups if needed.
- **Acceptance criteria:**
  - 1,000 unsigned HTTP requests to `--http` leave `access.jsonl` byte-for-byte unchanged and do not stop the server.
  - A `Scope::ALL` token presented to `--http` (without `--http-allow-admin`) is refused `insufficient_scope` on `books.vendor_1099` / `books.get_w9` / `books.access_log`.
- **Formal verification criteria:**
  - Deterministic integration tests in `crates/ledger-cli/tests/two_user.rs` verifying bounded disk growth under unsigned flood and `Scope::Admin` stripping by default.

#### Control 5: Close Audit `figure_head` Blind Spots & Complete MCP Access Logging (P1)
- **Before:**
  1. `NOT_FIGURES` (`ledger-store/src/audit.rs:55-82`) omits `receipt.unlinked`, `attachment.unlinked`, `attachment.withdrawn`, `statement.voided`, and `reconciliation.voided`, so removing evidence or voiding a reconciliation **after** `books.audit` does not invalidate `figure_head`, `attest_period`, or `export_cpa_package` audit standing.
  2. `list_resources` and `list_resource_templates` (`server.rs:2204-2220`) do not check `Scope::Read`; `list_prompts` and `get_prompt` (`server.rs:2222-2240`) check `Scope::Read` but do not log to `access.jsonl`.
- **After:**
  1. Remove `receipt.unlinked`, `attachment.unlinked`, `attachment.withdrawn`, `statement.voided`, and `reconciliation.voided` from `NOT_FIGURES` (or introduce a distinct `audit_head` that advances on any evidence/reconciliation removal while leaving pure additive evidence filings non-disruptive — note `audit.run` files its own workpaper via `document.filed` + `attachment.linked`, so those additive types MUST remain in `NOT_FIGURES`!).
  2. Enforce `Scope::Read` on `list_resources` / `list_resource_templates`, and record `list_prompts` / `get_prompt` / `list_resources` / `list_resource_templates` (or document an explicit exemption for static metadata) in `access.jsonl`.
- **Overhead / RTTs:** 0 RTTs; negligible access-log append for prompt/resource listing.
- **Complexity:** Low (~80 LOC).
- **Compatibility:** Fully backward-compatible; existing audit runs remain valid unless evidence was subsequently unlinked/withdrawn or reconciliations voided.
- **Acceptance criteria:**
  - Test in `crates/ledger-cli/tests/audit.rs`: run `books.audit`, then `books.void_reconciliation` or `books.unlink_receipt` -> `books.attest_period` MUST refuse with `audit_required` until a fresh `books.audit` runs.
  - Unauthenticated or write-only token calling `list_resources` / `list_resource_templates` is refused.
- **Formal verification criteria:**
  - Property test in `ledger-store/tests/audit.rs`: any journal event that can change the output of `books.audit`'s checks (`audit_findings`) MUST advance `figure_head` (soundness of audit invalidation: `audit_findings(s1) ≠ audit_findings(s2) ⟹ figure_head(s1) ≠ figure_head(s2)`).

#### Control 6: Protect Posted-Entry & Closed-Period Metadata + Push `policy.parties` into `Store` (P2)
- **Before:** `books:write` tokens can alter posted entries' party/vendor/instrument/settles/cleared tags, vendor 1099 decisions, account tax categories, and asset tax basis — even for entries inside **closed periods** — affecting 1099s, Schedule C/1065 summaries, and reconciliations. Also `policy.parties = require` is checked only in `ledger-mcp`, not in `Store::post_entry_checked`.
- **After:**
  1. Require `books:post` when mutating compliance/tax metadata on **posted** entries (or any entry in a closed period), keeping `books:write` for drafts. Specifically: `set_entry_party`, `set_entry_vendor`, `set_entry_instrument`, `set_entry_settles`, `unlink_receipt`, `unlink_attachment` check entry status (draft -> `books:write`; posted -> `books:post`), and `set_vendor_1099`, `set_tax_category`, `set_asset_tax_basis` require `books:post`.
  2. Move `policy.parties = require` enforcement into `Store::post_entry_checked` alongside `evidence::requirement` so no posting path can drift.
- **Overhead / RTTs:** 0 RTTs.
- **Complexity:** Low-Medium (~150 LOC; requires checking entry status inside `scopes::needs` or enforcing in tool handler with an explicit `Scope::Post` check).
- **Compatibility:** Tightens `books:write`-only tokens (notably default web assistants) so they cannot silently rewrite posted 1099/tax classifications; drafting workflows are unaffected.
- **Acceptance criteria:**
  - A `books:read,books:write` token can tag a draft with `set_entry_party`/`set_entry_vendor`, and is refused `insufficient_scope` when calling the same tool on a posted entry.
  - `Store::post_entry_checked` enforces `policy.parties = require` identically to `books.post_entry`.
- **Formal verification criteria:**
  - Property test verifying that under a `books:read,books:write` token, **no sequence of tool calls** changes any figure in `trial_balance`, `profit_and_loss`, `balance_sheet`, `cash_flow`, `tax_summary`, or `vendor_1099` (strict **Posted-Report Non-Interference** for `books:write`).

#### Control 7: Read Efficiency, Snapshot Pinning, and Cursor Pagination (P2)
- **Before:** 50+ read tools return unbounded lists; `books.search_entries` uses offset pagination; `SharedStore::store` serializes all concurrent readers behind a single mutex; no `head` field is returned on read envelopes and no cross-call snapshot pin exists.
- **After:**
  1. Add keyset cursor pagination (`after_id` / `cursor` + `limit` with sensible cap e.g. default 100, max 500 + `more`) to all unbounded list tools (`list_drafts`, `list_receipts`, `documents`, `parties`, `list_assets`, `statements`, `reconciliations`, `attestations`, `decisions`, `open_items`, `conventions`, `chart`).
  2. Include `head: { seq, hash }` on read-tool envelopes (or optional `if_head_seq` for `not_modified: true` short-circuiting) and optional `expect_head_seq` (fail with `head_moved` if the books changed between multi-call reads) so multi-report workflows (`trial_balance` + `balance_sheet` + `P&L`) are provably consistent.
  3. Replace `SharedStore::store` single `Mutex` with an `RwLock` (or serve pure reads from an `Arc<Ledger>` + read-only SQLite snapshot refreshed atomically at `call.closed`), eliminating reader-reader lock contention while preserving `CallGate` isolation (`WB-format-8`).
- **Overhead / RTTs:** Eliminates redundant full-payload reads on unchanged books; eliminates O(N) response spikes; enables parallel read concurrency.
- **Complexity:** Medium (~500-800 LOC across `server.rs`, `tools/*.rs`, `next_steps.rs`).
- **Compatibility:** Fully backward-compatible (new params optional; default limits chosen above small-company sizes, with explicit `more: bool` / `next_cursor`).
- **Acceptance criteria:**
  - Multi-call read with `expect_head_seq` detects an intervening write deterministically.
  - Concurrent read tools do not block each other on `SharedStore`.
  - Keyset pagination over growing lists never duplicates or skips items.
- **Formal verification criteria:**
  - Property test: concatenating all keyset pages at a fixed `head_seq` equals the unpaginated result set byte-for-byte.
  - Concurrency test: concurrent read during an open multi-line write call never observes uncommitted lines (`WB-format-8` isolation preserved under `RwLock`/snapshot).

#### Control 8: Typed Batch Tools for High-Frequency Writes (P2)
- **Before:** Creating a 4-line manual entry requires 5 write calls (`draft_entry` + 4 × `add_line`); clearing 100 bank-statement lines requires 100 `mark_cleared` calls; `import_bank_csv` is unbounded and un-stoppable on close (`local.rs:197-200`).
- **After:**
  1. Accept optional `lines: Vec<LineParam>` directly on `books.draft_entry` (capped e.g. at 200 lines) so a complete balanced draft is created in 1 atomic `call.begun`/`call.closed` transaction with 1 `request_key` and 1 access-log fsync.
  2. Add `books.mark_cleared_batch { items: [{ entry_id, line_index, cleared }] }` (capped e.g. at 500 items, rehearsed whole before journaling, all-or-nothing, `books:write`, `request_key` required).
  3. Make `books.import_bank_csv` honor `hurry_flag()` between rehearsal and first write (and cap max rows per call, e.g., 2,000 rows, closing the `local.rs` INVARIANT 10 close-bound exception).
- **Overhead / RTTs:** Reduces manual entry creation from 5-10 RTTs to 1 RTT (draft) + 2 RTTs (preview/confirm); reduces 100-line reconciliation clearing from 100 RTTs to 1 RTT (~50-100x reduction in fsyncs and token overhead).
- **Complexity:** Medium (~300 LOC).
- **Compatibility:** Fully additive; single-item `add_line` and `mark_cleared` remain unchanged.
- **Acceptance criteria:**
  - Batch tools rehearse all items before first journal write; a single invalid item journals zero lines (`WB-format-10`).
  - `text_fields::TABLE` exhaustively classifies all new batch fields (enforced by existing unit test).
  - Never mixes `Write` and `Post` actions in one unconfirmed call.
- **Formal verification criteria:**
  - Proptest in `ledger-cli/tests/call_transactions.rs`: a batch `draft_entry` with `N` lines produces the exact same `Ledger` state and `preview` digest as `draft_entry` + `N × add_line`, and rolls back completely on failure at line `k`.

#### Control 9: Preview TTL, Convention-Seq Binding, and `books.show` Hygiene (P3)
- **Before:**
  1. Preview digests have no TTL (a stale-in-time preview stays valid indefinitely if `head_seq`/`settings_seq` didn't change).
  2. `books.post_entry`'s preview payload does not include the conventions/approval-rules seq.
  3. `books.show` is `books:read` and lets remote web assistants hijack the local desktop GUI.
- **After:**
  1. Include `conventions_seq` in `books.post_entry` preview payload.
  2. Optionally bind previews to a coarse server-issued timestamp bucket or bounded preview cache (e.g., 15 min TTL) returning `stale_preview` after expiry.
  3. Disable `books.show` on `Via::Remote` (or require a GUI preference "Allow web assistants to navigate this window", default off), since a remote cloud assistant should not drive local window navigation unasked.
- **Overhead / RTTs:** 0 RTTs.
- **Complexity:** Low (~60 LOC).
- **Compatibility:** Fully backward-compatible for normal interactive flows (<15 min between preview and confirm).
- **Acceptance criteria:**
  - A preview older than TTL returns `stale_preview`.
  - A remote call to `books.show` is refused when remote navigation is disabled, leaving `ops/show.jsonl` untouched.
- **Formal verification criteria:**
  - Unit tests in `tools/entries.rs` and `local/remote/tests.rs` asserting preview expiry and remote `books.show` isolation.

#### Control 10: TIN Probe Throttling & Indexed `access_log` Reader (P3)
- **Before:** `tin_files::refuse` bounds each refused file to 2 vault candidates (`PROBE_BOUND = 2`), but local/`--http` callers have no rate limit on repeated `TIN_PROBE`/`TIN_HELD` refusals. Meanwhile `books.access_log` reads and re-verifies the entire `access.jsonl` file on every call (`tools/access.rs:80`).
- **After:**
  1. Add a per-token sliding-window limiter specifically on `TIN_PROBE` / `TIN_HELD` / `TIN_IN_TEXT` refusals (e.g., max 10/hour per token, returning `rate_limited` before opening the vault), raising practical brute-force cost from hours to decades.
  2. Cache verified `access.jsonl` byte offset / chain head in `AccessLog` so `books.access_log` verifies incrementally from the cached verified head instead of O(N) full-file hashing on every page, while `books.verify` / `books.audit` continue full-chain verification from genesis.
- **Overhead / RTTs:** 0 extra RTTs; reduces `books.access_log` latency from O(N) to O(page).
- **Complexity:** Low-Medium (~180 LOC).
- **Compatibility:** Fully backward-compatible.
- **Acceptance criteria:**
  - 11th `TIN_PROBE` refusal within an hour from one token is rejected without opening `vault/`.
  - `books.access_log` still detects a tampered line (if file size/mtime/inode changed unexpectedly) and `books.verify` always verifies from genesis.
- **Formal verification criteria:**
  - Unit tests in `tin_files.rs` and `ledger-store/src/access.rs` proving zero vault opens once throttled and chain-tamper detection parity between incremental and full reads.

---

## 9. Evidence Index & Analysis Limits

### 9.1 Primary Source & Test Evidence Cited
- **Authorization, scopes & sessions:** [scopes.rs](../crates/ledger-mcp/src/scopes.rs#L1-L466), [access.rs](../crates/ledger-mcp/src/access.rs#L1-L252), [server.rs](../crates/ledger-mcp/src/server.rs#L1844-L2386), [sessions.rs](../crates/ledger-mcp/src/sessions.rs#L1-L224), [auth.rs](../crates/ledger-store/src/auth.rs#L1-L656), [ledger-store/access.rs](../crates/ledger-store/src/access.rs#L1-L650).
- **Previews, confirmations, guards & next steps:** [tools/helpers.rs](../crates/ledger-mcp/src/tools/helpers.rs#L822-L911), [guards.rs](../crates/ledger-mcp/src/guards.rs#L1-L180), [next_steps.rs](../crates/ledger-mcp/src/next_steps.rs#L103-L157), [tools/entries.rs](../crates/ledger-mcp/src/tools/entries.rs#L336-L577), [tools/drafts.rs](../crates/ledger-mcp/src/tools/drafts.rs#L187-L275).
- **Call transactions & retries:** [calls.rs](../crates/ledger-mcp/src/calls.rs#L1-L493), [ledger-store/calls.rs](../crates/ledger-store/src/calls.rs#L1-L300), [docs/spec/claims/format.md](spec/claims/format.md#L223-L384).
- **Channels, remote OAuth, admin, lease, bridge & CLI token defaults:** [local.rs](../crates/ledger-mcp/src/local.rs#L2850-L3646), [local/remote/mod.rs](../crates/ledger-mcp/src/local/remote/mod.rs#L1-L2639), [local/remote/http.rs](../crates/ledger-mcp/src/local/remote/http.rs#L1-L642), [admin.rs](../crates/ledger-mcp/src/admin.rs#L78-L323), [commands.rs](../crates/ledger-host/src/commands.rs#L2136-L2188), [tokens.rs](../crates/ledger-host/src/tokens.rs#L1-L239), [bridge.rs](../crates/ledger-host/src/bridge.rs#L1-L83), [lease.rs](../crates/ledger-host/src/lease.rs#L1-L145), [extension.rs](../crates/ledger-host/src/extension.rs#L230-L243), [ledger-cli/src/main.rs](../crates/ledger-cli/src/main.rs#L275-L283).
- **Policies, approvals, audit & privacy:** [ledger-core/settings.rs](../crates/ledger-core/src/settings.rs#L192-L510), [ledger-core/conventions.rs](../crates/ledger-core/src/conventions.rs#L385-L435), [ledger-core/ledger.rs](../crates/ledger-core/src/ledger.rs#L9240-L9298), [ledger-store/store.rs](../crates/ledger-store/src/store.rs#L1655-L1760), [ledger-store/audit.rs](../crates/ledger-store/src/audit.rs#L1-L85), [text_fields.rs](../crates/ledger-mcp/src/text_fields.rs#L1-L138), [tin_files.rs](../crates/ledger-mcp/src/tin_files.rs#L1-L280), [tools/reports.rs](../crates/ledger-mcp/src/tools/reports.rs#L1182-L1370), [tools/audit.rs](../crates/ledger-mcp/src/tools/audit.rs#L372-L730), [ops.rs](../crates/ledger-store/src/ops.rs#L1-L60).
- **Specs & formal proofs:** [docs/mcp-interface.md](mcp-interface.md), [docs/spec/claims/remote.md](spec/claims/remote.md), [docs/spec/claims/app.md](spec/claims/app.md), [docs/spec/claims/assistants.md](spec/claims/assistants.md), [docs/verification.md](verification.md), [deploy/README.md](../deploy/README.md).
- **Existing test suites verified in source:** `crates/ledger-mcp/src/scopes.rs` (unit tests), `crates/ledger-mcp/src/local/remote/tests.rs`, `crates/ledger-mcp/src/tin_files.rs` (unit tests), `crates/ledger-store/src/auth.rs` & `access.rs` (unit tests), `crates/ledger-cli/tests/{local_server.rs, drafts.rs, call_transactions.rs, spec_kept.rs, spec_mcp.rs, tin_files.rs, tin_in_text.rs, two_user.rs, format_upgrade.rs, audit.rs}`.

### 9.2 Analysis Limits
1. **Static source-only analysis:** Per brief, no builds (`cargo test`, `just check`, `just prove`) and no live MCP or relay experiments were run; test coverage citations reflect tests present in source at `e9bd65b9a`, not live test execution in this session.
2. **External `bookspec` repository:** Lean proof files (`Bookspec/Calls.lean`, `Bookspec/Ledger.lean`) are pinned externally via `verify/lean/lakefile.toml` and were not fetched; formal proof coverage is cited from `docs/verification.md` and `docs/spec/claims/format.md`.
3. **Relay crate (`crates/relay`):** Relay-side TLS/ACME/DNS/mux internals were out of deep-dive scope beyond the `WB-remote-1` PROXY v2 + `proxy_secret` boundary verified in `crates/ledger-mcp/src/local/remote/`.
4. **Windows DACL / named-pipe enforcement:** Peer-ownership checks on Windows (`winsec.rs`, `ipc.rs`) were inspected by source references only; Linux `SO_PEERCRED` is the primary verified path.
