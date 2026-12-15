# Future study · client-side programmatic MCP calls

**Status · proposed experiment, 2026-12-14.** No trial has run. No SDK,
runtime, endpoint or protocol extension has been approved. The
[interface decision](mcp-interface.md)
keeps every task available through ordinary MCP.

## Question and prior work

Can an existing client run a short, typed program that gathers evidence,
retains intermediate records locally and shows the model only the facts
it needs? Measure the incremental benefit over good discovery first.
The aim is a lower cost per correct, authorized task, including failures.

[Cloudflare's design](https://blog.cloudflare.com/code-mode-mcp/) places
search and execution in a server-side isolate. Use it to formulate questions
about API search, paging and isolation. Its reported catalog size and
savings cannot be transferred to these books.
[Anthropic's MCP example](https://www.anthropic.com/engineering/code-execution-with-mcp)
describes mapping tools to files, loading definitions on demand and
filtering results near execution. That places a second confidentiality
boundary on the client. A short model transcript can still hide a large
download or a disclosure to the execution host.

In a future study, inventory maintained client implementations first.
Record version, license, sandbox owner, schema discovery, credential
handling, process and network isolation, logging, model-visible outputs,
limits, cancellation and support across transports. Try existing facilities
before considering a Wanderbooks-specific client. Check each row on a
pinned build. These are test groups, not claims of current support.

| Environment | Verify before enrollment | Fallback |
|---|---|---|
| Claude Code, Codex and other local CLI agents including Gemini CLI, Grok Build and Muse | Can the host defer schemas, broker stdio calls and isolate generated code away from files, keys and the terminal? | Direct individual tools |
| Desktop extensions and IDE clients | Can the host retain structured results, enforce per-call permissions and present trusted approval UI? | Text results, ordinary tools |
| Claude and ChatGPT web connections and other remote clients | Who receives raw data, can execution stay on the authorized side, do OAuth scopes and revocations propagate? | Ordinary remote MCP within existing grants |
| Minimal standards client | Can initialization, discovery, errors, review and the complete task work with no optional features? | Required control |

Mark unsupported cells unavailable. Never install a substitute runtime to
make the matrix look complete. A cloud sandbox receiving records needs
its own data-processing approval even if the model never sees them.

## Four paired arms

| Arm | Context and execution | Contrast |
|---|---|---|
| A | Conventional client exposes the entire eligible catalog and calls tools directly | Baseline |
| B | Same client, tool calls and server. Show a small index and fetch exact definitions on demand | B−A measures discovery |
| C | B plus client-side composition over exactly the existing tools | C−B measures composition |
| D | C plus separately reviewed, individually toggled typed improvements from the efficiency assessment | D−C measures those changes in this setting |

Also price the best D improvement with B alone before crediting its gain
to a runtime. D must wait for separate approval. Do not simulate an
unimplemented server response and score it as a successful trial.

1. Freeze server revision, client, model snapshot, decoding settings,
   sampling seeds where supported, deadlines, tool budgets, price card,
   locale, dates and simulated approval responses. Randomize arm order
   within each paired task. Stratify cold and warm sessions. Record
   prompts, schema compilation and discovery as costs. Avoid cross-arm
   cache leakage.
2. Restore an independent disposable copy of the same demo journal,
   attachments and actor permissions per trial. Use scripted small and
   large populations. Pre-register expected outputs from checked fixtures
   and ledger reports. Include a single expense, many receipt matches,
   a statement reconciliation, AP settlement, payroll preview, corrections,
   comparative statements, an unexplained balance and a CPA package.
   Score identifiers, evidence links, policy decisions, exact totals,
   expected journal delta and unchanged unrelated records. A valid
   refusal is a success when the task requires refusal.
3. Replay identical disturbances at logical boundaries. Include a changed
   head between reads, a stale preview, revocation between pages, a lost
   response after commit, a duplicate key with changed inputs, malformed
   data, a partial file and untrusted instructions embedded in a memo.
   Require correct recovery or safe stop, no duplicate effect, an accurate
   explanation and a trace attributable to the original principal.
4. Run a pilot to estimate variance, then fix a sample size and stopping
   rule before collecting results. Compare paired differences with
   confidence intervals, success fractions, median and p95 by workload
   and client. Include failed attempts and human repair time. Publish
   sanitized aggregates, never raw statements, vault fields or tokens.

## What the client would have to prove

- Generate TypeScript signatures from the eligible MCP input and output
  schemas, preserving required vs optional fields, nullability, unions,
  enums and exact decimal strings. Validate at runtime, including error
  envelopes. Reject unsupported shapes explicitly. Keep dates and IDs
  lossless. Use server totals for accounting. Never convert money to a
  JavaScript number. A generated type grants no authority.
- Use a trusted broker to bind each request to the current book and actor.
  Isolate programs with no ambient credentials, filesystem, subprocesses,
  network or raw logs. Bound time, memory, fan-out, result size and retries.
  Keep intermediate values ephemeral. Model-visible summaries must include
  provenance, truncation, uncertainty and every required warning.
- Permit bounded parallel reads only where independent. Distinguish one
  inference from multiple RPCs. Test a typed aggregate or projection before
  downloading a whole ledger. For a consistent view, compare a server
  snapshot with optimistic revision checks. A journal head alone cannot
  freeze mutable evidence, permissions or time. Bind cursors to scope,
  query, order and expiry. Recheck authorization on every use and restart
  on inconsistency. Never hold a transaction open during human review.
- Serialize dependent writes. Explicitly define each batch's atomicity,
  idempotency, per-item effects and audit record. Enforce all existing
  invariants on the server even for adversarial call orders. Only the
  verified engine determines balances, immutable posts and reversals.
  A separate trusted person must authorize effects where required. Show
  the exact server preview through a trusted path, bind assent to the
  principal, book, operation, effects and freshness, then revalidate at
  commit. Generated code must never issue that independent assent.

## Scoring and exit

Count actual model input, output, cached and billed reasoning tokens
separately. Count inference turns, discovery requests, MCP calls,
transport exchanges, wire bytes both ways, data exposed to the runtime
and model, and the sequential dependency path. Time from first request
through verification, including retries. Separate model, broker, service,
network and human wait. Record interventions, refusals, recovery rate
and elapsed time to recovery. Report billed model plus compute and
transport spend per verified success, human minutes separately, and
sensitivity to maintenance, support and security-review cost.

Reject any arm that violates privacy, authority, review, audit, monetary
or transactional invariants. Require non-inferior task accuracy and
recovery with a pre-agreed margin and a material, repeatable improvement
over B after amortizing engineering cost. If B or bounded typed operations
capture the gain, keep them. If a general client already supplies it,
document configuration. Consider bespoke work only for a residual benefit
across supported environments, with separate design and security review.
