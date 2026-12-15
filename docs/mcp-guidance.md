# What reaches the agent before a call

Static review of the MCP instructions, handbook, resources and six prompt
templates at `e9bd65b9a`. This is an assessment. The shipped guidance is
unchanged. In this file paths under `src` refer to
[ledger-mcp](../crates/ledger-mcp/). Tool names without a prefix mean
`books.*`.

## Coverage and cost

Run `python3 scripts/mcp-guidance.py` from the checkout. The
[scanner](../scripts/mcp-guidance.py) compares literal tool declarations
with the scope table, checks the Markdown files against their Rust
registrations and counts distinct literal names. It also checks for one row per tool in each of the handler and workflow
reviews. It fails for an unknown
name in a prompt or handbook file. A name match cannot verify arguments,
effect or correct sequencing. The scanner assumes the current Rust
attribute and include syntax. Repeat against the wire catalog when either
changes.

| Static artifact | Count | Source bytes | Distinct tool names |
|---|---:|---:|---:|
| Handbook | 24 | 71,129 | 117 of 140 |
| Prompt templates | 6 | 7,176 | 43 of 140 |
| Interface specification | 1 | Excluded from agent budget | 140 of 140 |

These are UTF-8 bytes with LF line endings, before substitution of company,
dates, evidence policy, period and document rules. Only requested sections
and prompts incur their delivery cost. The invoice and party chapters
together cost 19,475 bytes (27.4% of handbook source). Contract + entries
+ evidence costs 7,201 bytes, 63,928 fewer than loading all chapters,
roughly 15,982 tokens saved at four bytes per token before envelopes. This
comparison is an upper opportunity for a client loading everything.
A client already reading selected sections has no such saving.

The scanner prints all 23 names absent from the handbook. The most useful
additions are nearby read paths. Point reconcilers to `statements` and
`reconciliations`, file handlers to `find_attachment`, and reviewers to
`list_recurring`, `list_schedules`, `list_payroll_runs`, `ar_aging` and
`ap_aging`. Link to a specific decision or example where needed. Do not
expand every chapter with every alias. This can avoid a discovery round
on an unfamiliar task, with no RPC reduction for a client that already
knows the names. Verify that each suggested tool is available to the
current principal and measure first-choice accuracy before widening text.

## Prompt audit

[Prompt registration](../crates/ledger-mcp/src/tools/prompts.rs#L48)
checks arguments and tests name resolution. Those checks can pass while
a procedure describes a preview the server cannot produce. Each row below
is a proposed correction or retention decision. Call estimates assume the
agent follows the text literally. A fictitious preview can cause a real
write, so the safety gain dominates any saved call.

| Prompt and size | Observed direction → proposed procedure | Estimated effect and test |
|---|---|---|
| [Onboard](../crates/ledger-mcp/prompts/onboard.md), 1,421 B | Step 2 describes a preview and confirmation. [SetSettingParams](../crates/ledger-mcp/src/tools/kept.rs#L445) accepts changes and source. Show the exact reviewed changes first, then send one authorized atomic change set. A chart template is a proposal. | For five related settings replace five individual calls with one if all share provenance and authority. Test zero writes before approval and unchanged state after one invalid key. |
| [Monthly close](../crates/ledger-mcp/prompts/month_end_close.md), 1,144 B | Step 4 says preview all three runs. Only [run_schedules](../crates/ledger-mcp/src/tools/schedules.rs#L137) takes confirmation here. [run_recurring](../crates/ledger-mcp/src/tools/schedules.rs#L311) creates drafts. [run_depreciation](../crates/ledger-mcp/src/tools/assets.rs#L768) posts immediately. Review schedules before action, process resulting drafts and recheck blockers **after** generation and before the close preview. | Remove two impossible preview phases. Add one draft check where needed. Require the procedure to stop on an unresolved generated draft. Never send a live write as a probe. |
| [Annual compliance](../crates/ledger-mcp/prompts/annual_compliance.md), 850 B | Step 4 describes a preview for the year. [RunDepreciationParams](../crates/ledger-mcp/src/types.rs#L2806) requires a month. Inspect the asset schedule and already posted months, confirm intent and only run authorized months. | Avoid at least one invalid year request for a literal client. A previously posted year must cause zero speculative postings. Test partial years and catch-up amounts. |
| [Reconcile](../crates/ledger-mcp/prompts/reconcile.md), 1,135 B | Steps 4–5 omit the exact line key and the distinction between a [reconciliation preview and commitment](../crates/ledger-mcp/src/tools/reconciliation.rs#L123). Present the difference, line identities and statement to the reviewer. A match or preview alone never completes reconciliation. | One extra necessary confirmation call if the agent would otherwise stop at preview. Test two equal amounts on the same date, stale preview and a genuine zero difference. |
| [CPA handoff](../crates/ledger-mcp/prompts/cpa_handoff.md), 822 B | Keep verification and human destination choice. Name the [required cash accounts, as-of cutoff, audit conditions and explicit TIN choice](../crates/ledger-mcp/src/tools/reports.rs#L1173) at the export step. Full TIN inclusion defaults on. Block if disclosure authority is unclear. | Avoid one missing-argument retry and an unintended disclosure. Test a historical year, missing audit, unavailable TIN and redacted export. Download cost is outside MCP. |
| [Audit](../crates/ledger-mcp/prompts/audit.md), 1,804 B | Keep [preview, run and re-audit](../crates/ledger-mcp/src/tools/audit.rs#L373). Group independent statement reads at a consistent revision. Carry findings and source IDs forward. | Six reports across two periods can take one dependency wave instead of six, still six calls, if independent. Reject a mixed-revision comparison and require an authorized attestation. |

Treat these as low implementation effort, high safety priority. Link each
prompt instruction to its actual effect class and accepted fields in a
fixture test. Validate before/after journal heads, draft counts and audit
records, including denials. Keep normal tool-only clients working. No
accounting law changes for wording alone. Adding previews or approval
mechanisms is a separate, reviewed state-machine change. Reconcile the
[interface spec](mcp-interface.md#tool-design-principles) as well. It
groups recurring generation with immediate postings and describes some
empty envelope fields as universal despite
[next_steps::apply](../crates/ledger-mcp/src/next_steps.rs#L488) omitting
them. Never infer an empty list from a missing required control.

## Discovery choices

- Preserve the [512-character lead and 1,400-character connect limit](../crates/ledger-mcp/src/handbook.rs#L49).
  Eight descriptions repeat the company/start direction for clients that
  discard instructions. At most seven lead copies are redundant when all
  eight are visible together. Deferred discovery can leave only one.
  Keep the fallback until tests simulating truncated and absent instructions
  still identify the right company and start first.
- [Start](../crates/ledger-mcp/src/tools/kept.rs#L1270) already returns the
  24 section IDs and titles (1,273 compact JSON bytes for the array alone,
  15.5% of its 8,192-byte body target). Calling the bare handbook immediately
  afterwards to learn the same IDs is generally wasteful. Keep the initial
  map. Request contract and relevant sections by ID. A tool-only client
  then needs three calls for start, contract and entries instead of four.
  Independent sections can be requested in one wave after start.
- [Handbook](../crates/ledger-mcp/src/tools/settings.rs#L22) renders all
  sections to compute the index even when asked for one, then renders the
  requested section again. Three single-section calls invoke 75 section
  renders. An optional body-only path could need three, a 96% reduction in
  render count, **not** a measured latency reduction. Prefer the existing
  [Markdown resource](../crates/ledger-mcp/src/server.rs#L1774) where
  available. Test body equality under different policy/format settings,
  preserve tool fallback and never share rendered policy across books.
- [Resource discovery](../crates/ledger-mcp/src/server.rs#L1288) has nine
  fixed entries plus 24 sections and five templates (entry, attachment,
  journal, report, digest). Clients already holding a known URI can avoid
  catalog enumeration. Reading both the tool and its matching resource
  for verification duplicates the same authority. Cross-check with
  independent journal or report evidence instead. A resource read is
  still a protocol request. Neither prompts nor resources replace grants.
- [Tool listing](../crates/ledger-mcp/src/server.rs#L2129) returns one
  complete scope-filtered list, with private, zero-TTL hints for qualifying
  peers. Retaining fewer definitions in model context changes neither
  initial wire bytes nor server work. Respect negotiated freshness and
  refresh on permission or company changes. For clients supporting
  [MCP pagination](https://modelcontextprotocol.io/specification/2025-11-25/server/utilities/pagination),
  multiple pages can cap peak response size but add requests. Protocol
  discovery cursors do not automatically page rows inside a tool result.
