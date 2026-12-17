# Parity catalog

Every semantic feature we intend to clone, with its status. Updated in the
same commit as the feature. **The floor never decreases**: the count of
`done` items is monotonic across commits.

Statuses: `done` = implemented + invariant-tested + golden-covered.
`partial` = implemented but missing tests or goldens. `todo` = not started.
No other statuses. `crates/ledger-cli/tests/parity_floor.rs` enforces the
statuses and the floor in `cargo test`; `scripts/parity-floor.sh` enforces
in CI that the floor never falls between commits.

**Floor: 38 done** (2026-12-16 added draft recategorization and reimbursement reporting. 2026-11-07: the members' equity statement, the tax summary, the date-range P&L, the balance sheet and trial balance as of a date, the general ledger, the 1099 worksheet, prepaid and deferred amortization, draft discard, the evidence gate and the audit workpaper got hand-verified golden files, each recomputed independently by a second model, to 36; 2026-10-28; it was 10 on 2026-10-10, when the fixed-asset register was added, and the sections below record each rise; 2026-11-06: P4b S5 added one `done` row and S6 three, to 25, which the line had missed — the four rows' implementations and tests are named below).

| Area | GnuCash counterpart (a cross-check, not the spec) | Status | Notes |
|---|---|---|---|
| Chart of accounts (5 types, codes, hierarchy) | Accounts tab | done | `account.rs`; placeholder support in |
| Double-entry validation (balanced, ≥2 lines) | Journal validation | done | `journal.rs::validate` |
| Exact decimal money, no floats | — (we go further) | done | `money.rs`; Currency ISO codes |
| Posted-entry immutability | Read-only posted txns | done | reversal via `reverse_entry` |
| Trial balance | Reports → Trial Balance | done | golden-covered |
| Balance sheet (A = L + E) | Reports → Balance Sheet | done | current earnings folded in pre-close; golden-covered |
| Profit & loss | Reports → Income Statement | done | golden-covered |
| P&L for a date range, line per account (closing entries excluded) | Reports → Income Statement (custom dates) | done | hand-verified fixture + property tests; golden-covered (`tests/golden_reports.rs`, the fixture company extended with a three-leg entry, a January close and a February entry; `golden/profit_and_loss_period.json`, `golden_profit_and_loss_period`; worksheet `plan/golden-worksheets/profit-and-loss-period.md`) |
| Balance sheet as of a date, line per account | Reports → Balance Sheet (as of) | done | hand-verified fixture + property tests; golden-covered (`tests/golden_reports.rs`, the fixture company extended with a three-leg entry, a January close and a February entry; `golden/balance_sheet_as_of.json`, `golden_balance_sheet_as_of`; worksheet `plan/golden-worksheets/balance-sheet-as-of.md`) |
| General ledger by account (running balance, split) | Reports → General Ledger | done | hand-verified fixture, ties to trial balance; golden-covered (`tests/golden_reports.rs`, the fixture company extended with a three-leg entry, a January close and a February entry; `golden/general_ledger.json`, `golden_general_ledger`; worksheet `plan/golden-worksheets/general-ledger.md`) |
| Trial balance as of a date | Reports → Trial Balance (as of) | done | hand-verified fixture; golden-covered (`tests/golden_reports.rs`, the fixture company extended with a three-leg entry, a January close and a February entry; `golden/trial_balance_as_of.json`, `golden_trial_balance_as_of`; worksheet `plan/golden-worksheets/trial-balance-as-of.md`) |
| Statement of changes in members' equity | Reports → Statement of Changes in Equity | done | hand-verified two-member fixture incl. rounding and a close; golden-covered (`golden/members_equity_two_member.json`, `statements.rs::golden_members_equity_two_member`; worksheet `plan/golden-worksheets/members_equity_two_member.md`) |
| Tax line mapping + tax summary | Accounts → Tax line mapping; Tax reports | done | hand-verified fixture (50% meals, nondeductible, contra income); golden-covered (`golden/tax_summary_form_1065.json`, `tax.rs::golden_tax_summary_form_1065`; worksheet `plan/golden-worksheets/tax_summary_form_1065.md`) |
| Reversing entries | Reverse transaction | done | linked via `reversal_of`; dated on or after its original, every kind of entry (D-73) |
| Canonical report snapshots (JSON) | — (our oracle format) | done | `reports::snapshot` |
| Fixed-asset register + straight-line depreciation | Fixed Asset register | done | `assets.rs`; golden-covered schedule; idempotent runs; disposal with gain/loss; posted (the books') vs scheduled, in-service vs acquired dates, the §723, depreciable and §704(c) figures (P3) |
| Cash flow statement (direct, with the reconciliation schedule and noncash disclosures) | Reports → Cash Flow | done | R-FUTURE-3; BS-statement-3 (P3 defect 1) |
| Foreign-currency lines (base + foreign stored) | Multi-currency accts | done | R-FUTURE-1 |
| Period close (closing entry to Retained Earnings) | Close books | done | R-FUTURE-2 |
| Bank reconciliation (cleared flags + report) | Reconcile | done | — |
| QuickBooks CSV import (bank txns, chart of accounts) | Banking → Upload | done | R-FUTURE-4. Nonstandard headings require a mapping. A split with Debit and Credit or no headers requires explicit direction in MCP. A $75 sale with an empty memo stays $75 in after mapping, with no draft on refusal (both `bank_csv_review` suites). Each CSV decision names one physical line, even with CR-only exports, blank lines or quoted newlines. All three readers count line breaks in one pass. Files over 25 nonzero rows require the last full-review page’s digest, even in the standard layout. Large mask lists follow the selected page. One unfinished masked review can be reused within a session. A changed option, a consumed upload or a journal edit in another session cannot return a stale page. Import always recomputes the plan. The entire file is refused on an inexact amount or contradictory direction (BS-entry-7, both `exact_intake.rs` suites). The viewer clipboard also refuses malformed or inexact amounts. `just lean-model` checks seven input paths against law 48. Explicit bank/card CSV column mapping (header names or 1-based indices, extra columns, separate signed vs split `money_out`/`money_in`, `date_order`, `positive_purchases` required for signed liability files), exact kernel in/out/net totals, read-only `books.preview_bank_csv` (never consumes upload or creates drafts; 25-row pages with a stateless sealed `cursor`, an `unresolved_only` view, whole-file totals and flags on every page, and `preview_digest` only on the last unfiltered page), overlap detection against drafts, dated bank movements (including a payment and its return, even on the same day when the file shows both) and repeated source rows with per-row `row_decisions`, explicit `accept_entry_ids` for matches, identical bytes for filed imports and company- and journal-bound `preview_digest` verification and mandatory flag resolution on every import in `books.import_bank_csv` (`ledger-import` `tests/bank_csv_review.rs`, `ledger-cli` `tests/bank_csv_review.rs`) |
| QuickBooks IIF + XLSX export | Export / reports | done | R-FUTURE-4 |
| A/R invoices + payments + aging | Business → Invoices | done | R-FUTURE-5; since P4b S1 (D-45) a document's paid, outstanding and status are read from its tagged ledger lines, hand lines on the receivables account are refused, `books.void_document` and `books.control_check` tie the subledger to the control account (BS-arap-2); S2 `books.documents`/`books.document` and the viewer pages; S3 the invoice PDF; S4.1-S4.3 terms, numbers, line accounts, the issued PDF filed at issue (behind `documents_v2`, the owner's next upgrade); numbers, terms, line accounts, the party snapshots and the issued PDF filed with the invoice, through `books.create_invoice`'s preview and confirm (P4b S4.4); S4.5 the issued PDF carries the number, terms, PO, quantity and price, the bill-to's contact block and ship-to, the ways to pay with QR codes, the memo and the footer, and the viewer shows the number, terms, bill-to and PO and saves the issued copy |
| A/P bills + payments + aging | Business → Bills | done | R-FUTURE-5; the same S1 derivation and control guard on the payables account; S4.1-S4.3 the vendor's invoice number, terms, every line on its own account (behind `documents_v2`); the vendor's own invoice number (a duplicate refused), terms, line accounts and the vendor's invoice filed as the bill's evidence, through `books.create_bill`'s preview and confirm (P4b S4.4); S4.5 the viewer shows the vendor's number, the day received, terms and memo, and the handbook's procedure (numbers, terms, line accounts) |
| Payroll runs (accounting only, no tax tables) + tax remittance | Payroll | done | — |
| Tracking classes (divisional P&L) | Class tracking | done | invoice and bill lines take a class too (projects, BS-statement-5 statement 6; QBO/Xero class or tracking per line) |
| CPA handoff package (TB + GL xlsx, P&L + BS pdf, zip) | Reports → export | done | — |
| Budgets | Budgets | todo | R-FUTURE-6 (declined as bloat) |
| Scheduled transactions (recurring entries → drafts) | Scheduled txns / Recurring transactions | partial | hand-verified fixture incl. month-end dates; drafts only, by design |
| Payout gross-up (deposit → revenue, fees, adjustments) | Bank deposit with fee lines; Xero/QBO Stripe & Shopify integrations | partial | hand-verified fixture incl. classes and a negative payout; no statement parsers yet |
| 1099 vendor tracking + year-end worksheet | Vendors → Track payments for 1099; 1099 report | done | hand-verified fixture (bill payments, card exclusion, reversal, year boundary); 2027 threshold $2,100 known (Rev. Proc. 2026-35 §3.52; 2028 refused; floor unchanged at 36); golden-covered with the card recorded as a business card (`golden/form1099_worksheet.json`, `form1099.rs::golden_1099_worksheet`; worksheet `plan/golden-worksheets/1099-worksheet.md`) |
| Prepaid expense + deferred revenue amortization | Amortization schedules (Xero/QBO add-ons) | done | hand-verified fixture, to the cent; golden-covered (`golden/amortization_plans.json`, `schedules.rs::golden_amortization_plans`: plan, posted, remaining, P&L and balance sheet; worksheet `plan/golden-worksheets/amortization-plans.md`) |
| Automated cross-implementation diff harness (GnuCash first) | — (`just oracle`) | partial | live: `tests/oracle_gnucash.rs` runs 200 random books through GnuCash 5.10 in a pinned container, 15,800 exact comparisons, weekly in CI (docs/oracle.md Layer 5); open: fixture books diffed as `snapshot()` output, and the machine-readable catalog with CI enforcing this floor |
| Invoice sent tracking (who, how, to whom, when, original or reminder, the channel's reference) | Business → Invoices (Xero's "Sent"; QBO's email) | done | P4b S5; records, never sends (A-4); a send changes no figure; `invoice.sent` under `documents_v2` (D-52) |
| Multi-document settlements with early-payment discounts (gross method) | Business → Invoices/Bills; Receive payment | done | P4b S6: one entry, one party, one application per document (`kernel::settle`, BS-arap-6); a discount beyond the terms needs a reason; a bill with an asset line is refused (D-49); the bill and its payment tested, replay equal to live |
| A processor's fee on a payment received (gross presentation) | Xero/QBO Stripe & Shopify deposits | done | P4b S6: Dr the deposit the net, Dr processing fees the fee, Cr A/R the gross (A-4); `a_fee_posts_gross_to_receivables_and_net_to_the_bank` |
| Bills due, aging detail and tie-out, aging exports | Business → Bills; Reports → A/R and A/P Aging | done | P4b S6: `books.bills_due`, `detail`, `control`, `ar_aging.csv`/`ap_aging.csv` in `books.export` and the CPA package, each with its `TOTAL` tie-out (`the_aging_csvs_tie_to_the_control_check`) |

### Desktop viewer

| Area | Counterpart | Status | Notes |
|---|---|---|---|
| Official Mac installers | Open a downloaded app | partial | Developer ID, notarization, stapled tickets and Gatekeeper checks on the mounted image. Local negative cases in `macos_release.rs`. The `macos_only` run checks the real artifact without publishing. |
| GPUI desktop viewer | Existing Wanderbooks viewer | partial | Run `cargo run -p ledger-gui -- --demo` for disposable demo books. Overview, Reports, Cash, Profit, Accounts and Reconciliation use the shared books and report builders. X11 and Windows use the package icon. The GPUI shell tests cover navigation, mouse Back and Forward, search, tab isolation, accessibility and narrow layouts. The Books menu and first-run wizard use the existing owner operations. Choosing Connect an assistant opens the Connect page and leaves the agent dock alone. Mouse Back respects dialogs, including pending approvals and in-progress upgrades. Editing restore inputs invalidates a pending plan. Connect handles web approvals and opens once for new users after the server confirms no existing connection. The viewer reports server failures and offers retry. Prompt actions focus the current company's ready assistant with the request inserted for review. Otherwise they copy it. Transactions, entries and journal events support search and drilldowns. Parties and Projects support filters and drilldowns. Clicking a masked taxpayer ID copies it from the vault. The asset register, invoices and bills support drilldowns. Documents supports filtering, shows previews beside the list on wide screens, allows text selection in Markdown and plain text, and saves verified copies. Entries preview receipts inline. Accounts, reconciliations and assets link to related documents. Company shows the profile, conventions, owners, schedules and counterparties. Party and Project detail cards include linked documents and account activity. GPUI shares the existing preferences file for company identity, name, page, report settings, color scheme, scheme filter and initial Connect state. The initial window size uses saved bounds. The sidebar adapts to shorter windows, down to 300px at twice the scale: at the last steps the footer controls sit side by side, the wide status line moves to the integrity icon's tooltip and the company header is left out, so one section link and every footer control stay in view. Where the link area is very short, the scroll chevrons sit beside the link instead of over it. Hovering over a color scheme previews it until selection or dismissal. The 37-route sweep checks writable and read-only books. Live updates invalidate changed receipts in both the preview and integrity summary. Status badges, KPI details, empty states, Markdown headings and lists expose the same text to assistive technology. Taxpayer IDs use the same masked text for display and accessibility. Schedules over 120 months show 120 rows per page, with full totals and mouse Back restoring the page. The viewer bundles emoji and symbol fonts and shares five script fallbacks with PDF exports. Scroll arrows leave each sidebar link fully reachable at fractional display scales. Loading tabs show the remembered company name or its ID. Live figures refresh in place. Each tab offers View for the latest valid `books.show` after loading the books it refers to. Only a click opens the destination. A dismissed or opened suggestion stays closed across reloads. Changing company clears it. |

### P0 guard rails (2026-10-16)

P0 (`plan/served.md`) changed no feature in the catalog above, so no
status moved and the floor stands. It hardened what exists: an older
version refuses books from a newer one as newer, not corrupt (BS-format-1); the MCP server fails closed after an internal error, and no input
reaches one (dates are four-digit years, amounts at most a line's, BS-entry-4);
local files
were read only from the import roots, never the books, the vault or its
key (P2 slice 5 removed local paths: files now come in only as uploads,
D-46); no file with a full TIN is filed into the books (BS-partner-2); the agent is
told the rules in force in a short connect text and a handbook, and no
agent text points at the books' files, git or the repo.

## P4b: receivables and payables, first class (D-45; 2026-10-23 to 2026-10-27)

The two A/R and A/P rows above were `done` before P4b and stay `done`;
what moved is their notes, so the floor stands at 21. S1 changed what the
figures *are* (derived from tagged standing lines, so a reversed payment
no longer counts and a void is exact; proven by Lean `control_agrees`
and Kani `bounds_kept_is_the_definition_on_books_in_bounds`), S2 and S3
added the read tools, the viewer pages and the PDF, and S4.1 to S4.3
added terms, numbers, line accounts, the parties' snapshots and the
issued copy, journaled only when set so an old-shape document is byte
for byte the same. The rest of P4b (S4.4 and S4.5, S5 sent tracking, S6
paying on terms, S7 bad debts) is built on paused branches or open as
`plan/served.md` 8.0.1 says; each adds a note to these rows when it
lands. No golden moved.

## U0b: one attention engine (D-53, 2026-10-26)

No semantic feature changed, so no status moved and the floor stands (10
done). Needs attention used to be computed by the viewer alone; it now
lives in `ledger-package::attention`, over `PackageBooks`, and both the
viewer and `books.start` read it (the same items, the same prompts), so the
list the human sees and the next steps the agent gets cannot drift. The
parity test `the_viewer_and_books_start_see_the_same_attention` compares
them item for item on the demo books and on a book written entry by entry.

## Capability parity (AI-first phase)

Semantic parity (above) is about *correctness*: the engine computes the
right numbers. Capability parity is about *usefulness*: can the new system
do everything the GSheet+GDrive system does today? Tracked separately in
`docs/capability-parity.md`, with its own cutover rule (parallel run +
the owner's approval). The two catalogs converge: when both are green, the
sheet retires.

### P13 bookspec (2026-10-26)

P13 is a specification, not a feature, so no row of the semantic catalog
moves and the floor stands. It adds the checker crate (`bookspec/checker`:
the example schema, the rule identifiers `BS-<area>-<n>` and the `Engine`
trait), the runner (`bookspec/runner`: pass, fail or not claimed per rule),
and the rule index covering all 45 rules in `docs/spec/rules.md`'s index (`bookspec/spec/rules-index.md`). Every
existing bookspec example still runs on every `cargo test`, through both
the loader's own checks and the `Engine` trait.

### P4b S4.4: the create tools preview and confirm (2026-10-27)

The A/R and A/P rows above gain their note rather than a new row: no
parity item changed status, so the floor stands. `books.create_invoice`
and `books.create_bill` now preview without `confirmed` (the posting, the
number and due date it will take, the DRAFT or the discount, and nothing
written) and post with it (A-1), which is what the workflow reference
does before a document leaves the company. A bill in books that have
declared `documents_v2` names each line's account and keeps the vendor's
invoice (A-10, A-13); an invoice keeps the copy it issued (A-7, BS-arap-4) and
a `mailto` link for a human to send it, since the books never send (A-4).
`books.update_party` takes the party's email and terms per side (A-13) and
the owner's full contact block (D-55: phone, contact person, billing and
shipping addresses, billing email), which an invoice's bill-to copies at
issue.

### P4b S4.5: the issued PDF, the viewer and the handbook (2026-10-29)

The A/R and A/P rows above gain their note rather than a new row: no
parity item changed status, so the floor stands. The invoice a customer
pays from now prints its number, both dates, the terms (an early
discount reads in them), the customer's purchase order, each line's quantity beside its
price, the customer as it was at issue (contact, billing address, phone,
email and a Ship-to block), the company's email and website, the ways to
pay (each with a QR code when it has a link), the memo and the footer. The
current copy says it was re-created as of a day (never the wall clock).
The viewer's invoice page shows the number, terms, bill-to and PO and
saves the issued copy beside the re-created one; the Money in list names an
invoice by its number. The handbook's invoices-and-bills procedure is
complete (issue, collect, pay on terms, void or write off, the fee, the
CPA's list) and says what waits for the owner's upgrade. `docs/spec/claims/arap.md` gains
the claims for BS-arap-3 (terms) and BS-arap-4 (numbers and the issued copy). No golden moved.

### P9a self-host deployment (2026-10-26)

P9a is a deployment, not a semantic feature: the same engine, store, MCP
surface and reports on a machine of the owner's own. No row above changed
status and the floor stands. What it adds is the enforced isolation the
catalog's parity claims rest on in practice: a dedicated account, a data
root only that account can read, `books.start` saying
`service_user (enforced)` (`--isolation`), and the same bearer-guarded MCP
door on loopback for Caddy or a tunnel. `crates/ledger-cli/tests/two_user.rs`
proves the account boundary and the move's head in CI
(`.github/workflows/two-user.yml`); the recipe is `deploy/README.md`.
The cutover rule in `docs/capability-parity.md` is unchanged.

### P4b S5: sent tracking (2026-10-27)

The catalog gains one row: an invoice's recorded sends. The books never
send (A-4): `books.mark_sent` records who sent an invoice, how, to whom,
when, whether it was the original or a reminder, and the channel's own
reference, for an owner or a delegate such as an agent. The record is
`invoice.sent`, under `documents_v2` (D-52), and it moves no figure, so
the A/R and A/P rows' figures are unchanged. The floor never decreases:
the row is `done`, tested by `sends_replay_and_project`,
`a_send_changes_no_figure` and `mark_sent_records_who_and_how`. Sent
tracking also feeds Needs attention: an issued invoice nobody marked sent
(past `invoicing.unsent_days`) and an overdue invoice not reminded within
`invoicing.reminder_days` are one list in the viewer and in `books.start`,
each offering `books.mark_sent` (step 4; U0b's one engine).

### P4b S6 paying on terms (2026-10-27)

S6 adds the three rows above: multi-document settlements with
early-payment discounts (the gross method, A-8), the processor's fee
posted gross (A-4), and the bills-due list with the agings' detail,
tie-out and exports. The pre-S6 fixture's figures still hold (no figure
moves), and every new write needs the journal feature `documents_v2`,
which the owner's books declare at their next upgrade (D-52).
## P4b S7: bad debts (write-offs), 2026-10-27

A/R gained the direct write-off the owner chose (A-5; plan 8.2 S7): an
invoice that will not be collected comes off 1200 with Dr 6990 Bad Debt
Expense, its receivable line tagged `WriteOff` so the receipt's figures
stay derived, and its evidence of worthlessness filed in the same call
(BS-arap-5; IRC §166, §111; Treas. Reg. §1.166-1(e), (f), -2(a),
-3(a)). A same-year recovery is the reversal D-49 records, not a new
movement; bills are never written off. No row above changed status (the
A/R and A/P rows already say `done`), so the floor stands (10 done).

## P6: the evidence pipeline (2026-10-26–27)

No semantic feature of the catalog above moved, so no status changed and
the floor stands (10 done): P6 changes how evidence is kept, not how a
figure is computed. It adds one in-process extractor (a PDF's text and
pages, an XLSX's cells as exact decimal strings, plain text; 25 MiB, 30
pages, 2 MiB of text), journals each extraction as its own record (one per
attachment, extractor and version, its text a content-addressed blob whose
hash `books.verify` checks), holds identical bytes as one live attachment
(linked to every subject, legacy duplicates consolidated with
`duplicate_of`), records what a human read off a file (the closed
annotation field list, engine receipt numbers running from the max) and
what a payment settles (`entry.settles`, the only source of "reimbursed",
readable on the payment with `books.get_entry`),
and gives company records four more homes (`notices`, `correspondence`,
`plans`, `history`, D-20). Rules.md BS-ledger-12 states it; `docs/testing.md`'s P6
section lists its tests and the P12 mutation targets.

MCP reads mask tax ID shapes on older attachment labels and printed
groups in extracted text before truncation (WB-partner-15). The wire
tests in `ledger-cli/tests/evidence.rs` check the label after restart,
including a failed PDF in `books.start`, adjacent columns of figures,
the original download, its hash and the journal. Extraction uses the
filing scan (WB-partner-8) before any text preview is cut.

### P4: drafts, the evidence gate, the preview digest (2026-10-29)

Three new rows, none above changed status, and the floor stands.

| Area | Counterpart (a cross-check, not the spec) | Status | Notes |
|---|---|---|---|
| Draft states and discard (`books.set_draft_state`, `books.discard_draft`, `books.list_drafts`; Lean `Step.discard`) | Draft/pending transactions (QBO "pending"), voiding an unposted entry | done | `entry.draft_state_set` and `entry.draft_discarded` under `drafts_v2`; BS-entry-5; tests `discard_unblocks_close`, `draft_states_replay_and_project`, `a_draft_waits_for_its_receipt_and_posts`; the fixture `p4_before` was written by the version before and opens to the same figures; golden-covered (`ledger-store` `golden/draft_states_and_evidence_gate.json`, `golden_drafts.rs::golden_draft_states_and_evidence_gate`; worksheet `plan/golden-worksheets/draft-states-and-evidence-gate.md`) |
| One evidence gate (`evidence::requirement`) | Attach-required rules on posting | done | the store, the previews, the digest, the viewer and Needs attention call one function; `gui_and_server_gate_agree`, `a_reversal_needs_no_receipt_of_its_own` (D-47); golden-covered by the same file as the row above (every entry's `evidence::requirement`, the gate's refusals, a reversal exempt by origin) |
| Preview digest on every confirm (D-50) | Confirm dialogs | partial | `stale_preview_refused`, `every_confirm_tool_takes_a_preview`; detects drift, not a human's look |

The digest also gained `since_seq` (what was posted since a journal line,
backdated entries included: defect 6), `zero_net_accounts`,
`drafts_by_state` and the reconciliation split; reports gained
`as_of_status` and `strict`; the CPA package is refused while a draft
dated in it is open (4.8).

### P5: the agent surface (2026-10-29)

No semantic feature moved, so no status changed and the floor stands. P5
changes how an agent is told what to do, not how a figure is computed: the
result envelope on every tool result (`next_steps`, `guards`, `warnings`,
`head`), `books.start` v2, the prompts, the resource templates,
`books.journal_history` (the journal in words) and source corrections
(`source_revisions`: `convention.source_revised`, `decision.source_revised`,
`open_item.source_revised`). One new row, `partial` until a hand-verified
golden covers it:

| Area | Counterpart (a cross-check, not the spec) | Status | Notes |
|---|---|---|---|
| Audit trail in words (`books.journal_history`, the `describe` sentences) | QBO "Audit log", Xero "History and notes" | partial | tests `journal_history_traces_what_the_books_did`, `every_event_type_has_a_sentence`; the viewer keeps its own sentences (the shared describer is the server's) |

Both entry previews point to missing receipts first and to `books.post_entry`
for confirmation after approval. The wire test
`following_the_preview_posts_the_imported_draft` follows the suggested
action from a read-only preview of a bank import.
The onboarding prompt and `books.start` ask for approval before saving
settings because the first call applies them (`a_new_book_is_told_to_onboard`).

### P8: audit and attestations (2026-10-29)

Three new rows, none above changed status, and the floor stands.

| Area | Counterpart (a cross-check, not the spec) | Status | Notes |
|---|---|---|---|
| Audit run: one programme of checks over the statements, the control accounts, closes, schedules, assets, evidence, drafts, tax categories, 1099 decisions, settings and the store's integrity (`books.audit`, `books.workpaper`) | An auditor's workpaper; QBO "Audit log"/"Review" and Xero's "Reports review" are a cross-check only | done | BS-ledger-13; `ledger_core::audit`, `ledger_store::audit`; tests `audit_detects_each_seeded_defect` (every code seeded), `audit_is_deterministic`, `check_only_*` (the same programme as a check that files and journals nothing, never a stored run; `integrity_does_not_pass_an_unreadable_stored_file`), `workpaper_pdf_is_deterministic`; the fixture `p8_before` was written by the version before; golden-covered (`golden/audit_workpaper.json`, `golden_audit.rs::golden_audit_workpaper`: five findings in five areas, the 1099 and cash-flow inputs derived from the books; severities are the `CODES` table's CONVENTION; worksheet `plan/golden-worksheets/audit-workpaper.md`) Checks stored files and extracted text by hash, including unreadable and conflicting check-only cases (`audit.rs` in the CLI and store). |
| Attestations of receipts, entries and periods, weighed against `policy.attestation_bar` when asked (`books.attest_receipt`, `books.review_entry`, `books.attest_period`, `books.attestations`) | An accountant's sign-off on a month | partial | `below_bar_not_counted`, `amount_mismatch_never_counts`, `stale_head_period_attestation_refused`; the method is the client's own claim, and the books say so |
| The CPA package waits for a counted audit (`policy.cpa_package_requires_audit`) | A close checklist before handoff | partial | `cpa_package_refuses_without_a_counted_audit_unless_a_reason_is_given`; behind the feature `audits` |

## P11b: the agent dock, books homes, first run (2026-10-29)

Tabs and prepared assistant requests identify a book by its company name
and short name when distinct. An unnamed book uses its short name alone.
Report headings keep the saved company name. Covered by
`tabs_and_requests_identify_fresh_and_same_name_books` and
`running_in_app_agents_route_all_four_prompt_paths_for_both_clis`.

| Area | Counterpart (a cross-check, not the spec) | Status | Notes |
|---|---|---|---|
| Books home: a visible folder per book, `<Documents>/Wanderbooks/<id>`, holding `AGENTS.md`, `CLAUDE.md`, `.mcp.json` and `.claude/settings.json` and nothing of the books | A QBO/Xero company has no counterpart; the point is the agent's workplace (D-27) | partial | `books_home_holds_no_books_data`, `a_books_home_made_again_keeps_what_a_person_kept` (`crates/ledger-host/tests/books_home.rs`); `partial` until the macOS home is tried |
| Agent dock: Claude Code or Codex in a terminal along the bottom of the viewer, started in the books home; never required | QBO's assistant panel is a cross-check only | partial | `dock_runs_the_chosen_agent`, `agent_missing_offers_the_installer` (`crates/ledger-gui/tests/dock.rs`), active dock prompt routing across Overview, Accounts reconciliation, Party W-9 and shared Ask assistant (`crates/ledger-gui/tests/dock_prompt_routing.rs`: opens/focuses the company's dock and pastes sanitized prompt text once without submitting, falling back to clipboard copy when no in-app assistant is ready for pasted input); on Unix, closing wakes for each burst of final assistant output while preserving the two-second grace and child cleanup (`ui::dock::tests`); Linux checked; macOS by the CI run; Windows not offered (ConPTY unchecked) |
| Assistants in the window: each company's state (none, connected, working) as fixed-size icons on its tab and in the top bar, including while checking, with keyboard focus and activation in the top bar, "Ask your assistant" where a button that edits would be, the Connect page (a row per local tool, the keys with who is on each, Revoke), and a warning before closing the window or a tab with an assistant connected (plan P15 3.3, D-79) | QBO's "Accountant" invitations and Xero's "Advisor" access are a cross-check only | partial | WB-assist-1 to WB-assist-4; `crates/ledger-gui/tests/assistants.rs`; local assistants, and (unit B1) the question to the person when a web assistant asks and what each web connection may do; the web switch, address and steps are unit B3's, the Claude desktop extension C1 |
| First run with no terminal: the viewer sets up the private folder, the owner passphrase, the first books and an agent | QBO's "set up your company" flow | partial | CLI setup for another home explains how to keep later commands pointed at the test root (`ledger-cli/tests/setup.rs`). `first_run_onboards_with_no_terminal` (`crates/ledger-gui/tests/welcome.rs`); the AppImage's whole path is the EM's to try on a clean machine |
| Practice company on first run: a marked, separate book with a guide that only prepares assistant requests (`docs/practice.md`) | QBO's sample company | partial | `crates/ledger-gui/src/ui/practice_tests.rs` (first run, write boundary, no name guessing, empty states, four widths in both schemes, concurrent company creation, explicit connection choice), `progress_belongs_to_the_subscription_and_its_own_receipt` and `ledger-cli/tests/practice.rs` (two independent companies, receipt read back, approval, $29 posting, second journal unchanged and access refused) |

## P15 B1: the remote door (2026-11-21, D-83, D-86)

One new row below; none above changed status, so the floor stands. A second
HTTP door in the books server, on 127.0.0.1 and off until the app asks, is the
sign-in server web assistants knock on (WB-remote-1 to WB-remote-10,
`docs/mcp-interface.md` "The remote door"); the window asks the person when a
web assistant wants to connect. It is `partial`: the door is not on the
internet until the relay's client and certificates (unit B3) exist, and no
product's own sign-in has been tried against it yet.

| Area | Counterpart (a cross-check, not the spec) | Status | Notes |
|---|---|---|---|
| Web assistants reach a company over HTTPS and sign in with OAuth 2.1, approved by the person in the app's window; read and draft by default, posting per connection | QBO's and Xero's "connected apps" consent screens are a cross-check only | partial | WB-remote-1 to WB-remote-10, WB-assist-5; `ledger-mcp` unit tests in `src/local/remote/` (`tests.rs`, `proxy.rs`, `cimd.rs`, `pages.rs`, incl. coherent `inner -> principals` validation across `set_post`/revokes in `authenticate`, `approvals`, `exchange_code`, `decide`, and `finish`; a token request whose `resource` names another company than the grant is refused `invalid_target` for a code and for a refresh token, and leaves each usable for the approved company), `ledger-gui` `tests/assistants.rs`; open: tried with Claude and ChatGPT on the web, uploads and downloads over this door |
| Web assistants are turned on per company in the app (off by default), reached through the relay at one durable private address with the app's own certificate, and the page says in plain words how far it has got and what is wrong | Tailscale Funnel and Home Assistant Cloud do the same (a cross-check only) | partial | WB-link-1 to WB-link-6, WB-assist-6, WB-app-6; `ledger-link` `tests/link.rs` and `tests/acme.rs`, `ledger-cli` `tests/web_link.rs`, `ledger-gui` `tests/web_connect.rs`; open: the relay and a certificate authority are only tried in-process (never a real relay or authority), steps for ChatGPT and others (none written: untested), a key for products that take only a key, watching the certificate logs for a certificate the app did not ask for |

## P15 T1: every write is one transaction, exactly once (2026-11-21, D-88, D-89)

| Area | Counterpart (a cross-check, not the spec) | Status | Notes |
|---|---|---|---|
| A tool call's lines commit together with a closing line or not at all; a call that never closed, or failed, builds nothing in any replay; a failed call is on the record | A database transaction; QBO and Xero make a write all or nothing and say so on failure | partial | WB-format-8, WB-format-10; `ledger-store` `tests/calls.rs` (`a_crash_at_each_point_of_a_call_leaves_the_whole_call_or_none_of_it`, `a_replay_of_any_prefix_inside_a_call_is_the_replay_of_the_prefix_before_it`, `a_failed_call_is_on_the_record_and_builds_nothing`); partial until the Lean law is in bookspec and a `done` needs a golden |
| Every write carries a request key; a repeat returns the first answer and writes nothing, across a restart; the same key for another request is refused | An idempotency key (a payments API's `Idempotency-Key`); QBO's `requestid` | partial | WB-format-9; `ledger-cli` `tests/call_transactions.rs` (`a_repeat_of_a_key_returns_the_first_answer_and_writes_nothing`, `the_same_key_for_another_request_is_refused_in_words`, `every_tool_that_can_write_asks_for_a_key_and_no_other_does`); `books.import_bank_csv` is one transaction (`the_import_is_one_transaction`) |
| Books that haven't declared the feature take no write and still read; every set of books has a unique id | No counterpart; the owner's rule (D-89) | partial | WB-format-11, WB-format-12; `ledger-store` `tests/calls.rs` (`books_that_have_not_declared_the_feature_take_no_call_and_still_read`, `new_books_are_born_with_an_id_and_no_two_share_one`); `ledger-cli` `tests/format_upgrade.rs` (`books_p2_served_cut_over_whole`) |

## P15 section 9: backups without git (2026-11-21, D-91, D-92)

Two new rows below; none above changed status, so the floor stands. A backup is a
folder of plain files written once, optionally sealed with a passphrase
(WB-backup-1 to WB-backup-11, `docs/backups.md`); the old backup made with git
is gone. Both rows are `partial`: nothing of the window's folder chooser and
passphrase set-up has run on Windows or macOS, and the window part has no golden.

| Area | Counterpart (a cross-check, not the spec) | Status | Notes |
|---|---|---|---|
| A backup is a folder the person picks, made of files written once, complete when its manifest is in place; a restore previews first and restores only the head it previewed; a restore of any whole manifest is a prefix of the books; a destination only grows | QBO's "back up company" is one file on the vendor's servers; Xero's export is a copy; GnuCash keeps one file and a dated backup beside it | partial | WB-backup-1 to WB-backup-6, WB-backup-9, WB-backup-10; `ledger-store` `tests/backup.rs` (`a_backup_is_the_book_and_proves_whole`, `a_program_that_dies_at_any_write_leaves_what_proved_whole_before`, `two_programs_writing_one_destination_do_not_corrupt_it`), `tests/backup_props.rs` (`any_whole_manifest_restores_a_prefix_of_the_books`, `a_destination_only_grows`); `ledger-cli` `tests/backups.rs` |
| The backups can be protected with a passphrase, off by default, and a backup can be saved as one file | GnuCash and QBO export files are not sealed; a sealed archive with a passphrase is the usual cross-check | partial | WB-backup-7, WB-backup-8; `ledger-store` `tests/backup.rs` (`a_wrong_passphrase_never_yields_books_and_is_told_from_damage`, `a_single_file_holds_the_same_backup_plain_or_sealed`), `tests/backup_props.rs` (`a_wrong_passphrase_never_yields_books`) |

Backup verification still replays the journal and builds the full database.
The last backup at close creates an empty database for verification,
then commits the replayed rows together. A failed replay preserves the
previous rows and journal position, including during call recovery.
A rebuild is refused while a write is pending. Each
damaged database is kept separately (`ledger-store` `tests/spec_store.rs`,
`failed_catch_up_rolls_back_the_whole_suffix`,
`successive_repairs_preserve_each_damaged_database` and `tests/calls.rs`,
`a_cancelled_rebuild_preserves_the_live_database_and_open_call`). The floor
is unchanged.

## MCP: Needs attention is worked, the viewer stays put (2026-12-15)

No semantic feature changed, so no status moved and the floor stands. The
digest and confirmed changes that require a preview tell the agent how many
items need attention, to review each one and to finish all authorized work.
The count includes damage to files and the database. Passing
`attention_offset` to `books.start` reaches every page of the list
(`docs/mcp-interface.md`, "The Needs attention nudge"; `ledger-cli`
`tests/agent_surface.rs`). `books.show` offers a View button and only when
the human asks; no step or text sends an agent to it after a post.

## MCP: Consistent reconciliation tracking across start and digest (2026-12-15)

No semantic feature changed, so no status moved and the floor stands.
`books.start` and `books.digest` share one helper over
`ledger_store::reconcilable` to split cash, card, and statement-bearing
liability accounts by whether a statement is on file (`tracked` /
`reconciliation_tracked` vs `never_reconciled`), keeping `behind` for
tracked accounts that are due and leaving `unreconciled_accounts` and
Needs attention unchanged (`ledger-cli` `tests/agent_surface.rs`).

## Needs attention: grouped unlinked member-paid expenses (2026-12-15)

No semantic feature changed, so no status moved and the floor stands. Unlinked
member-paid expenses (no effective `entry.settles` link, IZ-18) group into one
`member_paid` Needs attention item per owner liability account
(`Target::Account`, shared via `ledger_package::unlinked_member_entries`),
showing the count of expenses without a settlement link alongside the separate
exact current ledger balance and suppressing any duplicate `due_to_owners`
balance reminder while unlinked expenses exist (preserving `due_to_owners` when
no unlinked expenses remain). `books.search_entries` adds
`unlinked_member_expenses: true` as the read-only drilldown returning the exact
matching entry IDs with `limit`/`offset` applied after filtering
(`docs/mcp-interface.md`, `docs/spec/claims/ledger.md`, `ledger-package`
`tests/member_attention.rs`, `ledger-cli` `tests/member_attention.rs`).
The list and count use the original expenses and payments that still
stand on the review date. Reversing a purchase removes it. Reversing a
linked payment restores the expense for review. Reinstating either entry
restores its original effect once. Ordinary search retains the full history.

## Viewer: a grouped Needs attention item lists its entries (2026-12-15)

No status moved and the floor stands. A grouped member-paid item on the
Overview has a "Review N entries" expander listing each entry still unlinked
from `ledger_package::find_with_entries`. Open an entry to see its receipt.
Back keeps the list expanded and restores the page’s scroll position.
The account link and Ask assistant are unchanged
(`ledger-gui` `ui::tests::a_grouped_attention_item_opens_each_entry`).

## Drafts: in-place offset recategorization (2026-12-16)

Bookspec law 49 covers the transition. The hand-calculated
`ledger-cli/tests/golden/recategorized.json` checks the posted totals
after restarting with both corrected drafts.

| Area | Counterpart (a cross-check, not the spec) | Status | Notes |
|---|---|---|---|
| In-place draft line recategorization (`books.set_draft_line_account`; `Ledger::set_draft_line_account`; `Step.recategorize`) | Re-categorizing an unposted bank feed / draft line in QBO/Xero | done | `entry.line_account_set` under journal feature `draft_line_account`; preserves entry id, amounts, sides, receipts, class, FX fields, draft state, and party tags; refuses stale `expected_account`, posted entries, closed periods, placeholder/control/unknown accounts, restricted entries, a change erasing all movement and inconsistent party shares; invalidates prior approvals and previews; tests in `ledger-core`, `ledger-store`, `ledger-gui`, and `ledger-cli` `tests/draft_line_account.rs` |

## Exact reimbursement accounting over `entry.settles` (2026-12-16)

| Area | Counterpart (a cross-check, not the spec) | Status | Notes |
|---|---|---|---|
| Member reimbursement allocations and report (`books.set_entry_settles`, `books.reimbursements`) | Pay back a member for business purchases | done | Bookspec law 50 and WB-ledger-15. Store tests preserve the original creditors, distinguish party corrections from directory changes and check restart after changes to split purchases. The wire test compares every byte of `ledger-cli/tests/golden/reimbursements.csv` including two members, a partial payment, a reversal, reinstatement, signed excess, a separate debt and an unknown legacy amount. `ledger-core`, `ledger-store` and `ledger-package` each have `tests/reimbursements.rs`. |

The feature `reimbursement_allocations` extends `entry.settles` with
the liability, exact amount and validation date. The live check covers
all dates when the entries stand. Converting old links preserves both
members of a joint repayment. Clearing them requires explicit replacement
(`legacy_settles.rs` in core, store and CLI). Replay preserves payer evidence
even when recorded after posting. A change of creditor or member role
cannot reassign an old purchase or settle an ambiguous one. A $40 share
cannot identify a member as the payer of $100. Separate $60 and $40
liability accounts support the corresponding split. The MCP restart
test keeps conflicting names visible before, during and after a returned
payment. Only the standing payment contributes to the paid amount.
Repeating a former member's tag cannot transfer a purchase or payment.
A merchant named on a repayment cannot settle a member's claim.
Unconfirmed credits appear separately from expenses in the CSV. An unresolved asset
debit or possible card payment needs review even with other cards on file. The read-only
viewer shows the purchase, the payments and the remaining amount
(`ledger-gui/tests/reimbursement_view.rs`). MCP exports CSV, JSON, XLSX
and PDF. The CPA package uses the same CSV for books with purchases
or payments. The report and viewer flag unmatched payments before
showing an amount as payable. The golden includes a $15 unmatched payment
beside $75 open and a $60 liability. The wire tests also cover a zero
balance with a $100 payment and an unlinked $100 purchase. In the other
direction, a shared account can have a $100 balance with zero confirmed
open amounts. All eight MCP status filters disclose unresolved purchases
and payments they omit and the balances affected, even with a payer filter
(`ledger-cli/tests/reimbursements.rs`).
