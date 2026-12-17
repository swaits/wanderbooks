# Wanderbooks MCP Workflows: Static Analysis, Traces, and Ergonomics Proposals

> **Status & Method:** Static analysis ONLY, derived directly from the `wanderbooks` source tree (`crates/ledger-mcp/src/**`, `crates/ledger-package/src/attention.rs`, `crates/ledger-core/src/audit.rs`, `crates/ledger-store/src/audit.rs`), the MCP interface specification (`docs/mcp-interface.md`), the compiled handbook (`crates/ledger-mcp/handbook/*.md`), the server connect text and MCP prompts (`crates/ledger-mcp/src/handbook.rs`, `crates/ledger-mcp/src/opening.rs`, `crates/ledger-mcp/prompts/*.md`, `crates/ledger-mcp/src/next_steps.rs`), and the test suite (`crates/ledger-cli/tests/agent_evals/*.json`, `mcp_journeys.rs`, `agent_surface.rs`, `spec_mcp.rs`, `oracle_mcp.rs`).
>
> **No Code Mode, no live MCP apps/books, no builds, no real data, and no live telemetry.** Every tool-call count, round count, and formula below is a reproducible static estimate from the code and contracts as checked out at base commit `e9bd65b9a`.

---

**Using preview 0.1.2?** The cost estimates and missing features below
describe an older revision. For current instructions, see the
[practice guide](practice.md), [bank and card imports](../crates/ledger-mcp/handbook/files-in-out.md)
and [member reimbursements](../crates/ledger-mcp/handbook/evidence-and-receipts.md).

**Update since the review.** The onboarding guidance in D1 is fixed.
`books.start` and the `onboard` prompt now ask for approval before
`books.set_setting` saves the proposed values. The tool still saves immediately.

The [engineering review](mcp-efficiency.md) sets the recommended order.
The P-numbered scenarios here model more aggressive alternatives. They
are sensitivity estimates, not a combined implementation plan. In particular,
keep global preview invalidation until the complete set of dependencies
is proved. Grouping human review into one sitting must preserve a distinct,
authorized decision for every item. Worst-case rows describe specified
stress cases. Without bounds on ledger growth, retries or refusal, there
is no finite maximum. Rounds count tool-producing turns and exclude a
final narrative reply.

## 1. Surface Census, Counting Model, and Architectural Constraints

### 1.1 Exact MCP Surface Census (100% Verified from Source)

| Surface Category | Exact Count | Source Reference |
|---|---:|---|
| **Registered MCP tools** | **140** | `crates/ledger-mcp/src/scopes.rs:59-214`, `crates/ledger-mcp/src/server.rs:642-670`, `crates/ledger-cli/tests/mcp_journeys.rs:128` |
| — `books:read` (`R`, `read_only_hint = true`) | **53** | `crates/ledger-mcp/src/scopes.rs:51,59-214` |
| — `books:admin` read-only (`books.access_log`) | **1** | `crates/ledger-mcp/src/scopes.rs:189,308-314` (total `read_only_hint = true`: **54**) |
| — `books:write` (`W`, always write) | **50** | `crates/ledger-mcp/src/scopes.rs:52,59-214` |
| — `PostWhenConfirmed` (`C`: `write` preview, `post` confirm) | **15** | `crates/ledger-mcp/src/scopes.rs:39-41,55,59-214` |
| — `books:post` (`P`, posts/mutates immediately, no preview) | **15** | `crates/ledger-mcp/src/scopes.rs:53,59-214` |
| — `books:admin` non-read-only (`A`: `vendor_1099`, `get_w9`, `export_cpa_package`, `back_up_now`) | **4** | `crates/ledger-mcp/src/scopes.rs:118,157,188,191` |
| — Conditional scope (`set_setting`: `Post`/`Admin`; `set_convention`: `Write`/`Post`) | **2** | `crates/ledger-mcp/src/scopes.rs:42-47,63,66,232-254` |
| — Write-transaction tools requiring `request_key` (86 non-RO minus 3 `READS_THAT_SEAL`) | **83** | `crates/ledger-mcp/src/calls.rs:89-99,153-181` |
| **MCP prompts** | **6** | `crates/ledger-mcp/src/tools/prompts.rs:52-102` (`onboard`, `reconcile`, `month_end_close`, `cpa_handoff`, `annual_compliance`, `audit`) |
| **Listed MCP resources** | **33** | `crates/ledger-mcp/src/server.rs:1288-1364` (9 static + 24 `books://handbook/{id}`) |
| **Advertised resource templates** | **5** | `crates/ledger-mcp/src/server.rs:1368-1408` (+ `books://attachments/{id}/page/{n}` and `books://receipts/{id}` handled at `server.rs:1786-1836`) |
| **Structured refusal guards** | **11** | `crates/ledger-mcp/src/guards.rs:21-62` |
| **Needs-attention detector kinds** | **39** | `crates/ledger-package/src/attention.rs:301-1880` |
| **Automated `books.audit` checks** | **27** | `crates/ledger-core/src/audit.rs:155-235` (17) + `crates/ledger-store/src/audit.rs:88-133` (10) |
| **Tools decorated with `FIRST_TOOLS` lead** | **8** | `crates/ledger-mcp/src/handbook.rs:49-58` |
| **Tools with `meta = always_load()`** | **1** | `crates/ledger-mcp/src/tools/kept.rs:1376` (`books.start`) |

### 1.2 Reproducible Counting Rules (Static Estimates, Not Live Telemetry)

Every workflow table separates five orthogonal cost dimensions so gains on one axis never mask regressions on another:

1. **MCP Tool Calls (`Tools`)**: Total `tools/call` invocations (plus any `prompts/get` or `resources/read` explicitly annotated as `+P` or `+R`). Does **not** include the one-time JSON-RPC `initialize` / `notifications/initialized` / `tools/list` session handshake (counted separately in W1).
2. **Parallel Read Batches (`ParReads`)**: Number of turns in which 2+ independent `read_only_hint = true` tool calls (or non-mutating previews) can be dispatched concurrently by the MCP client in a single inference round.
   - *Backend caveat*: `BooksServer::lock()` (`crates/ledger-mcp/src/server.rs:1053-1099`) acquires `SharedStore::store: tokio::sync::Mutex<Option<Store>>` on a `spawn_blocking` thread, so parallel reads still execute serially inside the Rust server, **but** they collapse `k` LLM inference rounds into **1** round.
3. **Sequential LLM Inference Rounds (`Rounds`)**: Minimum model turns required from start to finish, forced by:
   - **Data dependencies** (e.g., `books.draft_entry` -> returns `entry_id` -> `books.add_line` -> `books.post_entry` preview -> returns `preview` digest -> `books.post_entry` confirm);
   - **CLI / shell handoffs** (e.g., `sha256sum` -> `books.begin_upload` -> returns `command` -> `wanderbooks upload` -> filing tool);
   - **Human gates** (presenting a preview, asking a missing business fact, receiving approval).
   - *Write serialization assumption*: Two independent mutating calls *without* data dependency (e.g., two `books.add_line` calls once `entry_id` is known, or `M` `books.mark_cleared` calls once line indices are known) can theoretically be emitted in one client turn because `SharedStore::write_turn` (`server.rs:254-256`, `calls.rs:19-27`) serializes them server-side. However, because `add_line` appends in arrival order (affecting `line_index`) and write failures can partially commit across separate calls, **Minimum** assumes client-parallel batching of independent writes where safe; **Typical** assumes conservative sequential or small-batch writes matching standard MCP harnesses and `agent_evals/*.json`; **Worst-case** includes retries, missing metadata/receipts, `stale_preview` re-previews, and fallback loops.
4. **CLI / Shell Steps (`CLI`)**: Out-of-band commands required by D-46 (`files.rs:1-33,176-249`): `sha256sum` + `stat` (pre-upload), `wanderbooks upload` (file ingress), `wanderbooks download` (file egress), and `wanderbooks books upgrade` (owner-only format upgrade). Remote/web chat clients without a local shell **cannot execute these** without human intervention.
5. **Human Steps (`Human`)**: Explicit user turns required for business input, source-document supply, or confirmation of previews/postings/decisions. **Preservation rule:** Proposals NEVER remove or weaken a human confirmation or approval boundary.

### 1.3 Cross-Cutting Mechanics Driving Workflow Friction

1. **Write-Transaction `request_key` & Serialization (`crates/ledger-mcp/src/calls.rs:12-45, 322-376`)**: All 83 write tools require a caller-generated `request_key` (8–128 chars) on every non-preview call, and execute strictly one at a time under `write_turn`. While a call has written a journal line and not yet closed, reads wait (`server.rs:1060-1078`).
2. **Asymmetric `Preview` Digest Invalidation (`crates/ledger-mcp/src/tools/helpers.rs:822-910` vs `entries.rs:432-448` vs `drafts.rs:219-230`)**:
   - `books.post_entry` and `books.discard_draft` hash **only the target draft's canonical state + `settings_seq`**. Unrelated posts by other sessions (or confirming Draft #1 before Draft #2) do **not** invalidate Draft #2's preview.
   - **All 13 other `PostWhenConfirmed` tools** (`reverse_entry`, `run_schedules`, `dispose_asset`, `close_period`, `reconcile`, `purge_tin`, `create_invoice`, `create_bill`, `receive_payment`, `pay_bill`, `write_off_invoice`, `consolidate_duplicates`, `audit`) use `Preview::operation` (`helpers.rs:854-865`), which hashes **`head_seq`**. Therefore, **confirming item #1 immediately invalidates previews #2..N with `stale_preview`**, forcing a strict `preview -> human confirm -> confirm` cycle **one item at a time** (or re-previewing after every single confirm).
3. **D-46 File Ingress/Egress Dance (`crates/ledger-mcp/src/tools/files.rs:41-64,176-331`)**: Five legacy inline arguments (`content_base64`, `sha256` outside `begin_upload`/`find_attachment`, `csv_text`, `w9_content_base64`, `w9_sha256`) are hard-refused before dispatch. Every new file ingress requires **4 steps** (`sha256sum`/size -> `books.begin_upload` -> `wanderbooks upload` -> filing tool) and **3 inference rounds** (2 if `existing_attachment_id` deduplicates). Every file egress (`export`, `export_cpa_package`, `asset_labels`, `vendor_1099(csv=true)`, `get_w9`, `document(pdf=true)`, `workpaper`, `get_receipt(view=page_image|bytes)`) returns a `wanderbooks download` CLI command valid for 15 minutes.
4. **Draft line changes at the baseline.** The baseline had no general `remove_line` or `edit_line`. Changing an offset account required discarding the draft (preview and confirm) and re-drafting it (`draft_entry` and `L` calls to `add_line`). In 0.1.2, use `books.set_draft_line_account` to change an account and `books.preview_entry` to review the change.
5. **Instruction / Prompt / Code Drifts Discovered by Static Analysis**:

| # | Location | Stated Behavior | Actual Source Behavior | Impact |
|---|---|---|---|---|
| **D1** | `crates/ledger-mcp/prompts/onboard.md:4` | "record them with `books.set_setting`; each call is previewed, then confirmed." | `books.set_setting` (`tools/kept.rs:1402-1445`, `scopes.rs:63`) has **no `confirmed`/`preview`**; it commits immediately. | Agents pass unknown `confirmed` or expect a preview step that does not exist. |
| **D2** | `crates/ledger-mcp/prompts/month_end_close.md:6` & `annual_compliance.md:6` | "`books.run_schedules`, `books.run_recurring` and `books.run_depreciation`, each previewed first." | Only `books.run_schedules` (`scopes.rs:104`, `tools/schedules.rs:191-216`) previews. `books.run_recurring` (`tools/schedules.rs:310-353`) and `books.run_depreciation` (`tools/assets.rs:767-850`) have **no `confirmed` parameter** and execute immediately (`Scope::Post`). | Calling `run_depreciation` expecting a preview immediately posts depreciation entries without human sign-off. |
| **D3** | `crates/ledger-mcp/src/handbook.rs:331-332` (`connect_text`) & `handbook/evidence-and-receipts.md:7` | "Invoice, bill, payment and payroll tools post at once, unchecked: attach their evidence right after." | `create_invoice`, `create_bill`, `receive_payment`, `pay_bill` were upgraded in P4b S4.4 to `PostWhenConfirmed` (`scopes.rs:164-167`, `documents.rs:446-660`, `settlements.rs:306-373`), and `create_bill` requires `upload_id`/`existing_attachment_id` under `documents_v2`! Only `run_payroll` & `remit_payroll_taxes` still post at once unchecked. | Connect text misleads agents on every session about AR/AP confirmation behavior. |
| **D4** | `docs/mcp-interface.md:861-868` | Lists 10 guard codes in `guards.rs`. | `crates/ledger-mcp/src/guards.rs:45,50-62` defines **11** guard codes (adds `audit_required` -> `books.audit`). | Spec omits the CPA-package / period-attestation audit guard. |
| **D5** | `crates/ledger-mcp/src/tools/kept.rs:1326-1359` | `books.start` `truncated` field lists cut counts for `conventions`, `open_items`, `settings_summary`, `projects`. | `needs_attention.items` is capped at 12 (and popped down to 4 under `START_MAX = 8192` bytes) and `drafts.awaiting_evidence` at 10 (popped down to 3) **without adding them to `truncated`**, and no standalone `books.needs_attention` tool exists. | Agents can miss attention items silently when a book has >12 (or >4 under budget) items. |

---

## 2. End-to-End Workflow Traces (W1–W14)

### W1. Initialization & Orientation

- **Scope:** (a) Routine session orientation on active books; (b) First-time onboarding of new books (`state: "needs_onboarding"`): company settings, chart of accounts, control roles, payment instruments, parties/members, evidence & party policies, opening balances, backup folder, viewer offer.
- **Source refs:** `opening.rs:20-51`, `handbook.rs:49-71,281-366`, `tools/kept.rs:1050-1445`, `tools/chart.rs:56-184,330-420`, `tools/settings.rs:9-114`, `tools/instruments.rs:332-425`, `tools/backup.rs:110-120`, `prompts/onboard.md`, `agent_evals/onboarding_to_first_post.json`, `mcp_journeys.rs:106-165,1499-1565`, `agent_surface.rs:397-463`.
- **Exact existing tools & prompts:**
  - *Session orientation:* `books.start`, `books.handbook`, `books.chart`, `books.settings`, `books.conventions`, `books.open_items`, `books.projects`, `books.roles`, `books.instruments`, `books.backup` (or resources `books://start`, `books://chart`, `books://settings`, `books://conventions`, `books://handbook/{id}`).
  - *Onboarding writes:* prompt `onboard`, `books.set_setting`, `books.chart_template`, `books.begin_upload` + `books.import_chart_csv` (or `N × books.add_account`), `books.assign_role`, `books.add_instrument`, `books.add_party`/`books.add_vendor`/`books.add_customer`, `books.set_convention`, `books.draft_entry` + `K × books.add_line` + `books.post_entry` (preview & confirm), `books.trial_balance`, `books.show`.
- **Needed inputs & dependencies:**
  - Session handshake (`initialize`, `notifications/initialized`, `tools/list`) precedes first tool call.
  - `books.start` is always first (`meta = always_load()`, `FIRST_TOOLS` lead). If `format_upgrade` is present (`kept.rs:1278-1283`), **all 83 write tools are blocked** (`format_upgrade_pending`) until the human runs `wanderbooks books upgrade ID` or upgrades in the desktop app with the owner passphrase.
  - During onboarding, `books.chart_template` returns raw CSV text in JSON (`chart.rs:179-183`), **but** `books.import_chart_csv` only accepts `upload_id` (`chart.rs:381-386`, `files.rs:41-64`). Applying Wanderbooks' own template therefore forces writing CSV to disk -> `sha256sum` -> `books.begin_upload(purpose="import")` -> `wanderbooks upload` -> `books.import_chart_csv` -> `books.set_setting`.
  - Opening balance entry depends on chart creation (`draft_entry` -> `K` accounts via `add_line` -> `post_entry` preview -> human verify -> `post_entry` confirm -> `trial_balance`).

#### Real Current Trace vs Proposed Trace (W1b: Onboarding a 2-Member LLC with Starter Chart + 8 Opening-Balance Accounts)

- **Current trace:**
  1. `books.start(focus="onboarding")` + `prompts/get(onboard)` [R1] -> sees `state: "needs_onboarding"`.
  2. Ask human company facts (name, entity type, owners, FY start, timezone, receipt/party policies, opening balances, backup folder) [H1].
  3. Parallel: `books.chart_template(entity_type="partnership", owners=[...])`, `books.handbook(section="entries")`, `books.handbook(section="evidence-and-receipts")` [R2].
  4. Present proposed chart & settings to human; human approves [H2].
  5. Write template CSV to temp file + `sha256sum` [CLI1]; call `books.begin_upload(purpose="import")` [R3]; run `wanderbooks upload` [CLI2]; call `books.import_chart_csv(upload_id)` [R4].
  6. `books.set_setting(changes=[company.*, books.*, policy.*])` + `books.add_instrument` ×2 (bank, card) + `books.add_party` ×2 (members) [R5].
  7. `books.draft_entry(date, description="Opening balances", no_party_reason="opening balance")` [R6] -> returns `entry_id`.
  8. `8 × books.add_line(entry_id, ...)` [R7–R14, or 1 parallel batch if client batches writes].
  9. `books.post_entry(entry_id)` (preview) [R15] -> show preview to human; human confirms [H3].
  10. `books.post_entry(entry_id, confirmed=true, preview=digest)` [R16].
  11. Parallel: `books.trial_balance()`, `books.show(report="trial_balance")`, `books.backup()` [R17].
- **Proposed trace (with P1 atomic multi-line draft + P5 `books.apply_chart_template`):**
  1. `books.start(focus="onboarding")` + `prompts/get(onboard)` [R1].
  2. Ask human facts + opening balances [H1].
  3. Parallel: `books.chart_template(...)` + `books.handbook(section="entries")` [R2]; human approves chart [H2].
  4. Parallel/sequential setup: `books.apply_chart_template(entity_type, owners, adjustments)` + `books.set_setting(...)` + `2 × books.add_instrument` + `2 × books.add_party` [R3] (0 CLI steps!).
  5. `books.draft_entry(..., lines=[8 lines], return_preview=true)` [R4] -> returns `entry_id` + `preview` digest in 1 call; human confirms [H3].
  6. `books.post_entry(entry_id, confirmed=true, preview=digest)` [R5].
  7. Parallel: `books.trial_balance()`, `books.show(report="trial_balance")`, `books.backup()` [R6].

#### Reproducible Counts & Formulas (W1)

Let `A` = accounts added manually (if no CSV), `K` = opening-balance lines, `I` = instruments, `M` = members/parties, `T` = truncated `books.start` follow-up reads (`0..4`).

| Scenario | Metric | Current (Formula / Count) | Proposed (P1 + P5) |
|---|---|---:|---:|
| **Min (W1a: active-book session orientation, no truncation)** | Tools / ParReads / Rounds / CLI / Human | `1` (`books.start`) / `0` / `1` / `0` / `0` | `1` / `0` / `1` / `0` / `0` |
| **Typical (W1a: orientation w/ chart + 1 handbook + 1 truncated list)** | Tools / ParReads / Rounds / CLI / Human | `4` / `1` (3 reads) / `2` / `0` / `0` | `4` / `1` / `2` / `0` / `0` |
| **Typical (W1b: 2-member LLC onboarding, template CSV, `K=8`, `I=2`, `M=2`)** | Tools / ParReads / Rounds / CLI / Human | `22 + 1P` (`11 + K + I + M` = 23) / `2` / `12–17` / `2` / `3` | `12 + 1P` (`9 + I + M` = 13) / `2` / `6` / `0` / `3` |
| **Worst (W1b: remote client w/o shell adding `A=35` accounts + `K=15` lines + `I=4` + `M=4` + format upgrade block)** | Tools / ParReads / Rounds / CLI / Human | `10 + A + K + I + M = 68 + 1P` / `2` / `60+` / `1` (owner upgrade) / `4` | `10 + I + M = 18 + 1P` / `2` / `7` / `1` (owner upgrade) / `4` |

- **Unsupported steps (honest limits):**
  - **No in-protocol format upgrade**: `format_upgrade_pending` blocks all writes until owner runs `wanderbooks books upgrade ID` or desktop app with passphrase (`handbook/format-upgrade.md:10`). Intentional security boundary.
  - **Remote/web agents cannot apply `chart_template` via `import_chart_csv`** because `import_chart_csv` requires `wanderbooks upload` CLI execution (`tools/chart.rs:386`, `tools/files.rs:254-331`).
  - **No `books.set_setting` preview** despite `prompts/onboard.md:4` claiming it previews.

---

### W2. Ordinary Expenses and Income

- **Scope:** Recording day-to-day cash/card expenses, revenue, multi-line splits, foreign-currency lines, template-based entries (`books.draft_from_template`), platform payout gross-ups (`books.record_payout`), member-paid expenses and reimbursements (`books.set_entry_settles`), with party/instrument/project tagging, receipt compliance, optional approval rules, preview-confirm, and viewer/digest handoff.
- **Source refs:** `tools/entries.rs:167-510`, `tools/kept.rs:1749-1858`, `tools/payouts.rs:8-99`, `tools/attachments.rs:85-141`, `tools/evidence.rs:179-203`, `tools/parties.rs:309-340,1501-1550`, `tools/instruments.rs:427-460`, `tools/reports.rs:416-620,780-944`, `handbook/entries.md`, `handbook/revenue-and-payouts.md`, `agent_evals/receipt_backed_post.json`, `mcp_journeys.rs:166-249,2004-2110`.
- **Exact existing tools:** `books.chart`, `books.parties`, `books.instruments`, `books.projects`, `books.conventions`, `books.add_account`, `books.add_party`/`books.add_vendor`/`books.add_customer`, `books.set_fx_rate`, `books.draft_entry`, `books.add_line`, `books.draft_from_template`, `books.record_payout`, `books.set_entry_party`, `books.set_entry_vendor`, `books.set_entry_instrument`, `books.set_entry_settles`, `books.begin_upload`, `books.attach_receipt`, `books.link_receipt`, `books.preview_entry`, `books.approve_entry`, `books.post_entry`, `books.show`, `books.digest`.
- **Needed inputs & dependencies:**
  - Account codes (`books.chart`), party id/name (`books.parties`), optional instrument (`books.instruments`) and project (`books.projects`).
  - **Sequential chain for a manual `L`-line receipt-backed entry:**
    1. `books.draft_entry` (returns `entry_id`) — **cannot pass `lines` or `upload_id`**.
    2. `L × books.add_line(entry_id, ...)` — depends on `entry_id`.
    3. Receipt upload (`sha256sum` -> `books.begin_upload` -> `wanderbooks upload` -> `books.attach_receipt(entry_id, upload_id)`). Note: if you preview *before* attaching the receipt, attaching the receipt **changes the draft preview digest** (`entries.rs:440`), forcing a second `post_entry` preview!
    4. `books.post_entry(entry_id)` (or `books.preview_entry(entry_id)`) -> returns `preview` digest -> human approves.
    5. Optional: if `policy.approval_rules = enforce` and `approvals_missing` is non-empty, obtain approver consent -> `books.approve_entry(entry_id, approver)` -> **does not change `post_entry` preview digest** (`entries.rs:432-442` does not hash approvals) -> `books.post_entry(entry_id, confirmed=true, preview=digest)`.
    6. Post-commit contract (`handbook/contract.md:15-16`): `books.show(entry_id)` + `books.digest(since=...)`.
  - **Template shortcut (`books.draft_from_template`)** collapses `draft_entry + L×add_line` into 1 call, **but** lacks `instrument`, `class`/project, `upload_id`, and `return_preview` (`kept.rs:1759-1827`).
  - **Payout shortcut (`books.record_payout`)** collapses gross-up lines into 1 call, **but** lacks `party`, `instrument`, `upload_id`, and `return_preview` (`payouts.rs:18-98`) — under `parties = "require"`, requires an extra `books.set_entry_party` before posting!

#### Real Current Trace vs Proposed Trace (W2 Typical: Receipt-Backed 2-Line Expense with Known Account & Existing Party)

- **Current trace:**
  1. Parallel read (if chart/parties not yet cached in session): `books.chart()`, `books.parties()` [R1]; shell `sha256sum` + size on receipt [CLI1].
  2. Parallel: `books.draft_entry(date, description, party, instrument)` + `books.begin_upload(sha256, size, mime, name, purpose="receipt")` [R2].
  3. Shell: `wanderbooks upload ...` [CLI2]; `books.add_line(entry_id, dr)` + `books.add_line(entry_id, cr)` [R3].
  4. `books.attach_receipt(entry_id, upload_id)` [R4].
  5. `books.post_entry(entry_id)` (preview) [R5] -> show preview to human; human confirms [H1].
  6. `books.post_entry(entry_id, confirmed=true, preview=digest)` [R6].
  7. Parallel: `books.show(entry_id)`, `books.digest(since=...)` [R7].
- **Proposed trace (with P1 atomic `draft_entry(lines, upload_id, return_preview=true)`):**
  1. Parallel read (if uncached): `books.chart()`, `books.parties()` + shell `sha256sum` [R1, CLI1].
  2. `books.begin_upload(purpose="receipt")` [R2] -> shell `wanderbooks upload` [CLI2].
  3. `books.draft_entry(date, description, party, instrument, lines=[dr, cr], upload_id=..., return_preview=true)` [R3] -> creates balanced draft, attaches receipt, returns `entry_id` + full `post_entry` preview & digest in **1 call**! Show preview to human; human confirms [H1].
  4. `books.post_entry(entry_id, confirmed=true, preview=digest)` [R4].
  5. Parallel: `books.show(entry_id)`, `books.digest(since=...)` [R5].

#### Reproducible Counts & Formulas (W2)

Let `L` = entry lines (`≥ 2`), `E` = entries in a batch, `R_new` = 1 if receipt required & not yet uploaded (0 if exempt/under threshold).

| Scenario | Metric | Current (Formula / Count) | Proposed (P1 + P3) |
|---|---|---:|---:|
| **Min (under-threshold 2-line expense, chart/party known, skip show/digest)** | Tools / ParReads / Rounds / CLI / Human | `3 + L = 5` (`draft`, `2×add_line`, `preview`, `post`) / `0` / `4` / `0` / `1` | `2` (`draft+lines+preview`, `post`) / `0` / `2` / `0` / `1` |
| **Typical (2-line receipt-backed expense, chart/party fetched once, + `show` & `digest`)** | Tools / ParReads / Rounds / CLI / Human | `9 + L = 11` / `2` / `7` / `2` / `1` | `7` / `2` / `5` / `2` / `1` |
| **Typical (platform payout gross-up via `record_payout` w/ party + statement receipt + `show` + `digest`)** | Tools / ParReads / Rounds / CLI / Human | `8` (`begin_upload`, `record_payout`, `set_entry_party`, `attach_receipt`, `post`×2, `show`, `digest`) / `1` / `6` / `2` / `1` | `5` (`begin_upload`, `record_payout(+party+upload_id+preview)`, `post`, `show`, `digest`) / `1` / `4` / `2` / `1` |
| **Worst (6-line split FX expense, new vendor + new account + receipt + approval rule + `set_entry_settles` + previewed before receipt causing `stale_preview`)** | Tools / ParReads / Rounds / CLI / Human | `15 + L = 21` / `2` / `13–15` / `2` / `3` (confirm + approver + settle check) | `12` / `2` / `8` / `2` / `3` |

- **Unsupported steps (honest limits):**
  - **Baseline cost for changing a line.** This model charged two calls to discard the draft and `1 + L` calls to rebuild it. The 0.1.2 account change takes one call before a fresh preview.
  - **No batch `books.post_entries`**: confirming `E` drafts requires `E` separate `books.post_entry` calls (though `post_entry`'s entry-scoped digest allows confirming them in one turn without `stale_preview`!).

---

### W3. Receipt Ingestion, Matching, and Attachment

- **Scope:** Uploading a receipt or document under D-46, deduplicating by SHA-256, reading extracted text or page images, annotating metadata (`receipt_number`, payee, amount, date, instrument, `reimbursable_to`), matching to an existing posted or draft entry (or multiple subjects), replacing a wrong receipt without violating the evidence gate, and consolidating historical duplicates.
- **Source refs:** `tools/files.rs:113-331`, `tools/attachments.rs:85-570`, `tools/evidence.rs:37-360`, `server.rs:1786-1836`, `handbook/evidence-and-receipts.md`, `handbook/attachments.md`, `handbook/files-in-out.md`, `mcp_journeys.rs:539-673,3261-3428`.
- **Exact existing tools & resources:** `books.begin_upload`, `books.attach_receipt`, `books.file_document`, `books.link_receipt`, `books.link_attachment`, `books.unlink_receipt`, `books.unlink_attachment`, `books.withdraw_attachment`, `books.attachments`, `books.list_receipts`, `books.get_receipt`, `books.find_attachment`, `books.annotate_attachment`, `books.consolidate_duplicates`, `books.search_entries`, `books.list_drafts`, `books.get_entry`; resources `books://attachments/{id}` and `books://attachments/{id}/page/{n}`.
- **Needed inputs & dependencies:**
  - Pre-upload requires exact local file `sha256` and byte `size` (CLI `sha256sum` / `stat`), `mime_type`, `file_name`, `purpose` (`receipt` or `document`).
  - `books.begin_upload` checks active non-withdrawn attachments by SHA-256 first (`files.rs:277-301`); if found, returns `existing_attachment_id` (skipping `wanderbooks upload` -> jump straight to `books.link_receipt` or `books.link_attachment`).
  - **Reading scanned/image PDFs (`no OCR`, D-15):** `books.get_receipt` defaults to `view="meta"` (first 8 KiB extracted text + `pages` + `text_status`). If `text_status` is empty/failed, calling `books.get_receipt(view="page_image", page=1)` does **not** return image bytes — it returns a `wanderbooks download` CLI command (`attachments.rs:524-545`), forcing an extra CLI download + local image read! By contrast, MCP `resources/read` on `books://attachments/{id}/page/{n}` (`server.rs:1799-1823`) returns the PNG directly as `BlobResourceContents`.
  - **Matching to entries:** `books.search_entries` searches **posted entries only** (`entries.rs:664-707`), takes `account_id` (integer, not code), and has **no amount filter** (`SearchEntriesParams` has `account_id`, `date_from`, `date_to`, `text`, `limit`, `offset`), so matching an unlinked receipt by amount requires fetching candidate entries in a date window via `books.search_entries` + `books.list_drafts` (and `books.get_entry` if lines/party are needed).
  - **Replacing a receipt on a posted entry (`handbook/evidence-and-receipts.md:8`):** Order is strictly enforced — must attach/link replacement **first**, then `books.unlink_receipt` (with `reason`), else `ensure_receipt_not_required` refuses with `receipt_required` (`server.rs:1105-1144`).

#### Real Current Trace vs Proposed Trace (W3 Typical: Ingest 1 New PDF Receipt, Read Text, Match to Unattached Draft/Entry, Annotate)

- **Current trace:**
  1. Shell `sha256sum` + `stat` on local PDF [CLI1]; call `books.begin_upload(purpose="receipt")` [R1].
  2. Shell `wanderbooks upload ...` [CLI2]; call `books.attach_receipt(upload_id)` (unlinked initially if target entry unknown) [R2] -> returns `attachment_id`.
  3. Parallel: `books.get_receipt(attachment_id)` (reads first 8 KiB extracted text), `books.list_drafts()`, `books.search_entries(date_from=..., date_to=...)` [R3].
  4. Parallel (once matched to `entry_id`): `books.link_receipt(attachment_id, entry_id)` + `books.annotate_attachment(attachment_id, fields={payee, amount, date, ...})` [R4].
- **Proposed trace (with P6 rich `search_entries` amount/status filter + P11 remote upload URL / inline resource hint):**
  1. Shell `sha256sum` + `stat` [CLI1] (or direct pre-signed HTTPS upload for remote client); `books.begin_upload(purpose="receipt")` [R1].
  2. `wanderbooks upload` [CLI2]; `books.attach_receipt(upload_id)` [R2].
  3. `books.get_receipt(attachment_id)` [R3] -> extracts payee/amount/date -> 1 targeted `books.search_entries(status="all", amount=..., date_from=..., date_to=...)` [R4].
  4. `books.link_receipt(attachment_id, entry_id)` + `books.annotate_attachment(...)` [R5] (and when entry is already known, `books.attach_receipt(entry_id, upload_id, annotate={...})` collapses step 4 into step 2!).

#### Reproducible Counts & Formulas (W3)

Let `F` = receipts ingested, `P` = pages inspected on a scanned PDF (`P=0` if text extracted), `D` = duplicate groups consolidated.

| Scenario | Metric | Current (Formula / Count) | Proposed (P6 + P11) |
|---|---|---:|---:|
| **Min (already-stored file deduplicated by SHA-256, entry known)** | Tools / ParReads / Rounds / CLI / Human | `2` (`begin_upload` -> `existing_attachment_id`, `link_receipt`) / `0` / `2` / `1` (`sha256sum`) / `0` | `2` / `0` / `2` / `1` / `0` |
| **Typical (1 new text-PDF receipt ingested, matched to entry, annotated)** | Tools / ParReads / Rounds / CLI / Human | `6` / `1` / `4–5` / `2` / `0` (or `1` if ambiguous match) | `4–5` / `1` / `3–4` / `2` (or `0` remote URL) / `0–1` |
| **Typical (batch of `F=10` new receipts for known entries, annotated)** | Tools / ParReads / Rounds / CLI / Human | `3F = 30` (`begin_upload`, `attach_receipt`, `annotate`) / `0` / `12–30` / `20` (or 2 batched shell scripts) / `0` | `2F = 20` (with inline `annotate` on `attach_receipt`) / `0` / `3–4` / `2` batched shell / `0` |
| **Worst (scanned 3-page PDF, no text, matched across 15 entries, replaces wrong receipt on posted entry, plus duplicate consolidation)** | Tools / ParReads / Rounds / CLI / Human | `1 + 1 + 1(meta) + 3(page_image) + 1(search) + 15(get_entry) + 1(link) + 1(unlink) + 1(withdraw) + 1(annotate) + 2(consolidate_duplicates) = 28` / `2` / `10–12` / `5` (`sha256`, `upload`, `3×download`) / `2` (confirm match + consolidate) | `12 + 3R` (via `books://attachments/{id}/page/{n}` + amount filter on `search_entries`) / `2` / `6` / `2` / `2` |

- **Unsupported steps (honest limits):**
  - **No built-in OCR** (intentional: D-15; image-only PDFs return `text_status: "image_only"` and require multimodal page inspection).
  - **Remote/web agents cannot upload receipts** without a human running `wanderbooks upload` locally (no HTTP upload URL returned by `begin_upload`).
  - **No amount filter or draft inclusion on `books.search_entries`**, forcing broad date scans + `list_drafts`.
  - **Consolidating duplicates does not migrate annotations** from withdrawn duplicates (`handbook/evidence-and-receipts.md:12`).

---

### W4. Bank Import and Categorization

> **Available in 0.1.2.** Use `books.preview_bank_csv` for a read-only
> review with mapped columns, totals and possible duplicate matches.
> For a signed card column specify `positive_purchases`. Resolve flags and
> review every page before calling `books.import_bank_csv` with the current
> `preview_digest`. Use `books.set_draft_line_account` to correct an
> account in place and preview the changed draft again. These tools
> address points 2, 3 (account changes) and 5 in the historical review below.

- **Scope:** Archiving a bank/credit-card CSV export (`import_source`), importing transactions as draft entries with categorization rules, resolving ambiguous slash dates (`date_order`) and TIN-masked bank descriptions, re-categorizing unmapped drafts (`default_offset_code`), deduplicating overlapping exports, tagging parties/instruments/projects, attaching receipts where required, and posting the batch.
- **Source refs:** `tools/entries.rs:709-880`, `tools/attachments.rs:143-204`, `tools/files.rs:78-83,254-331`, `tools/drafts.rs:114-256`, `handbook/files-in-out.md:10-12`, `handbook/attachments.md:6`, `mcp_journeys.rs:2514-2581`, `oracle_mcp.rs:3149-3216`.
- **Exact existing tools:** `books.chart`, `books.conventions`, `books.parties`, `books.instruments`, `books.begin_upload`, `books.file_document`, `books.import_bank_csv`, `books.list_drafts`, `books.get_entry`, `books.discard_draft`, `books.draft_entry`, `books.add_line`, `books.set_entry_party`, `books.set_entry_instrument`, `books.attach_receipt`, `books.set_draft_state`, `books.post_entry`, `books.digest`.
- **Needed inputs & dependencies — Major Friction Points Discovered in Source:**
  1. **Double-upload of the exact same CSV file!** `books.file_document` requires `purpose: "document"` (`files.rs:79`), whereas `books.import_bank_csv` requires `purpose: "import"` (`files.rs:81`). Because uploads are single-use (`files::filed(claim)`), obeying `handbook/attachments.md:6` ("File a bank export before importing it and pass `source_attachment_id`") requires **two `begin_upload` calls and two `wanderbooks upload` executions of the exact same CSV bytes**!
  2. **At the baseline there was no dry run or duplicate detection.** `import_bank_csv` immediately created `N` drafts all-or-none (`entries.rs:797-843`). It checked closed periods and missed rows already posted or drafted in a prior import.
  3. **The original workflow rebuilt each recategorized draft.** Discarding it (preview and confirm), calling `books.draft_entry` and adding two lines took five calls per row. The figures below use that historical cost.
  4. **No `party`, `instrument`, or `class` rules on `import_bank_csv`:** Every imported draft that survives must still be tagged with `books.set_entry_party` (mandatory under `parties = "require"`) and optionally `books.set_entry_instrument` (for card/debit 1099 exclusion).
  5. **The original reader assumed negative purchases.** This forced a separate conversion for card exports with positive purchases. In 0.1.2, map the original file and set `positive_purchases: true` for these cards.

#### Historical Baseline vs Proposal (W4 Typical: Monthly Bank CSV with `N=25` Rows, `U=5` Unmapped/Recategorized, `D=2` Overlap Duplicates, 10 Need Receipts, `parties="require"`)

- **Baseline at `e9bd65b9a`**
  1. Parallel reads: `books.chart()`, `books.conventions(kind="mapping")`, `books.parties()`, `books.instruments()` [R1] + shell `sha256sum` [CLI1].
  2. **First upload (archive):** `books.begin_upload(purpose="document")` [R2] -> `wanderbooks upload` [CLI2] -> `books.file_document(category="import_source")` [R3] -> `source_attachment_id`.
  3. **Second upload (import):** `books.begin_upload(purpose="import")` [R4] -> `wanderbooks upload` [CLI3] -> `books.import_bank_csv(upload_id, bank_account_code, default_offset_code, rules, source_attachment_id)` [R5] -> creates 25 drafts (no parties/instruments).
  4. Present unmapped (`U=5`) & duplicate (`D=2`) items to human; ask categorizations & missing receipts [H1].
  5. Discard `U+D = 7` drafts: `7 × books.discard_draft` (preview) [R6] -> human confirms discards [H2] -> `7 × books.discard_draft(confirmed=true)` [R7].
  6. Rebuild `U=5` recategorized drafts: `5 × books.draft_entry` (with `party` & `instrument`) [R8] -> `10 × books.add_line` [R9].
  7. Tag remaining `N - U - D = 18` imported drafts: `18 × books.set_entry_party` (+ up to `18 × books.set_entry_instrument` if debit/card) [R10].
  8. Mark 10 drafts awaiting receipts (`10 × books.set_draft_state(awaiting_evidence)`) [R11]; preview remaining 13 ready drafts (`13 × books.post_entry` preview) [R12] -> human approves batch [H3].
  9. Confirm 13 ready drafts (`13 × books.post_entry(confirmed=true, preview=...)`) [R13] (no `stale_preview` because `post_entry` digest is entry-scoped!).
  10. `books.digest(since=...)` [R14].
- **Proposed trace (with P1 in-place draft edit + P4 single-pass `import_bank_csv` w/ archive, preview, dedup, `party_rules`, `instrument` + P3 batch post):**
  1. Parallel reads: `books.chart()`, `books.conventions()`, `books.parties()`, `books.instruments()` + `sha256sum` [R1, CLI1].
  2. `books.begin_upload(purpose="import")` [R2] -> `wanderbooks upload` [CLI2] (uploaded ONCE!).
  3. `books.import_bank_csv(upload_id, ..., file_as_import_source=true, preview=true, party_rules=..., instrument=...)` [R3] -> returns parsed rows, rule matches, 2 duplicate flags, 5 unmapped rows — writes nothing yet!
  4. Show preview (2 duplicates to skip, 5 unmapped to categorize) to human; human gives 5 accounts & confirms [H1].
  5. `books.import_bank_csv(upload_id, ..., file_as_import_source=true, skip_rows=[2 dups], row_overrides=[5 accounts], party_rules=..., instrument=...)` [R4] -> archives source file AND creates 23 accurately categorized, party/instrument-tagged drafts in **1 call**!
  6. Mark 10 drafts `awaiting_evidence` + preview 13 ready drafts [R5] -> human approves posting [H2].
  7. Batch confirm 13 ready drafts (`books.post_entries` or 13× `post_entry`) [R6] -> `books.digest` [R7].

#### Reproducible Counts & Formulas (W4)

Let `N` = CSV rows, `U` = unmapped rows recategorized, `D` = duplicate rows discarded, `P_r` = rows ready to post (`N - D - W_e`), `W_e` = rows parked `awaiting_evidence`.

| Scenario | Metric | Current (Formula / Count) | Proposed (P1 + P3 + P4) |
|---|---|---:|---:|
| **Min (`N=5` clean rows, all rule-matched, `U=0, D=0`, `parties="off"`, under receipt threshold, skip `file_document`)** | Tools / ParReads / Rounds / CLI / Human | `2 + 2N + 1 = 13` (`begin_upload`, `import_bank_csv`, `5×preview`, `5×post`, `digest`) / `0` / `6` / `2` / `1` | `5` (`begin_upload`, `import(preview)`, `import`, `post_entries`, `digest`) / `0` / `5` / `2` / `1` |
| **Typical (`N=25, U=5, D=2, P_r=13, W_e=10`, `parties="require"`, archive source)** | Tools / ParReads / Rounds / CLI / Human | `9 + 2(U+D) + 3U + (N-U-D) + W_e + 2P_r + 1 = 93` / `1` / `14` / `3` / `3` | `9 + W_e + 1 = 20` (or `10` w/ batch draft-state) / `1` / `7` / `2` / `2` |
| **Worst (`N=100, U=30, D=10, P_r=60, W_e=30`, ambiguous `date_order` retry + `instrument` tags + `parties="require"`)** | Tools / ParReads / Rounds / CLI / Human | `10 + 2(40) + 3(30) + 2(60) + 30 + 2(60) + 1 = 451` / `1` / `20+` / `3` / `4` | `11 + 30 + 1 = 42` (or `12` w/ batch draft-state) / `1` / `8` / `2` / `3` |

- **Unsupported steps (honest limits):**
  - **No automated bank feeds / Plaid / OFX / QFX / QBO parsers** (out of scope per `docs/mcp-interface.md:2453`; CSV only: 3-col or 4-col Intuit layout).
  - **No sign-inversion option** for positive-charge credit-card CSVs.
  - **No duplicate detection** across overlapping bank CSV exports.
  - **No in-place editing of imported draft lines** (must discard + recreate).

---

### W5. Bank and Credit Card Reconciliation

- **Scope:** Reconciling each bank, cash, or credit-card account monthly against the institution's PDF statement: checking last reconciliation, uploading and filing the statement, recording opening/closing balances, marking every cleared ledger line, drafting any missing bank-side items (fees, interest, unrecorded charges), previewing `books.reconcile` until `difference == "0.00"`, confirming reconciliation, and showing/offering digest (plus voiding a mis-recorded statement or reconciliation if needed).
- **Source refs:** `tools/reconciliation.rs:78-458`, `prompts/reconcile.md`, `handbook/reconciliation.md`, `server.rs:851-897`, `agent_evals/reconciliation.json`, `mcp_journeys.rs:2514-2581`.
- **Exact existing tools & prompts:** prompt `reconcile`, `books.start`, `books.reconciliations`, `books.statements`, `books.begin_upload`, `books.file_document`, `books.record_statement`, `books.get_receipt` (reading statement text/pages), `books.reconcile` (preview & confirm), `books.mark_cleared`, `books.search_entries`, `books.get_entry`, `books.draft_entry` + `books.add_line` + `books.post_entry` (for unrecorded bank fees/interest), `books.void_reconciliation`, `books.void_statement`, `books.show`, `books.digest`.
- **Needed inputs & dependencies — Major Friction Points:**
  1. **`books.mark_cleared` is strictly 1 line per call (`reconciliation.rs:78-98`)!** Reconciling a checking account with `M=40` cleared transactions requires **40 separate `books.mark_cleared` calls** (40 `request_key`s, 40 journaled write transactions)!
  2. **Two-step statement registration:** Must call `books.file_document(category="statement")` -> returns `attachment_id` -> then `books.record_statement(attachment_id, account, period_start, period_end, opening_balance, closing_balance)`.
  3. **Global `head_seq` invalidation on multi-account reconciliation:** `books.reconcile` uses `Preview::operation` (`reconciliation.rs:270`), hashing `head_seq`. When reconciling 3 accounts (checking, savings, credit card) at month end, confirming account #1 **invalidates** the previews of accounts #2 and #3 (`stale_preview`), forcing sequential per-account human confirmation!
  4. **Finding `line_index`:** `books.reconcile` preview conveniently returns `uncleared_lines` with `(entry_id, line_index, date, description, side, amount)` (`reconciliation.rs:251-264`) — calling `books.reconcile` preview *before* `mark_cleared` avoids calling `books.search_entries` + `M × books.get_entry` just to discover `line_index`! (Good pattern already supported by the server, though not explicitly taught in `prompts/reconcile.md`.)

#### Real Current Trace vs Proposed Trace (W5 Typical: 1 Bank Account, `M=35` Cleared Lines, 1 Unrecorded Bank Fee)

- **Current trace:**
  1. Parallel: `books.start()`, `prompts/get(reconcile)`, `books.reconciliations(account)`, `books.statements(account)` [R1].
  2. Ask human for statement PDF + opening/closing balances [H1].
  3. Shell `sha256sum` [CLI1]; `books.begin_upload(purpose="document")` [R2]; shell `wanderbooks upload` [CLI2]; `books.file_document(category="statement")` [R3] -> `attachment_id`.
  4. `books.record_statement(attachment_id, account, period_start, period_end, opening_balance, closing_balance)` [R4].
  5. `books.reconcile(statement_attachment=attachment_id)` (initial preview to fetch `uncleared_lines` with `line_index`) + `books.get_receipt(attachment_id)` (to read statement lines) [R5].
  6. Notice 1 unrecorded $15 bank fee on statement -> `books.draft_entry` [R6] -> `2 × books.add_line` [R7] -> `books.post_entry` preview [R8] -> human confirms fee entry [H2] -> `books.post_entry(confirmed=true)` [R9].
  7. `35 × books.mark_cleared(entry_id, line_index, cleared=true)` [R10 — 35 tool calls; 1–4 rounds depending on client batching].
  8. `books.reconcile(statement_attachment=attachment_id)` (preview showing `difference: "0.00"`) [R11] -> show to human; human confirms [H3].
  9. `books.reconcile(statement_attachment=attachment_id, confirmed=true, preview=digest)` [R12].
  10. Parallel: `books.show(reconciliation=id)`, `books.digest(since=...)` [R13].
- **Proposed trace (with P1 atomic draft + P2 batch `mark_cleared(lines=[...])` + P3 account-scoped reconcile preview):**
  1. Parallel: `books.start()`, `prompts/get(reconcile)`, `books.reconciliations(account)`, `books.statements(account)` [R1].
  2. Human provides statement PDF [H1].
  3. `sha256sum` [CLI1] -> `books.begin_upload` [R2] -> `wanderbooks upload` [CLI2] -> `books.file_document(category="statement")` [R3] -> `books.record_statement(...)` [R4].
  4. Parallel: `books.reconcile(statement_attachment)` (initial uncleared list) + `books.get_receipt(attachment_id)` [R5].
  5. Draft missing bank fee in 1 call (`books.draft_entry(..., lines=[2], return_preview=true)`) [R6] -> human confirms fee [H2] -> `books.post_entry(confirmed=true)` [R7].
  6. **1 call:** `books.mark_cleared(lines=[35 items])` [R8].
  7. `books.reconcile(statement_attachment)` preview (`difference: "0.00"`) [R9] -> human confirms [H3] -> `books.reconcile(confirmed=true, preview=digest)` [R10].
  8. Parallel: `books.show(reconciliation=id)`, `books.digest(...)` [R11].

#### Reproducible Counts & Formulas (W5)

Let `A` = accounts reconciled, `M` = cleared lines per account, `U` = unrecorded bank-side entries drafted (`2` lines each).

| Scenario | Metric | Current (Formula / Count) | Proposed (P1 + P2 + P3) |
|---|---|---:|---:|
| **Min (`A=1`, `M=1` line, statement already filed, `U=0`, matching `agent_evals/reconciliation.json`)** | Tools / ParReads / Rounds / CLI / Human | `5` (`start`, `record_statement`, `mark_cleared`, `reconcile`×2) / `0` / `5` / `0` / `1` | `5` / `0` / `5` / `0` / `1` |
| **Typical (`A=1`, `M=35` lines, new PDF statement, `U=1` bank fee, + `show` + `digest`)** | Tools / ParReads / Rounds / CLI / Human | `12 + M + 5U = 52 + 1P` / `3` / `13–16` / `2` / `3` | `13 + 2U = 15 + 1P` / `3` / `11` / `2` / `3` |
| **Worst (`A=3` accounts: 2 banks + 1 CC, `M=50` each = 150 lines, `U=4` missing items, 1 mis-recorded statement voided & re-recorded)** | Tools / ParReads / Rounds / CLI / Human | `3(12 + 50) + 5(4) + 2(void+re-record) = 208 + 3P` / `6` / `35+` / `6` / `7` (3×confirm + missing items) | `3(13) + 2(4) + 2 = 49 + 3P` / `6` / `15` (all 3 reconciliations confirmed in 1 human turn via P3!) / `6` / `5` |

- **Unsupported steps (honest limits):**
  - **No automated bank statement PDF line parser** (agent must read extracted text via `books.get_receipt` or `page_image` if scanned and match lines in inference).
  - **No batch `books.mark_cleared`** today (`reconciliation.rs:78-98`).

---

### W6. Missing Receipts & Outstanding Issues

> **Since the baseline** — In 0.1.1, read `books.start` and pass
> `needs_attention.next_offset` back as `attention_offset` until no next
> offset remains. Counts cover the whole queue. After a change, start again
> at the first page. Each member liability account has one reminder for its
> unlinked expenses. Use `books.search_entries` with the account’s
> `account_id` and `unlinked_member_expenses: true` to review them.
> The estimates below describe the earlier interface at `e9bd65b9a`.

- **Scope:** Discovering all open operational/compliance issues (missing receipts on posted entries, drafts `building` or `awaiting_evidence`, open manual items, member-paid expenses awaiting `set_entry_settles`, uncategorized accounts, unreconciled accounts, failed PDF text extractions, overdue/unsent invoices, missing W-9s/1099 decisions), triaging with the human, parking drafts awaiting evidence, recording decisions/open items, and closing issues cleanly.
- **Source refs:** `crates/ledger-package/src/attention.rs:1-1941` (all 39 attention kinds), `tools/kept.rs:1055-1361,1571-1748`, `tools/drafts.rs:114-256`, `tools/reports.rs:780-944`, `tools/evidence.rs:179-203`, `agent_evals/draft_awaiting_a_receipt.json`, `handbook/drafts-and-reversals.md`, `handbook/settings-and-conventions.md`.
- **Exact existing tools:** `books.start`, `books.digest`, `books.list_drafts`, `books.set_draft_state`, `books.discard_draft`, `books.open_items`, `books.raise_item`, `books.resolve_item`, `books.record_decision`, `books.decisions`, `books.search_entries`, `books.get_entry`, `books.list_receipts`, `books.get_receipt`, `books.attach_receipt`, `books.set_entry_settles`, `books.set_entry_party`, `books.set_tax_category`, `books.documents`, `books.vendor_1099`.
- **Discovery limits at the baseline commit**
  1. `books.start` runs `ledger_package::attention::find()` (39 kinds), **but truncates `needs_attention.items` at 12** (and pops down to **4** under the 8 KB `START_MAX` budget at `kept.rs:1326-1328`) and truncates `drafts.awaiting_evidence` at 10 (popped down to **3** at `kept.rs:1329-1331`).
  2. **At the baseline commit there was no queue pagination.** When `needs_attention.counts` shows 25 total items across 9 kinds, `books.start` hides 13–21 of them. To reconstruct the hidden items, the agent must fan out across **6–9 different tools** (`books.list_drafts`, `books.digest(since="YYYY-01-01")`, `books.open_items`, `books.documents(kind="invoices")`, `books.documents(kind="bills")`, `books.vendor_1099`, `books.parties`, `books.list_assets`, `books.list_periods`) — **and even then**, three attention kinds (`member_paid`, `extraction_failed`, `invoice_never_sent` / `invoice_not_reminded` thresholds) have **no dedicated filter tool**!
  3. `books.digest` only scans entries posted since `since` (or `since_seq`) — missing receipts on entries *earlier* than `since` won't appear unless you pass `since="1900-01-01"` (which dumps the entire ledger's posted entries into context!).

#### Real Current Trace vs Proposed Trace (W6 Typical: Weekly Triage — 3 Drafts Awaiting Evidence, 2 Missing Receipts, 2 Open Items, 2 Unsettled Member Reimbursements)

- **Current trace:**
  1. `books.start()` [R1] -> sees `needs_attention.counts` (say 16 items, 4–12 shown).
  2. Fan-out parallel read to get untruncated views: `books.list_drafts()`, `books.open_items()`, `books.digest(since="YYYY-01-01")`, `books.documents(kind="invoices", status="overdue")`, `books.documents(kind="bills", status="overdue")` [R2].
  3. Inspect 3 waiting drafts & 2 missing-receipt entries: `5 × books.get_entry` (parallel) [R3].
  4. Present consolidated action list to human; human supplies 2 receipts, says 1 draft is duplicate (discard), confirms which 2 member-paid entries a reimbursement settled, resolves 1 open item [H1].
  5. Upload 2 receipts (`2 × [sha256sum -> begin_upload -> wanderbooks upload -> attach_receipt]`) + `books.discard_draft` preview + `books.set_entry_settles` + `books.resolve_item` [R4–R6, CLI1–4].
  6. Preview 1 newly-evidenced draft (`books.post_entry` preview) [R7] -> human confirms post & discard [H2] -> `books.post_entry(confirmed=true)` + `books.discard_draft(confirmed=true)` [R8].
  7. `books.digest(since=...)` [R9].
- **Proposed trace (with P7 `books.needs_attention` + P6 `books.search_entries(missing_receipt=true, include_lines=true)`):**
  1. `books.start()` [R1] -> `books.needs_attention(limit=100)` [R2] returns **every** one of the 16 items across all 39 kinds (including `member_paid` entry IDs and `extraction_failed` attachment IDs) in **1 call**!
  2. Present full triage list to human [H1].
  3. Upload 2 receipts + `attach_receipt` + `discard_draft` preview + `set_entry_settles` + `resolve_item` + `post_entry` preview [R3–R5, CLI1–4].
  4. Human confirms post & discard [H2] -> confirm both [R6] -> `books.digest` [R7].

#### Reproducible Counts & Formulas (W6)

Let `K_hidden` = distinct domains needed when `books.start` truncates (`0` if `≤ 4..12` items, `5–9` if truncated), `E_insp` = entries inspected, `R_att` = receipts supplied, `D_disc` = drafts discarded, `P_post` = drafts posted, `O` = open items raised/resolved.

| Scenario | Metric | Current (Formula / Count) | Proposed (P6 + P7) |
|---|---|---:|---:|
| **Min (park 1 draft awaiting receipt, as in `agent_evals/draft_awaiting_a_receipt.json` triage leg)** | Tools / ParReads / Rounds / CLI / Human | `2` (`start`, `set_draft_state`) / `0` / `2` / `0` / `1` | `2` / `0` / `2` / `0` / `1` |
| **Typical (weekly triage, 16 items truncated in `start`, `E_insp=5`, `R_att=2`, `D_disc=1`, `P_post=1`, `O=1`, 1 `set_entry_settles`)** | Tools / ParReads / Rounds / CLI / Human | `1 + 5 + 5 + 2(2) + 2 + 2 + 1 + 1 + 1 = 22` / `2` / `9` / `4` / `2` | `1 + 1 + 2(2) + 2 + 2 + 1 + 1 + 1 = 13` / `1` / `7` / `4` / `2` |
| **Worst (backlog cleanup: 40 attention items incl. 15 missing receipts across prior year, 10 drafts, 5 member-paid unsettled, 5 open items)** | Tools / ParReads / Rounds / CLI / Human | `1 + 8 + 25(get_entry) + 15(2) + 10(2) + 5 + 5 + 1 = 95` / `3` / `14+` / `30` (or batched) / `3` | `1 + 1 + 1(get_entries) + 15(2) + 10(preview) + 1(post_entries) + 5 + 5 + 1 = 55` / `1` / `9` / `2` batched / `3` |

- **Unsupported steps (honest limits):**
  - At the baseline commit, `books.start` omitted items beyond the first 12 (or 4 under `START_MAX`).
  - The baseline had no filter for `member_paid` entries or `extraction_failed` PDFs outside the first page of `books.start`.

---

### W7. Accounts Payable (AP) and Accounts Receivable (AR)

- **Scope:** Full AR lifecycle (customer setup, `create_invoice` preview w/ draft PDF -> confirm w/ issued PDF, `mark_sent`, `ar_aging`/`documents`/`document`, `receive_payment` single/multi-invoice w/ processor fee & early-payment discount, `write_off_invoice` & bad-debt recovery, `void_document`) and full AP lifecycle (vendor setup, vendor bill PDF upload, `create_bill` preview -> confirm w/ duplicate ref guard, `bills_due`/`ap_aging`, `pay_bill` single/multi-bill w/ early-payment discount, `control_check`).
- **Source refs:** `tools/documents.rs:445-1110`, `tools/settlements.rs:250-578`, `tools/sent.rs:42-120`, `tools/write_offs.rs:35-142`, `tools/parties.rs:480-680`, `handbook/invoices-and-bills.md`, `handbook/control-roles.md`, `spec_mcp.rs:2722-2890`.
- **Exact existing tools:** `books.add_customer`, `books.add_vendor`, `books.add_party`, `books.update_party`, `books.roles`, `books.assign_role`, `books.create_invoice`, `books.create_bill`, `books.mark_sent`, `books.receive_payment`, `books.pay_bill`, `books.void_document`, `books.write_off_invoice`, `books.documents`, `books.document`, `books.ar_aging`, `books.ap_aging`, `books.bills_due`, `books.control_check`, `books.begin_upload`, `books.attach_receipt`, `books.reverse_entry`, `books.show`, `books.digest`.
- **Needed inputs & dependencies:**
  - All 5 core AR/AP posting tools (`create_invoice`, `create_bill`, `receive_payment`, `pay_bill`, `write_off_invoice`) are `PostWhenConfirmed` (`C`) — **good!** They already take full multi-line payloads (`lines: Vec<DocumentLineParam>`) or multi-document `applications` in one call, and `create_bill` / `write_off_invoice` accept `upload_id`/`existing_attachment_id` inline!
  - **Two real friction bottlenecks remain:**
    1. **Global `head_seq` preview digest (`helpers.rs:854-865`):** Previewing 5 invoices or 5 vendor bills in one turn, getting human approval for all 5, and confirming them **fails on #2..#5 with `stale_preview`** because confirming #1 increments `head_seq`!
    2. **Invoice PDF delivery double-download:** `books.create_invoice` preview hands over a **DRAFT PDF** (`wanderbooks download`), then `books.create_invoice(confirmed=true)` files the **ISSUED PDF** as `attachment_id` (returning `attachment_id` + `sha256`, **not** a download command!), so to hand the issued PDF to the human to email, the agent must make an extra `books.document(ref="invoice:N", pdf=true)` (or `books.get_receipt(attachment_id, view="bytes")`) call (`documents.rs:576-579, 1025-1046`) + another `wanderbooks download` CLI step, and then after the human sends it, `books.mark_sent`!
    3. **`books.void_document` has NO preview (`scopes.rs:168`, `documents.rs:802-832`)**: unlike `reverse_entry`, `void_document` posts its reversal immediately with `Scope::Post` (inconsistent with preview-before-post!).

#### Real Current Trace vs Proposed Trace (W7 Typical: Issue 1 Invoice -> Send -> Collect Payment w/ Fee, AND Enter 1 Vendor Bill -> Pay w/ 2/10 Net 30 Discount)

- **Current trace (AR cycle — 1 invoice):**
  1. Parallel check: `books.parties(role="customer")`, `books.roles()`, `books.chart()` [R1].
  2. `books.create_invoice(customer, date, terms, lines=[...])` (preview -> returns DRAFT PDF download + `preview` digest) [R2]; optionally `wanderbooks download` draft PDF [CLI1]; show preview to human [H1].
  3. `books.create_invoice(..., confirmed=true, preview=digest)` [R3] -> posts & files issued PDF (`attachment_id`).
  4. `books.document(ref="invoice:N", pdf=true)` (or `books.get_receipt(attachment_id, view="bytes")`) [R4] -> returns `wanderbooks download` command for issued PDF [CLI2]; human emails customer & confirms sent [H2].
  5. `books.mark_sent(invoice="invoice:N", on, via="email", kind="original")` [R5].
  6. *(Later, when paid):* `books.receive_payment(invoice, date, deposit_to, amount, fee, instrument, reference)` (preview) [R6] -> human confirms [H3] -> `books.receive_payment(..., confirmed=true, preview=digest)` [R7] -> `books.show(entry_id)` + `books.digest` [R8].
- **Current trace (AP cycle — 1 vendor bill):**
  1. Shell `sha256sum` on vendor PDF [CLI1] -> `books.begin_upload(purpose="document")` [R1] -> `wanderbooks upload` [CLI2].
  2. `books.create_bill(vendor, date, vendor_ref, terms, lines, upload_id)` (preview — upload is NOT consumed on preview!) [R2] -> human confirms [H1].
  3. `books.create_bill(..., confirmed=true, preview=digest)` [R3] -> posts & files PDF.
  4. *(When paying):* `books.bills_due(through=...)` [R4] -> `books.pay_bill(bill, date, paid_from, amount, discount, instrument, reference)` (preview) [R5] -> human confirms [H2] -> `books.pay_bill(..., confirmed=true, preview=digest)` [R6] -> `books.show` + `books.digest` [R7].
- **Proposed trace (with P3 entity-scoped preview digests + issued PDF download returned directly on `create_invoice(confirmed=true)`):**
  - AR cycle drops step 4 (`books.document(pdf=true)` not needed because `create_invoice(confirmed=true)` includes `file.download` alongside `attachment_id`), saving 1 tool call + 1 round per invoice; and batching `B` invoices/bills/payments no longer suffers `stale_preview` cascades (collapsing `B` human approval turns into **1**!).

#### Reproducible Counts & Formulas (W7)

Let `B` = invoices or bills processed in one batch.

| Scenario | Metric | Current (Formula / Count) | Proposed (P3) |
|---|---|---:|---:|
| **Min (enter & confirm 1 bill w/ `existing_attachment_id`, vendor known)** | Tools / ParReads / Rounds / CLI / Human | `2` (`create_bill` preview + confirm) / `0` / `2` / `0` / `1` | `2` / `0` / `2` / `0` / `1` |
| **Typical AR (1 invoice issued -> PDF handed -> `mark_sent` -> `receive_payment` -> `show` + `digest`)** | Tools / ParReads / Rounds / CLI / Human | `11` (`3` reads + `2` invoice + `1` doc pdf + `1` mark_sent + `2` payment + `2` show/digest) / `2` / `8` / `2` / `3` | `10` / `2` / `7` / `2` / `3` |
| **Typical AP (1 vendor bill w/ PDF upload -> `bills_due` -> `pay_bill` -> `show` + `digest`)** | Tools / ParReads / Rounds / CLI / Human | `8` / `1` / `7` / `2` / `2` | `8` / `1` / `7` / `2` / `2` |
| **Worst (batch of `B=5` bills to enter & confirm + `B=5` bills to pay + 1 bad-debt write-off w/ evidence + 1 bounced check replacement + `control_check`)** | Tools / ParReads / Rounds / CLI / Human | `5(3)+5(2)+3+10+1 = 39` (plus up to `8` `stale_preview` retries if batched!) / `1` / `24+` (forced 1-by-1 by `head_seq`) / `12` / `12` (1 per doc/payment!) | `39` / `1` / `10` (batch preview -> 1 human confirm -> batch confirm!) / `12` / `4` |

- **Unsupported steps (honest limits):**
  - **No credit memos or vendor credits** (`tools/documents.rs:805`: "To lower a valid document, not void it: a credit memo (later)"; `handbook/invoices-and-bills.md:122`: "record a credit when one is built").
  - **No automated invoice emailing or payment collection/disbursement** (intentional boundary, D-45 / A-4: returns `mailto` link only; human/delegate sends & collects).
  - **Overpayments / customer retainers** are refused on `receive_payment` and must be manually booked to `2300 Customer Deposits` via `draft_entry`/`add_line`/`post_entry` (`handbook/invoices-and-bills.md:59-61`).
  - **No preview on `books.void_document`** (posts immediately).

---

### W8. Recurring Transactions (Schedules & Recurring Entries)

- **Scope:** (a) Prepaid expense & deferred revenue amortization schedules (`create_schedule`, `list_schedules`, `run_schedules` preview & confirm); (b) Recurring journal entry templates (`create_recurring`, `list_recurring`, `run_recurring` -> drafts -> party/instrument/receipts -> preview -> confirm).
- **Source refs:** `tools/schedules.rs:67-354`, `handbook/prepaid-and-recurring.md`, `prompts/month_end_close.md:6`, `mcp_journeys.rs:1882-2003,3164-3260`.
- **Exact existing tools:** `books.create_schedule`, `books.list_schedules`, `books.run_schedules`, `books.create_recurring`, `books.list_recurring`, `books.run_recurring`, `books.set_entry_party`, `books.set_entry_instrument`, `books.begin_upload`, `books.attach_receipt`, `books.post_entry`, `books.reverse_entry`, `books.discard_draft`, `books.show`, `books.digest`.
- **Needed inputs & dependencies:**
  - **Schedules (`prepaid_expense` / `deferred_revenue`):** Original upfront payment must be posted first (with receipt). `books.create_schedule` registers the plan; `books.run_schedules(through)` previews all due months across all schedules in **1 call** (`confirmed=false`), then posts all of them in **1 call** (`confirmed=true`, receipt-exempt). Very clean!
  - **Recurring entries (`books.create_recurring` + `books.run_recurring`):**
    1. `books.create_recurring` accepts `description`, `frequency` (`weekly|monthly|quarterly|yearly`), `start`, `end?`, `lines: Vec<RecurringLineParam>` (`account`, `side`, `amount`) — **NO `party`, NO `instrument`, NO `class`/project!** (`tools/schedules.rs:239-291`).
    2. `books.run_recurring` requires `Scope::Post` (`scopes.rs:107`) even though it **only creates drafts**, and has **no `confirmed`/preview mode** (`schedules.rs:310-353`), contradicting `prompts/month_end_close.md:6`!
    3. Every draft generated by `books.run_recurring` (say `R` monthly bills/subscriptions) must then be individually tagged with `books.set_entry_party` (mandatory under `parties = "require"`), optionally `books.set_entry_instrument`, attached to its monthly receipt (`begin_upload` -> `wanderbooks upload` -> `attach_receipt`), previewed (`books.post_entry`), approved by human, and confirmed (`books.post_entry(confirmed=true)`).
    4. **No edit/end/retire tool** for either schedules or recurring entries! If a recurring rent amount changes from $2,000 to $2,200 or a subscription is canceled, you **cannot** set an `end` date or deactivate the existing recurring entry — future `books.run_recurring` calls will keep generating obsolete drafts that must be discarded (`books.discard_draft` ×2) every month!

#### Real Current Trace vs Proposed Trace (W8 Typical: Monthly Run of 2 Amortization Schedules + 4 Recurring Expenses w/ Receipts & `parties="require"`)

- **Current trace:**
  1. Parallel read: `books.list_schedules()`, `books.list_recurring()` [R1].
  2. `books.run_schedules(through=month_end)` (preview) + `books.run_recurring(through=month_end)` (immediately creates 4 untagged drafts) [R2].
  3. Show schedule preview & ask human for 4 monthly receipts [H1].
  4. `books.run_schedules(through=month_end, confirmed=true, preview=digest)` + `4 × books.set_entry_party` + `4 × books.begin_upload` [R3, CLI1 (`sha256sum` ×4)].
  5. Shell `4 × wanderbooks upload` [CLI2]; `4 × books.attach_receipt` [R4].
  6. `4 × books.post_entry` (preview) [R5] -> human confirms all 4 [H2].
  7. `4 × books.post_entry(confirmed=true, preview=...)` [R6] -> `books.digest` [R7].
- **Proposed trace (with P9 `party`/`instrument`/`class` on `create_recurring` + `retire_recurring` + `confirmed` preview on `run_recurring` + P3 batch `post_entries`):**
  1. Parallel: `books.run_schedules(through)` (preview) + `books.run_recurring(through)` (preview, `Scope::Write`) [R1].
  2. Human confirms schedules & supplies 4 receipts [H1].
  3. `books.run_schedules(confirmed=true)` + `books.run_recurring(confirmed=true)` (generates 4 already-party/instrument-tagged drafts!) + `4 × books.begin_upload` [R2, CLI1].
  4. Shell `4 × wanderbooks upload` [CLI2]; `4 × books.attach_receipt(..., return_preview=true)` (or `attach_receipt` + preview) [R3–R4] -> human confirms 4 posts [H2].
  5. `books.post_entries([...])` [R5] -> `books.digest` [R6].

#### Reproducible Counts & Formulas (W8)

Let `S` = amortization schedules (all run in 1 preview + 1 confirm regardless of `S`), `R` = recurring drafts generated this run.

| Scenario | Metric | Current (Formula / Count) | Proposed (P3 + P9) |
|---|---|---:|---:|
| **Min (run `S` schedules only, `R=0`)** | Tools / ParReads / Rounds / CLI / Human | `2` (`run_schedules` preview + confirm) / `0` / `2` / `0` / `1` | `2` / `0` / `2` / `0` / `1` |
| **Typical (`S=2` schedules + `R=4` recurring w/ receipts & `parties="require"`)** | Tools / ParReads / Rounds / CLI / Human | `2(list) + 2(sched) + 1(run_rec) + 5R + 1(digest) = 26` / `1` / `7` / `8` (or 2 batched) / `2` | `2(sched) + 2(run_rec) + 3R + 1(post_entries) + 1(digest) = 18` / `1` / `6` / `8` (or 2 batched) / `2` |
| **Worst (`S=5, R=10`, plus 2 canceled recurring entries generating stale drafts that must be discarded + 1 price-changed draft rebuilt from scratch)** | Tools / ParReads / Rounds / CLI / Human | `2 + 2 + 1 + 5(10) + 2(3 discards) + 3(rebuild) + 1 = 65` / `1` / `12` / `20` / `3` | `2 + 2 + 2(retire/update once) + 3(10) + 1 + 1 = 38` / `1` / `6` / `20` / `2` |

- **Unsupported steps (honest limits):**
  - **No `update_recurring` or `retire_recurring` / `end_recurring` tool** (`tools/schedules.rs:65-354`).
  - **No `party`, `instrument`, or `class` on `books.create_recurring`**, forcing per-draft metadata tagging every run.
  - **No preview on `books.run_recurring`** (contradicts `prompts/month_end_close.md:6`), and it requires `Scope::Post` despite creating only drafts (`scopes.rs:107`).
  - **No schedule cancellation / early termination tool** (e.g., canceled prepaid insurance policy refunded mid-term must be manually reversed/adjusted while the schedule continues showing due months).

---

### W9. Payroll

- **Scope:** Onboarding employees (`add_party` role `employee` + `set_w4`), verifying payroll control roles (`6100`, `6110`, `2110–2150`), running payroll from human/provider-supplied gross/withholding/employer-tax figures (`run_payroll`), attaching the payroll register afterward, remitting payroll taxes (`remit_payroll_taxes`), and listing payroll runs (`list_payroll_runs`).
- **Source refs:** `tools/payroll.rs:9-164`, `tools/parties.rs:528-553,1268-1303`, `tools/chart.rs:330-369`, `handbook/control-roles.md`, `handbook/evidence-and-receipts.md:7`, `handbook/parties-and-tins.md:13`, `docs/mcp-interface.md:2453,2788-2816`, `oracle_mcp.rs:2041-2102`.
- **Exact existing tools:** `books.roles`, `books.assign_role`, `books.parties`, `books.add_party`, `books.set_w4`, `books.run_payroll`, `books.remit_payroll_taxes`, `books.list_payroll_runs`, `books.begin_upload`, `books.attach_receipt`, `books.link_attachment`, `books.draft_entry` + `books.add_line` + `books.post_entry` (required workaround for split federal/state remittances!), `books.show`, `books.digest`.
- **Needed inputs & dependencies — Major Gaps Discovered in Source:**
  1. **Accounting-only (no tax tables):** Caller must supply all 8 decimal figures per employee (`gross_pay`, `federal_withholding`, `state_withholding`, `ss_employee`, `medicare_employee`, `ss_employer`, `medicare_employer`, `other_deductions`).
  2. **NO preview/confirm on `books.run_payroll` or `books.remit_payroll_taxes`!** Both require `Scope::Post` (`scopes.rs:178-179`) and **post immediately** (`tools/payroll.rs:73-75, 123-125`). The agent must compose a prose summary for the human *before* calling the tool, with no server-computed preview lines, resulting balances, or `preview` digest!
  3. **Evidence attached only AFTER posting:** Neither `run_payroll` nor `remit_payroll_taxes` accepts `upload_id`/`existing_attachment_id`; the payroll register PDF must be uploaded and attached to the returned `entry_id` (and optionally linked to `payroll_run` subject) *after* posting (`handbook/evidence-and-receipts.md:7`).
  4. **`books.remit_payroll_taxes` cannot split Federal (IRS) vs State remittances (`tools/payroll.rs:117-130`)!** It sweeps **ALL** outstanding payroll tax payables (`ledger.payroll_tax_payables()`) into **one** entry paid to **one** `agency` party! In any US state with state income tax withholding, IRS EFTPS and the state revenue department are paid in **two separate payments to two different agencies** (often on different dates). `books.remit_payroll_taxes` literally cannot represent that — the agent must fall back to manual `draft_entry` + `add_line` + `post_entry`!

#### Real Current Trace vs Proposed Trace (W9 Typical: Biweekly Payroll for 3 Existing Employees + Federal & State Tax Remittances + Payroll Register PDF)

- **Current trace:**
  1. Parallel check: `books.roles()`, `books.parties(role="employee")`, `books.list_payroll_runs()` [R1].
  2. Human supplies payroll provider register PDF & per-employee figures [H1]; agent shows prose preview & gets human go-ahead [H2].
  3. `books.run_payroll(date, cash_account, lines=[3 employees])` (posts immediately!) + `books.begin_upload(purpose="receipt")` for payroll register [R2, CLI1 (`sha256sum`)].
  4. Shell `wanderbooks upload` [CLI2]; `books.attach_receipt(entry_id=run.entry_id, upload_id, link_to=[{kind:"payroll_run", id:run_id}])` [R3].
  5. **Tax remittances (Federal IRS + State — `remit_payroll_taxes` cannot split!):**
     - If **only** federal taxes exist: `books.remit_payroll_taxes(date, cash_account, agency="IRS")` (1 call).
     - If **both** federal and state exist: 2 manual entries -> `2 × books.draft_entry` [R4] -> `6 × books.add_line` (e.g., 4 lines IRS + 2 lines State) [R5] -> `2 × books.post_entry` preview [R6] -> human confirms [H3] -> `2 × books.post_entry(confirmed=true)` [R7].
  6. Parallel: `books.show(entry_id=run.entry_id)`, `books.digest(since=...)` [R8].
- **Proposed trace (with P9 preview/confirm + inline `upload_id` on `run_payroll`, and `accounts`/`payables` subset filter + preview/confirm on `remit_payroll_taxes`):**
  1. Parallel check: `books.roles()`, `books.parties(role="employee")` [R1]; human supplies register + figures [H1].
  2. `sha256sum` [CLI1] -> `books.begin_upload` [R2] -> `wanderbooks upload` [CLI2].
  3. `books.run_payroll(date, cash_account, lines=[3], upload_id=..., confirmed=false)` (server preview!) [R3] -> human confirms server preview [H2].
  4. `books.run_payroll(..., confirmed=true, preview=digest)` (posts AND attaches register atomically!) [R4].
  5. Parallel previews: `books.remit_payroll_taxes(date, cash_account, agency="IRS", payables=["federal_withholding","ss","medicare"])` + `books.remit_payroll_taxes(date, cash_account, agency="State", payables=["state_withholding"])` [R5] -> human confirms [H3] -> confirm both (with P3 target-scoped digests) [R6].
  6. Parallel: `books.show`, `books.digest` [R7].

#### Reproducible Counts & Formulas (W9)

Let `E_new` = new employees onboarded (each needs `add_party` + `set_w4` = 2 calls), `T_ag` = distinct tax agencies remitted (`1` if federal-only, `2+` if federal + state/local).

| Scenario | Metric | Current (Formula / Count) | Proposed (P3 + P9) |
|---|---|---:|---:|
| **Min (1 existing employee, federal-only remittance, no register upload, roles known)** | Tools / ParReads / Rounds / CLI / Human | `2` (`run_payroll`, `remit_payroll_taxes`) / `0` / `2` / `0` / `2` | `4` (adds explicit server preview on both!) / `0` / `4` / `0` / `2` |
| **Typical (3 existing employees, payroll register PDF, `T_ag=2` Federal+State, + `show` + `digest`)** | Tools / ParReads / Rounds / CLI / Human | `3(reads) + 1(run) + 2(upload+attach) + 12(2 manual remittances) + 2(show/digest) = 20` / `2` / `8` / `2` / `3` | `2(reads) + 1(upload) + 2(run prev+conf) + 4(2 remit prev+conf) + 2(show/digest) = 11` / `3` / `7` / `2` / `3` |
| **Worst (first payroll: `E_new=4` employees w/ W-4s + 2 `assign_role` fixes + 1 uncategorized `set_tax_category` + register PDF + `T_ag=3` agencies w/ receipts)** | Tools / ParReads / Rounds / CLI / Human | `3 + 8 + 2 + 1 + 1 + 2 + 18 + 6(receipts) + 2 = 43` / `2` / `14+` / `8` / `4` | `2 + 8 + 2 + 1 + 1(upload) + 2 + 6 + 6 + 2 = 30` / `3` / `10` / `8` / `3` |

- **Unsupported steps (honest limits):**
  - **No payroll tax calculation / withholding tables / FICA wage-base caps** (out of scope, `docs/mcp-interface.md:2453`).
  - **No partial or per-agency payroll tax remittance** in `books.remit_payroll_taxes` (`tools/payroll.rs:117-125`).
  - **No Form 941 / 940 / W-2 / W-3 generation** or payroll filing.
  - **No preview/confirm flow** on `run_payroll` or `remit_payroll_taxes`.

---

### W10. Corrections and Reversals

- **Scope:** Correcting mistakes without mutating posted history ("Posted is forever"): reversing a posted entry (`reverse_entry` preview + confirm) and posting a corrected replacement entry, voiding an erroneous invoice/bill (`void_document`), voiding a mis-recorded reconciliation/statement (`void_reconciliation`, `void_statement`), discarding an unposted draft (`discard_draft`), replacing/withdrawing attachments (`attach_receipt` -> `unlink_receipt`/`unlink_attachment` -> `withdraw_attachment`), correcting fixed asset metadata (`correct_asset`, `label_asset`), renumbering/renaming accounts (`renumber_account`, `rename_account`), retiring conventions (`retire_convention`), revising/superseding decisions (`record_decision`), and purging a TIN (`purge_tin`).
- **Source refs:** `tools/entries.rs:512-577`, `tools/documents.rs:802-832`, `tools/reconciliation.rs:394-457`, `tools/drafts.rs:187-256`, `tools/attachments.rs:228-390`, `tools/assets.rs:198-355`, `tools/chart.rs:186-328`, `tools/kept.rs:1548-1632`, `tools/parties.rs:1151-1267`, `handbook/drafts-and-reversals.md`, `agent_evals/reversal.json`.
- **Exact existing tools:** `books.search_entries`, `books.get_entry`, `books.reverse_entry`, `books.draft_entry`, `books.add_line`, `books.link_receipt`, `books.post_entry`, `books.void_document`, `books.void_reconciliation`, `books.void_statement`, `books.discard_draft`, `books.unlink_receipt`, `books.unlink_attachment`, `books.withdraw_attachment`, `books.correct_asset`, `books.label_asset`, `books.renumber_account`, `books.rename_account`, `books.retire_convention`, `books.record_decision`, `books.purge_tin`, `books.show`, `books.digest`.
- **Needed inputs & dependencies:**
  - **Reversal + replacement entry** is the single most common correction:
    1. Read original (`books.get_entry` — gets lines, date, party, instrument, `receipts[0].attachment_id`).
    2. `books.reverse_entry(entry_id, date, description)` (preview) -> human confirms -> `books.reverse_entry(..., confirmed=true, preview=digest)`. (Reversals are receipt-exempt and inherit parties automatically.)
    3. Build replacement: `books.draft_entry` -> `L × books.add_line` -> `books.link_receipt(existing_attachment_id, new_entry_id)` (reuses original receipt with 0 uploads!) -> `books.post_entry` (preview) -> human confirms -> `books.post_entry(confirmed=true, preview=digest)`.
  - **Stale-preview bottleneck on multi-entry reversals:** `books.reverse_entry` uses `Preview::operation` (`entries.rs:554-559`), hashing global `head_seq`! Reversing `R` mistakenly posted entries (e.g., a wrong bank import batch of 5 entries) **cannot** be previewed in one batch, approved once, and confirmed together — confirming reversal #1 immediately triggers `stale_preview` on reversals #2..#5!
  - **Voiding a paid document** requires reversing its payment(s) first (`books.reverse_entry` ×2), then `books.void_document` (1 call, no preview!).

#### Real Current Trace vs Proposed Trace (W10 Typical: Reverse 1 Mis-Categorized Posted 2-Line Receipt-Backed Entry & Post Corrected Replacement)

- **Current trace:**
  1. `books.get_entry(entry_id)` [R1] -> reads lines, party, `receipts[0].attachment_id`.
  2. `books.reverse_entry(entry_id, date, description)` (preview) [R2] -> human confirms reversal [H1].
  3. `books.reverse_entry(entry_id, date, description, confirmed=true, preview=digest)` [R3].
  4. `books.draft_entry(date, description, party, instrument)` [R4] -> `2 × books.add_line` [R5] -> `books.link_receipt(orig_att_id, new_id)` [R6] -> `books.post_entry(new_id)` (preview) [R7] -> human confirms replacement [H2].
  5. `books.post_entry(new_id, confirmed=true, preview=digest)` [R8].
  6. Parallel: `books.show(entry_id=new_id)`, `books.digest(since=...)` [R9].
- **Proposed trace (with P1 atomic `draft_entry(lines, existing_attachment_id, return_preview=true)` + P3 target-scoped `reverse_entry` digest):**
  1. `books.get_entry(entry_id)` [R1].
  2. Parallel previews: `books.reverse_entry(entry_id, date, description)` (preview) + `books.draft_entry(..., lines=[2], existing_attachment_id=orig_att_id, return_preview=true)` [R2] -> show **both** reversal and replacement previews to human in **1** turn! Human approves both [H1].
  3. Confirm both: `books.reverse_entry(..., confirmed=true, preview=rev_digest)` + `books.post_entry(new_id, confirmed=true, preview=post_digest)` [R3] (works cleanly because neither invalidates the other once `reverse_entry` uses entry-scoped digest under P3!).
  4. Parallel: `books.show(entry_id=new_id)`, `books.digest(since=...)` [R4].

#### Reproducible Counts & Formulas (W10)

Let `R` = posted entries reversed & replaced (each `L` lines).

| Scenario | Metric | Current (Formula / Count) | Proposed (P1 + P3) |
|---|---|---:|---:|
| **Min (reverse 1 known entry only, no replacement, as in `agent_evals/reversal.json` reversal leg)** | Tools / ParReads / Rounds / CLI / Human | `2` (`reverse_entry` preview + confirm) / `0` / `2` / `0` / `1` | `2` / `0` / `2` / `0` / `1` |
| **Typical (reverse + replace 1 posted 2-line receipt-backed entry, + `show` + `digest`)** | Tools / ParReads / Rounds / CLI / Human | `9 + L = 11` / `1` / `9` / `0` / `2` | `7` / `2` / `4` / `0` / `1` (both previews approved together!) |
| **Worst (reverse & replace `R=5` posted 3-line entries after bad batch post, forced 1-by-1 by `head_seq` on `reverse_entry`)** | Tools / ParReads / Rounds / CLI / Human | `R(7 + L) + 2 = 52` / `1` / `20+` / `0` / `6` (5 sequential reversal confirms + replacements) | `1(get_entries) + 5(rev prev) + 5(draft+prev) + 5(rev conf) + 1(post_entries) + 2 = 19` / `2` / `4` / `0` / `1` |

- **Unsupported steps (honest limits):**
  - **No atomic `reverse_and_replace`** (by design, reversal and replacement are two distinct journaled entries; P1 + P3 makes them 1 human approval round without breaking immutability).
  - **No preview on `books.void_document`, `books.void_reconciliation`, `books.void_statement`, `books.correct_asset`, `books.renumber_account`, `books.rename_account`, `books.retire_convention`** (`scopes.rs` marks all as `P`).
  - **Closed-period errors** cannot be reversed inside the closed period; the reversal must be dated in an open period (intentional accounting law, `BS-period-1`).

---

### W11. Comparative and Financial Reporting

- **Scope:** Producing and explaining standard financial statements (Trial Balance, P&L, Balance Sheet, Direct-Method Cash Flow), project/class P&L (`profit_and_loss_by_class`, `project`), party/vendor summaries (`party`, `parties`), fixed-asset register/schedules (`list_assets`, `asset_schedule`), period-over-period / YoY / multi-month comparative analysis, exporting PDF/XLSX/CSV/JSON/IIF files (`books.export`), and displaying comparative views in the desktop viewer (`books.show`).
- **Source refs:** `tools/reports.rs:281-1122`, `tools/projects.rs:295-450`, `tools/parties.rs:1304-1499`, `tools/assets.rs:646-765`, `server.rs:1157-1190,1288-1408`, `handbook/tracing-figures.md`, `handbook/viewer.md`, `handbook/files-in-out.md:14-16`, `oracle_mcp.rs:589-1760`.
- **Exact existing tools & resources:** `books.trial_balance`, `books.profit_and_loss`, `books.balance_sheet`, `books.cash_flow`, `books.profit_and_loss_by_class`, `books.projects`, `books.project`, `books.list_classes`, `books.parties`, `books.party`, `books.list_assets`, `books.asset_schedule`, `books.ar_aging`, `books.ap_aging`, `books.export`, `books.show`, `books.search_entries`, `books.get_entry`; resources `books://reports/{kind}{?start,end,as_of}`, `books://digest{?since,since_seq,as_of}`.
- **Needed inputs & dependencies — Major Comparative-Reporting Gap Discovered in Source:**
  1. **`books.show` supports `columns: "month"|"quarter"|"year"` and `compare: "prior_period"|"prior_year"`** for `profit_and_loss`, `balance_sheet`, `cash_flow`, and `tax_summary` (`reports.rs:581-595`, `server.rs:1157-1190`) — **ONLY in the desktop viewer!**
  2. **NONE of the MCP report tools (`profit_and_loss`, `balance_sheet`, `cash_flow`, `trial_balance`, `export`) accept `columns` or `compare`!**
     - Comparing Q2 vs Q1 (or YoY) across the 3 statements requires **6 separate tool calls** (2× P&L, 2× BS, 2× CF) and **computing every dollar variance and percentage change inside LLM inference** (creating decimal-arithmetic drift risk!).
     - Analyzing a 12-month monthly P&L trend (Jan–Dec) requires **12 separate `books.profit_and_loss` calls** (and 12 `balance_sheet` calls for monthly Balance Sheet trends)!
  3. **No inline MCP tool for `tax_summary`, `members_equity`, `general_ledger`, or `general_journal`:** These exist only as `books.export(report=..., format="json"|"pdf"|"xlsx"|"csv"|"iif")`, which hands over a `wanderbooks download` CLI command (`reports.rs:946-1028`), never returning structured JSON inline!

#### Real Current Trace vs Proposed Trace (W11 Typical: YoY Comparative Financial Package — Current Period vs Prior Year P&L, Balance Sheet, Cash Flow + Explain Top 3 Variances + Show in Viewer + Export PDF)

- **Current trace:**
  1. Parallel read (6 report calls): `books.profit_and_loss(curr)`, `books.profit_and_loss(prior)`, `books.balance_sheet(curr)`, `books.balance_sheet(prior)`, `books.cash_flow(curr)`, `books.cash_flow(prior)` [R1] -> agent computes all variances manually in LLM inference!
  2. Drill into top 3 moving accounts: `3 × books.search_entries(account_id, date_from, date_to)` [R2] -> `6 × books.get_entry` (for top 2 entries per account) [R3].
  3. Show comparative P&L in viewer & export PDF: `books.show(report="profit_and_loss", start, end, compare="prior_year")` + `books.export(report="profit_and_loss", format="pdf", start, end)` [R4] -> shell `wanderbooks download` [CLI1].
- **Proposed trace (with P8 `compare`/`columns` on report tools + P6 `search_entries(account, include_lines=true)`):**
  1. Parallel read (3 comparative calls): `books.profit_and_loss(start, end, compare="prior_year")`, `books.balance_sheet(as_of, compare="prior_year")`, `books.cash_flow(start, end, compare="prior_year")` [R1] -> exact `Decimal` variances & `%` deltas computed deterministically by `ledger-core`!
  2. Drill into top 3 moving accounts in 1 round: `3 × books.search_entries(account="6xxx", date_from, date_to, include_lines=true)` [R2] (no `get_entry` loop!).
  3. Parallel: `books.show(report="profit_and_loss", start, end, compare="prior_year")` + `books.export(...)` [R3] -> `wanderbooks download` [CLI1].

#### Reproducible Counts & Formulas (W11)

Let `C` = periods/columns compared (`2` for YoY, `4` for quarterly, `12` for 12-month trend), `S` = statements (`1..3`), `V` = variance accounts drilled, `E_v` = entries inspected per account.

| Scenario | Metric | Current (Formula / Count) | Proposed (P6 + P8) |
|---|---|---:|---:|
| **Min (single YTD P&L + BS check)** | Tools / ParReads / Rounds / CLI / Human | `2` / `1` / `1` / `0` / `0` | `2` / `1` / `1` / `0` / `0` |
| **Typical (YoY comparative 3-statement review, `C=2, S=3`, drill `V=3` accounts × `E_v=2` entries, + `show` + 1 PDF export)** | Tools / ParReads / Rounds / CLI / Human | `C·S + V + V·E_v + 2 = 17` / `4` / `4` / `1` / `0` | `S + V + 2 = 8` / `3` / `3` / `1` / `0` |
| **Worst (12-month monthly P&L + BS trend + YoY CF + `tax_summary` + `members_equity` + export 3 PDFs + drill 5 accounts × 4 entries)** | Tools / ParReads / Rounds / CLI / Human | `12 + 12 + 2 + 2(export json) + 3(export pdf) + 5 + 20 = 56` / `5` / `6` / `5` (2 JSON reads + 3 PDFs) / `0` | `1(P&L 12m) + 1(BS 12m) + 1(CF YoY) + 2(inline tax_summary & members_equity) + 3(pdf) + 5(search w/ lines) = 13` / `3` / `3` / `3` (PDFs only) / `0` |

- **Unsupported steps (honest limits):**
  - **No `columns` or `compare` parameters on MCP report or export tools** (viewer-only via `books.show`).
  - **No inline JSON tools for `tax_summary`, `members_equity`, `general_ledger`, or `general_journal`** (download-only via `books.export`).
  - **No budgeting / budget-vs-actual reporting** anywhere in `ledger-core` or `ledger-mcp`.

---

### W12. Month-End and Year-End Close

- **Scope:** Executing the company's data-driven monthly close (`month_end_close` prompt: close_step conventions, reconciling all tracked bank/card accounts, clearing open drafts, running amortization schedules, recurring entries, and monthly depreciation, disposing any retired assets, verifying TB/P&L/BS/control_check/verify, creating & closing the period with cumulative member split, running month-end `books.audit` + verifier attestations + `attest_period`, backing up) and year-end compliance (`annual_compliance` prompt: open items, compliance calendar, 1099/W-9 review, annual fixed-asset schedule & depreciation check, closing all 12 months, recording year-end decisions).
- **Source refs:** `prompts/month_end_close.md`, `prompts/annual_compliance.md`, `tools/periods.rs:9-167`, `tools/schedules.rs:136-354`, `tools/assets.rs:646-950`, `tools/audit.rs:372-730`, `tools/backup.rs:110-150`, `tools/kept.rs:1055-1200`, `agent_evals/month_end_close.json`, `mcp_journeys.rs:1632-1881`.
- **Exact existing tools & prompts:** prompts `month_end_close`, `annual_compliance`; `books.start(focus="close")`, `books.conventions(kind="close_step")`, `books.list_periods`, `books.create_period`, `books.list_drafts`, `books.run_schedules`, `books.run_recurring`, `books.list_assets`, `books.asset_schedule`, `books.run_depreciation`, `books.dispose_asset`, `books.trial_balance`, `books.profit_and_loss`, `books.balance_sheet`, `books.control_check`, `books.verify`, `books.close_period`, `books.audit`, `books.workpaper`, `books.attest_receipt`, `books.review_entry`, `books.attest_period`, `books.attestations`, `books.open_items`, `books.record_decision`, `books.raise_item`, `books.backup`, `books.back_up_now`, `books.digest`, `books.show` (plus W5 reconciliation tools for each unreconciled account).
- **Needed inputs & dependencies:**
  - Periods must be closed **strictly in chronological order** (`tools/periods.rs:34`) and **cannot close while any open draft exists in the period** (`open_drafts` guard).
  - **Prompt/code mismatch (D2):** `month_end_close.md:6` and `annual_compliance.md:6` instruct the agent to preview `run_schedules`, `run_recurring`, and `run_depreciation`, but **only `run_schedules` has a preview**; `run_recurring` and `run_depreciation` execute immediately on first call!
  - **Stand-still head requirement for `books.attest_period` (`audit.rs:657-696`):** `books.audit(confirmed=true)` must run **after** `close_period(confirmed=true)` (because closing writes the closing entry and advances `figure_head`), and **no** entry/document/close/settings/role write may occur between `books.audit` and `books.attest_period`! (Attaching receipts, filing audits, and recording attestations do *not* move `figure_head`, `handbook/attestations-and-audit.md:14`.)
  - **Per-entry attestation N+1 loop:** If the company attests every entry/receipt at month-end (`audit.md` step 4), `E` posted entries in the month require `E × get_entry` + `E × get_receipt` + `E × attest_receipt` + `E × review_entry` = **`4E` tool calls** (performed by independent verifier agent(s))!

#### Real Current Trace vs Proposed Trace (W12 Typical: Month-End Close — Already Reconciled, 0 Drafts, 2 Schedules, 1 Active Asset, Clean Statements, Close Period + Month Audit + Attest Period)

- **Current trace (excluding W5 bank reconciliations counted in W5):**
  1. Parallel: `books.start(focus="close")`, `prompts/get(month_end_close)`, `books.conventions(kind="close_step")`, `books.list_periods()`, `books.list_drafts(as_of=month_end)`, `books.list_assets(as_of=month_end)` [R1].
  2. *(If period not yet created):* `books.create_period(name, start, end)` + `books.run_schedules(through=month_end)` (preview) [R2].
  3. Show schedule preview + planned depreciation (from `list_assets`) to human; human confirms [H1].
  4. `books.run_schedules(through=month_end, confirmed=true, preview=digest)` + `books.run_depreciation(period="YYYY-MM")` (no preview!) [R3].
  5. Parallel verification reads: `books.trial_balance(as_of=month_end, strict=true)`, `books.profit_and_loss(start, end, strict=true)`, `books.balance_sheet(as_of=month_end, strict=true)`, `books.control_check(as_of=month_end)`, `books.verify()` [R4].
  6. `books.close_period(period_id)` (preview — shows closing entry & cumulative member split) [R5] -> show human; human confirms close [H2].
  7. `books.close_period(period_id, confirmed=true, preview=digest)` [R6].
  8. `books.verify()` + `books.audit(through=month_end, scope="month")` (preview) [R7] -> human confirms audit [H3].
  9. `books.audit(through=month_end, scope="month", confirmed=true, preview=digest)` [R8] -> *(independent verifier inspects entries/receipts & calls `attest_period`)* -> `books.attest_period(period, method)` [R9].
  10. Parallel: `books.digest(since=month_start, as_of=month_end)`, `books.backup()` [R10].
- **Proposed trace (with P10 `books.period_status` read bundle + P9 `confirmed` preview on `run_depreciation`):**
  1. Parallel: `books.start(focus="close")`, `prompts/get(month_end_close)`, `books.period_status(month="YYYY-MM")` (returns period record, close_steps, open drafts, unreconciled accounts, due schedules/recurring/depreciation, control_check, and statements summary in **1 call**!) [R1].
  2. Parallel previews: `books.run_schedules(through)` + `books.run_depreciation(period, confirmed=false)` [R2] -> human confirms both in **1** turn [H1].
  3. Confirm both (with P3 target-scoped digests) [R3].
  4. `books.verify()` + `books.close_period(period_id)` (preview) [R4] -> human confirms close [H2] -> `books.close_period(confirmed=true)` [R5].
  5. `books.audit(through, scope="month")` preview [R6] -> human confirms [H3] -> `books.audit(confirmed=true)` [R7] -> `books.attest_period` [R8] -> `books.digest` [R9].

#### Reproducible Counts & Formulas (W12)

Let `A_rec` = accounts to reconcile (see W5), `M_cl` = months closed in one catch-up (`1` for month-end, up to `12` for year-end), `E_att` = entries/receipts attested by verifier (`0` if period-only, `E` if full receipt+entry attestation).

| Scenario | Metric | Current (Formula / Count) | Proposed (P3 + P9 + P10) |
|---|---|---:|---:|
| **Min (clean period already created, no schedules/assets/audit, matching `agent_evals/month_end_close.json`)** | Tools / ParReads / Rounds / CLI / Human | `5` (`start`, `list_periods`, `close_period`×2, `verify`) / `0` / `5` / `0` / `1` | `4` (`start`, `close_period`×2, `verify`) / `0` / `4` / `0` / `1` |
| **Typical (month-end close, `M_cl=1`, reconciled, 2 schedules, 1 asset, month audit + `attest_period`, `E_att=0`)** | Tools / ParReads / Rounds / CLI / Human | `21 + 1P` / `4` / `10` / `0` / `3` | `14 + 1P` / `3` / `9` / `0` / `3` (gains explicit preview on `run_depreciation`!) |
| **Worst (year-end catch-up: `M_cl=4` open months closed sequentially + `4×` monthly `run_depreciation` + 1 asset disposal + `E_att=30` entries/receipts attested + annual audit + `backup`)** | Tools / ParReads / Rounds / CLI / Human | `4(10) + 2(dispose) + 4(30) + 6(audit+attest) + 4(annual compliance reads) = 172 + 2P` / `6` / `28+` / `0` / `8` | `4(6) + 2 + 1(get_entries) + 30(get_receipt) + 2(batch attest_receipts & review_entries) + 6 + 2 = 67 + 2P` / `5` / `14` / `0` / `6` |

- **Unsupported steps (honest limits):**
  - **No `confirmed` preview on `books.run_depreciation`** (contradicts `month_end_close.md:6` and `annual_compliance.md:6`).
  - **No multi-month depreciation loop in one call** (`books.run_depreciation` takes one `YYYY-MM`; passing `YYYY-12` alone catches up skipped months in December with an ASC 250 warning rather than posting per-month entries).
  - **No automated closing of multiple periods in one call** (each period requires its own `close_period` preview -> confirm because `close_period` hashes `head_seq`).

---

### W13. Tax Preparation & CPA Package

- **Scope:** Preparing a complete year-end handoff for the CPA (`cpa_handoff` prompt): verifying journal/blobs, confirming all 12 periods are closed and all accounts reconciled, resolving uncategorized tax accounts (`tax_categories`, `set_tax_category`), deciding 1099 status for every vendor (`set_vendor_1099`), collecting missing W-9s and member SSNs into the encrypted TIN vault (`set_w9`, `set_tin`, `get_w9`), setting fixed-asset tax basis / §723 / §704(c) (`set_asset_tax_basis`), running the `vendor_1099` worksheet, passing the `policy.cpa_package_requires_audit` gate (`books.audit(scope="cpa_handoff")` + independent verifier attestations at `policy.attestation_bar`), exporting the CPA zip (`books.export_cpa_package`), checking `tin_gaps` and IIF warnings, and downloading the zip via `wanderbooks download`.
- **Source refs:** `prompts/cpa_handoff.md`, `tools/reports.rs:1124-1380`, `tools/parties.rs:258-475,775-1267`, `tools/tax.rs:9-80`, `tools/assets.rs:356-400`, `tools/audit.rs:239-272,372-730`, `handbook/cpa-handoff.md`, `handbook/1099.md`, `handbook/parties-and-tins.md`, `handbook/attestations-and-audit.md`, `mcp_journeys.rs:1124-1273,2111-2263`, `oracle_mcp.rs:3417-3500`.
- **Exact existing tools & prompts:** prompt `cpa_handoff`; `books.start`, `books.verify(blobs=true)`, `books.list_periods`, `books.reconciliations`, `books.control_check`, `books.tax_categories`, `books.set_tax_category`, `books.list_vendors`, `books.parties`, `books.set_vendor_1099`, `books.begin_upload(purpose="w9")` + `books.set_w9`, `books.set_tin`, `books.get_w9`, `books.vendor_1099`, `books.list_assets`, `books.set_asset_tax_basis`, `books.audit(scope="cpa_handoff")`, `books.workpaper`, `books.attest_receipt`, `books.review_entry`, `books.attest_period`, `books.attestations`, `books.export_cpa_package`, `books.digest`.
- **Needed inputs & dependencies:**
  - **Scope elevation:** `books.vendor_1099`, `books.get_w9`, and `books.export_cpa_package` all require **`books:admin`** (`scopes.rs:118,157,188`), and `books.set_tin`/`books.set_w9` require **`books:post`** (`scopes.rs:155-156`). An agent with only `books:read`+`books:write`+`books:post` is refused on `vendor_1099` and `export_cpa_package`!
  - **Audit gate (`reports.rs:1199-1239`, `audit.rs:245-271`):** Once a book has declared `audits` and holds at least one audit run (or `policy.cpa_package_requires_audit = refuse`), `books.export_cpa_package` refuses with `audit_required` unless an audit of scope `cpa_handoff` or `full` stands at the **current `figure_head`** AND has a `period.attested` claim meeting `policy.attestation_bar` (default for year-level: `reasoning_effort >= high`, `adversarial == true`, `verifier_agents >= 2`). Overriding requires human-supplied `without_audit_reason` (journaled as a decision).
  - **Open drafts gate (`reports.rs:1243-1285`):** Any draft dated `<= as_of` refuses with `open_drafts` unless posted/discarded or overridden with `allow_open_drafts`.
  - **TIN vault isolation (`BS-partner-2`, `tin_files.rs`):** Full TINs go ONLY via `set_tin`/`set_w9` (and W-9 PDF via `begin_upload(purpose="w9")`). The exported CPA zip (and any TIN-bearing CSV) is recorded in `tin_files` so it can never be accidentally filed back into the books (`mcp_journeys.rs:749-828`).
  - **Stale legal thresholds (`handbook/rules-that-change.md`):** The baseline knew the general threshold through 2026. Version 0.1.1 also includes the [published 2027 threshold](https://www.irs.gov/pub/irs-drop/rp-26-35.pdf#page=23). For 2028 and later, `books.vendor_1099` refuses until the agent confirms the applicable figure with the human and passes `threshold` explicitly.

#### Real Current Trace vs Proposed Trace (W13 Typical: Clean Year-End, 12 Closed Months, 1 Missing W-9 + 1 Undecided 1099 Vendor, Existing `cpa_handoff` Audit & Attestation)

- **Current trace:**
  1. Parallel: `books.start()`, `prompts/get(cpa_handoff)`, `books.verify(blobs=true)`, `books.list_periods()`, `books.reconciliations()`, `books.control_check(as_of=year_end)`, `books.handbook(section="cpa-handoff")` [R1].
  2. Parallel tax checks: `books.vendor_1099(year=YYYY)`, `books.list_assets(as_of=year_end)`, `books.attestations(through=year_end, kind="period")` [R2] -> discovers 1 undecided vendor, 1 missing W-9, and confirms `cpa_handoff` audit/attestation standing.
  3. Ask human for 1099 decision, contractor W-9 PDF + TIN, and confirm `include_tins: true` + target folder [H1].
  4. Shell `sha256sum` on W-9 [CLI1]; `books.begin_upload(purpose="w9")` + `books.set_vendor_1099(...)` [R3] -> note: `set_vendor_1099` is a ledger mutation! Does it move `figure_head`? If `vendor_1099_decision` changes figures/audit state, re-check `audit_is_current`!
  5. Shell `wanderbooks upload` W-9 [CLI2]; `books.set_w9(party, tin, tin_type, w9_upload_id, ...)` [R4].
  6. `books.export_cpa_package(as_of=year_end, include_tins=true)` [R5] -> returns `file.download` command + `tin_gaps: []` + IIF `warnings`.
  7. Shell `wanderbooks download --book ... --to <folder>` [CLI3]; `books.digest(since=year_start, as_of=year_end)` [R6].
- **Proposed trace (with P10 `books.period_status` / pre-handoff readiness check + P11 remote download URL option):**
  - Pre-checks collapse steps 1–2 from 9 calls to **3** (`start`, `prompts/get`, `period_status(year)` + `vendor_1099`), saving 6 read calls; all human TIN/audit gates remain 100% preserved!

#### Reproducible Counts & Formulas (W13)

Let `V_u` = undecided 1099 vendors, `W_m` = missing W-9s/TINs collected, `T_u` = uncategorized accounts fixed, `A_b` = assets needing tax basis.

| Scenario | Metric | Current (Formula / Count) | Proposed (P7 + P10 + P11) |
|---|---|---:|---:|
| **Min (everything closed, verified, audited, attested, 0 gaps, `include_tins=true`)** | Tools / ParReads / Rounds / CLI / Human | `8 + 1P` (`start`, `verify`, `list_periods`, `reconciliations`, `control_check`, `vendor_1099`, `export_cpa_package`, `digest`) / `1` / `4` / `1` (`download`) / `1` (confirm TINs & folder) | `5 + 1P` (`start`, `period_status`, `vendor_1099`, `export_cpa_package`, `digest`) / `1` / `4` / `1` (or `0` remote URL) / `1` |
| **Typical (`V_u=1, W_m=1, T_u=0, A_b=0`, existing audit)** | Tools / ParReads / Rounds / CLI / Human | `14 + 1P` / `2` / `6` / `3` (`sha256`, `upload`, `download`) / `1` | `10 + 1P` / `2` / `6` / `3` / `1` |
| **Worst (first handoff: `V_u=5, W_m=3, T_u=4, A_b=3`, needs fresh `cpa_handoff` audit + 2 independent verifier runs attesting 40 entries + `tin_gaps` re-export)** | Tools / ParReads / Rounds / CLI / Human | `9 + 5 + 3(2) + 4 + 3 + 2(audit) + 4(40) + 2(attest_period+attestations) + 2(export×2) + 1 = 194 + 1P` / `4` / `18+` / `8` (`3×2` W-9s + `2×` zip) / `3` | `5 + 5 + 3(2) + 4 + 3 + 2 + 1(get_entries) + 40(get_receipt) + 2(batch attest) + 2 + 2 + 1 = 73 + 1P` / `4` / `12` / `8` / `3` |

- **Unsupported steps (honest limits):**
  - **No tax return preparation or e-filing** (Form 1065, 1120-S, 1120, Schedule C, K-1 tax depreciation, §704(c) ongoing allocations, or 1099-NEC IRIS/FIRE filing — intentionally CPA's responsibility, `docs/mcp-interface.md:2454`, `handbook/cpa-handoff.md:7`).
  - **Remote clients cannot save the CPA zip** without the human running `wanderbooks download` on a machine with the CLI & admin token.
  - **No `books.export_cpa_package` dry-run preview** to inspect `tin_gaps` and IIF warnings before spending disk/CPU zipping all receipts (though `reports.rs:1296-1318` already runs an in-memory dry build when override decisions exist!).

---

### W14. Discrepancies, Audits, and Unusual Transactions

- **Scope:** (a) Investigating discrepancies & running adversarial audits (`audit` prompt: `books.audit` 27 checks + `books.workpaper`, `books.verify(blobs=true)`, `books.control_check`, `books.digest` for `journal_repairs`/`stale_rules`/`control_problems`/`settings_problems`, `books.search_entries`, `books.get_entry`, `books.get_receipt` text + `page_image`, `books.journal_history` incl. rolled-back calls, `books.access_log`, `books.find_attachment`, `books.consolidate_duplicates`, `books.attest_receipt`, `books.review_entry`, `books.attest_period`, `books.attestations`); (b) Handling unusual transactions: multi-currency FX entries (`set_fx_rate` + FX `add_line`), split-entry anti-splitting flags (`post_entry.split_detected`), TIN-in-text refusals & bank-CSV TIN masking, member property contributions with §723/§704(c) basis (`register_asset` + `set_asset_tax_basis`), on-spec projects (`add_project`, `update_project`, `project`), UCC §3-311 "paid in full" warning (`receive_payment(paid_in_full_marking=true)`), bounced-check replacement via `2300 Customer Deposits`, and prior-year bad-debt recoveries (IRC §111).
- **Source refs:** `prompts/audit.md`, `tools/audit.rs:1-780`, `tools/journal.rs:90-137`, `tools/access.rs:58-111`, `tools/reports.rs:708-944`, `tools/evidence.rs:37-360`, `tools/settings.rs:115-160`, `tools/assets.rs:461-645`, `tools/projects.rs:181-400`, `handbook/attestations-and-audit.md`, `handbook/tracing-figures.md`, `handbook/fixed-assets.md`, `handbook/projects.md`, `handbook/invoices-and-bills.md:130-165`, `crates/ledger-core/src/audit.rs:155-235`, `crates/ledger-store/src/audit.rs:88-133`, `agent_surface.rs:62-138`.
- **Exact existing tools & prompts:** prompt `audit`; `books.audit`, `books.workpaper`, `books.verify`, `books.control_check`, `books.digest`, `books.search_entries`, `books.get_entry`, `books.get_receipt`, `books.find_attachment`, `books.consolidate_duplicates`, `books.journal_history`, `books.access_log`, `books.attest_receipt`, `books.review_entry`, `books.attest_period`, `books.attestations`, `books.trial_balance`, `books.profit_and_loss`, `books.balance_sheet`, `books.cash_flow`, `books.set_fx_rate`, `books.register_asset`, `books.set_asset_tax_basis`, `books.asset_labels`, `books.add_project`, `books.update_project`, `books.add_class`, `books.project`, `books.projects`, `books.show`.
- **Needed inputs & dependencies — Major Friction Points:**
  1. **N+1 audit inspection explosion:** `prompts/audit.md` step 3–4 requires reading **every posted entry** in the scope's period against its receipt (`search_entries` -> `E × get_entry` -> `E × get_receipt` -> `E × attest_receipt` -> `E × review_entry`). Because `search_entries` omits lines/parties/instruments and returns only `EntrySummary`, and `attest_receipt`/`review_entry` are strictly 1-per-call, auditing `E=50` entries takes **`1 + 4E = 201` tool calls** (even *before* opening any `page_image`!).
  2. **No anomaly/discrepancy screening filters:** `books.audit` checks 27 deterministic structural/policy invariants (great!), **but** investigating *unusual transactions* (e.g., unusually large amounts, round-dollar expenses, weekend postings, duplicate amounts to the same vendor on adjacent days, or entries lacking party/instrument) has **no server-side filter** on `books.search_entries` (no `min_amount`, `max_amount`, `party`, `missing_receipt`, `missing_party`, `reversal_only` filters), forcing full pagination + `get_entry` loops!
  3. **Journal/access forensics pagination:** `books.journal_history` returns at most 200 lines per call (forward pagination via `after_seq`) and `books.access_log` returns at most 500 records per call (backward pagination via `before`, requires `books:admin`).

#### Real Current Trace vs Proposed Trace (W14 Typical: Monthly Adversarial Audit of `E=20` Posted Entries + 2 Findings Diagnosed via `journal_history`)

- **Current trace:**
  1. Parallel: `books.start(focus="audit")`, `prompts/get(audit)`, `books.audit(through, scope="month")` (preview), `books.verify(blobs=true)`, `books.control_check(as_of=through)` [R1] -> show audit check list to human [H1].
  2. `books.audit(through, scope="month", confirmed=true, preview=digest)` [R2] -> returns findings + `run.id` + `workpaper_attachment`.
  3. Parallel read: `books.workpaper(id=run.id)`, `books.digest(since=month_start, as_of=through)`, `books.search_entries(date_from=month_start, date_to=through)` [R3].
  4. Fetch all 20 entries: `20 × books.get_entry` (parallel batch) [R4].
  5. Fetch all 20 receipts: `20 × books.get_receipt` (parallel batch; plus `page_image` via `books://attachments/{id}/page/1` for any scanned receipts) [R5].
  6. Trace 2 anomalies in journal: `2 × books.journal_history(subject="entry:X")` [R6].
  7. Compare statements to prior period: `2 × trial_balance`, `2 × profit_and_loss`, `2 × balance_sheet` (6 calls) [R7].
  8. Record attestations (separate verifier): `20 × books.attest_receipt` + `20 × books.review_entry` [R8–R9] -> present findings to human [H2].
  9. *(Once findings clean):* `books.attest_period(period, method)` + `books.attestations(through)` [R10].
- **Proposed trace (with P6 `search_entries(include_lines=true)` + P8 comparative statements + P10 batch `attest_receipts` / `review_entries`):**
  1. Parallel: `books.start(focus="audit")`, `prompts/get(audit)`, `books.audit(through, scope="month")` (preview), `books.verify(blobs=true)`, `books.control_check(as_of=through)` [R1] -> human confirms [H1].
  2. `books.audit(confirmed=true, preview=digest)` [R2].
  3. Parallel: `books.digest(...)`, `books.search_entries(date_from, date_to, include_lines=true)` (replaces `20 × get_entry`!), `books.profit_and_loss(..., compare="prior_period")`, `books.balance_sheet(..., compare="prior_period")`, `books.trial_balance(as_of=through)` [R3].
  4. Fetch 20 receipts (`20 × books.get_receipt` in parallel) + `2 × books.journal_history(subject=...)` [R4].
  5. Record batch attestations (independent verifier): `books.attest_receipts([...20...])` + `books.review_entries([...20...])` [R5] -> present findings to human [H2].
  6. `books.attest_period` + `books.attestations` [R6].

#### Reproducible Counts & Formulas (W14)

Let `E` = posted entries audited in scope, `F_inv` = findings traced via `journal_history`, `P_scan` = scanned receipt pages inspected.

| Scenario | Metric | Current (Formula / Count) | Proposed (P6 + P8 + P10) |
|---|---|---:|---:|
| **Min (investigate 1 disputed figure on 1 account: `search_entries` -> `get_entry` -> `journal_history` -> `show`)** | Tools / ParReads / Rounds / CLI / Human | `4` / `0` / `4` / `0` / `0` | `3` (`search_entries(include_lines=true)`, `journal_history`, `show`) / `0` / `3` / `0` / `0` |
| **Typical (monthly adversarial audit, `E=20` entries, `F_inv=2`, `P_scan=0`)** | Tools / ParReads / Rounds / CLI / Human | `16 + 4E + F_inv = 98 + 1P` / `5` / `10` / `0` (or `1` if workpaper PDF downloaded) / `2` | `12 + E + F_inv = 34 + 1P` / `3` / `6` / `0` / `2` |
| **Worst (annual full adversarial audit by 2 verifier agents, `E=200` entries, `P_scan=15` scanned pages, `F_inv=10`, plus `access_log` & `consolidate_duplicates`, 1 re-audit after fixes)** | Tools / ParReads / Rounds / CLI / Human | `22 + 4(200) + 2(200)(second verifier) + 15(page_image) + 10 + 3 = 1,250 + 1P` / `12+` / `25+` / `16` (`15` PNGs + `1` workpaper PDF) / `4` | `18 + 200(get_receipt) + 15R(resource PNGs) + 4(batch attest/review ×2 verifiers) + 10 + 3 = 235 + 1P + 15R` / `6` / `10` / `1` / `4` |

- **Unsupported steps (honest limits):**
  - **No statistical / heuristic anomaly queries** (amount thresholds, duplicate-amount/date detection, out-of-hours postings) on `books.search_entries`.
  - **Self-reported attestation `method` (`audit.rs:18-19`):** The server cannot cryptographically verify whether two independent models/agents actually reviewed entries (documented honestly in `handbook/attestations-and-audit.md:25`).
  - **No automated FX revaluation / unrealized gain-loss tool** (FX rates are stored via `set_fx_rate` and applied per line at entry time via `add_line`, but period-end FX revaluation of foreign-currency monetary balances must be calculated externally and booked via manual `draft_entry`/`add_line`).

---

## 3. Master Summary Table (Typical Scenarios, Current vs Proposed)

*All figures are reproducible static estimates from code analysis (not live telemetry). Human approval/decision counts are preserved except where P3 collapses artificial `head_seq` 1-by-1 confirmation splits into a single multi-item human approval turn.*

| Workflow | Typical Scenario | Current Tools | Proposed Tools | Tool Δ | Current Rounds | Proposed Rounds | CLI (Cur → Prop) | Human (Cur → Prop) | Driving Proposals |
|---|---|---:|---:|---:|---:|---:|---:|---:|---|
| **W1a** Orientation (active) | Start + chart + 1 handbook + 1 truncated read | 4 | 4 | 0% | 2 | 2 | 0 → 0 | 0 → 0 | (Baseline already lean) |
| **W1b** Onboarding (new) | 2-member LLC, starter chart, `K=8` opening lines | 22+1P | 12+1P | **−45%** | 12–17 | 6 | 2 → **0** | 3 → 3 | **P1, P5** |
| **W2** Ordinary Exp/Inc | 2-line receipt-backed expense + `show`/`digest` | 11 | 7 | **−36%** | 7 | 5 | 2 → 2 | 1 → 1 | **P1** |
| **W3** Receipt Ingestion | 1 new PDF uploaded, matched, annotated | 6 | 4–5 | **−17–33%** | 4–5 | 3–4 | 2 → 2 (0 remote) | 0–1 → 0–1 | **P6, P11** |
| **W4** Bank CSV Import | `N=25` rows, `U=5` unmapped, `D=2` dups, `parties=require` | 93 | 20 | **−78%** | 14 | 7 | 3 → **2** | 3 → 2 | **P1, P3, P4** |
| **W5** Reconciliation | 1 bank acct, `M=35` lines, 1 missing bank fee | 52+1P | 15+1P | **−71%** | 13–16 | 11 | 2 → 2 | 3 → 3 | **P1, P2, P3** |
| **W6** Missing Receipts/Issues | Weekly triage (16 items truncated in `start`) | 22 | 13 | **−41%** | 9 | 7 | 4 → 4 | 2 → 2 | **P6, P7** |
| **W7** AP & AR | AR invoice cycle + AP bill cycle (1+1) | 19 | 18 | −5% *(−58% rounds on batch)* | 15 | 14 *(batch: 24→10)* | 4 → 4 | 5 → 5 *(batch: 12→4)* | **P3** |
| **W8** Recurring & Schedules | 2 schedules + 4 recurring w/ receipts | 26 | 18 | **−31%** | 7 | 6 | 8 → 8 | 2 → 2 | **P3, P9** |
| **W9** Payroll | 3 employees + register + Fed & State taxes | 20 | 11 | **−45%** | 8 | 7 | 2 → 2 | 3 → 3 | **P3, P9** |
| **W10** Corrections/Reversals | Reverse + replace 1 posted 2-line entry | 11 | 7 | **−36%** | 9 | 4 | 0 → 0 | 2 → 1 | **P1, P3** |
| **W11** Comparative Reports | YoY 3-statement review + 3 variance drills | 17 | 8 | **−53%** | 4 | 3 | 1 → 1 | 0 → 0 | **P6, P8** |
| **W12** Month-End Close | Close 1 reconciled month + schedules + depr + audit | 21+1P | 14+1P | **−33%** | 10 | 9 | 0 → 0 | 3 → 3 | **P3, P9, P10** |
| **W13** Tax Prep & CPA Pkg | Year-end handoff + 1 undecided 1099 + 1 W-9 | 14+1P | 10+1P | **−29%** | 6 | 6 | 3 → 3 | 1 → 1 | **P7, P10, P11** |
| **W14** Discrepancies/Audit | Monthly adversarial audit (`E=20` entries, 2 traces) | 98+1P | 34+1P | **−65%** | 10 | 6 | 0 → 0 | 2 → 2 | **P6, P8, P10** |

---

## 4. Concrete Improvement Proposals (No Code Mode)

Every proposal preserves Wanderbooks' core invariants: exact `Decimal` strings (`server.rs` INVARIANT 3), preview-before-post (`server.rs` INVARIANT 4), server-side receipt enforcement (`server.rs` INVARIANT 5), D-46 zero-bytes-in-context (`files.rs`), BS-partner-2 TIN vault isolation (`tin_files.rs`), and immutable posted history (`AGENTS.md`).

---

### P1. Atomic Multi-Line Draft Creation & In-Place Draft Line Replacement

- **Target workflows:** W1b (onboarding opening balances), W2 (expenses/income/payouts/templates), W4 (bank import recategorization), W5 (missing bank fees), W10 (corrections/reversals).
- **Exact change:**
  1. Add optional fields to `books.draft_entry` (`DraftEntryParams` in `types.rs` / `tools/entries.rs:167-268`):
     - `lines?: Vec<AddLineInput>` (each `{account, side, amount, foreign_currency?, foreign_amount?, fx_rate?, class?}`)
     - `upload_id?: String` / `existing_attachment_id?: u64` (mutually exclusive, matching `create_bill` / `write_off_invoice`)
     - `return_preview?: bool` (when `true` and lines are supplied & balanced, returns `PostEntryOut` preview + `preview` digest in the same response, posting nothing)
  2. Add the same optional `party?`, `instrument?`, `upload_id?`, `existing_attachment_id?`, `return_preview?` to `books.record_payout` and `books.draft_from_template`.
  3. Add narrow tool `books.replace_draft_lines` (`Scope::Write`, drafts only): replaces all lines on an unposted draft atomically (refused if posted or discarded), clearing any prior `entry.approved` approvals (matching `approve_entry`'s contract that changing lines invalidates approvals).
- **Before / After & Quantified Savings:**
  - *Manual `L`-line entry:* `3 + L` calls / `4` rounds -> **`2` calls / `2` rounds** (`draft_entry(lines, return_preview=true)` -> human confirm -> `post_entry(confirmed=true)`). Saves `1 + L` tool calls and `2` rounds on **every** manual entry (`L=2`: −60% calls; `L=8` opening balance: −82% calls).
  - *Recategorizing `U` imported drafts:* `5U` calls (`discard`×2 + `draft` + `2×add_line`) -> **`U` calls** (`replace_draft_lines`), saving `4U` calls and eliminating `U` discard confirmations.
- **Implementation complexity:** **Medium.** `books.draft_entry` multi-line + attachment + preview is pure `crates/ledger-mcp` (reuses `store.create_entry`, `store.add_line`, `store.attach_receipt`, and `post_entry`'s preview builder inside one existing `calls.rs` write transaction!). `books.replace_draft_lines` requires a new journal event `entry.lines_replaced` in `ledger-core` + `ledger-store` gated by a new journal format feature (e.g., `draft_line_edit`, following `drafts_v2`).
- **Backward compatibility:** 100% additive on `draft_entry` / `record_payout` / `draft_from_template` (existing empty-draft + `add_line` callers unchanged). `books.replace_draft_lines` is a new `Scope::Write` tool in `scopes.rs` and `calls.rs`.
- **Accounting, security & formal implications:**
  - *Accounting:* Drafts remain completely out of all reports (`BS-entry-5`). `return_preview: true` still **never posts**; human confirmation via `books.post_entry(confirmed=true, preview=digest)` remains mandatory.
  - *Security:* `upload_id` passes through the exact same `take_file` + `refuse_tin_file` + `files::filed` checks; `request_key` wraps the entire atomic draft creation as one `calls.rs` transaction (all-or-nothing rollback if any line or attachment fails!).
  - *Formal methods:* Adding `lines` to `draft_entry` touches **zero** `ledger-core` arithmetic or Lean steps (replays existing `CreateEntry` + `AddLine` steps). Adding `replace_draft_lines` requires a new `Step::ReplaceDraftLines` constructor and preservation proof in `bookspec/lean/Bookspec/` (drafts only: preserves `PostedImmutable`, `Balanced`, `NoDraftInClosedPeriod`, and clears draft approvals) plus pin update (`verify/lean/lakefile.toml` + `Cargo.toml`).
- **Acceptance criteria:**
  - `spec_mcp.rs`: test atomic rollback when line 3 of 3 has an invalid account/amount (journal byte-for-byte unchanged, upload claim unspent); test `return_preview=true` returns a digest accepted verbatim by `books.post_entry(confirmed=true, preview=...)`.
  - `agent_evals/`: verify `receipt_backed_post.json` and `onboarding_to_first_post.json` still pass unchanged, and add an atomic-draft eval achieving `≤ 2` write calls per entry.
  - If `replace_draft_lines` is included: `just prove` passes with new bookspec Lean theorem; `approve_entry` invalidation test passes; `books.post_entry` returns `stale_preview` if lines were replaced after preview.

---

### P2. Batch Line Clearing on `books.mark_cleared`

- **Target workflows:** W5 (bank & credit card reconciliation), W12 (month-end close).
- **Exact change:** Extend `MarkClearedParams` (`tools/reconciliation.rs:78-98`) backward-compatibly so callers pass **either** the existing single-line `{entry_id, line_index, cleared}` **or** `lines: Vec<{entry_id: u64, line_index: usize, cleared: bool}>` (mutually exclusive, max e.g. 500 lines per call). Validate **all** `(entry_id, line_index)` entries upfront before journaling any `line.cleared` event (all-or-nothing, `server.rs` INVARIANT 2).
- **Before / After & Quantified Savings:**
  - *Reconciling an account with `M` statement lines:* `M` calls -> **`1` call**.
  - Typical (`M=35`): saves **34 tool calls** (−65% of W5 total calls) and 34 journaled `call` transactions.
  - Worst (`A=3, M=50` each = 150 lines): saves **147 tool calls**.
- **Implementation complexity:** **Low.** Pure `crates/ledger-mcp/src/tools/reconciliation.rs` + `types.rs`. Uses `calls.rs` single-transaction framing; no journal format change needed because it emits existing `line.cleared` events inside one call transaction.
- **Backward compatibility:** 100% backward-compatible (existing single-line calls unchanged; same tool name, same `Scope::Write`).
- **Accounting, security & formal implications:**
  - *Accounting:* Clearing flags do not alter balances or posted lines; `books.reconcile(confirmed=true)` still enforces `difference == 0.00` against the recorded statement (`reconciliation.rs:229-277`).
  - *Security:* Validating all targets before the first write guarantees a bad `(entry_id, line_index)` leaves the journal byte-for-byte untouched.
  - *Formal methods:* Zero changes to `ledger-core` kernel or Lean model.
- **Acceptance criteria:**
  - `spec_mcp.rs`: test mixed valid + invalid line in `lines` refuses with zero journal changes; test both single-line and batch payloads produce identical `books.reconcile` balances and cleared lists; test `cleared: false` un-clearing in batch.

---

### P3. Target-Scoped Preview Digests & Batch Confirm (`books.post_entries`)

- **Target workflows:** W2 (batch posting), W4 (bank import posting), W5 (multi-account reconciliation), W7 (batch AP bills / AR invoices / payments), W8 (recurring batch), W9 (multi-agency tax remittances), W10 (multi-entry reversals & reverse+replace).
- **Exact change:**
  1. Replace global `head_seq` in `Preview::operation` (`tools/helpers.rs:854-865`) with **target-scoped state digests** (matching `books.post_entry` at `entries.rs:432-442` and `books.discard_draft` at `drafts.rs:219-225`) for tools whose effect depends only on a narrow target slice:
     - `books.reverse_entry`: hash target entry's canonical state + whether already reversed + period status of `date` + `settings_seq`.
     - `books.reconcile`: hash target account's cleared/uncleared lines through `statement_date` + statement record + account's last reconciliation + `settings_seq`.
     - `books.receive_payment` / `books.pay_bill` / `books.write_off_invoice`: hash referenced document(s)' canonical `doc_state` + `settings_seq` (plus period status of `date`).
     - `books.create_bill`: hash vendor id + `vendor_ref` duplicate-check state + line account states + `settings_seq` (note: `books.create_invoice` **must keep** invoice-sequence dependency because sequential invoice numbering `BS-arap-4` depends on the last issued invoice number!).
     - `books.dispose_asset`: hash target asset state + posted depreciation entries for that asset + `settings_seq`.
     - Keep global `head_seq` (or `figure_head`) for genuinely book-wide operations: `books.close_period`, `books.run_schedules`, `books.consolidate_duplicates`, `books.audit`, and `books.purge_tin`.
  2. Also return `file: HandedFile` (download command for the issued PDF) directly from `books.create_invoice(confirmed=true)` alongside `attachment_id` and `sha256`, saving the follow-up `books.document(pdf=true)` call.
  3. Add `books.post_entries` (`Scope::Post`, `entries: Vec<{entry_id, preview, expected_total?}>`, `confirmed: true`): verifies every draft's preview digest, receipt gate, party gate, and approval gate upfront, then posts all atomically inside one `calls.rs` transaction (refusing whole with per-entry guard details if any fails).
- **Before / After & Quantified Savings:**
  - *Batch of `B=5` bills/payments or `R=5` reversals:* Current forces `B` sequential preview->confirm human turns because confirming #1 triggers `stale_preview` on #2..#B. Proposed allows **1** parallel preview turn -> **1** human approval turn -> **1** confirm turn (saves `B - 1` human rounds and `2(B - 1)` inference rounds!).
  - *Reverse + replace 1 entry (W10):* Collapses 2 human rounds and 9 inference rounds down to **1** human round and **4** inference rounds.
  - *Posting `P_r=13` bank-import drafts (W4):* `13` `post_entry` confirm calls -> **`1` `post_entries` call**.
- **Implementation complexity:** **Medium.** Pure `crates/ledger-mcp` (`helpers.rs`, `entries.rs`, `reconciliation.rs`, `documents.rs`, `settlements.rs`, `write_offs.rs`, `assets.rs`). No journal format change.
- **Backward compatibility:** 100% compatible (digest format stays 64-char SHA-256 hex string; `books.post_entry` unchanged; `books.post_entries` is additive).
- **Accounting, security & formal implications:**
  - *Accounting & Safety (D-50 check!):* Note that `helpers.rs:831` cites owner decision D-50 ("a post by another session in between forces a re-preview"), which **already** exempted `books.post_entry` (`entries.rs:431`: "Another session's unrelated post does not disturb it") and `books.discard_draft`. Extending the exact same target-scoped invariant to `reverse_entry`, `reconcile`, `create_bill`, `receive_payment`, `pay_bill`, `write_off_invoice`, and `dispose_asset` **still detects every relevant drift** (e.g., another session reversing the same entry, clearing a line on the same account, paying the same invoice, closing the target period, or changing any setting) while removing false-positive `stale_preview` cascades on unrelated writes. **Decision note for owner:** confirm relaxing D-50 from global `head_seq` to target-scoped state hash on those 7 tools (while keeping global `head_seq` on `close_period`, `audit`, `run_schedules`, `consolidate_duplicates`, and invoice-sequence-scoped hash on `create_invoice`).
  - *Security:* `books.post_entries` requires every entry's own `preview` digest and enforces all guards (`receipt_required`, `party_required`, `party_shares`, `approval_required`, `stale_preview`) before posting line 1.
  - *Formal methods:* Zero changes to `ledger-core` or Lean.
- **Acceptance criteria:**
  - `spec_mcp.rs`: test that posting an unrelated entry does NOT invalidate a `reverse_entry` or `reconcile` preview on a different entry/account, while clearing a line on the same account or changing a setting DOES return `stale_preview`.
  - Test `books.post_entries` fails atomically (zero entries posted) if entry #3 of 5 fails `receipt_required` or `stale_preview`.

---

### P4. Single-Pass Bank CSV Import: Auto-Archive, Dry-Run Preview, Deduplication, Sign Inversion & Party/Instrument Rules

- **Target workflows:** W4 (bank & credit card CSV import and categorization).
- **Exact change:** Extend `ImportBankCsvParams` (`tools/entries.rs:709-880`) with optional parameters:
  - `file_as_import_source?: bool` — archives the uploaded CSV bytes directly as `category: "import_source"` linked to `bank_account_code` (deduplicating by SHA-256 if already filed), eliminating the double upload!
  - `preview?: bool` — dry-run mode (no writes, no `request_key` needed, upload claim **NOT spent**): parses CSV, checks date ambiguity and closed periods, matches `rules` and `party_rules`, flags probable duplicates against existing posted/draft entries on `bank_account_code` (same date + exact amount), and returns parsed rows + `unmapped_rows` + `duplicate_candidates` + `masked` TIN warnings!
  - `skip_rows?: Vec<usize>` and `row_overrides?: HashMap<usize, {offset_code?, party?, class?, description?}>` — lets the agent apply human-approved categorizations and skip duplicates in the real import call!
  - `party_rules?: HashMap<String, String>` (longest-match substring -> party id/name), `instrument?: String` (default payment instrument tagged on every imported draft, e.g., company debit/credit card), and `invert_signs?: bool` (for positive-charge credit-card CSVs).
- **Before / After & Quantified Savings:**
  - *Typical monthly bank CSV (`N=25, U=5, D=2`, `parties="require"`, archive source):*
    - Uploads: **2 uploads (`3` CLI steps) -> `1` upload (`2` CLI steps)**.
    - Calls: **`93` calls -> `20` calls (−78%)** (with P1/P3).
    - Inference rounds: **`14` -> `7` (−50%)**.
- **Implementation complexity:** **Medium.** Pure `crates/ledger-mcp/src/tools/entries.rs` + `crates/ledger-import` (for `invert_signs` and row-index tracking). No journal format change; reuses `store.file_document`, `store.create_entry`, `store.add_line`, `store.set_entry_party`, `store.set_entry_instrument`.
- **Backward compatibility:** 100% additive; existing `books.import_bank_csv` calls behave identically. Note: in `scopes.rs`, `preview: true` should require `books:read` or `books:write` (consistent with `PostWhenConfirmed` previews) and `calls.rs::is_write_call` should treat `preview: true` as non-writing (no `request_key`, upload claim retained).
- **Accounting, security & formal implications:**
  - *Accounting:* Imported rows still land strictly as **drafts** (never auto-posted); duplicate detection is advisory/explicit (`skip_rows` chosen after human review), never silently dropping bank lines.
  - *Security:* D-46 fully preserved (CSV bytes never enter LLM context — only masked parsed transaction rows appear in preview); `file_as_import_source` runs `refuse_tin_file` or respects bank-CSV masking policy (note: check `tin_files.rs` interaction — `handbook/files-in-out.md:12` already notes bank CSVs with non-SSN 9-digit references pass `file_document` unless matching a vault TIN or hyphenated SSN/EIN; if a raw bank CSV contains a hyphenated SSN/EIN, `file_as_import_source` must refuse filing the raw unmasked bytes just as `file_document` does today!).
  - *Formal methods:* Zero changes to `ledger-core` kernel or Lean.
- **Acceptance criteria:**
  - `mcp_journeys.rs`: test `preview: true` writes 0 journal lines, leaves `upload_id` claim reusable for the subsequent real import, flags an already-posted same-date/same-amount entry as a duplicate candidate, and `file_as_import_source: true` files & links the CSV to `bank_account_code` in one upload.
  - `oracle_mcp.rs`: test `invert_signs: true` puts positive credit-card charges on Credit Liability / Debit Expense.

---

### P5. Direct Starter Chart Application (`books.apply_chart_template`)

- **Target workflows:** W1b (new-book onboarding — especially remote/web agents without shell access).
- **Exact change:** Add `books.apply_chart_template` (`Scope::Write`, `tools/chart.rs`): takes `{entity_type, owners, include_codes?, exclude_codes?, rename?: HashMap<code, name>, extra_accounts?: Vec<AddAccountParams>, apply_settings?: bool, decided_by?: String}` — rehearses the entire starter chart on a cloned ledger (matching `import_chart_csv`'s all-or-nothing guarantee at `chart.rs:403-420`) and creates all accounts in one write transaction, optionally applying the template's default settings in the same call or leaving them for `books.set_setting`.
- **Before / After & Quantified Savings:**
  - *Local onboarding:* Removes temp-file write + `sha256sum` + `begin_upload` + `wanderbooks upload` + `import_chart_csv` (**−2 CLI steps, −2 tool calls, −3 inference rounds**).
  - *Remote/web onboarding (no shell):* Replaces `35 × books.add_account` with **`1` call** (**−34 tool calls, −30+ rounds**).
- **Implementation complexity:** **Low.** Pure `crates/ledger-mcp/src/tools/chart.rs`, reusing `ledger_import::chart_template` and `import_chart_csv`'s rehearsal loop.
- **Backward compatibility:** Purely additive new tool (`books.chart_template` remains read-only for proposal/review; `books.import_chart_csv` remains for user-supplied custom spreadsheets).
- **Accounting, security & formal implications:**
  - *Accounting:* Rehearsed whole on clone before writing; enforces `policy.require_tax_category` and duplicate/hierarchy rules identically to `import_chart_csv`.
  - *Security:* Zero violation of D-46 because starter templates are server-generated constants inside `ledger-import`, not user files. If `apply_settings: true` is used, scope check must escalate to `Scope::Post` (matching `books.set_setting`), or keep `apply_chart_template` strictly chart-only (`Scope::Write`) so `books.set_setting` retains clear separation of privilege! **(Recommended: keep chart-only, `Scope::Write`, and pair with 1 `books.set_setting` call.)**
  - *Formal methods:* Zero changes to `ledger-core` or Lean.
- **Acceptance criteria:**
  - `mcp_journeys.rs`: verify `books.apply_chart_template("partnership", ["Ann", "Bo"])` produces byte-for-byte identical chart state to `chart_template` -> `upload` -> `import_chart_csv`.

---

### P6. Rich Entry Search & Batch Entry Read (`books.search_entries` Enhancements + `books.get_entries`)

- **Target workflows:** W3 (receipt matching), W6 (missing receipts triage), W11 (variance drill-down), W14 (discrepancy hunting & adversarial audits).
- **Exact change:**
  1. Extend `SearchEntriesParams` (`tools/entries.rs:664-707`) with optional filters & projection flags:
     - `account?: String` (accepts account code OR id via `resolve_account`, alongside existing `account_id`)
     - `status?: "posted" | "draft" | "all"` (default `"posted"` for 100% backward compatibility)
     - `party?: String` (resolve via `resolve_party`), `missing_party?: bool`, `missing_receipt?: bool`
     - `amount?: String`, `min_amount?: String`, `max_amount?: String` (exact `Decimal` strings)
     - `include_lines?: bool` (default `false`; when `true`, returns full `GetEntryOut`-equivalent lines, party, instrument, and receipt IDs, capped at e.g. `limit <= 100` to keep payloads bounded!)
  2. Add `books.get_entries` (`Scope::Read`, `entry_ids: Vec<u64>`, max 100): batch read returning `Vec<GetEntryOut>`.
- **Before / After & Quantified Savings:**
  - *Auditing `E=20` entries (W14):* `1 search + 20 get_entry` (`21` calls, 2 rounds) -> **`1` call, 1 round** (`−95%` entry-fetch calls).
  - *Auditing `E=200` entries (W14 worst):* `201` calls -> **`2` calls** (2 pages of 100).
  - *Receipt matching by exact amount (W3):* `search` + `list_drafts` + `N × get_entry` -> **`1` call** (`search_entries(status="all", amount="42.50", date_from=..., date_to=..., include_lines=true)`).
- **Implementation complexity:** **Low–Medium.** `crates/ledger-mcp/src/tools/entries.rs` + `ledger-store` query helper (already holds full `Ledger` in memory under `Store`, so filtering in memory over `posted_entries()`/`drafts()` is fast and deterministic!).
- **Backward compatibility:** 100% additive; default parameters return identical `EntrySummary` rows.
- **Accounting, security & formal implications:**
  - *Accounting:* Read-only; exact `Decimal` comparison (`parse_amount`), never float comparisons.
  - *Security:* Never exposes TINs (entries hold no TINs; `books:read` scope). Bounding `limit` (e.g., `<= 100` when `include_lines=true`) prevents context-window blowup.
  - *Formal methods:* Zero changes to `ledger-core` or Lean.
- **Acceptance criteria:**
  - `spec_mcp.rs`: test `include_lines=true` matches `books.get_entry` field-for-field on every returned entry; test `missing_receipt=true` matches `ledger_core::evidence::requirement` (same oracle as `digest` and `attention.rs`); test `amount` refuses non-decimal strings.

---

### P7. Untruncated `books.needs_attention` Tool & Honest `books.start` Truncation Reporting

- **Target workflows:** W1a (orientation), W6 (missing receipts & outstanding issues), W12 (month-end close), W13 (CPA handoff readiness).
- **Exact change:**
  1. Add `books.needs_attention` (`Scope::Read`, `read_only_hint = true`): calls the exact same `ledger_package::attention::find_with` used by `books.start` and the desktop viewer, with optional filters `severity?: "problem"|"todo"|"info"`, `kind?: String` (any of the 39 kinds, e.g., `missing_receipt`, `member_paid`, `extraction_failed`, `invoice_never_sent`), `limit?: u32` (default 50, max 200), `offset?: u32`.
  2. Fix `books.start` (`tools/kept.rs:1306-1359`, drift D5) so whenever `needs_attention.items` or `drafts.awaiting_evidence` are truncated by the 12/10 cap or `START_MAX = 8192` byte cap, `truncated` explicitly reports `"needs_attention: N more (books.needs_attention)"` and `"drafts.awaiting_evidence: N more (books.list_drafts)"`.
- **Before / After & Quantified Savings:**
  - *Weekly triage with >12 attention items (W6):* Replaces 5–9 scattered read calls (`list_drafts`, `digest`, `open_items`, `documents`×2, `vendor_1099`, `list_assets`, `list_periods`) + still missing 3 kinds -> **`1` call** returning all 39 kinds with exact `tool`+`args` pointers!
- **Implementation complexity:** **Low.** Pure `crates/ledger-mcp/src/tools/kept.rs` (wrapping existing `ledger_package::find`).
- **Backward compatibility:** 100% additive; `books.start` stays strictly `<= 8 KiB` (`START_MAX`).
- **Accounting, security & formal implications:**
  - *Accounting:* Single source of truth (`ledger_package::attention`) guarantees 100% parity between viewer, `books.start`, and `books.needs_attention`.
  - *Security:* Read-only (`books:read`); exposes zero TINs or file bytes. Note: `Integrity::check` hashes all blobs on disk (`attention.rs:220-238`) — `books.needs_attention` should accept `check_files?: bool` (default `false` or reuse cached integrity) so repeated paginated calls don't re-hash gigabytes of receipts!
  - *Formal methods:* Zero changes to `ledger-core` or Lean.
- **Acceptance criteria:**
  - `agent_surface.rs`: test `books.start` with 20 attention items reports exact truncation count in `truncated` pointing to `books.needs_attention`, and `books.needs_attention` returns all 20 items matching `ledger_package::find` exactly.

---

### P8. Native Comparative & Multi-Period Reporting in MCP Report Tools + Inline `tax_summary` / `members_equity`

- **Target workflows:** W11 (comparative & financial reporting), W12 (month-end close), W14 (audit variance review).
- **Exact change:**
  1. Add optional `columns?: "total" | "month" | "quarter" | "year"` and `compare?: "prior_period" | "prior_year"` (mutually exclusive with non-`total` `columns`, matching `books.show` rules at `server.rs:1157-1190`) to `books.profit_and_loss`, `books.balance_sheet`, and `books.cash_flow`.
  2. Compute exact `Decimal` period-over-period `change` (`current - prior`) and optional `change_pct` (explicitly `null` when prior is `0.00`, computed with `Decimal` arithmetic in `ledger-core`/`ledger-package`, never `f64`!) inside the server.
  3. Add inline read-only tools `books.tax_summary` and `books.members_equity` (both `Scope::Read`, supporting `compare` where applicable) so agents don't have to invoke `books.export(..., format="json")` + `wanderbooks download` just to read tax-line totals or member capital movements!
- **Before / After & Quantified Savings:**
  - *YoY 3-statement review (W11):* `6` report calls + LLM arithmetic -> **`3` calls** with exact engine-computed `Decimal` deltas.
  - *12-month monthly P&L + BS trend (W11 worst):* `24` report calls + `2` JSON exports (`2` CLI downloads) -> **`2` report calls + `2` inline reads (`0` CLI downloads)** (**−85% calls**).
- **Implementation complexity:** **Medium.** Reuses the comparative/column date-slicing logic that `ledger-gui` already uses for `books.show` (extracting shared column/comparison builder into `ledger-package` so GUI and MCP never diverge!).
- **Backward compatibility:** 100% additive; omitted `columns`/`compare` returns existing schema unchanged.
- **Accounting, security & formal implications:**
  - *Accounting:* Eliminates LLM subtraction/percentage errors on financial variances! Preserves `AGENTS.md` non-negotiable #1 (`Decimal` only, no `f32`/`f64`, all output amounts as decimal strings with ≥2 places) and #4 (pure function of ledger). Enforces the same `<= 240` column cap as `books.show`.
  - *Security:* Read-only (`books:read`); `members_equity` exposes no TINs (capital account figures only).
  - *Formal methods:* Any new delta/ratio arithmetic goes into `ledger-core::kernel` (or `ledger_core::money::sub_exact`), with Kani harness + `tests/kernel_bridge/` property test!
- **Acceptance criteria:**
  - `oracle_mcp.rs`: verify `profit_and_loss(columns="month")` columns sum to `profit_and_loss(columns="total")` to the exact cent; verify `compare="prior_year"` deltas equal `sub_exact(curr, prior)` for every account line and total; verify `strict: true` applies to the ending date.

---

### P9. Recurring, Depreciation & Payroll Completeness + Preview Parity + Prompt/Doc Drift Fixes

- **Target workflows:** W1b (onboarding), W7 (AR/AP docs), W8 (recurring entries), W9 (payroll), W12 (month-end/year-end close).
- **Exact change:**
  1. **Recurring entries (`tools/schedules.rs`):**
     - Add optional `party?`, `instrument?`, `class?` (per line) to `books.create_recurring`, carried onto every generated draft.
     - Add `books.update_recurring` / `books.retire_recurring` (`Scope::Write` or `Post`, journaled `recurring.updated` / `recurring.retired`, preserving history of generated occurrences).
     - Lower `books.run_recurring` scope from `Scope::Post` to `Scope::Write` (it only creates drafts!) and add optional `preview?: bool` (or `confirmed` pattern) so agents can see due occurrences before generating drafts.
  2. **Preview parity on immediate-post tools:** Add `confirmed?: bool` + `preview?: String` (`PostWhenConfirmed`, `C`) to `books.run_depreciation`, `books.run_payroll`, `books.remit_payroll_taxes`, and `books.void_document` — plus optional `upload_id?`/`existing_attachment_id?` on `run_payroll` & `remit_payroll_taxes`.
  3. **Split payroll tax remittance (`tools/payroll.rs:91-135`):** Add optional `accounts?: Vec<String>` (specific payroll payable codes, e.g., `["2110","2120","2130"]` for IRS vs `["2140"]` for State) or `payables?: Vec<String>` to `books.remit_payroll_taxes`, defaulting to all outstanding payroll payables when omitted.
  4. **Fix all 4 verified prompt/handbook/spec drifts (D1–D4):**
     - `prompts/onboard.md:4`: remove false claim that `books.set_setting` previews (or add `confirmed` to `set_setting`).
     - `prompts/month_end_close.md:6` & `prompts/annual_compliance.md:6`: align with actual `confirmed` preview support (resolved once `run_depreciation` and `run_recurring` preview!).
     - `handbook.rs:331-332` (`connect_text`) & `handbook/evidence-and-receipts.md:7`: update to reflect that `create_invoice`, `create_bill`, `receive_payment`, `pay_bill` **do** preview-and-confirm (and `create_bill` attaches the bill PDF inline).
     - `docs/mcp-interface.md:861-868`: add the 11th guard code `audit_required`.
- **Before / After & Quantified Savings:**
  - *Payroll with Federal + State taxes (W9):* `20` calls -> **`11` calls (−45%)** and eliminates error-prone manual 6-line journal entries!
  - *Recurring entries (W8):* Eliminates `R` per-run `set_entry_party` calls and eliminates monthly `discard_draft` ×2 cleanup on canceled subscriptions.
  - *Safety gain:* Closes the dangerous preview gap where `run_depreciation`, `run_payroll`, `remit_payroll_taxes`, and `void_document` currently post immediately without server preview!
- **Implementation complexity:** **Medium–High.**
  - Prompt/doc fixes + `run_depreciation`/`run_payroll`/`remit_payroll_taxes`/`void_document` previews + `remit_payroll_taxes` account filter: **Low–Medium** (mostly `ledger-mcp` + small `ledger-core`/`ledger-store` filter on `remit_payroll_taxes`).
  - `party`/`instrument`/`class` on `RecurringEntry` + `retire_recurring`: **Medium** (requires a journal format feature in `ledger-core` + `ledger-store`).
- **Backward compatibility:**
  - **Breaking-change watch:** Adding mandatory `confirmed: true` + `preview` to `run_depreciation`, `run_payroll`, `remit_payroll_taxes`, and `void_document` changes existing callers (and `mcp_journeys.rs` / `oracle_mcp.rs` tests) that currently call them without `confirmed`. Roll out cleanly in one coordinated release (just as P4b S4.4 upgraded `create_invoice`/`create_bill`/`receive_payment`/`pay_bill` to `PostWhenConfirmed`!) and update `scopes.rs` (`P` -> `C`) + `next_steps.rs`.
- **Accounting, security & formal implications:**
  - *Accounting:* Previewing `run_payroll`, `remit_payroll_taxes`, `run_depreciation`, and `void_document` strictly **improves** accounting safety ("No silent posts, ever", `docs/mcp-interface.md:2434`). Partial `remit_payroll_taxes` prevents mis-attributing state withholding to the IRS.
  - *Security:* Moving `run_payroll`, `remit_payroll_taxes`, `run_depreciation`, `void_document` from `P` to `C` lets `books:write` tokens preview them while keeping `books:post` required to commit (`scopes.rs` INVARIANT 3).
  - *Formal methods:* `remit_payroll_taxes` with account subset must preserve `Balanced` (debits to selected payroll liability accounts == credit to cash, refused if any selected account is not a payroll liability or exceeds its balance); `retire_recurring` preserves all posted entries. Update `bookspec/lean` if `RecurringEntry` or `RemitPayrollTaxes` step changes.
- **Acceptance criteria:**
  - `scopes.rs`: `a_tool_that_takes_confirmed_posts_only_when_confirmed` passes for all newly previewed tools.
  - `oracle_mcp.rs`: test split Federal vs State `remit_payroll_taxes` leaves each liability at `0.00` and tags each entry with its own agency party.
  - `prompts.rs` / `handbook.rs` tests: verify zero drift between prompt/connect-text claims and `scopes.rs` `PostWhenConfirmed` table!

---

### P10. Close/Audit Read Bundle (`books.period_status`) & Batch Attestation (`books.attest_receipts`, `books.review_entries`)

- **Target workflows:** W12 (month-end & year-end close), W13 (CPA handoff readiness), W14 (adversarial audits).
- **Exact change:**
  1. Add `books.period_status` (`Scope::Read`, `{period?: "YYYY-MM", year?: i32}`): returns a single compact readiness snapshot combining `list_periods` slice, `conventions(kind="close_step")`, open drafts in range, unreconciled accounts, due schedules/recurring/depreciation counts, `control_check`, latest `audit` standing & `attestations` count, and `backup` standing — replacing 6–9 separate orientation reads at close/handoff time.
  2. Add batch attestation tools `books.attest_receipts` (`items: Vec<AttestReceiptParams>`, max 100) and `books.review_entries` (`items: Vec<ReviewEntryParams>`, max 100), both `Scope::Write`: validate all items upfront, compare every `(attachment_id, entry_id, amount, date)` independently against the ledger (recording `disagrees` accurately per item, never short-circuiting or smoothing!), and journal all claims in one `calls.rs` transaction.
- **Before / After & Quantified Savings:**
  - *Month-end close & CPA handoff readiness reads (W12/W13):* `6–9` read calls -> **`1` call**.
  - *Adversarial audit of `E=20` entries (W14):* `40` attestation write calls -> **`2` calls** (`1` `attest_receipts` + `1` `review_entries`). On `E=200` annual audit (2 verifiers): **`800` calls -> `4` calls**!
- **Implementation complexity:** **Low–Medium.** Pure `crates/ledger-mcp` (`tools/periods.rs` or `tools/reports.rs` + `tools/audit.rs`), reusing existing store methods.
- **Backward compatibility:** 100% additive; existing single-item `attest_receipt` and `review_entry` unchanged.
- **Accounting, security & formal implications:**
  - *Accounting:* Read-only (`period_status`) and non-figure-moving (`attest_*`, `audit.rs` INVARIANT 6).
  - *Security:* Every item in `attest_receipts` still carries its own read `amount` and `date`, compared individually against the entry, and `disagrees == true` still never counts (`audit.rs` INVARIANT 1). Risk to monitor: batching makes it slightly easier for a sloppy verifier agent to rubber-stamp; mitigate by requiring explicit per-entry `amount` and `date` read off the receipt (no default/auto-fill) and keeping `method` self-reported transparently per `audit.rs` INVARIANT 3.
  - *Formal methods:* Zero changes to `ledger-core` kernel or Lean.
- **Acceptance criteria:**
  - `agent_surface.rs` / `mcp_journeys.rs`: test `attest_receipts` records an agreeing item as `counted: true` and a disagreeing item in the same batch as `disagrees: true, counted: false`; test `period_status` matches individual `list_periods`, `list_drafts`, `control_check`, and `reconciliations` outputs.

---

### P11. Remote-Safe D-46 File Handoff (Pre-Signed Upload/Download URLs & Resource Page Pointer)

- **Target workflows:** W1b (remote chart upload), W2/W3 (receipt upload & scanned PDF reading), W4 (bank CSV upload), W5 (statement PDF upload), W7 (invoice PDF download & bill PDF upload), W11 (report export), W13 (CPA package download), W14 (workpaper PDF & scanned receipt audit).
- **Exact change:**
  1. When a session is connected over the remote HTTP/OAuth door (`crates/ledger-mcp/src/local/remote/`), include a short-lived (15 min), single-use, bearer-bound HTTPS upload/download URL (or human browser handoff link) alongside the existing `wanderbooks upload`/`download` CLI command in `BeginUploadOut` and `HandedFile` — preserving D-46 (zero file bytes ever pass through the LLM context!).
  2. In `books.get_receipt` (`tools/attachments.rs:465-570`), include `page_resource_uri_template: "books://attachments/{id}/page/{page}"` in `GetReceiptOut` (when `mime_type == "application/pdf"` and `pages > 0`) so MCP clients that support `resources/read` blob images fetch page PNGs directly via the existing `server.rs:1799-1823` handler instead of running `books.get_receipt(view="page_image")` -> `wanderbooks download` -> disk read! Also add `books://attachments/{id}/page/{page}` to `resource_templates()` (`server.rs:1368-1408`) so clients discover it formally!
- **Before / After & Quantified Savings:**
  - *Auditing `P_scan=15` scanned receipt pages (W14 worst):* `15 × get_receipt(view="page_image")` + `15 × wanderbooks download` + `15` disk reads -> **`15` direct `resources/read` calls, `0` CLI steps**!
  - *Remote/web clients (Claude.ai, ChatGPT):* Unblocks file uploads/downloads entirely (currently **impossible** without the human running a local `wanderbooks` CLI command).
- **Implementation complexity:** **Low** for item 2 (10 lines in `server.rs` + `tools/attachments.rs`); **Medium–High** for item 1 (requires authenticated upload/download endpoints on the remote door/relay with strict Content-Length <= 25 MiB, SHA-256 verification, single-use expiry, and CSRF/XSS-free browser handoff pages matching `local/remote/pages.rs`).
- **Backward compatibility:** 100% additive optional fields; local stdio/CLI `wanderbooks upload`/`download` commands stay unchanged.
- **Accounting, security & formal implications:**
  - *Security (CRITICAL):* Preserves D-46 strictly (file bytes go directly between user browser/device and books server, NEVER through LLM tokens). Pre-signed download URLs for TIN-bearing files (`export_cpa_package`, `vendor_1099(csv=true)`, `get_w9`) MUST require authenticated owner/admin session re-verification (never an unauthenticated bearer URL in chat transcripts!), matching `local/remote/pages.rs` security posture!
  - *Formal methods:* Zero changes to `ledger-core` or Lean.
- **Acceptance criteria:**
  - `agent_surface.rs`: verify `resources/templates/list` advertises `books://attachments/{id}/page/{page}` and reading it returns valid PNG bytes matching `get_receipt(view="page_image")`.
  - `local/remote/tests.rs`: verify expired, wrong-token, or replayed upload/download URLs fail closed (HTTP 401/403/410) and TIN-bearing downloads require explicit authenticated confirmation.

---

## 5. Appendix: 100% MCP Surface Coverage Audit

### 5.1 Complete 140-Tool Inventory Mapped to Workflows (W1–W14)

*Every tool in `crates/ledger-mcp/src/scopes.rs:59-214` (140/140 = 100%) with exact source line, scope (`R`=Read, `W`=Write, `C`=PostWhenConfirmed, `P`=Post, `A`=Admin, `Cond`=Conditional), transaction class (`RO`=read-only, `TX`=write transaction w/ `request_key`, `SEAL`=READS_THAT_SEAL), and workflow mapping.*

| # | Exact Tool Name | Source Ref | Scope | Class | Workflows |
|---:|---|---|---|---|---|
| 1 | `books.access_log` | `crates/ledger-mcp/src/tools/access.rs:58` | A | RO | W14 |
| 2 | `books.add_account` | `crates/ledger-mcp/src/tools/chart.rs:92` | W | TX | W1, W2 |
| 3 | `books.add_class` | `crates/ledger-mcp/src/tools/projects.rs:423` | W | TX | W1, W14 |
| 4 | `books.add_customer` | `crates/ledger-mcp/src/tools/parties.rs:480` | W | TX | W1, W2, W7 |
| 5 | `books.add_instrument` | `crates/ledger-mcp/src/tools/instruments.rs:332` | W | TX | W1, W13 |
| 6 | `books.add_line` | `crates/ledger-mcp/src/tools/entries.rs:270` | W | TX | W1, W2, W4, W5, W9, W10, W14 |
| 7 | `books.add_party` | `crates/ledger-mcp/src/tools/parties.rs:528` | W | TX | W1, W2, W7, W9 |
| 8 | `books.add_project` | `crates/ledger-mcp/src/tools/projects.rs:181` | W | TX | W1, W14 |
| 9 | `books.add_vendor` | `crates/ledger-mcp/src/tools/parties.rs:504` | W | TX | W1, W2, W7 |
| 10 | `books.annotate_attachment` | `crates/ledger-mcp/src/tools/evidence.rs:113` | W | TX | W3 |
| 11 | `books.ap_aging` | `crates/ledger-mcp/src/tools/settlements.rs:474` | R | RO | W7, W11 |
| 12 | `books.approve_entry` | `crates/ledger-mcp/src/tools/kept.rs:1829` | P | TX | W2 |
| 13 | `books.ar_aging` | `crates/ledger-mcp/src/tools/settlements.rs:461` | R | RO | W7, W11 |
| 14 | `books.asset_labels` | `crates/ledger-mcp/src/tools/assets.rs:401` | R | RO | W12, W14 |
| 15 | `books.asset_schedule` | `crates/ledger-mcp/src/tools/assets.rs:646` | R | RO | W11, W12 |
| 16 | `books.assign_role` | `crates/ledger-mcp/src/tools/chart.rs:343` | P | TX | W1, W7, W9 |
| 17 | `books.attach_receipt` | `crates/ledger-mcp/src/tools/attachments.rs:85` | W | TX | W2, W3, W4, W6, W7, W8, W9, W10 |
| 18 | `books.attachments` | `crates/ledger-mcp/src/tools/attachments.rs:418` | R | RO | W3, W6 |
| 19 | `books.attest_period` | `crates/ledger-mcp/src/tools/audit.rs:657` | W | TX | W12, W13, W14 |
| 20 | `books.attest_receipt` | `crates/ledger-mcp/src/tools/audit.rs:590` | W | TX | W12, W13, W14 |
| 21 | `books.attestations` | `crates/ledger-mcp/src/tools/audit.rs:704` | R | RO | W12, W13, W14 |
| 22 | `books.audit` | `crates/ledger-mcp/src/tools/audit.rs:372` | C | TX | W12, W13, W14 |
| 23 | `books.back_up_now` | `crates/ledger-mcp/src/tools/backup.rs:120` | A | TX | W1, W12 |
| 24 | `books.backup` | `crates/ledger-mcp/src/tools/backup.rs:110` | R | RO | W1, W12 |
| 25 | `books.balance_sheet` | `crates/ledger-mcp/src/tools/reports.rs:355` | R | RO | W11, W12, W14 |
| 26 | `books.begin_upload` | `crates/ledger-mcp/src/tools/files.rs:254` | W | TX | W1, W2, W3, W4, W5, W6, W7, W8, W9, W13 |
| 27 | `books.bills_due` | `crates/ledger-mcp/src/tools/settlements.rs:375` | R | RO | W7 |
| 28 | `books.cash_flow` | `crates/ledger-mcp/src/tools/reports.rs:386` | R | RO | W11, W14 |
| 29 | `books.chart` | `crates/ledger-mcp/src/tools/chart.rs:56` | R | RO | W1, W2, W4, W7 |
| 30 | `books.chart_template` | `crates/ledger-mcp/src/tools/chart.rs:144` | R | RO | W1 |
| 31 | `books.close_period` | `crates/ledger-mcp/src/tools/periods.rs:31` | C | TX | W12 |
| 32 | `books.consolidate_duplicates` | `crates/ledger-mcp/src/tools/evidence.rs:225` | C | TX | W3, W14 |
| 33 | `books.control_check` | `crates/ledger-mcp/src/tools/documents.rs:1090` | R | RO | W7, W12, W13, W14 |
| 34 | `books.conventions` | `crates/ledger-mcp/src/tools/kept.rs:1462` | R | RO | W1, W2, W4, W12 |
| 35 | `books.correct_asset` | `crates/ledger-mcp/src/tools/assets.rs:284` | P | TX | W10 |
| 36 | `books.create_bill` | `crates/ledger-mcp/src/tools/documents.rs:586` | C | TX | W7 |
| 37 | `books.create_invoice` | `crates/ledger-mcp/src/tools/documents.rs:445` | C | TX | W7 |
| 38 | `books.create_period` | `crates/ledger-mcp/src/tools/periods.rs:9` | W | TX | W12 |
| 39 | `books.create_recurring` | `crates/ledger-mcp/src/tools/schedules.rs:239` | W | TX | W8 |
| 40 | `books.create_schedule` | `crates/ledger-mcp/src/tools/schedules.rs:67` | W | TX | W8 |
| 41 | `books.decisions` | `crates/ledger-mcp/src/tools/kept.rs:1633` | R | RO | W6, W12 |
| 42 | `books.digest` | `crates/ledger-mcp/src/tools/reports.rs:780` | R | RO | W2, W4, W5, W6, W7, W8, W9, W10, W12, W13, W14 |
| 43 | `books.discard_draft` | `crates/ledger-mcp/src/tools/drafts.rs:187` | C | TX | W4, W6, W8, W10 |
| 44 | `books.dispose_asset` | `crates/ledger-mcp/src/tools/assets.rs:861` | C | TX | W12 |
| 45 | `books.document` | `crates/ledger-mcp/src/tools/documents.rs:967` | R | RO | W7 |
| 46 | `books.documents` | `crates/ledger-mcp/src/tools/documents.rs:834` | R | RO | W6, W7 |
| 47 | `books.draft_entry` | `crates/ledger-mcp/src/tools/entries.rs:167` | W | TX | W1, W2, W4, W5, W9, W10, W14 |
| 48 | `books.draft_from_template` | `crates/ledger-mcp/src/tools/kept.rs:1749` | W | TX | W2 |
| 49 | `books.export` | `crates/ledger-mcp/src/tools/reports.rs:946` | R | RO | W11, W13 |
| 50 | `books.export_cpa_package` | `crates/ledger-mcp/src/tools/reports.rs:1172` | A | SEAL | W13 |
| 51 | `books.export_settings` | `crates/ledger-mcp/src/tools/kept.rs:1447` | R | RO | W1 |
| 52 | `books.file_document` | `crates/ledger-mcp/src/tools/attachments.rs:143` | W | TX | W3, W4, W5 |
| 53 | `books.find_attachment` | `crates/ledger-mcp/src/tools/evidence.rs:37` | R | RO | W3, W14 |
| 54 | `books.get_entry` | `crates/ledger-mcp/src/tools/entries.rs:579` | R | RO | W3, W4, W5, W6, W10, W11, W14 |
| 55 | `books.get_receipt` | `crates/ledger-mcp/src/tools/attachments.rs:465` | R | RO | W3, W5, W6, W7, W14 |
| 56 | `books.get_w9` | `crates/ledger-mcp/src/tools/parties.rs:1096` | A | SEAL | W13 |
| 57 | `books.handbook` | `crates/ledger-mcp/src/tools/settings.rs:9` | R | RO | W1, W13 |
| 58 | `books.import_bank_csv` | `crates/ledger-mcp/src/tools/entries.rs:709` | W | TX | W4 |
| 59 | `books.import_chart_csv` | `crates/ledger-mcp/src/tools/chart.rs:371` | W | TX | W1 |
| 60 | `books.instruments` | `crates/ledger-mcp/src/tools/instruments.rs:407` | R | RO | W1, W2, W4 |
| 61 | `books.journal_history` | `crates/ledger-mcp/src/tools/journal.rs:90` | R | RO | W14 |
| 62 | `books.label_asset` | `crates/ledger-mcp/src/tools/assets.rs:198` | W | TX | W10, W14 |
| 63 | `books.link_attachment` | `crates/ledger-mcp/src/tools/attachments.rs:309` | W | TX | W3, W9 |
| 64 | `books.link_receipt` | `crates/ledger-mcp/src/tools/attachments.rs:206` | W | TX | W2, W3, W10 |
| 65 | `books.list_assets` | `crates/ledger-mcp/src/tools/assets.rs:694` | R | RO | W6, W11, W12, W13 |
| 66 | `books.list_classes` | `crates/ledger-mcp/src/tools/projects.rs:443` | R | RO | W11 |
| 67 | `books.list_drafts` | `crates/ledger-mcp/src/tools/drafts.rs:114` | R | RO | W3, W4, W6, W12 |
| 68 | `books.list_payroll_runs` | `crates/ledger-mcp/src/tools/payroll.rs:137` | R | RO | W9 |
| 69 | `books.list_periods` | `crates/ledger-mcp/src/tools/periods.rs:133` | R | RO | W6, W12, W13 |
| 70 | `books.list_receipts` | `crates/ledger-mcp/src/tools/attachments.rs:442` | R | RO | W3, W6 |
| 71 | `books.list_recurring` | `crates/ledger-mcp/src/tools/schedules.rs:293` | R | RO | W8 |
| 72 | `books.list_schedules` | `crates/ledger-mcp/src/tools/schedules.rs:119` | R | RO | W8 |
| 73 | `books.list_vendors` | `crates/ledger-mcp/src/tools/parties.rs:240` | R | RO | W13 |
| 74 | `books.mark_cleared` | `crates/ledger-mcp/src/tools/reconciliation.rs:78` | W | TX | W5 |
| 75 | `books.mark_sent` | `crates/ledger-mcp/src/tools/sent.rs:42` | W | TX | W7 |
| 76 | `books.open_items` | `crates/ledger-mcp/src/tools/kept.rs:1727` | R | RO | W1, W6, W12 |
| 77 | `books.parties` | `crates/ledger-mcp/src/tools/parties.rs:1304` | R | RO | W2, W4, W7, W9, W11, W13 |
| 78 | `books.party` | `crates/ledger-mcp/src/tools/parties.rs:1358` | R | RO | W11 |
| 79 | `books.pay_bill` | `crates/ledger-mcp/src/tools/settlements.rs:345` | C | TX | W7 |
| 80 | `books.post_entry` | `crates/ledger-mcp/src/tools/entries.rs:336` | C | TX | W1, W2, W4, W5, W6, W8, W9, W10 |
| 81 | `books.preview_entry` | `crates/ledger-mcp/src/tools/drafts.rs:258` | R | RO | W2, W6 |
| 82 | `books.profit_and_loss` | `crates/ledger-mcp/src/tools/reports.rs:317` | R | RO | W11, W12, W14 |
| 83 | `books.profit_and_loss_by_class` | `crates/ledger-mcp/src/tools/reports.rs:1030` | R | RO | W11 |
| 84 | `books.project` | `crates/ledger-mcp/src/tools/projects.rs:327` | R | RO | W11, W14 |
| 85 | `books.projects` | `crates/ledger-mcp/src/tools/projects.rs:295` | R | RO | W1, W2, W11, W14 |
| 86 | `books.purge_tin` | `crates/ledger-mcp/src/tools/parties.rs:1151` | C | TX | W10 |
| 87 | `books.raise_item` | `crates/ledger-mcp/src/tools/kept.rs:1662` | W | TX | W6, W12 |
| 88 | `books.receive_payment` | `crates/ledger-mcp/src/tools/settlements.rs:306` | C | TX | W7, W14 |
| 89 | `books.reconcile` | `crates/ledger-mcp/src/tools/reconciliation.rs:122` | C | TX | W5 |
| 90 | `books.reconciliations` | `crates/ledger-mcp/src/tools/reconciliation.rs:357` | R | RO | W5, W13 |
| 91 | `books.record_decision` | `crates/ledger-mcp/src/tools/kept.rs:1571` | W | TX | W6, W10, W12 |
| 92 | `books.record_payout` | `crates/ledger-mcp/src/tools/payouts.rs:8` | W | TX | W2 |
| 93 | `books.record_statement` | `crates/ledger-mcp/src/tools/reconciliation.rs:300` | W | TX | W5 |
| 94 | `books.register_asset` | `crates/ledger-mcp/src/tools/assets.rs:461` | W | TX | W12, W14 |
| 95 | `books.remit_payroll_taxes` | `crates/ledger-mcp/src/tools/payroll.rs:91` | P | TX | W9 |
| 96 | `books.rename_account` | `crates/ledger-mcp/src/tools/chart.rs:225` | P | TX | W10 |
| 97 | `books.renumber_account` | `crates/ledger-mcp/src/tools/chart.rs:186` | P | TX | W10 |
| 98 | `books.resolve_item` | `crates/ledger-mcp/src/tools/kept.rs:1704` | W | TX | W6 |
| 99 | `books.retire_convention` | `crates/ledger-mcp/src/tools/kept.rs:1548` | P | TX | W10 |
| 100 | `books.reverse_entry` | `crates/ledger-mcp/src/tools/entries.rs:512` | C | TX | W7, W8, W10 |
| 101 | `books.review_entry` | `crates/ledger-mcp/src/tools/audit.rs:624` | W | TX | W12, W13, W14 |
| 102 | `books.roles` | `crates/ledger-mcp/src/tools/chart.rs:330` | R | RO | W1, W7, W9 |
| 103 | `books.run_depreciation` | `crates/ledger-mcp/src/tools/assets.rs:767` | P | TX | W12 |
| 104 | `books.run_payroll` | `crates/ledger-mcp/src/tools/payroll.rs:9` | P | TX | W9 |
| 105 | `books.run_recurring` | `crates/ledger-mcp/src/tools/schedules.rs:310` | P | TX | W8, W12 |
| 106 | `books.run_schedules` | `crates/ledger-mcp/src/tools/schedules.rs:136` | C | TX | W8, W12 |
| 107 | `books.search_entries` | `crates/ledger-mcp/src/tools/entries.rs:664` | R | RO | W3, W5, W6, W10, W11, W14 |
| 108 | `books.set_asset_tax_basis` | `crates/ledger-mcp/src/tools/assets.rs:356` | W | TX | W13, W14 |
| 109 | `books.set_convention` | `crates/ledger-mcp/src/tools/kept.rs:1495` | Cond | TX | W1 |
| 110 | `books.set_draft_state` | `crates/ledger-mcp/src/tools/drafts.rs:151` | W | TX | W4, W6 |
| 111 | `books.set_entry_instrument` | `crates/ledger-mcp/src/tools/instruments.rs:427` | W | TX | W2, W4, W8 |
| 112 | `books.set_entry_party` | `crates/ledger-mcp/src/tools/parties.rs:1501` | W | TX | W2, W4, W6, W8 |
| 113 | `books.set_entry_settles` | `crates/ledger-mcp/src/tools/evidence.rs:179` | W | TX | W2, W6 |
| 114 | `books.set_entry_vendor` | `crates/ledger-mcp/src/tools/parties.rs:309` | W | TX | W2 |
| 115 | `books.set_fx_rate` | `crates/ledger-mcp/src/tools/settings.rs:115` | W | TX | W2, W14 |
| 116 | `books.set_party_roles` | `crates/ledger-mcp/src/tools/parties.rs:681` | W | TX | W1, W13 |
| 117 | `books.set_setting` | `crates/ledger-mcp/src/tools/kept.rs:1402` | Cond | TX | W1 |
| 118 | `books.set_tax_category` | `crates/ledger-mcp/src/tools/tax.rs:39` | W | TX | W6, W9, W13 |
| 119 | `books.set_tin` | `crates/ledger-mcp/src/tools/parties.rs:1014` | P | TX | W13 |
| 120 | `books.set_vendor_1099` | `crates/ledger-mcp/src/tools/parties.rs:258` | W | TX | W13 |
| 121 | `books.set_w4` | `crates/ledger-mcp/src/tools/parties.rs:1268` | W | TX | W9 |
| 122 | `books.set_w9` | `crates/ledger-mcp/src/tools/parties.rs:775` | P | TX | W13 |
| 123 | `books.settings` | `crates/ledger-mcp/src/tools/settings.rs:66` | R | RO | W1 |
| 124 | `books.show` | `crates/ledger-mcp/src/tools/reports.rs:416` | R | RO | W1, W2, W5, W7, W8, W9, W10, W11, W12, W14 |
| 125 | `books.start` | `crates/ledger-mcp/src/tools/kept.rs:1371` | R | RO | W1, W5, W6, W12, W13, W14 |
| 126 | `books.statements` | `crates/ledger-mcp/src/tools/reconciliation.rs:331` | R | RO | W5 |
| 127 | `books.tax_categories` | `crates/ledger-mcp/src/tools/tax.rs:9` | R | RO | W6, W13 |
| 128 | `books.trial_balance` | `crates/ledger-mcp/src/tools/reports.rs:281` | R | RO | W1, W11, W12, W14 |
| 129 | `books.unlink_attachment` | `crates/ledger-mcp/src/tools/attachments.rs:354` | W | TX | W3, W10 |
| 130 | `books.unlink_receipt` | `crates/ledger-mcp/src/tools/attachments.rs:228` | W | TX | W3, W10 |
| 131 | `books.update_party` | `crates/ledger-mcp/src/tools/parties.rs:554` | W | TX | W1, W7 |
| 132 | `books.update_project` | `crates/ledger-mcp/src/tools/projects.rs:224` | W | TX | W14 |
| 133 | `books.vendor_1099` | `crates/ledger-mcp/src/tools/parties.rs:341` | A | SEAL | W6, W13 |
| 134 | `books.verify` | `crates/ledger-mcp/src/tools/reports.rs:708` | W | TX | W12, W13, W14 |
| 135 | `books.void_document` | `crates/ledger-mcp/src/tools/documents.rs:802` | P | TX | W7, W10 |
| 136 | `books.void_reconciliation` | `crates/ledger-mcp/src/tools/reconciliation.rs:431` | P | TX | W5, W10 |
| 137 | `books.void_statement` | `crates/ledger-mcp/src/tools/reconciliation.rs:394` | P | TX | W5, W10 |
| 138 | `books.withdraw_attachment` | `crates/ledger-mcp/src/tools/attachments.rs:274` | W | TX | W3, W10 |
| 139 | `books.workpaper` | `crates/ledger-mcp/src/tools/audit.rs:536` | R | RO | W12, W13, W14 |
| 140 | `books.write_off_invoice` | `crates/ledger-mcp/src/tools/write_offs.rs:35` | C | TX | W7 |

### 5.2 Prompts, Resources, Templates, and Guards Coverage

- **6 MCP Prompts (`tools/prompts.rs:52-102`):** `onboard` (W1), `reconcile` (W5), `month_end_close` (W12), `cpa_handoff` (W13), `annual_compliance` (W12/W13), `audit` (W14).
- **33 Listed Resources (`server.rs:1288-1364`):** `books://start`, `books://settings`, `books://conventions`, `books://chart`, `books://reports/trial-balance`, `books://reports/balance-sheet`, `books://reports/profit-and-loss`, `books://digest`, `books://handbook`, plus all 24 `books://handbook/{id}` sections (`contract`, `entries`, `drafts-and-reversals`, `evidence-and-receipts`, `attachments`, `files-in-out`, `reconciliation`, `fixed-assets`, `prepaid-and-recurring`, `revenue-and-payouts`, `invoices-and-bills`, `projects`, `parties-and-tins`, `1099`, `cpa-handoff`, `attestations-and-audit`, `settings-and-conventions`, `viewer`, `backups`, `self-host`, `format-upgrade`, `rules-that-change`, `control-roles`, `tracing-figures`).
- **5 Advertised Resource Templates (`server.rs:1368-1408`):** `books://entries/{id}`, `books://attachments/{id}`, `books://journal/{seq}`, `books://reports/{kind}{?start,end,as_of}`, `books://digest{?since,since_seq,as_of}` (+ handled-but-unadvertised `books://attachments/{id}/page/{n}` and legacy `books://receipts/{id}` at `server.rs:1786-1836`).
- **11 Refusal Guard Codes (`guards.rs:21-62`):** `stale_preview` (`tool` again), `format_upgrade_pending` (`books.start`), `receipt_required` (`books.attach_receipt`), `approval_required` (`books.approve_entry`), `party_shares` (`books.set_entry_party`), `party_required` (`books.set_entry_party`), `open_drafts` (`books.list_drafts`), `untagged_control_line` (`books.control_check`), `duplicate_vendor_ref` (`books.search_entries`), `first_number_locked` (`books.settings`), `audit_required` (`books.audit`).

### 5.3 Explicit Limits of This Static Analysis

1. **Static estimates, not live telemetry:** All tool counts, parallel read batches, sequential inference rounds, and CLI counts are computed statically from Rust handlers, parameter schemas, preview-digest dependencies, and test traces (`agent_evals/*.json`, `mcp_journeys.rs`). Real-world LLM agents may take extra exploratory or recovery turns (e.g., forgetting `request_key`, triggering ambiguous-reference refusals, or reading extra handbook sections).
2. **No builds, tests, or live MCP sessions were executed** (per task brief). Line numbers and behavior reflect the checked-out repository tree at commit `e9bd65b9a`.
3. **Server latency and payload token sizes are not measured:** While `books.start` is hard-capped at `8,192` bytes (`START_MAX`) and `books.get_receipt` text preview at `8 KiB` (`64 KiB` inline cap on `view="text"`), actual token budgets depend on company size (chart length, entry count, attachment count).
4. **Proposed new tool names** (`books.replace_draft_lines`, `books.post_entries`, `books.apply_chart_template`, `books.get_entries`, `books.needs_attention`, `books.tax_summary`, `books.members_equity`, `books.update_recurring`, `books.retire_recurring`, `books.period_status`, `books.attest_receipts`, `books.review_entries`) do **not** exist in the repository today and appear strictly inside proposed traces and Section 4 proposals.
