# wanderbooks

Wanderbooks keeps double-entry books on your computer. The **desktop viewer**
lets you inspect entries, receipts and reports. A connected assistant uses
MCP to import files, prepare drafts and post entries with the permissions
you grant. The viewer is read-only for bookkeeping.

**Cost.** The software is free and open source. You can explore the sample
company without an account. Your assistant provider may charge for a plan
or usage. Check its terms before connecting.

**Banking.** Wanderbooks records transactions and reconciles them to your
statements. It cannot open a bank account, hold funds or move money.

## Try the desktop preview

1. [Download Wanderbooks for macOS, Windows or Linux](https://github.com/swaits/wanderbooks/releases).
   **Use sample data only in the preview.** Follow the
   [installation guide](docs/install.md) and the notes for your version.
2. Explore Juniper Studio to see transactions, receipts and reports. To try
   writing an entry, choose **Start with a practice company** if offered.
   Otherwise create separate test books and give them a distinctive short
   name such as `studio-practice`. The currency is permanent.
3. Open **Books → Connect an assistant…** in that company. Check the
   company name and short name before sending a request. Ask the assistant
   to show the accounts and amounts and wait for your approval before posting.
4. Inspect the draft and its receipt in the viewer. After approval, check
   the posted entry and the change in the report.

[Try a $29 sample expense](docs/practice.md) and check the result.
A draft leaves profit unchanged. Posting the sample lowers profit and
checking by $29.

**Which version has which features?** The [0.1.1 preview](https://github.com/swaits/wanderbooks/releases/tag/v0.1.1)
can connect to Claude Code or Codex. It already supports importing a
standard bank CSV as drafts through an assistant. The practice guide,
[card CSV preview](docs/practice.md#try-a-card-preview-without-importing),
in-place draft category changes and itemized reimbursement report require
a newer build from `main`. Ask your assistant to show you each amount
and its direction before importing. It can flag possible duplicates and
ask about mixed personal and business charges.

Each company has its own ledger and assistant permissions. Switching tabs
changes your view. It does not change the company an existing assistant
session can reach. Review that company's connections before sharing access.
A local assistant with other permissions on your computer can have access
outside MCP. Information the assistant reads may go to its provider.

See [the assistant interface](docs/mcp-interface.md) for the tool contracts,
[project status](plan/STATUS.md) and [the roadmap](plan/roadmap.md).

## How it works

- **`ledger-core`** — the semantics engine. Exact decimal money, five
  account types, balanced journal entries, immutable posted log with
  reversing entries, trial balance, P&L, balance sheet, the statement of
  cash flows (direct method, with the reconciliation and noncash
  schedules), fixed-asset register with straight-line depreciation.
- **`ledger-store`** — durable storage. The source of truth is an
  append-only, hash-chained JSONL journal; SQLite is a disposable
  projection rebuilt from it; receipts live in a content-addressed blob
  store. Drafts are durable, corrupt projections self-heal.
- **`ledger-mcp`** — the assistant interface. Its tools are served by the
  books server (`wanderbooks server`) on the data root's local sockets and
  reached through the assistant bridge (`wanderbooks mcp --book ID`).
  The server checks drafts and receipt requirements, detects potential
  splits and provides a digest for human review.
- **`ledger-import`** — QuickBooks interop. Import bank/credit-card CSVs
  and chart-of-accounts CSVs; export IIF journal entries (for QuickBooks
  Desktop) and XLSX reports.
- **`ledger-config`** — reads and exports settings in `wanderbooks.toml`
  format. Each company's journal holds its current settings.
- **`ledger-gui`** — the viewer: a read-only, live window on the books for owners and their
  accountant (GPUI). Answers first (cash, runway, profit, what needs
  attention), then every number drills down to its lines, its entry, the
  rendered receipt, and the journal history. Follows the journal live:
  a change the agent makes appears in milliseconds. `--demo` opens a
  realistic demo company.

## Verification

This is the storytold way applied to accounting: agents verify against
oracles, never ship what they haven't demonstrated.

- About 2,950 tests across the two workspaces (2026-10-29): invariant tests encoding accounting law, golden-file
  report snapshots, property tests (proptest), end-to-end MCP tests through
  a real books server.
- **Formal proofs of the accounting laws** (`just prove`,
  `docs/verification.md`). Kani model-checks the engine's arithmetic
  kernel exhaustively within bounds. Lean 4 proves that, after any
  sequence of commands, the trial balance balances, the accounting
  equation holds, posted entries are forever, closed periods stay
  frozen, and a close moves exactly the net income to equity. The first
  pass found three engine bugs that every test, fuzzer, and mutant had
  missed: negative amounts accepted, and two crashes on oversized
  amounts. It also caught a soundness bug in the model checker itself.
- Mutation testing via cargo-mutants, a local run (paused for development
  until the P12 max-testing pass, D-33; not a CI job, D-59); fuzzing via
  cargo-fuzz (11.5M+ executions, zero crashes), weekly in CI.
- GnuCash is *a* behavioral cross-check, never the authority and never
  a code source (clean room, MIT OR Apache-2.0). See the
  [proofs and their limits](docs/verification.md). Where any other program disagrees, we work out
  from principles who is right.

## Developing

From a source checkout, `cargo run -p ledger-gui -- --demo` opens the
sample company. The command-line installer for Linux and macOS also
configures Claude Code when given a book name. Inspect [install.sh](install.sh)
before running it. See [the self-hosting guide](deploy/README.md) for
running the server without a window.

Every tool the recipes use (Rust, just, Kani, Lean, cargo-mutants,
cargo-fuzz, Node for deploys) is pinned in `mise.toml`:

```sh
mise install
just          # lists the recipes: check, build, prove, demo, ...
```

## Layout

```
crates/ledger-core/    # engine: money, accounts, journal, ledger, reports
crates/ledger-store/   # journal + SQLite projection + blob store
crates/ledger-mcp/     # MCP tools, resources, handbook, receipt policy
crates/ledger-import/  # QBO CSV import, IIF/XLSX export
crates/ledger-config/  # wanderbooks.toml company settings
crates/ledger-cli/     # `wanderbooks`: the one executable (every mode)
crates/ledger-host/    # the host, the agents' bridge, the owner's commands
crates/ledger-package/ # the shared read-only view: the CPA package, the invoice PDF, Needs attention
crates/ledger-vault/   # the TIN vault (XChaCha20-Poly1305 under the book's key)
crates/ledger-gui/     # the viewer: read-only, live (GPUI)
verify/lean/           # builds bookspec's accountancy laws as Lean theorems (`just prove`)
# the formal accounting specification lives in its own repository, https://git.swaits.com/swaits/bookspec (pinned dev-dependency, P13)
fuzz/, oracle/         # fuzz targets; the GnuCash differential (`just oracle`)
deploy/                # the self-host recipe and system unit (P9a)
site/                  # wanderbooks.ai and install.sh
docs/                  # requirements, architecture, oracle, parity, testing, verification, spec, glossary
plan/                  # served.md (the plan), STATUS.md, roadmap.md, HANDOFF.md, gui.md
AGENTS.md              # operating manual for agents working here
```

## License

MIT OR Apache-2.0. See `LICENSE-MIT` and `LICENSE-APACHE`.
