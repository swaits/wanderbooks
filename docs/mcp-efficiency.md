# Engineering review · the cost of completing bookkeeping through MCP

**Decision requested** — approve a small first batch of guidance and read-path
work for design review. All examples below are proposals or descriptions of
the existing contract. No new tool or change to an existing tool is shipped
by this assessment. The [interface decision](mcp-interface.md) retains pure
MCP. The [client study](mcp-code-mode.md) remains unexecuted.

## What matters most

1. **Fix the guidance that can lead to unintended writes first.** Several
   workflows describe previews the handler does not provide. Do not rely
   on an extra argument to make a mutation safe. Review the CPA export
   exception and filter correctness before automating more work.
2. **Keep the tools and expose fewer definitions to the model at once.**
   The [wire census](mcp-census.md) reconciled 140 names across 27 routers
   with the four permission tiers, source declarations, annotations and
   interface documentation. A full disposable stdio list was 561,849
   bytes, about 140,463 tokens at four bytes per token. In the objects,
   output schemas alone cost 321,068 bytes (57.2%), inputs 157,218
   (28.0%) and descriptions 58,275 (10.4%). Even deleting all descriptions
   would leave most of the cost and make discovery worse.
3. **Target repeated operations.** A 35-line statement costs 35 individual
   clear calls before reconciliation. A bounded typed operation could
   eliminate 34 of those calls. Additive draft lines and clearing have
   narrower proof obligations than a general batch interpreter.
4. **Separate authority from balance.** A write-plus-post principal can
   perform both sides of a preview. The digest binds covered state, while
   the recorded approver name alone does not authenticate a second person.
   A perfectly balanced posting can still be fraudulent. Before extending
   automated writes, require a decision on independent approval, policy
   administration and least-privilege defaults. Bind any required approval
   to the acting principal, independent approver, book, exact effects,
   expiry and policy revision. Refuse changed or replayed approvals.
   Include denial, revocation and recovery tests. The [authorization
   assessment](mcp-authorization.md) ranks controls and their costs.

### Reading the evidence

- [Handler review](mcp-tool-review.md) maps every tool to implementation,
  scope, shape and proposed treatment. M01–M12 cover cross-cutting risks.
  Treat suspected defects as source findings pending fixture reproduction.
- [Workflow traces](mcp-workflows.md) give minima, typical scenarios and
  stress formulas for 14 families. W2 models 11 calls for a receipt-backed
  expense including display and digest. W4 models 93 for a 25-row import
  with exceptions. W5 models 52 plus a prompt for a 35-line reconciliation
  with a missing fee. Their optimistic alternatives combine several changes.
  The ranked decisions below isolate smaller, independently testable steps.
- [Guidance inventory](mcp-guidance.md) covers 24 handbook sections
  (71,129 source bytes), six prompts (7,176) and resource handoffs.
  These are available on demand. Do not charge every session for them.

The [response measurements](mcp-responses.md) cover 317 JSON-RPC replies
on three disposable suites. In Juniper Studio, when the entries section is
known, its plain resource costs 2,088 bytes versus 9,916 for the tool with
the index. That saves 7,828 bytes in one exchange with no extra lookup.
Keep the tool fallback. A monthly digest costs 12,446 bytes against
103,324 for full history. Narrow only when the task actually covers one
month. Across 93 synthetic replies carrying both representations,
1,048,022 JSON-RPC bytes included 493,421 structured bytes. These are
sample costs, not a production frequency distribution. The separate
file transfer matters too. The Juniper CPA reply was 3,702 bytes, with
another 362,738 bytes in the ZIP.

The measured full list contains 561,664 bytes of individual tool objects.
A client retaining those objects for validation and exposing only
`books.start` plus 139 name/title stubs initially would present about
21,792 bytes (5,448 estimated tokens), a projected 96.1% initial reduction.
The server still transfers the list. Charge subsequent lookups, indexing
and any selection failures. A client already omitting output schemas has
less to gain. Scope filtering alone gives 215,954 bytes for read,
487,459 for read/write and 539,759 with post. Select grants by need alone.
The 102,249 repeated definition bytes overlap the 61,750 duplicate output
schema bytes. Keep schemas self-contained, with no external resolver.

### Reproduce the baseline

From the repository root on Linux with the pinned toolchain, use a
debug build with the test knobs available. The census creates and removes
its own home, company and tokens. No credentials or financial records
are needed.

```sh
prlimit --core=1:1 -- cargo build --locked -p ledger-cli --no-default-features
prlimit --core=1:1 -- scripts/mcp-census.py --bin target/debug/wanderbooks --check
prlimit --core=1:1 -- python3 scripts/mcp-guidance.py
```

A census diff is a review trigger. Check scope visibility, changed names,
warning text, compatibility and per-task costs before deliberately updating
a baseline. A byte limit alone would reward removing safety information.

## How to interpret the estimates

Use a verified, authorized task as the denominator. Sum all attempts,
including abandoned work, retries, human corrections and repeated model
input. Record human minutes separately. Never improve a score by skipping
evidence, narrowing a date range silently, suppressing a refusal, replacing
a person with a program or returning incomplete books.

One MCP request can perform hundreds of internal queries. An inference can
issue several independent requests. Conversely a user decision can take
time without any RPC. For a prospective client estimate elapsed time as
model time plus sequential network/service waves plus human wait. Within a
wave use the longest dependent path, including queueing on the shared
store. Frequency, bandwidth, cache billing, inference time and approval
latency are unknown here. At an illustrative 100 ms per serialized RPC,
99 avoided exchanges save 9.9 seconds of network wait **only**. If all
were parallel at equal latency the network saving can approach zero.
Price tokens with the actual client's input, cached-input and output rates,
then add runtime and transport costs. Do not bill raw wire bytes as model
tokens. Projections overlap and must not be added together.

## Ranked decisions

Order reflects harm avoided, work removed across tasks, confidence and
maintenance burden. S means local text or mapping with contract tests,
M means a shared read path or optional schema with several fixtures,
L means a new command, permission model or persistent state requiring
independent review and recovery proofs. All examples use the existing
`books.` prefix unless explicitly proposed.

### 1 · Correct the directions before shortening them (S)

The [six-prompt review](mcp-guidance.md) traces exact steps. Onboarding
says to preview settings. Month-end says to preview recurring generation
and depreciation. Neither a successful parse nor the word “preview” in
model output establishes that the call is harmless. First display and
review the proposed effects, then invoke only the actual authorized
operation. Refresh open drafts after generation. For annual work pass a
month, never a year, to depreciation. Keep the confirmation steps on
tools that support them. One eliminated invalid call is useful. Avoiding
a mistaken live posting matters more.

Make prompt and handbook examples executable in a disposable fixture
with a write monitor and real input schemas. The current
[name test](../crates/ledger-mcp/src/tools/prompts.rs) cannot detect
wrong effect classes. Include tool-only clients with no prompts and
clients dropping initialization text. Acceptance criteria and counterexamples
are in the review. Keep any new approval enforcement a separate decision.

### 2 · Reduce reads inside a single request (M, no contract change)

The repeated work comes from using full list functions to answer smaller
questions while holding the store lock.

| Request | Deterministic work today | Candidate and modeled bound |
|---|---|---|
| [search_entries](../crates/ledger-mcp/src/tools/entries.rs#L665) | One [search](../crates/ledger-store/src/store.rs#L6324), then one [attachment listing](../crates/ledger-store/src/store.rs#L9891) per returned entry just to count rows | Fetch counts grouped by the IDs in the selected page. At 50 rows, 51 relevant SELECTs → at most 2. At the 500 cap, 501 → 2. |
| [list_receipts](../crates/ledger-mcp/src/tools/attachments.rs#L443), attachments | Each [receipt_out](../crates/ledger-mcp/src/tools/helpers.rs#L389) resolves links. [attachment_links](../crates/ledger-store/src/store.rs#L5876) reads filing state then selects links. | Reuse the filing ID on the row, load ordered links in one bounded group. For 100 returned receipts, 201 relevant SELECTs → 2. Excludes any extra subject-label reads. |
| get_receipt, statements, reconcile, link/unlink, CSV source checks | The internal [find_attachment helper](../crates/ledger-mcp/src/tools/helpers.rs#L379) collects the full metadata list before finding one ID. [Statement rendering](../crates/ledger-mcp/src/tools/reconciliation.rs#L10) repeats it. | Indexed ID lookup or one join. For 12 statements and 1,000 files, 12,000 attachment rows materialized → 12. This helper differs from the public duplicate search tool. |

These are source-derived counts for the named operations on successful
calls, not measured wall times or total transaction queries. Same wire
bytes, same RPC count. Compare query traces and deterministic instruction
counts on small and large fixtures before claiming speed. Gate on identical
row order, unknown-ID errors, totals, active/withdrawn treatment and links,
including a file both filed and linked. A grouped join must never multiply
money rows. Preserve the blob join and verification on content reads.
Differentially compare the old and new query at one snapshot, checking
no mutation and no added scope. Search counts currently include withdrawn
rows while list defaults hide them. Preserve that distinction in a
performance patch. A count alone cannot prove evidence sufficiency.

### 3 · Make the client consume each fact once (S)

[Result construction](../crates/ledger-mcp/src/next_steps.rs#L513)
preserves matching serialized text alongside the structured object. The
[MCP tool specification](https://modelcontextprotocol.io/specification/2025-11-25/server/tools)
recommends text compatibility for structured replies. A client can validate
the object and omit a *semantically identical* parsed text block from the
model transcript. Keep nonmatching explanations, blocks, errors, links,
warnings and provenance. Example: one report object plus a JSON string of
the same report → one object. This can remove approximately one payload
from context while saving zero transport bytes or MCP calls. Never drop
a differing amount, scale, ID or redaction on a loose numeric comparison.
Test structured, text-only, mixed and error paths, including decimal strings
and values beyond integer precision. The server can also avoid two deep
object clones and parsing text merely to detect equality if the producer
tracks the matching block. Prove byte parity and measure allocations first.

Use [existing resource and section paths](mcp-guidance.md#discovery-choices)
before proposing new ones. Start → bare index → contract → entries can be
three requests. Prefer a direct section URI for clients that support it.
Do not load the entire handbook by default or require resources to proceed.

### 4 · Fix confirmation handoff and isolate repeated schema prose (S–M)

[Key injection](../crates/ledger-mcp/src/calls.rs#L153) marks the key
required on 83 schemas, including the 15 conditional tools. The
[write classifier](../crates/ledger-mcp/src/calls.rs#L103) exempts their
previews. [Dispatch](../crates/ledger-mcp/src/server.rs#L1855) strips
the key before the [confirmation suggestion](../crates/ledger-mcp/src/next_steps.rs#L146)
copies arguments. Thus an agent that mechanically submits the suggested
arguments after approval can get a missing-key refusal. The
[test helper](../crates/ledger-cli/tests/common/mod.rs#L1200) supplies
keys automatically, masking this failure mode in aided journeys.

Example: post preview → reviewed confirmation with no key → refusal →
keyed retry (3 calls) becomes preview → reviewed confirmation with a
fresh key (2). State explicitly that suggested args are partial. Generate
the action key in trusted client state at the decision boundary, retain
it before dispatch and reuse it only for the exact lost-response retry.
Do not inject a repeatable server-generated key or treat a suggested call
as assent. Keep schemas usable by simple validators. Compare documenting
the strict safe subset against a conditional schema on each client before
changing required fields.

[KEY_WORDS](../crates/ledger-mcp/src/calls.rs#L80) is 286 ASCII bytes.
For example, retain length bounds in schema and try this 119-byte field
description, keeping full validation and error instructions in the handler.

> Use a fresh plain key per action. For a lost reply retry exactly the same call and key. Never reuse for another action.

Across 83 fields that projects to 13,861 bytes or about 3,465 tokens
under eager loading. A session exposing two such definitions saves about
84 tokens. No change to monetary or retry semantics. Require strict-client
validation, untouched raw calls in the tests, one commit after response
loss, refusal on changed arguments, fresh review after stale preview and
an unaltered audit trail. Reject shortening if first-attempt accuracy drops.

### 5 · Give reads a bounded answer and a stable way back (M–L)

[Entry search](../crates/ledger-mcp/src/tools/entries.rs#L665) has useful
account, date, text and offset filters. It returns newest first, normally
50, capped at 500. The [summary](../crates/ledger-mcp/src/types.rs#L2108)
contains total debits, receipt count and reversal link. A total debit
cannot answer “which signed bank line cleared?” The response lacks a
continuation signal. An exact 100 matches at default size can require
three calls to establish exhaustion. A look-ahead row and explicit
continuation reduce that to two. With concurrent writes, offset paging
can duplicate or skip entries. [Journal history](../crates/ledger-mcp/src/tools/journal.rs#L96)
already shows the utility of a sequence, head and more flag.

Propose a bounded, opt-in bank-line view with account, date, currency,
exact amount and side, entry ID, line index, explicit clearing state,
reversal and evidence status. Use a stable date/entry/line tie-breaker and
an opaque continuation scoped to the principal, book, query and revision.
Check changed permission and expiry on use. Reject stale or inconsistent
pages with a safe restart point. A head hash alone cannot pin non-journal
state. Keep a detail path and current ordering for existing consumers.
Restrict sorting and fields to typed choices, with no general query
language. For 50 distinct candidates requiring detail, one page plus 50
get_entry calls could become one page plus three ambiguous details, 51 → 4.
If all are ambiguous the saving disappears. Test multiple bank lines per
entry, equal values, FX, voids, partial evidence, exact page boundaries,
revocation, inserts and repeated cursors against one checked snapshot.
No new monetary formula is needed.

### 6 · Remove serial edits where the domain already supplies one intent (L)

Use [draft_from_template](../crates/ledger-mcp/src/tools/kept.rs#L1750)
when the company's rule actually fits. Use [bank CSV import](../crates/ledger-mcp/src/tools/entries.rs#L710)
for reviewed files. Neither grants permission to post. Prefer two narrow
extensions over an arbitrary list of RPCs.

- A complete draft with typed lines can replace draft_entry plus one
  [add_line](../crates/ledger-mcp/src/tools/entries.rs#L271) per line.
  A two-line ordinary entry goes from five to three calls through preview
  and confirmation, excluding unchanged evidence, approval and digest.
  This saves nothing for an existing one-call template. Keep partial drafts
  for incremental work. Validate every account, party, project and FX
  input, reuse engine commands and commit the draft atomically.
- [mark_cleared](../crates/ledger-mcp/src/tools/reconciliation.rs#L79)
  addresses one posted line. A proposed batch of at most 100 explicit
  line identities and desired states, tied to the reviewed statement
  and expected revision, replaces 100 writes with one. With reconciliation
  preview and confirmation that phase becomes 102 → 3, still two separate
  review steps where policy requires them. Do not auto-clear ambiguous
  matches, invent balancing entries or skip statement verification.

Keep current tools. Reject duplicate/conflicting items and unauthorized
members before effects. Require one retry identity for the exact ordered
batch, operation-level and per-item attribution, atomic rollback, bounded
error details, unchanged individual evidence and fresh confirmation on
changed effects. Differentially compare with the permitted sequence
including reports, references and audit meaning. Inject a failure at every
position, crash around commit, retry, revoke and race a concurrent edit.
Prove invariants by composition of the existing steps or extend the
transition proofs before adding a new primitive. Keep exact arithmetic
in the kernel with corresponding Kani, bridge and Lean obligations.
Never infer human approval from batching.

### 7 · Move repeated comparisons to the reporting layer (M–L)

The [P&L](../crates/ledger-mcp/src/types.rs#L1045) and
[balance sheet](../crates/ledger-mcp/src/types.rs#L1422) are single-range
or single-date operations. For two periods of trial balance, P&L and
balance sheet, six reads can already occupy one model wave. A typed
comparison returning aligned rows or material changes with source IDs
could use one request and one coherent revision. Six full reports packed
into one reply might save no context. Start with one statement and two
periods. Preserve strict mode and each period's status, account and currency
identity, explicit cutoffs, disappeared rows, rounding and undefined ratios.
Never classify a movement as fraud. Require each side to equal the existing
report exactly, with zero, negative, missing, fiscal-boundary and restated
bases tested. Reuse verified totals and prove any new difference or ratio
logic. Keep existing reports for consumers needing all the evidence.

### 8 · Give refusals an actionable, safe classification (M)

[Guard conversion](../crates/ledger-mcp/src/guards.rs#L108) recognizes
structured codes or a known text prefix. Other refusals can be text only.
[Dispatch](../crates/ledger-mcp/src/server.rs#L2100) distinguishes not
started from potentially executed but unrecorded work. Preserve those
distinctions. Add a stable code, safe field path, execution status and
permitted next action without disclosing private inputs, credentials or
hidden tools. For a stale preview, replace blind retry → repeat refusal →
fresh preview with fresh preview → new human decision. One wasted call
avoided per such mistake, zero on success. A missing grant must not prompt
an automatic privilege change. For uncertain outcomes, stop and reconcile
the original request key before issuing any new action. Keep the legacy
text and test unknown codes, redaction, restricted callers, stale state
and transport loss. A machine-readable remedy must never authorize itself.

## Proposals to decline

- A single catch-all dispatcher, arbitrary SQL, hosted scripts or a
  mandatory generated client. These hide individual capabilities and
  increase the trusted code needed to inspect and authorize a request.
- Unconditional deletion of text results, evidence links, digest, guard
  details or human review. A shorter transcript with an unverifiable or
  unauthorized post fails the task.
- Global schema/result caches, user-controlled field paths, silent caps
  and mutable offset scans presented as snapshots. Their apparent savings
  depend on stale or overbroad access.
- Generic retry loops, parallel writes and blanket auto-confirmation.
  Measure the time and cost of the safe recovery path instead.
