# Testing strategy

How wanderbooks knows its books are right. Strongest oracle first: a
test's worth is where its idea of "correct" comes from, not what it runs.
Formal proofs are in `docs/verification.md`; the authorities every rule
comes from are in `docs/spec/`. Every crate is covered: `ledger-core`, the
store, import, config, and MCP in full; the GUI where it computes and
writes numbers (its view model and formatting) and in its read-only
promise.

## Keep experiments out of real books

Use `common::Home` and `common::Server` in CLI tests. They create a
temporary home and pass its private root to the server. For a standalone
test use `wanderbooks setup --home TEST_HOME --root DIR` with an empty
test home and a private folder inside it. Pass that same `--root DIR`
to the server, host, MCP bridge and other commands. Check the book ID
with `books.start` before the first write.

`--home` affects setup only. The server normally looks up the account
through the operating system. Changing `HOME` in a shell does not isolate
it. For an end-to-end exercise, run inside a disposable OS account or
a sandbox where the real home is unavailable.

## Layers

| Layer | Oracle (rank) | Where | Command | Runtime | Gates |
|---|---|---|---|---|---|
| Spec-derived examples | written specs with sources (1) | `tests/spec_*.rs`, `invariants.rs`, `statements.rs`, `assets.rs`, ...; the store's `tests/spec_store.rs` (written blind, from its specs only) | `just check` | seconds | every change |
| Regressions | the bug, named (1) | beside the code they cover, `*_regression`/named for the defect | `just check` | seconds | every change |
| Compatibility contracts | journals written under older rules must open, and replay to the figures their version computed (1) | `ledger-store/tests/store.rs` (`books_written_under_older_rules_still_open`; `books_an_earlier_version_wrote_open_to_its_figures` over `tests/fixtures/old-books`: books main 188c90ea wrote, with main's own figures in `expected.json`, in the writer and the viewer; `every_figure_over_old_books_is_computed_or_refused`); `ledger-cli/tests/hostile_args.rs` `old_books_answer_every_tool`; `ledger-gui/tests/old_books.rs` | `just check` | ~30s | every change |
| Properties | laws over all inputs (2) | `properties.rs`, `spec_*.rs`, `kernel_bridge/` | `just check` | seconds | every change |
| Metamorphic | scaling, reversal, ordering invariance (2) | `spec_reports.rs` | `just check` | seconds | every change |
| Refusal law (store) | a refused command never reaches the journal, an accepted one always does; the live ledger equals its journal's replay in every part, and the books reopen to it (2, 3) | `store.rs` `refused_commands_never_reach_the_journal` | `just check` (`STORE_CASES=5000` deeper) | ~20s | every change |
| Fault injection (store) | a full disk or a cut-off append leaves whole, openable books (1) | `ledger-store/tests/faults.rs`, `store.rs` (`power_loss_at_any_byte_of_the_last_append_is_recovered`) | `just check` | ~5s | every change |
| Concurrency (store) | a viewer reading while the books are written sees only whole books, never a false "differs" (2) | `ledger-store/tests/concurrency.rs` | `just check` | <1s | every change |
| Model-based stateful | the Lean state machine, transcribed (3) | `tests/model.rs` | `just check` | ~3s | every change |
| Model coverage | every public command on `Ledger` is named on `docs/command-steps.md` with the step of the Lean model it is, and the commands that are no step are a pinned list (3) | `tests/command_steps.rs` | `just check` | <1s | every change |
| Differential: Decimal vs i64 | the kernel at two types (3) | `kernel_bridge/` | `just check` | <1s | every change |
| Differential: GnuCash | another implementation, adjudicated (3) | `tests/oracle_gnucash.rs`, bookspec `gnucash/oracle/` | `just oracle` | ~2 min | weekly |
| Formal proofs | Kani (bounded) and Lean (unbounded) | `src/proofs/`, `verify/lean/` | `just prove` runs fast harnesses and the Lean audit. `just prove-slow` runs `kani_slow`. `just prove-list` names both sets. | See [timings and limits](verification.md#running-it) | weekly (CI runs both) |
| Fuzzing | crash, hang, broken books (4); for `fuzz_store_replay` (validly chained journals with fuzz-chosen events): books that open must verify, and the viewer must accept exactly what the writer does | `fuzz/fuzz_targets/`, corpora in `fuzz/corpus/` | `just fuzz <target> <secs>` | 10 min each | weekly |
| Miri | undefined behavior in our use of dependencies (4) | the core's unit, bridge, invariant tests (the exhaustive calendar walk aside) | `just miri` | ~4 min | on demand |
| Golden | `tests/golden/fixture_company.json` (5) | `invariants.rs` | `just check` | <1s | every change |
| Kernel only | no `Decimal` arithmetic outside `src/kernel/`: no raw operator, none of rust_decimal's own arithmetic or rounding methods, no `Iterator::sum` (AGENTS.md, bar item 1; the proofs are about the kernel only) | `scripts/raw-decimal-arith.sh`, which asks clippy twice and compares; every crate of the workspace is held at zero since K-U12 (the justfile's `kernel_only_crates`; the recipe fails when a folder under `crates/` is not in it) | `just kernel-only` (in `just check`, the lint part) | ~1 min warm, a few minutes cold (two clippy runs of the crate) | every change. A waiver is an `#[allow]` with a `reason`; the last line counts them, and no crate has one |
| Dependencies | no crate in the lock file with a known vulnerability (RustSec) or yanked; none under a licence that does not fit MIT OR Apache-2.0; none from a source `deny.toml` does not name; none of our own unmaintained (4) | `deny.toml`, each exception with its reason and date | `just deny` (in `just check`, the lint part) | seconds, needs the network | every change, and weekly (`scheduled.yml`), since an advisory is published when it is, not when we push. First run, 2026-11-09: 23 advisories; closed by upgrades (quick-xml, rusqlite, rust_xlsxwriter, rmcp, rustls, tokio, zstd, pulldown-cmark) but two, lived with in `deny.toml` |
| Notices | every crate the program links and every font it embeds, with the licence text each asks to travel with (1, the licence itself) | `THIRD-PARTY-NOTICES.txt`, written by cargo-about from `ledger-cli`'s manifest, by `scripts/notices-packaged.py` (the crates' own licence files, where cargo-about could only give a licence's standard text with a placeholder for the copyright line) and from the licence files beside the fonts | `just notices`; `just notices-check` (in `just check`, the lint part) | ~2 min (12 CPU-minutes: it reads every crate's files for licence text) | every change that touches a dependency or a font. `just notices` writes the file; `just notices-check` fails when a dependency changed and the file was not regenerated, and the fix is `just notices` and committing the result |
| Benchmarks | a baseline (6) | `ledger-core/benches/books.rs`, `ledger-store/benches/store.rs` | `just bench` | ~2 min | none (no budget, by decision) |
| Coverage | the code lines, regions and branches the suites execute (6) | `ledger-core` and `ledger-store` library sources (`src/proofs.rs` is Kani-only and excluded, as are test and bench files) | `just coverage` (HTML and a per-file table in `target/coverage/`), `just coverage-check` (docs/coverage-floor.md's floor, 0.5 pp tolerance) | ~1–3 h (nightly branch coverage) | weekly (`scheduled.yml`) |
| Mutation | can the tests fail? | `ledger-core` (2026-10-13: 1,011 caught + 13 timeouts of 1,024 viable, 0 missed) | `just mutants` | ~3 h | weekly |
| Mutation (store) | can the tests fail? | `ledger-store` (2026-10-13: 357 caught + 1 timeout of 365 viable, from 82%; three of its seven survivors then killed; four equivalent left: `sort_value`'s two arms, `OpenFlags` `|` vs `^`, the long form of a sweepless close) | `just mutants-store` | ~12 min | weekly |
| Mutation (import) | can the tests fail? | `ledger-import` (2026-10-13: from 91 of 171 (53%) to 208 of 239 viable on the full run; the 31 survivors (XLSX layout, borders, alignment, exact-text grouping, IIF transliteration, tax-summary optional sections, day-equals-month dates) then killed by targeted tests, re-run clean but one: a blank amount cell written unbordered on an unruled row, invisible, so equivalent; 2026-10-19, the first scheduled run in CI: 375 tested, 327 caught, 42 unviable, 6 missed (the tax-basis rule marks, a heading's alignment, the totals row's blank cells, and that blank cell, after all: a ruled row writes it, an unruled one writes none), all six then caught by `rule_marks_match_their_notes`, `asset_register_xlsx_headings_and_totals_rule` and `xlsx_missing_amounts_are_cells_only_on_ruled_rows`, each checked against its mutant by hand) | `just mutants-import` | ~2 h | weekly |
| Mutation (roles, reload) | can the tests fail? | control roles and settings reload (2026-10-15, targeted: the role paths in `ledger-core` 30 caught of 30 viable; `ledger-store`'s journaling and replay of `role.assigned` 20 of 20; `ledger-mcp` settings, reload, roles, digest 28 of 28) | `cargo mutants -F` on those functions (see the commit) | ~15 min | with the crate's weekly run |
| Mutation (config) | can the tests fail? | `ledger-config` (2026-10-14: 55 caught of 55 viable) | `just mutants-config` | minutes | weekly |
| Mutation (MCP) | can the tests fail? | `ledger-mcp` (2026-10-14: from 197 caught + 5 timeouts of 328 viable (62%) to 314 caught + 2 timeouts of 331; of its 15 survivors, five then killed by targeted tests (the settings file beside the books, year earnings with an open period and with last year's partial close, year 1, a failed flush), one dead guard removed (`profit_and_loss_by_class` skipping placeholders, which never take postings), nine equivalent: `money` rescaling an amount already at two places, the lock wait's deadline instant, `year_earnings` starting the day the year starts either way, the bank import's rehearsal sides (a line's side can't make a draft refuse) and its zero-amount side (zero rows are dropped by the parser), a disposal's zero gain adding zero, and the CPA package index summing debits instead of credits (entries balance)) | `just mutants-mcp` | ~1 h | weekly |
| Mutation (GUI) | can the tests fail? | `ledger-gui` view model and formatting (2026-10-14: 140 caught of 176 viable on the full run, then 92 of 99 on a targeted rerun of the money paths after new tests; of its 7 survivors, one then killed by a test (burn over exactly one month, confirmed by a rerun of `compute_kpis`'s 48 mutants), two dead arms removed (`parties`' bill arms: the ledger tags bill entries with their vendor, which wins), four equivalent: an entry's debits vs its credits (they balance), the three-month burn boundary (both paths give 3), burn over zero covered months (only when the first entry is after the window, which then holds no loss), and `compact`'s sign test at zero (zero prints "$0" unsigned either way)) | retired 2026-10-18 (owner: it crushed the machine; for the viewer, test its two musts directly: it never writes the books, `tests/read_only.rs`, and every figure it shows is the engine's, `tests/view_model.rs`) | | never |

CI: `.github/workflows/check.yml` runs `just check` on every push, as
six parts on six runners side by side (the justfile's `check_shards`:
`lint`, `gui-unit`, `gui-tests`, `gpui`, `cli`, `rest`; on one runner the job took
72 minutes on 2026-11-09). `just check` here runs the same six in turn,
`just check-shard <part>` one of them, and the lint part fails if the
workflow's list is not the justfile's;
`two-user.yml` the self-host deployment's two-account check (P9a).
The portable macOS and Windows workflows check the server-only build, then
run GPUI library, shell and taxpayer ID tests before the full workspace suite.
macOS also renders offscreen and cross-builds for Intel. GPUI 0.3 has no
headless renderer on Windows. Release builds package the GPUI viewer.
Headless GPUI tests need the `gpui-tests` feature of `ledger-gui`, and their
contexts open no visible window.

`just server-only` checks that the viewer and its windowing and graphics
dependencies stay out of the server build. GPUI macros require Rust 1.100 or newer.
The GUI manifest declares this minimum and the installer checks it.

`scheduled.yml` runs the proofs, the oracle, the coverage report and floor,
and the fuzz targets weekly. Mutation ran there in shards until 2026-10-29 (`just mutants-mcp 3/16` runs the fourth of sixteen; GitHub stops a job at six hours), and is now local only (D-59). Test timeouts are three times each run's own baseline, never under the recipe's floor, so a slower runner doesn't report false timeouts. The viewer has no mutation job. Development mutation runs are paused until the P12 max-testing pass (D-33, 2026-10-20): each unit records its targets in a **For P12** paragraph instead. Mutation testing is a local run, not a CI job (the owner, 2026-10-29, D-59): the weekly shards were removed from `scheduled.yml`, and the "weekly" in the mutation rows above is history (the 2026-10-26 run: real survivors and timeouts in every crate, the debt P12 clears).

Seeds and failure databases: proptest's seed files are checked in and
replay on every run. Proptest finds a seed file from the test's source
path, and says nothing when the file it looks for is not there, so a
seed file left behind by a moved test is silently never read again.
There are two places it reads. A test that is one file, `tests/x.rs`,
reads `tests/x.proptest-regressions`. A test that is a folder,
`tests/x/main.rs` with modules beside it, reads
`tests/proptest-regressions/main.txt` for `main.rs` and
`tests/proptest-regressions/<module>.txt` for `<module>.rs`; every
folder test in a crate shares those files. A source file under `src/`
reads `proptest-regressions/<path under src>.txt` at the crate root.
When a test file becomes a folder, or a module moves, its seed file
moves with it. `crates/ledger-core/tests/seed_files.rs` walks every
crate and fails when a seed file has no property test that reads it
(2026-11-09: the kernel bridge's three recorded failures had not been
replayed since the bridge became a folder, and one found during K-U8
was never checked in). When proptest writes a new seed file during a
run, check it in with the fix. The GnuCash oracle's books come from
fixed seeds (`SEED` in `oracle_gnucash.rs`). Fuzz corpora live in
`fuzz/corpus/<target>`.

Golden review: `fixture_company.json` is hand-verified (docs/oracle.md,
Layer 1). The van depreciation golden was replaced on 2026-10-13 by a
hand computation (`van_schedule_is_the_hand_computed_one`) after every
row was checked against it.

The dated sections below are each unit's record as of its date. Those from
before the GPUI cutover describe the egui viewer: its harness, painted-shape
checks, widgets, file names and test names. They are kept as history. The
layer table and the CI notes above, and the tests in
`crates/ledger-gui/tests/` and `src/ui/`, describe the current viewer.

## P0 guard rails (2026-10-16)

Laws added with P0 (`plan/served.md`) and its review, each with the test
that would fail if it broke:

| Law | Test |
|---|---|
| Books from a newer wanderbooks are "newer", never "corrupt", from the writer, the viewer and the server; damage stays corruption (BS-format-1) | `ledger-store` `tests/format.rs` (`old_reader_gets_newer_journal`, `damaged_journals_are_still_corrupt`); `ledger-gui` `tests/newer_journal.rs`; `ledger-cli` `tests/startup.rs` |
| A line the gate refuses is called newer only once the next line's `prev` checks its hash; a last line is "newer or damaged" | `a_damaged_line_that_looks_newer_is_corrupt_when_the_next_line_checks_it`, `an_unreadable_last_line_is_reported_as_newer_or_damaged`, `a_newer_line_the_next_line_chains_onto_is_newer_and_intact` (the message vouches for that line only) |
| The envelope and its hash are frozen across formats: a next line in a newer format (a float, a string seq, keys of its own) settles by its `prev` alone, never as corrupt; a key beside the envelope is newer, never dropped, and still checked through; a refused line followed by an unreadable one is "newer or damaged" | `format.rs` `a_newer_format_frames_its_lines_its_own_way`, `an_unknown_envelope_key_is_newer_and_checked_through`, `a_refused_line_followed_by_a_garbled_line_is_unverified` |
| The writer and the viewer read bytes alike: a line that isn't UTF-8 is corrupt to both; an older version never repairs (truncates) newer books | `a_line_that_is_not_utf8_is_corrupt_for_the_viewer_and_the_writer`, `an_old_reader_never_repairs_newer_books` |
| A newer format is newer whatever its features look like; a blank line is damage to the viewer as to the writer | `format.rs` `a_newer_format_is_newer_whatever_its_features_look_like`; `a_blank_line_is_corrupt_for_the_viewer_and_the_writer` |
| A request that panics stops the server: every later request, on every session, is refused | `server.rs` `a_request_that_panics_stops_the_server` |
| No input reaches a panic (each would stop the server for every session): every tool with arguments generated from its schema and made hostile (wrong types, u64::MAX, decimals of 30+ digits or absurd exponents, dates like 0000-00-00, 99999-12-31, +262142-12-31, 2026-02-30, periods like 999999-01, control and format characters, long strings), every resource URI generated; the inputs that once panicked, pinned; after each property the server restarts and the books reopen (a call a command accepts but replay refuses would brick them); every tool and resource over every old book (BS-entry-4) | `ledger-cli` `tests/hostile_args.rs` `hostile_tool_arguments_never_stop_the_server` (with a floor: most calls reach a tool, some succeed), `hostile_resource_uris_never_stop_the_server`, `inputs_that_once_panicked_are_refused_or_answered`, `old_books_answer_every_tool`; `MCP_CASES` and `OLD_BOOKS_CASES` (default 3 per tool per book) set the cases |
| Dates are in 0001-01-01 through 9999-12-31 and amounts at most a line's, for every new command; replay accepts every line an earlier version accepted (each bound has its pair: the command refuses past it, the replayed old line is accepted); a figure derived past exact arithmetic or chrono's calendar is refused, never a panic; a recurring run makes at most 1,000 drafts (BS-entry-4) | `ledger-core` `tests/spec_bounds.rs`, `calendar.rs` tests, `plans_at_the_edges_are_computed_or_refused`, `intervals_reach_chronos_last_day`, `a_vendor_part_is_scaled_exactly_or_refused`, the `share_property` cases; `ledger-store` `tests/bounds.rs`, `tests/store.rs` (the old-books tests); `server.rs` `periods_are_a_year_and_a_month`, `dates_are_four_digit_years_and_real_days` |
| Opening the books changes nothing until every complete line passes in memory (chain, gate, first line, replay); the viewer applies the writer's first-line rule (BS-format-1) | `format.rs` `a_bad_complete_line_before_a_torn_tail_leaves_the_journal_as_it_was`, `the_first_line_is_store_created_for_the_viewer_and_the_writer`; `fuzz_store_replay` (the first line varies) |
| UTF-16 text without a byte-order mark is scanned like any text; a refused `books.set_w9` marks no file; a refused resource read never echoes a TIN | `tin_files.rs` (tests) `utf16_text_without_a_byte_order_mark_is_scanned_either_way_round`, `a_refused_set_w9_never_marks_its_file`, unit test `only_nul_interleaved_bytes_read_as_utf16_without_a_mark`; `spec_vault.rs` `resource_refusals_never_echo_a_tin` |
| idempotentHint only where a repeat with the same arguments leaves the journal and the vault as they were; every tool's hints pinned in one table | `spec_vault.rs` `idempotent_tools_change_nothing_when_repeated`; `annotations_complete` |
| books.settings lists every receipt-required and exempt account, uncut; a fresh company is "a new company"; the lint catches `just` however it ends and where the books are | `mcp_journeys.rs` `every_receipt_account_left_out_of_the_connect_text_is_in_books_settings`; `handbook.rs` `a_fresh_company_is_a_new_company`; `tool_text_lint_catches_helpers_and_locations` |
| A file with full TINs is never written to a path (handed over instead, D-29), and never filed into the books: every file the server read or wrote with TINs (from any session, after a restart, out of a CPA package), by every filing tool | `mcp_journeys.rs` `tin_bearing_files_are_refused_when_given_back_to_be_filed`; `spec_vault.rs` `a_package_is_handed_over_and_never_written`; `tin_files.rs` (tests) `a_tin_bearing_file_is_refused_from_every_session_and_after_a_restart`; unit test `a_recorded_tin_file_is_refused_by_every_reader_of_the_registry` |
| Text filed into the books is refused when it holds a TIN the vault keeps (nine digits, 3-2-4 by hyphen, space or dot, 2-7 by hyphen or space, anywhere) or a stand-alone printed SSN or EIN (123-45-6789, 12-3456789), and only then: a bank export (routing numbers, long references, a date next to an amount) and a longer number holding an SSN shape go in; a locked vault leaves the printed shapes (BS-partner-2) | `tin_files.rs` (tests) `text_with_a_vault_tin_or_a_printed_one_is_refused_and_a_bank_export_is_not`; unit tests `text_holding_a_vault_tin_is_refused_in_every_rendering`, `a_printed_ssn_or_ein_is_refused`, `a_longer_number_holding_a_tin_shape_passes`, `an_ordinary_bank_export_passes`, `binary_bytes_are_not_scanned` |
| Filing is no TIN oracle: text with more than two TIN-shaped numbers ending in a known TIN's last four (the books' TIN and W-9 facts, then the vault's own) is refused before the vault is opened, byte for byte alike whether one is the vault's TIN or none is, the vault open or locked, by every filing tool; one or two such numbers are compared against the vault, one number written many ways counts once, and other last fours never count (BS-partner-2) | `tin_files.rs` (tests) `text_probing_for_a_tin_is_refused_alike_by_every_filing_tool`; unit tests `text_probing_for_a_tin_is_refused_alike_whether_or_not_it_holds_it` (the vault never opened for a probe), `one_or_two_candidates_are_compared_against_the_vault` |
| Free text (a memo, note, reason, description, reference, a class, project or period name, a receipt's words) is refused when it looks like a tax id (nine digits alone, 3-2-4, 2-7, any dash, dot or space, in any Unicode form) and an invoice number, a phone number, a reference of ten digits or more, an amount and a date pass; a party's own fields stay strict; the refusal names the field, says where a tax id goes and never repeats it; every string of every write tool is classed in one table and a new one fails the build; a reference field (tag, serial, invoice or payment reference, account code, file name, label) takes a bare nine digits and refuses the grouped shapes; a dot joins only an SSN's both groups, a date and its reference or a decimal pass, a line break or a zero-width character hides nothing; a bank file is kept with the number masked to its last four, a rule matches the bank's own words, and the answer says how many and where; a chart file is refused naming row and column; text composed from stored text is masked, never refused (an old asset still depreciates and is disposed of); a journal line an earlier version took replays and the audit names it (WB-partner-15) | `tests/free_text_tin.rs` (ledger-core: every grouping, every separator, the allow-list, the dot and the longer run, a reference, each command, a payment's reference, a project's field, replay); `text_fields.rs` unit tests `every_string_a_write_tool_takes_is_in_the_table`, `the_table_names_only_strings_the_tools_take`, `a_reference_takes_nine_digits_and_refuses_a_printed_tax_id`, `a_refusal_never_quotes_a_key_the_caller_chose`; `ledger-store` `tests/free_text_old_books.rs`; `ledger-cli` `tests/tin_in_text.rs` `a_bank_rule_keyed_on_a_nine_digit_reference_still_matches`; `server_tests.rs` `a_call_with_a_tax_id_in_free_text_is_refused_unrun_and_writes_nothing`; `bank_csv.rs` and `chart_csv.rs` unit tests; `ledger-store` `tests/audit.rs` `the_store_refuses_text_that_looks_like_a_tax_id_and_journals_nothing`, `integrity_detects_each_seeded_defect`; `ledger-cli` `tests/tin_in_text.rs` |
| The connect text fits its budgets, its lead stands alone, it states the receipt rule enforced (exact threshold in the base currency, required and exempt accounts, reversals) and the parties rule in force, and the company name can't break it (control and format characters) | `handbook.rs` `instructions_budget`, `a_typical_company_gets_the_whole_connect_text`, `the_company_name_is_one_plain_line`; `receipt_policy.rs` `the_rule_told_is_the_rule_enforced`, `a_long_or_odd_account_list_stays_short_and_plain`; a new session is told the settings in force: `a_new_session_is_told_the_settings_in_force` |
| No text the agent is given (whole tool JSON, resources, connect text, handbook, every error template and refusal) points at files, git, GitHub, repo docs, flags or helper commands; descriptions fit 700 characters (listed exceptions, P5; and what git itself said of a failed backup, which `books.backup` passes on to the human as git said it, its paths hidden) | `tool_text_lint`, `tool_descriptions_fit_700_characters`; `ledger-core` `an_unknown_year_threshold_is_never_guessed` |
| Every tool is annotated (openWorldHint false on all but `books.back_up_now`), and the read-only hint is true in behaviour (journal, every file of the books' folder but what every call writes by design: the access log, `ops/` (the viewer's side channel for `books.show`, which is not the books), the books' own backup and the files handed over; the database's rows and the vault unchanged) | `annotations_complete`; `spec_mcp.rs` `read_only_tools_change_nothing` (checked on every call in `Mcp::tool`) |
| A bare (or empty-`since`) digest covers this month so far, on any day of it, as the server counts it (the end-to-end test reads the server's own month, and starts over if it turns) | `a_bare_digest_covers_this_month_so_far`; `mcp_journeys.rs` `digest_resource_bare_reads` |
| The handbook: every section, "all" in order, the schema names every id | `handbook_sections_render_the_rule_in_force`, `the_whole_handbook_is_every_section_in_order`, `mcp_journeys.rs` `handbook_tool_and_resources` |

## P0 mutation testing (2026-10-16)

Every mutant cargo-mutants makes in the final P0 diff (`jj diff -r
'main..@'`, `--in-diff`), per crate, against that crate's tests (the
recipes' settings: `STORE_CASES=64`, `MCP_CASES=16`, no shrinking; the
viewer against its lib tests and `newer_journal`). Final run:

| Crate | Mutants | Caught | Timeouts | Unviable | Missed |
|---|---|---|---|---|---|
| `ledger-mcp` | 296 | 208 | 3 | 71 | 14 (equivalent, below) |
| `ledger-store` | 73 | 58 | 0 | 12 | 3 (equivalent, below) |
| `ledger-config` | 35 | 35 | 0 | 0 | 0 |
| `ledger-gui` | 9 | 6 | 0 | 3 | 0 |
| `ledger-core` | 1 | 1 | 0 | 0 | 0 |

(`ledger-cli`'s change makes no mutant.) After the filing scan's probe
bound (BS-partner-2), `tin_files.rs` alone was run again against the
whole P0 diff: 74 mutants, 74 caught, among them every mutant of the
bound (`probes` made true or false, `>` made `>=`, `==` or `<`, the
last four's `%` made `/` or `+`, here and for the vault's own last
fours) and of the shared `tin_shaped` scan. The three MCP timeouts are
`resolved` without its hop limit (`< 40` made true, the count made to
go down or stay 0): a link loop then never ends, so the tests can't
pass. The first run missed 36 in the MCP server, 5 in the store, 4 in
config and 1 in the viewer. Each was killed by a test of the law it
broke, removed by simpler code, or is equivalent:

- **Killed (MCP).** A section's title is its heading
  (`a_title_is_the_heading_text`; through the server the handbook tool titles a
  section by its heading and "all" as the whole handbook,
  `handbook_tool_and_resources`). A `.jpg` or `.jpeg` W-9
  was taken (`every_w9_file_type_is_taken`); P2 slice 5 judges the W-9
  by its first bytes, not its name, so that mutant's code is gone (the
  test now checks each type by its bytes). The waker wakes: a request pending until another thread wakes it completes
  (`a_request_that_waits_is_woken_and_completes`). Three more were
  killed by tests of the import roots and their walk (a refused default
  root dropped, never fatal; a folder swapped for a link or a pipe never
  walked through; a read failure naming its kind, never the path): P2
  slice 5 removed `books.import_local_file` and the import roots, and
  those tests with them. `resolved` followed 40 links, as the kernel
  does, and no more (`resolved_follows_forty_links_and_no_more`): it went
  with ledger-mcp's `paths.rs`, and that test with it, in D-44. A file is saved only to
  a new file in a folder that exists, and a missing folder or a taken
  file is refused as such, never as a failed write
  (a CPA package test, and
  `the_w9_file_goes_to_the_vault_never_the_documents`; P2 slice 6 took
  the paths out of the tools, and the package test with them). The CPA
  package
  marks only its own TIN files: a statement it carries still goes in
  afterwards (`a_tin_bearing_file_is_refused_from_every_session_and_after_a_restart`).
  An unreadable TIN-file registry refuses every file
  (`an_unreadable_registry_refuses_every_file`). Text that isn't UTF-8
  is scanned when its type is `text/*`, a JSON type (`/json`, `+json`)
  or its name says text (`encodings` in the `tin_files.rs` unit tests).
- **Killed (store).** `read_journal_and_format` returns every line and
  the format in force (`read_journal_and_format_gives_every_line_and_the_format`).
  The newline that ends a line is no part of it, so the viewer's words
  about a damaged line are the writer's, opening and following
  (`the_viewer_and_the_writer_say_the_same_of_a_damaged_line`; it kills
  `snapshot.rs` `raw.len() - 1` → `/ 1`).
- **Killed (config).** The short rule (no codes listed) counts each kind
  of account, whichever kinds there are, and says nothing of accounts
  when there are none (`the_short_rule_counts_each_kind_of_account`); a
  code of exactly 12 characters is kept whole
  (`a_long_or_odd_account_list_stays_short_and_plain`).
- **Killed (viewer).** The journal page tells a `journal.format_set`
  line (`a_format_this_version_reads_opens_and_the_journal_page_tells_it`).
- **Simpler code (MCP).** `inspect` compared `canonicalize` with
  `resolved`; only a race between those two calls could make them differ,
  and the file read was the checked one either way. It now places an
  existing path by `canonicalize` itself. `read_checked` refused by the
  file's size before reading, so its read limit (`limit + 1`) was only
  reached by a file growing during the read; the read's limit is now the
  one check (the 25 MiB upload test kills `+ 1` → `* 1`). `openat` failed
  on `fd < 0`, now on `fd == -1`, as openat(2) specifies. (`inspect`,
  `read_checked`, the `openat` walk and that 25 MiB test were removed
  with the import roots in P2 slice 5.)
- **Equivalent (MCP, all 14 missed; the walk and its stubs were removed
  in P2 slice 5).** `^` for `|` in the open flags
  (six: the walk's first step, each folder's two, the file's two, and
  `openat`'s `O_CLOEXEC`): `O_RDONLY` is 0 and `O_DIRECTORY`, `O_NOFOLLOW`,
  `O_NONBLOCK`, `O_CLOEXEC` are distinct bits, so `a ^ b` is `a | b`.
  `&` for `|` in the first step's `O_RDONLY | O_DIRECTORY`: it opens `/`
  read-only either way, and `/` is always a folder. The off-Unix stubs
  (`Protected::inodes`, five mutants; `open_walk`; `hard_linked`) are
  not compiled on Linux, so their mutants change nothing here.
- **Equivalent (store, all 3 missed).** `Snapshot::journal_format` and
  `Store::journal_format` returning the default: this version reads
  format 1 with no features only (`SUPPORTED_JOURNAL_FORMAT` 1,
  `KNOWN_FEATURES` empty), and that is the default, so no journal it
  opens has another format in force; the first format 2 or feature makes
  them killable. `Store::open` setting aside a torn tail when
  `complete <= raw.len()`: `repair_torn_tail` re-reads the journal under
  the writer lock and does nothing when it ends in a newline.

### Round 3 (2026-10-17)

`cargo mutants --in-diff` on this round's changes (the diff from the
round-2 stack to round 3), per crate, output under
`~/.cache/wanderbooks/mutants/p0-r3-<crate>` (`MCP_CASES=16`,
`STORE_CASES=64`, `PROPTEST_MAX_SHRINK_ITERS=0`):

| Crate | Mutants | Caught | Missed, then killed | Equivalent | Timeouts | Unviable |
|---|---|---|---|---|---|---|
| `ledger-core` (tests of core and store) | 63 | 53 | 3 | 1 | 0 | 6 |
| `ledger-store` | 40 | 34 | 0 | 0 | 2 | 4 |
| `ledger-mcp` | 85 | 63 | 5 | 1 | 0 | 16 |
| `ledger-config` (a doc comment only) | 0 | | | | | |

- **Killed (core).** `replay_add_line_fx`'s size check (`>` to `==` or
  `>=`) and `validate_recurring`'s (`>` to `>=`): a line, base or
  foreign, added or replayed, and a template line may be exactly the line
  limit (`spec_bounds.rs` `the_bound_is_the_line_limit_itself`).
- **Timeouts (store, counted as caught).** `run_recurring`'s cap (`>` to
  `==` or `<`): without it, a monthly entry run through 9999-12-31 writes
  some 95,000 drafts, which is what the cap is for
  (`bounds.rs` `a_recurring_run_has_an_end`).
- **Killed (MCP).** `text_of`'s byte-order-mark arms: text with a mark and
  no NUL byte at all (full-width digits, CJK) is still read as UTF-16
  (`utf16_with_a_mark_is_read_whatever_it_holds`); its NUL-stripped
  reading (`!=` to `==`): NULs scattered in text hide no TIN
  (`nuls_scattered_in_text_hide_no_tin`); `nul_interleaved`'s eighth
  (`*` to `+`): half NUL on one side and three of sixteen on the other is
  not UTF-16; `redact_value`'s array arm: a TIN inside an array of an
  error's data is masked (`redact_error_masks_every_tin_in_the_message_and_data`).
- **Equivalent.** `k1::share_property` returning early on
  `whole <= 0 && total <= 0` instead of `||`: `whole` is
  `min(pool, total)` with both sums of non-negative amounts, so the two
  differ only when `whole` is 0 and `total` positive, where the
  computation goes on to split 0 into zeros, the early answer.
  `redact_value`'s guard `has_full_tin(t)` replaced by `true`:
  `redact_full_tins` returns its input unchanged when it finds no run,
  exactly when `has_full_tin` is false, so the guard only saves a copy.

### Round 4 (2026-10-17)

`cargo mutants --in-diff` on this round's changes (replay restored to
main's rules, derived figures checked, the old-books contracts), per
crate, output under `~/.cache/wanderbooks/mutants/p0-r4-<crate>`
(`MCP_CASES=16`, `OLD_BOOKS_CASES=1`, `STORE_CASES=64`,
`PROPTEST_MAX_SHRINK_ITERS=0`; the GUI's old-books test over the edge
books only, `OLD_BOOKS_ONLY=x_draft_max_lines,x_schedule_chrono_end,...`,
since `asset_long_life` alone takes three minutes a run):

| Crate | Mutants | Caught | Missed, then killed | Equivalent | Timeouts | Unviable |
|---|---|---|---|---|---|---|
| `ledger-core` (tests of core and store) | 176 | 153 | 6 | 3 | 0 | 14 |
| `ledger-store` | 12 | 11 | 0 | 0 | 0 | 1 |
| `ledger-mcp` | 81 | 13 | 5 | 1 | 0 | 62 |
| `ledger-config` | 7 | 7 | 0 | 0 | 0 | 0 |
| `ledger-gui` | 221 | 47 | 137 | 11 | 7 | 19 |

- **Killed (core).** `name_payroll_parties` (replaced by `Ok(())`, and
  `==` to `!=` in merging one employee's lines): a payroll entry names
  its employees, each with their net pay, live and on replay
  (`spec_parties.rs` `a_payroll_entry_names_the_employees_it_paid`);
  `entry_flow`'s `across_left -= take` (`+=`, `/=`): across is used up
  in order (`entry_flow_takes_across_in_order_until_used_up`);
  `share_target`'s debit filter (`==` to `!=`): an unbalanced draft
  moving no money splits over its debits
  (`a_share_target_without_money_is_the_debits`); `resolve`'s capital
  debit sign: members' derived shares net their capital lines
  (`derived_member_shares_net_their_capital_lines`). These were in code
  this round touched only to make it checked; the core and store tests
  never reached them (the MCP tests did).
- **Killed (MCP).** `lines_settled` (whole and in parts): an empty, an
  unbalanced and a Decimal-overflowing draft are not settled, a
  balanced draft and a posted entry are (`server.rs`
  `settled_lines_are_posted_or_balanced_drafts`).
- **Killed (GUI).** The pages' display of what can't be computed and
  of the edges was barely asserted: new tests in `tests/edges.rs` and
  beside the pages (`test_support.rs` renders a page headless and reads
  its painted text and shapes) cover the runway and "coming up" on the
  cash page, the balance chart's labels and hover, an entry's totals
  (balanced, out of balance, too large to total), a party's span and
  monthly chart at chrono's edges, a split entry's part, the register's
  reconciliation colours, the company page's cards, the report range,
  prior period and column limit, and the transaction row. The rerun
  (`p0-r4-gui-rerun`) left only the equivalents.
- **Equivalent (GUI, 11).** `party_span`'s `<` to `<=` (twice): they
  differ only at year 0, which chrono holds, so the fallback is never
  taken. The asset notice's `>` to `>=`: with nothing unposted both
  amounts are 0 and nothing is pushed. `occurrences_from`'s five
  arithmetic mutants: each leaves `k0` a lower bound on the first
  occurrence on or after `from`, so only the walk's length changes. The
  cash forecast's `>` to `>=`: a zero amount added to inflow instead of
  subtracted from outflow. The company page's `total.is_zero()` guard:
  a schedule's total is always positive. Its recurring total's `==` to
  `!=`: a template always balances, so its credits sum to its debits.
- **Equivalent.** `entry_flow`'s filters `v > 0` to `>= 0` and `v < 0`
  to `<= 0`: they only add zeros to a sum. `split_first`'s
  `weights.is_empty() || total.is_zero()` to `&&`: every weight is
  positive (a percent above 0, a member's share checked above 0), so a
  non-empty list never sums to zero. `lines_settled`'s side filter
  `l.side == s` to `!=`: it swaps which sum is called debits, and the
  comparison and the overflow refusal are symmetric.
- **A real defect found while writing these tests:** the depreciation
  true-up named its final month with chrono's `%Y`, which signs a year
  past 9999 ("+10004-03"), while the lines don't, so an asset whose life
  ran past 9999 never trued up and could depreciate past its salvage
  (`spec_replayed_extremes.rs` `a_life_past_9999_trues_up_to_the_cent`).

## P1: the books keep how they are kept (2026-10-17)

| Law | Test |
|---|---|
| Replay is pure: after any sequence of settings, convention, decision, open-item, template and approval commands, valid or refused, the live store, the store reopened from its journal and the viewer's snapshot hold the same settings and conventions, and the store verifies (database row for row) | `ledger-store` `tests/settings.rs` `settings_replay_is_pure` (proptest, 512 cases per check; 2,000 by hand, release, passed) |
| Settings need journal format 2: books this version made declared it as they were created, so a change journals only itself; a change to what is set journals nothing; books in format 1 refuse a change (nothing journaled) until their format upgrade, then make it after the one declaration; refused changes journal nothing | `a_change_needs_journal_format_2`, `refused_changes_journal_nothing` |
| Approval rules block nothing until enforced; then an entry a rule covers posts only once its approver approved it as it stands | `approval_rules_off_by_default`; `ledger-cli` `spec_kept.rs` `approval_rules_through_the_server` |
| A template drafts exactly, odd cents by largest remainder, its slots named by each draft, all or nothing | `templates_draft_exactly_or_not_at_all`, `template_slots_take_the_account_each_draft_names`, `templates_draft_through_the_server`, core `splits_are_exact` |
| Books written under P1 open to the same record forever | `books_written_under_p1_open_to_their_record` (fixture `old-books/p1_record`, also in every old-books test of the store, the viewer and the server) |
| A settings file imports exactly, reads as it did, and an export round-trips; a masked EIN never imports | `ledger-config` codec unit tests, `tests/codec_props.rs` `exports_round_trip` (512 cases), `ledger-cli` `the_toml_and_its_examples_import_and_round_trip` |
| The books keep their settings: changed only with books.set_setting, the EIN only ever masked, read from the books after a restart; no tool imports a settings file (D-44: no settings file is read, books.import_settings is gone, and the file-moving tests went with it) | `spec_kept.rs` `settings_live_in_the_books_and_the_ein_leaves_masked`, `books_keeping_their_settings_take_no_settings_file` |
| books.start fits in 8 KB and says what it cut | `start_fits_in_8_kb` |
| Values are canonical; no full TIN but the company's EIN; settings hold together; replay takes shapes | core `settings::tests` |
| Every new tool on the happy path, schema-checked; read-only tools change nothing; idempotent tools repeat as no-ops | `spec_mcp.rs` `inv1_*`, `read_only_tools_change_nothing`; `spec_vault.rs` `idempotent_tools_change_nothing_when_repeated` |
| The connect text names books.start in its lead and where settings live, in budget, journaled or not | `instructions_budget`, `a_typical_company_gets_the_whole_connect_text` |
| Fuzzed journals of the new events open in the writer and the viewer alike, verify, and read every way without a panic | `fuzz_settings_replay` (and `fuzz_store_replay` with the new types) |
| A record changes no figure | Lean `Step.record_changes_no_figure`, `Reachable.records` |

### P1 mutation testing (2026-10-17)

Every mutant in the P1 diff (`--in-diff`), per crate, against that
crate's tests and its nearest callers' (the recipes' settings:
`STORE_CASES=64`, `MCP_CASES=16`, no shrinking). First run, then after
targeted tests:

| Crate | Mutants | First run: caught / timeouts / unviable / missed | Missed after |
|---|---|---|---|
| `ledger-core` (with `ledger-store`'s tests) | 486 | 318 / 5 / 41 / 122 | 1 (equivalent) |
| `ledger-config` (with `ledger-cli`'s) | 72 | 44 / 0 / 2 / 26 | 0 |
| `ledger-store` | 113 | 81 / 0 / 28 / 4 | 1 (equivalent) |
| `ledger-mcp` | 260 | 156 / 0 / 96 / 8 | 0 |
| `ledger-gui` | 25 | 7 / 12 / 3 / 3 | 0 |

No survivor was a bug; each was a test gap, now closed by a test of
the law it broke:

- **Core.** `tests/settings_units.rs`: every settings accessor's exact
  value, the company profile and its order, every party-policy
  spelling, fiscal-year bounds off January, the TIN detector's joiner
  limits, each text, share and month-day boundary, every tax
  classification and the return it names, the one-quadrillion cap,
  today in the company's time zone, and the display of members, lists
  and the masked EIN. `tests/conventions_units.rs`: slot names (32 and
  33 characters), summaries cut at 160 characters, template bounds (2
  and 50 lines kept, 1 and 51 refused, a share out of (0, 1] named by
  its line), the approval fingerprint against an independent FNV-1a of
  the hashed text, approval rules at the limit and one cent over
  (debits only), and which fields make a convention's revision.
- **Store.** An empty import still moves the books in (once); a
  posting template replay can't read is newer.
- **Config.** The TOML comment scanner (a `#` in basic and literal
  strings, an escaped quote), comments carried by an import, a masked
  EIN matching, not matching and into empty books, an empty list
  changing nothing, `differences` naming each field, the export's
  provenance lines, the receipt policy with and without `config.json`
  (`tests/effective_policy.rs`, on its text since D-44).
- **MCP.** `sync` takes the books' settings once per change
  (`books_take_their_own_settings_once_per_change`); the books://start, settings and conventions resources; a
  renumber names exactly the conventions that name the old code.
- **Viewer.** The Company page's cards (`tests/kept.rs`): live
  conventions and not retired ones, standing decisions and not
  superseded ones, open items and not resolved ones, who decided each
  and when, a late item saying so in words ("overdue since", added for
  this: colour alone told only the sighted), and the empty-profile copy
  of books that keep their settings. An unknown argument exits 2
  (`tests/command_line.rs`; until D-44 it also checked the vault key
  flag, gone with the viewer's loose-books-folder mode).
  The first run's 12 timeouts were builds slowed by parallel work: the
  rerun caught them all.

Equivalent: `holds_printed_tin` mapping a full-width digit by `/`
instead of `-` (every such digit becomes the digit 1: it asks only
whether a character is a digit), and `approval_gate`'s fast path (`||`
made `&&`: with rules off or none, the probe's `approvals_missing` is
empty either way, so only the cost differs).

**After the cutover (2026-10-17).** Two fixes found by the first
company's P1 cutover, mutation-tested on their diff (27 mutants: 22
caught, 4 unviable, 1 equivalent): the K-1 worksheet prints a share by
its value, at least two places ("50%" and "0.5" alike print "0.50":
`a_share_prints_the_same_however_it_was_written`, and `spec_vault`'s
package test), and the filing scan passes the company's own EIN printed
2-7 and nothing else (`the_company_s_own_ein_printed_as_an_ein_passes`,
`tests/tin_files.rs` `the_company_s_own_ein_goes_in_and_no_other`).
Equivalent: `share_text`'s `scale() < 2` made `<= 2` (padding a
two-place share to two places changes nothing).

## P2 slice 1: one executable (2026-10-18)

The development stdio mode (gone since D-44: books are served by
`wanderbooks server` alone) and `wanderbooks gui` ran the server and the
viewer from the one executable (plan D-22); `tests/one_executable.rs`
drove both, and `just server-only` builds, clippies and tests the build
without the viewer and fails if it links a window library. Mutation on
the diff, two jobs, the viewer left out (owner, 2026-10-18): the server's
`run` against the server's tests, 14 mutants, 12 caught or unviable, the
exit text's then caught by a new test, and one equivalent (`<` vs `<=`
on the ten-second lock deadline); the CLI, 24 mutants against its tests
in the default build and the `run_gui` arms again in the server-only
build (`--no-default-features`), every one caught in the build where its
code exists.

## P2 slice 2: the data root (2026-10-18)

`ledger_store::root` (plan 3.4, 5.5) and `wanderbooks setup`:
`tests/root.rs` (32), the module's unit tests (4), `ledger-cli/tests/setup.rs`
(3). Three review rounds (12 findings, then 5, then 1, all fixed).
Mutation on the diff, the viewer left out, two jobs: the CLI, 7 of 7
caught; `root.rs`, 47 missed on the first run, then new tests (the blob
copier's strays, errors other than not-found, the buffer that grows
behind `getpwuid_r`/`getgrgid_r`, the private-group rule) and a rerun:
201 mutants, 163 caught, 23 unviable, 1 timeout (the growing buffer
halved instead of doubled, which never ends), and 14 left, none
reachable by a test:
- the lookups' failure guards (`rc != 0 || null || null` with `&&`,
  five): on every lookup that succeeds they agree, and this account's
  own lookup always succeeds;
- `NotFound` guards whose other errors end the same way (setup's
  `symlink_metadata` of the chosen root, where creating fails with the
  same error; the location note's removal, unreachable after the note
  was checked to be a plain file; a subfolder's lookup inside a root
  already opened);
- `create_book`'s clean-up after `Store::create` fails in a folder it
  just made (no test can make that fail);
- `make_private_dirs`' `AlreadyExists` guard (two setups racing);
- `sync_dir` (durability, not visible to a test);
- the group's member check (`!` deleted), which agrees on every account
  whose own group lists no members, the usual case.

## Viewer color schemes (2026-10-19)

`ledger-gui/src/schemes.rs` (docs/color-schemes.md). No mutation run (the
viewer's rule); its two musts are tested directly instead:
- `schemes::painted::every_scheme_paints_the_same_words_and_figures_readably`
  draws thirteen pages (an entry, the company, assets, documents, overview,
  cash, profit, transactions, the P&L, the balance sheet, accounts,
  parties, the journal) in all 80 schemes, a thread a page, and reads what
  was painted where it can be seen: every run of text, report rows
  included, is the same and in the same place in every scheme, and each is
  at 4.5:1 or better against what was painted under it by then (the fills
  in paint order, cut to their clips, translucent ones laid over what was
  below; every section of a text, its own color or the fallback). It found
  egui's placeholder text (its weak text, 60% alpha of the text) at 2.8:1.
  Not painted by it: hover, selection and new-entry rows, tooltips and
  the menu, whose grounds the palette tests check by arithmetic.
- `the_system_turning_light_or_dark_changes_nothing`: starting as eframe
  does (following the system), a scheme chosen and the system then
  flipped leaves every painted color as it was. It fails on the first
  version, which set only the current theme's style.
- The palette tests check every scheme: every text color at 4.5:1 on
  every ground (soft fills included), text over secondary over faint each
  at least 1.2 times the contrast of the next on its worst ground, chart
  series at 3:1 on cards and the hover tint, the charts' three series shown
  together and gains, losses and text each ΔE 20 or more apart, the
  logo's initial readable on the accent, light or dark as its background
  is, and the filter showing exactly its mode; the menu test chooses,
  filters and keeps a scheme, and its accessible labels check only the
  family in force and select the variant in force; `app::tests` restores
  the scheme (and the old light/dark choice) from the preferences.

The first version's review (2026-10-19) found figures turning unreadable
when the system's theme flipped, Ayu and the families after it out of
reach in a short window, Income and Net the same color in twelve schemes,
pills, faint figures and the logo initial below 4.5:1, a new-entry tint
that bleached reds and greens, and a "same figures" test that compared
only accessibility labels (no report rows); all fixed, with the tests
above. Round 2 found secondary and faint text made alike by lifting each
alone (identical in Wanderbooks Light), the painted test picking a text's
ground without paint order or clips, and every family's accessible label
carrying the hidden check; fixed, with the tests above. The owner, trying
it (2026-10-19): Ayu out of reach (the family list scrolled inside the
menu, its scroll bar hidden), the families not alphabetical, and a click on
a variant's colors doing nothing. Now the families are alphabetical, in
columns with no scrolling, and a variant's whole row is its button;
`every_family_is_on_screen_in_order_and_a_whole_row_chooses` checks all
three in a tall window and a short one. The live preview (owner, the same
day) is checked by `a_hovered_scheme_is_shown_live_and_only_a_click_keeps_it`
with frames 10 ms apart: not worn before 50 ms, worn after, the next row's
scheme on moving, the one in force off the rows and at once on closing,
nothing kept until a click. Earlier: the viewer's own light palette's green below 4.5:1 on the
sidebar (4.35:1), and a first fix (moving colors toward the text color)
that turned Everforest's red and green into the same grey; colors keep
their hue and change only lightness.

## P2 slices 3 to 8 (2026-10-19 to 2026-10-20)

From slice 3 on, mutation testing waits for P12 (D-33, owner 2026-10-20:
"put a pause on all the mutation testing … For now I want to focus on
the building"). Each slice was reviewed until a round came back clean and
passes `just check`; what P12 must still cover is listed at the end.

**Slice 3, opening and closing the books.** The books server on local
sockets (`ledger-mcp` `local.rs`, `admin.rs`, `opening.rs`), the host, its
leases and the agents' bridge (`ledger-host`). `ledger-cli/tests/
local_server.rs` (the server and its admin socket), `open_while_held.rs`
(the plan's named P2 tests under names of their own: last-holder close,
one host and server, the bridge opening closed books, cold start, restart
with writes across it, close during bursts of posts, SIGTERM and SIGHUP,
a clean host from a hostile bridge, respawn and backoff, no TCP, the app
scope, cancel, malformed input, a frozen host and server, books made
mid-session), `setup.rs`, `one_executable.rs`; unit tests in `ledger-host`,
`admin.rs`, `local.rs`, `opening.rs`; `ledger-store/tests/root.rs`
(adoption). Eight review rounds (13, 22, 9, 4, 4, 10, 3, 3 findings; the
last three found the core clean). The burst tests compare the posts in the
books with the posts answered.

**Slice 4, access.** Tokens, the door, scopes, the access log and the
owner passphrase (`ledger-store` `auth.rs`, `access.rs`, `chain.rs`,
`passphrase.rs`; `ledger-mcp` `scopes.rs`, `access.rs`): their unit tests,
`local_server.rs` (401/403, a session bound to its token, every call
recorded once with refusals, a damaged token log refusing every agent),
`open_while_held.rs` (the bridge picking up a token made mid-session),
`setup.rs` (the passphrase prompts, at a real terminal).

**One keyring item per token (2026-10-22; superseded by U0e, D-63: there
is no keyring, so no second item and no locked or unreachable one, and
the tests named below were replaced, see "U0e" at the end).** On the live books a
reconnected bridge got no token from a keyring that couldn't be read,
was told to "make a token", and after `token create --replace` ran on a
token the keyring no longer gave while `download` read a revoked one.
The test keyring is now a folder per collection that a test can lock,
make unreachable, or plant a second item in (tokens.rs INVARIANT 4), and
the keeping and reading logic is shared with the OS keyring's.
`tokens.rs` unit tests (two items are said, never one of them given;
keeping removes every item first and reads back; a keyring that keeps
something else is refused; locked or unreachable is an error, never no
token), `bridge.rs` `a_keyring_that_cant_be_read_is_said_never_make_a_token`
and `each_new_session_reads_the_keyring_again` (against the scripted
server), `local.rs` `a_token_check_says_whether_the_text_is_the_live_one`,
`admin.rs` (`token_check` carries a hash, never a text), and
`open_while_held.rs`
`token_check_one_item_per_token_and_a_keyring_that_cant_be_read` (`token
check`'s every state end to end, a planted second item refused by
`check` and by the bridge and repaired by `--replace`, a bridge with an
unreachable keyring told so, a token the keyring can't keep revoked
again). The real Secret Service stays behind the ignored
`os_keyring_keeps_and_forgets`: tests never touch this computer's
keyring.

**Slice 5, files in and out.** Uploads by hash and size, exports handed
over by the server (`ledger-store` `uploads.rs`, `exports.rs`; `ledger-mcp`
`tools/files.rs`; `wanderbooks upload`/`download`): unit tests (expiry,
the grant replaced or lapsed while bytes arrive, a second send refused),
`local_server.rs`, `one_executable.rs`, `tin_files.rs` and the MCP specs
the import roots' removal changed. Four review rounds.

**Slice 6, the viewer.** Finding the books in the data root, settings from
the journal, presence through `ops/`, Save a copy and Open, the Export
menu, one builder for the CPA package (`ledger-package`): the viewer's
suites (`exports.rs`, `read_only.rs`, `show.rs`, `kept.rs`, `live.rs` and
the rest), `ledger-package/tests/package.rs`, `ledger-store` `saving.rs`
and `ops.rs`.

**Slice 7, backups and restore.** (Rewritten for the plain-folder form,
D-91: see "Backups in plain folders" below; the git form's tests are gone and
the table there says what holds each promise now.) `ledger_store::backup`,
`Root::restore`, `ledger-mcp` `backup.rs` and `tools/backup.rs`, the loop in
`local.rs`: `ledger-cli/tests/backups.rs` (18: the folder after a write, the
quiet before a backup, close and catching up at the next open, admin only and
the head unmoved, another history never written over, restore beside and on a
clean install, of the previewed backup only, with its vault and key, refusing
damage, never overwriting, a failed replace, a backup folder never made again,
drills on open and a failed drill flagged, old settings and an old history left
alone and said, a clone of an old backup adopted), `open_while_held.rs`
(`books restore` and its default id), `tests/root.rs` (never moving books
something holds).

**Slice 8, the viewer's menu, setup, no confinement (D-32).**
`ledger-gui/tests/owner_menu.rs` (each item through a fake owner, the
restore checked first, nothing of the books written, busy states;
screenshots looked at), `open_while_held.rs` (`books back-up`, the viewer
holding new books and closing the books, `connect` making anew a token
the keyring lost and saying when an agent refuses, the two lease
intents), `one_executable.rs` (the scaffold gone, and saying so),
`spec_kept.rs` (`isolation` is `same_user (advisory)`). Two review rounds.

**Slice 9, the cutover's put-aside.** `wanderbooks books put-aside ID
DATA-DIR [--vault DIR --vault-key FILE] [PATH...]` (root INVARIANT 8)
moves the old copies of adopted books whole into numbered folders of
their own in `legacy/`, a list of where each came from written first.
`ledger-store/tests/root.rs` (seven: a preview moves nothing; every byte
moved and the list written; refused while the books lack its journal, a
stored file, a vault record or the key, or when its head moved since the
preview; refused while held open, for a link, a path named twice, inside
the root or missing, and for a vault or key given as a plain path;
what adoption left behind and records the books sealed anew go aside
too; a registry rewritten is refused; a move cut short puts back what it
moved), `ledger-cli/tests/open_while_held.rs` (from the command line).
Three review rounds of data safety alone (12 findings, then 5, then 3
minor; all fixed but one: a vault record the old journal never named, a
crash between sealing and journaling, would be listed as the books'
newer copy; nothing is lost, the old vault going aside whole; hardening
for P7).

**Tests that mutation found, before the pause.** Pass 1 on slices 3 to 6
(each crate's own tests, the viewer left out): `ledger-store` 385 mutants
(44 missed), `ledger-package` 137 (38), `ledger-mcp` 497 (247),
`ledger-host` 666 (275), `ledger-cli` 47 (11). Pass 2 (the survivors again
with the end-to-end tests) left 38, 13, 90 and 11 in the first four; the
`ledger-host` pass was stopped. Then:
- `ledger-cli`'s 11 are all in the `#[cfg(not(unix))]` stubs
  (`owner_passphrase`, `run_files`, `run_local`, `run_server`): not
  compiled on Linux, so equivalent here;
- `ledger-mcp` (`access.rs`, `admin.rs`, `settings.rs`, `tools/files.rs`,
  `tools/kept.rs`): all 14 killed (each access record's request id, the
  admin socket's four-MiB line, `TokenText`'s and `CallError`'s text, no
  server meaning nothing sent, a book's own settings before it holds any,
  the caller's token in a printed command, a long name cut to 255 bytes,
  a settings file moving into the books). **One real bug:** the command
  line took an admin answer longer than four MiB, or cut off before its
  newline, whenever the bytes that came still parsed; it is refused now
  (`an_answer_is_one_line_of_at_most_four_mib`);
- `ledger-package`: tests for a dotfile's twin, receipts on the year's
  first and last days, a vendor's payments from the settings' accounts
  alone, the index's amount as written (`package.rs:482`'s debit side is
  not equivalent: amounts keep the scale they were written with), the
  TIN source's three cases. **Two real bugs**, found reading the naming:
  a twin's number went on the last dot of the whole path, so in a folder
  with a dot ("a.b") the second "notes" landed in another folder; and a
  name of dots alone ("..") could climb out of its folder when the zip is
  unpacked. Both fixed
  (`a_twins_number_goes_on_its_own_name_and_no_name_climbs_out_of_its_folder`);
- `ledger-store`: a private log stays 0700 (`chain.rs:204`'s two mutants
  are not equivalent); the two `flock` flag mutants in `ops.rs` (`|` for
  `^` on disjoint bits) are equivalent. The other 34 were triaged, not yet
  tested (masking keys one by one, a null TIN, token replacement across
  books, the chain's messages, export and upload expiry boundaries, the
  short-salt record, the dotfile and no-hard-link paths of `save_new`).

**For P12:** the whole diff from `168494b` (main before slice 3) to the
tip; `ledger-store`'s 34 triaged survivors; `ledger-mcp`'s `local.rs` (45)
and `server.rs` (31) survivors; `ledger-host`'s pass 2; slices 7 and 8 from
scratch (`ledger-store` `backup.rs` and `root.rs`, `ledger-core`
`settings.rs`, `ledger-mcp` `backup.rs`, `tools/backup.rs`, `local.rs`,
`admin.rs`, `ledger-host` `commands.rs`, `ledger-cli`). The survivor lists
are kept with the run's output, outside the repository.
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P3: odd cents (2026-10-20)

Defect 17 (BS-partner-1; D-10, D-38), built without its mutation run
(D-33); what P12 must cover is listed at the end. Every expected figure is
worked by hand in the test's comment.

**The named regression.** `the_audit_odd_cent_never_piles_up_across_closes`
(`ledger-core` `tests/odd_cent.rs`): an audit finding's −287.53 at 50/50,
anonymized, with a close to retained earnings between two members closes.
The run rule left A −287.54 / B −287.52; the rule since P3 gives −287.53
each (March: Dr 3000 143.76, Dr 3001 143.77). Its bookspec example is
`bookspec/examples/members-close.odd-cent-across-closes.toml`; it and the
other `members-close.*` examples are checked with every example by
`ledger-core` `tests/bookspec/` (`every_bookspec_example_holds`).

**Core** (`ledger-core` `tests/odd_cent.rs`): a true-up from inception
(`members_closes_true_up_from_inception`); a close that posts nothing
(`a_close_that_posts_nothing_carries_no_true_up`) and one that posts only a
sweep (`a_true_up_rides_on_a_distribution_sweep`, P3 review R-3); a reorder
(`reordering_members_keeps_counting_from_the_first_close`); a share change
and a return to the old shares (`a_share_change_starts_a_new_count`); a
member joining mid-year (`a_member_joining_mid_year_starts_a_new_count`,
R-8); a journaled start other than the derived one
(`a_journaled_start_other_than_the_derived_one_is_refused`); whole yen and
thousandths of a dinar (`a_yen_book_closes_to_members_in_whole_yen`,
`a_dinar_book_closes_to_members_in_thousandths`); the statement on a date
before and after its period closes
(`a_members_capital_on_a_date_does_not_change_when_its_period_closes`); a
pending true-up that shows only once posted
(`a_pending_true_up_shows_only_once_posted`, R-1); three members at 33.33%
/ 33.33% / 33.34% over twelve months, the statement checked against the
same entries never closed on every day of the year and the K-1 worksheet
at every month end (`three_members_at_a_third_each_over_twelve_months`).
Added by the P3 review: a gold book splits to the finest unit a line
carries, not cents (`a_gold_book_splits_to_the_finest_unit_a_line_carries`);
the K-1 worksheet shares contributed property in whole yen
(`a_yen_books_k1_shares_property_in_whole_yen`, and `share_property`'s unit
test in `k1.rs`); a reorder of the members in the settings moves no cent on
a day before the count's first close, nor in "other"
(`a_reorder_moves_no_cent_before_the_counts_first_close`). Each fails on
the code before the review's fix.
Properties (512 cases each): `members_capital_never_drifts_a_cent_from_their_share`
(a legacy prefix under the three earlier rules, then months closed to the
members in either order, to retained earnings or not at all; a close that
posts nothing changes no capital, R-3),
`each_members_capital_chains_and_holds_through_closes`,
`period_ends_rise_with_close_order` (R-10.6). In `statements.rs`:
`a_different_close_ends_a_legacy_run` (the run rule, still replayed) and
`a_different_close_no_longer_restarts_the_count`, the run rule's arm of
`a_run_of_closes_never_piles_up_rounding`, and February in
`a_partnership_closes_into_members_capital` (Bob 683.33 → 683.34: his share
of February's unclosed income is what its close will give, D-38). Unit
tests in `kernel/` (`apportion_cumulative_refuses_mismatched_or_out_of_range_inputs`,
`apportion_cumulative_trues_up_a_legacy_split`) and `periods.rs`
(`allocate_cumulative_*`: whole yen, a dinar, a loss, a 28-place share
refused, R-5). Bridges (`tests/kernel_bridge/`):
`apportion_cumulative_agrees`,
`allocate_cumulative_agrees_with_the_integer_model`.

**Store** (`ledger-store`): `members_closes_replay_under_the_rule_they_were_journaled_with`
(each rule; with a close to retained earnings between, the rule since P3
ends 0.01 / 0.01 and the run rule 0.02 / 0.00); `tests/member_closes.rs`:
`the_first_cumulative_close_declares_its_feature`,
`an_unknown_rounding_is_newer_not_corrupt` (R-9),
`a_count_that_starts_later_journals_its_start` (a share change: since_seq
2 journaled and replayed; added by the P3 review),
`a_close_journaled_with_another_start_refuses_to_open`,
`the_first_close_after_the_upgrade_trues_up_the_old_rules`, on the new
old-books fixture `x_member_closes` (written by main 00226a4c's Store API:
three untagged closes, three `"largest_remainder"`, `"cumulative"` broken by
a close to retained earnings; it opens to main's figures in
`books_an_earlier_version_wrote_open_to_its_figures`, R-2); `format.rs`
`an_older_reader_stops_at_the_members_cumulative_feature`.

**MCP and viewer**: `ledger-cli` `close_period_shows_each_members_running_split`
(`tests/mcp_journeys.rs`: the preview's `members` is the confirmed one; after
a restart, `list_periods`' `close_rule` and the statement of members'
equity); `old_books_name_each_closes_rule_and_true_up_at_the_next_close`
(the old-books fixture `x_member_closes` through the server: every
`close_rule` an earlier rule gives, and December's true-up, the preview the
confirmed close); `ledger-gui` `a_members_page_shows_the_same_capital_before_and_after_a_close`
and `a_yen_members_page_splits_in_whole_yen` (what is owed to each member
and their property, in whole yen) (`tests/odd_cent.rs`).

**Proofs**: docs/verification.md (the three P3 laws).

**For P12** (nothing run here, D-33): `kernel::apportion_cumulative` (the
length and range guards; `checked_sub` for `checked_add`; the subtraction
skipped); `periods::allocate_cumulative` (the sign; `given` not negated for
a loss; `places` ignored; the exactness filter, zero products included);
`Ledger::members_regime` and `regime_where` (skip versus break at a close
to anything else; the order-free compare made ordered; the date filter
`<=` for `<`; `given` added to the wrong member; the count's order; the
next count's order as of a day before it begins);
`Regime::allocate` (the order); `Ledger::members_split` and
`close_period_to_steps` (the start check; the `posts` gate; the recorded
rule; the sweeps before the parts); `member_close_run` (it reads only
run-rule records); `member_close_split`; `reports::members_equity`
(`allocate(C)` replaced by `given`, R-1; `places`; "other"'s order);
`k1::share_property` and the viewer's `owed_to_member` (`places`); the store's
`close_to_from_journal` and `close_period_to` (the tag mapping; `since_seq`'s
parse; a tag that isn't text; the feature declaration);
`format::declared_knowing`; the MCP's `close_period` and `list_periods`
fields; `Currency::allocation_places`. P3's accept counts `ledger-core` and
`ledger-import` (R-6); the store and MCP mutants above are for the whole
pass.
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P3: the IIF and as-of (2026-10-20)

Defects 7 and 21 (plan P3; the owner's decisions D-36). Rules
BS-statement-4 (a package as of a day) and BS-format-2 (the IIF). No
mutation run (D-33): what P12 must cover is at the end.

**Named regression tests**, each from its reproduction, on anonymized
fixtures:
- Defect 7, DOCNUM: `ledger-import` `tests/spec_import.rs`
  `iif_docnum_is_the_entry_id` (a draft never posted, three entries
  posted out of id and date order: DOCNUM 3, 2, 4 on the TRNS and every
  SPL; the file had written 1, 2, 3).
- Defect 7, the characters (D-36, plain ASCII):
  `iif_writes_plain_ascii_and_lists_every_change` (accented letters,
  Chinese, emoji, a fullwidth colon and fullwidth digits, a tab in a
  name, controls, a decomposed accent, private use: each written form
  exact, every change listed exactly), `iif_every_line_ends_cr_lf`,
  `iif_change_warnings_are_one_line_each`,
  `iif_keeps_a_tin_readable_to_the_package_scan` (an en-dash or
  no-break-space TIN in a memo stays a TIN to the package's TIN scan),
  `iif_distinct_accounts_never_share_a_name` (review R2: duplicate names,
  by case, siblings, a fullwidth colon against a hyphen, two private-use
  names; a name that is another's tagged form tagged in turn; the clash
  left when two codes are written alike refused),
  `iif_fits_quickbooks_desktop_limits` (Intuit's limits, found in the P3
  review: a level past 31 characters cut, two alike once cut tagged, a
  subaccount under its cut parent; an account number past 7 characters
  and two written alike left out of ACCNUM; a memo past 4,095 cut; every
  line of the warnings exact; a hand-built level past 31 refused),
  `iif_warnings_group_the_memos_by_what_is_written_differently` (the
  lead's call: 100 depreciation memos with an em dash make one line),
  `iif_warnings_never_hold_a_tin` (a TIN in a memo or an account name,
  in ASCII or fullwidth digits, never in a warning),
  `iif_field_transliteration_exact` and `iif_paths_and_transliteration`
  (the old expectations, "Caf? meals" among them, rewritten to the rule).
- Defect 21, the package's IIF: `ledger-package` `tests/package.rs`
  `as_of_package_iif_stops_at_as_of` (next year's rent was in the file;
  now the four entries of the year, by id, tied to the trial balance),
  `the_iif_through_as_of_at_its_edges` (an entry on as_of in, the day
  after out, a reversal after as_of leaving its original, as of a day
  before the first entry: the accounts and no transaction).
- Defect 21, every file: `every_file_in_an_as_of_package_stops_at_as_of`
  (review R4: books the same through as_of, one set with a 1099 payment,
  its receipt and an asset bought the day after, a reversal of the entry
  dated as_of, the members' contributions and an earlier desk sold, build
  the same package byte for byte, every file and which files there are,
  PDFs included, with and without TINs and receipts, with and without a
  fixed asset register, mid-year and at year end; a package days later
  sees the activity). Undoing any one of the as-of
  bounds (the IIF's entries, its FIXASSET typing, the 1099 worksheet's
  `through`, the fixed asset register's presence) fails it; checked by
  hand.
- D-36, the 1099 worksheet: `the_1099_worksheet_stops_at_as_of` (a
  payment on as_of counts, the day after doesn't; a vendor under the
  threshold so far is not yet reportable; a year-end package and the
  tools' worksheet unchanged).
- D-36, closes: `iif_leaves_out_period_closes` (two months closed: no
  close written, income and expenses equal the year's profit and loss,
  balances the trial balance without the closes).
- Plan P3's accept, a bookspec example per regression test: the as-of
  ones (`bookspec/examples/as-of-package-stops-at-as-of.toml`,
  `1099-worksheet-through-as-of.toml`) and the IIF's
  (`iif-quickbooks-journal-file.toml`, formats appendix), each expected
  value derived by hand. `ledger-core` `tests/bookspec/` loads every
  example, the formats appendix's too, and checks the as-of ones' trial
  balances, profits and losses and 1099 payments against the engine
  (`every_bookspec_example_holds`, the one loader of every example; the
  tests beside it refuse a query no crate answers, a format query outside
  the formats appendix, an unknown appendix, a payee not in the setup, a
  figure query leaving out an account, payee or entry line it covers, an
  as-of query given a period, `after` past the last event, members'
  shares not summing to 1 and a members close declared with another
  rounding, and show `after` asks the books after that event);
  `the_bookspec_iif_example_matches_the_engine`
  reads the IIF example and checks the engine gives exactly its file and
  changes.
- Review R18 and the README: `one_list_of_cash_accounts_per_package`,
  `the_readme_lists_what_the_iif_writes_differently` (the memos grouped:
  six depreciation memos and a lunch with an em dash, one line).

**Exhaustive and property tests.** `iif.rs`'s unit tests write every
one of the 1,112,064 Unicode scalar values (alone, after a letter, before
one) and check the field is printable ASCII without a double quote and a
fixed point, its changed runs empty exactly when it is unchanged, and a
level never empty, colon-free, trimmed and at most 31 characters (a
complete check over the finite alphabet; review R15); `with_tag`'s and
`changed_runs`' edges by hand; `the_transliteration_table_is_pinned`
samples deunicode 1.6.0, pinned exactly in `Cargo.toml` (R14).
Properties: `iif_round_trips_random_books` (memos mixing ASCII, Latin-1,
dashes and quotes, every kind of line break, controls, CJK, emoji,
combining marks, private use; DOCNUM, CR LF, the changes list exact),
`iif_names_never_clash_and_every_change_is_listed` (random charts from a
pool of clashing names, long names alike once cut, codes with colons,
past 7 characters, and one alike another once trimmed; every warning
line checked against the books and the file), `iif_ties_to_the_trial_balance_as_of` (2,000
cases: random books with reversals and closed months, random as_of; the
file's entries and balances against the trial balance without the
closes).

**End to end.** `ledger-cli` `oracle_mcp.rs`:
`iif_declares_accounts_by_role_and_balances_every_transaction` (as_of,
DOCNUM the ids, the warnings exact: the fixture's line-broken memo and
the engine's own "Depreciation — Laptop — 2025-03" memos, the alias, a
range refused), `iif_without_as_of_is_as_of_today_and_ties_to_the_trial_balance`
(review R5), `cpa_package_holds_the_year_and_its_evidence` (the IIF from
the prior year's sale through as_of; a payment after as_of to the
contractor left out of the 1099 worksheet; the note's count);
`mcp_journeys.rs` (a Chinese account name through the server: ASCII text, CR LF,
`warnings`); `spec_mcp.rs` (iif with as_of); `ledger-gui`
`tests/exports.rs` (the README's IIF line names the as_of).

**Names in every script, in the PDFs and the viewer.** Inter has no
Chinese, Japanese, Korean, Arabic, Hebrew, Thai or Devanagari glyphs:
every such character printed as Inter's empty box (glyph 0), and the
viewer drew boxes too. `ledger-import` `src/fonts.rs` now bundles the
fallbacks, each once: a subset of Noto Sans CJK SC
(`fonts/NotoSansCJK-LICENSE.txt` says how it was made) and Noto Sans
Arabic UI, Hebrew, Thai and Devanagari, unmodified
(`fonts/NotoSans-LICENSE.txt`: versions, upstream commits, SHA-256; 412,968
bytes for the four). Arabic is the UI form because Noto Sans Arabic 2.013
draws a letter's dots as marks of their own, which Typst writes as text
runs of their own: its PDFs' text read "شلام" for "سلام", with letters
doubled. No emoji font (about 10 MB): an emoji prints as an empty box in
the PDFs. Tests: `fonts.rs`
`every_template_names_every_fallback_in_order`; `pdf.rs`
`chinese_japanese_and_korean_print_as_written` and
`arabic_hebrew_thai_and_devanagari_print_as_written` (every glyph from
its script's font, none glyph 0); `spec_import.rs`
`pdf_keeps_chinese_japanese_and_korean_names` (the ToUnicode map) and
`pdf_prints_every_bundled_script_as_written` (the PDF read back with
hayro, the viewer's own reader: Arabic and Hebrew read right to left give
the words, the lam-alef ligature included; Thai, Devanagari and Chinese
left to right; every font embedded; failed with Noto Sans Arabic 2.013).
The viewer registers the same `FALLBACKS` after its own fonts in every
family (`ledger-gui` `theme.rs` `every_family_falls_back_to_the_noto_fonts`:
the very bytes, by pointer, and a real glyph for each script's letters in
every family) and `tests/scripts.rs`
`account_names_in_other_scripts_show_as_written` (the Accounts page paints
each name; with `SHOT_DIR` set, it saves `scripts.png`: looked at,
2026-10-20). egui shapes and joins each word, right to left for Arabic
and Hebrew, but doesn't reorder the words of a right-to-left phrase:
"مكتب الرياض" shows its two words left to right.

**TINs in any script (BS-partner-2).** `ledger_core::parties::has_full_tin`
missed "１２３－４５－６７８９": the fullwidth hyphen-minus, the ideographic
and thin spaces, the Hebrew maqaf and the other Unicode dashes weren't
separators, and a zero-width space or a right-to-left mark between digits
ended a run. Past ASCII every Zs space, every Dash character and the
compatibility forms of the dot, slash and underscore now separate, and
default-ignorable characters don't count (`docs/spec/sources/unicode-tin-text.md`,
Unicode 17.0); ASCII reads as before. `spec_parties.rs`
`has_full_tin_reads_every_script_and_separator` and the property
`has_full_tin_keeps_its_ascii_reading` (2,000 cases: on ASCII the same
answer as the old reading, kept in the test; elsewhere it finds at least
what the old one did).

**Second review (2026-10-20).** QuickBooks gives a subaccount its
parent's type (Intuit): `iif_a_subaccount_of_another_type_stands_at_the_top_level`
(a bank account under a header that is no bank, an asset's cost under
"Fixed assets": each written at the top level, keeping its type, listed,
its own subaccount with it, a name it then shares told apart by code);
`check_iif` now checks every subaccount's type is its parent's and every
parent is declared before it; `iif_declares_each_parent_before_its_subaccounts`.
The file names no customer or vendor (Intuit states no need for an IIF
journal; QuickBooks Desktop asks for one on A/R or A/P):
`the_readme_names_the_entries_on_receivables_and_payables`. A memo line
whose digits are masked says so (`iif_warnings_never_hold_a_tin`, which
now also holds a name and a memo that are a TIN only once written, digits
a tab apart: with `has_full_tin` reading every script, nothing else
tested the masks' second pass). `iif_fits_quickbooks_desktop_limits` now
holds a number of exactly 7 characters (kept) and two alike but for case
(left out): undoing either bound of the 7 had failed no test. Each was
checked by undoing it and seeing its test fail.

The GnuCash differential (`oracle/`) compares the engine's figures and
has no IIF and no package, so it has nothing to re-adjudicate here.

Each of the review's fixes was checked by undoing it by hand and seeing
its test fail (2026-10-20): the 31-character cut, the clash loop's
second round, the double quote, the TIN mask, the memo cut, each reason
a number is left out, the memo grouping, the tag's colon; and, for the
builder's, the as_of `<=`, the register's presence, the 1099 `through`,
the closes filter, the FIXASSET date filter and the package's cash list.

**For P12:** mutation over `ledger-import` `iif.rs` (each `breaks` arm,
the control, quote and `None` arms of `each_piece`, the deunicode
post-mapping, `segment`'s colon, trim, cut and "?" fallback, `tag`,
`with_tag`'s room, the clash loop's depth bound, rounds and tag,
`journal_to_iif`'s clash and length refusals, the number rules, the memo
cut, each `changes` comparison and its order, `warnings`' grouping,
order and masks, `shown`, DOCNUM, `EOL`), `pdf.rs` (the fallback font),
`ledger-package` `iif.rs` (`<=` in the as_of filter, the closes filter,
the FIXASSET date filter) and `package.rs` (the cash and financing
resolution, the register's presence, the 1099 `through`, the README's
IIF line, closes sentence, warnings block and 1099 wording), and
`ledger-core` `form1099.rs` (the `through` bound), `ledger-mcp`
`server.rs` (the iif report, range and as_of checks, `warnings`, the
package note), `ledger-gui` `menu.rs` (the note). From the second
review: `iif.rs` `iif_accounts`' type filter on parents and
`apart_from`, `parents_first`, the `AtTopLevel` change, the TIN note's
condition and `receivable_payable`; `fonts.rs` and `theme.rs`
`font_definitions`; the README's A/R and A/P sentence; `ledger-core`
`parties.rs` `tin_separator`'s arms and `tin_invisible`, and the gap that
doesn't count them.
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P3: cash flow (defect 1, 2026-10-20)

The statement of cash flows was rebuilt by the direct method (BS-statement-3, D-35), and what a member or a lender pays for the company shown as
cash borrowed and spent (D-42, BS-statement-3 statement 16). Built, reviewed twice, `just
check` and `just prove`; no mutation run (D-33): what P12 must cover is at
the end.

- **Named regressions** (`crates/ledger-core/tests/spec_cash_flow.rs`;
  also bookspec examples, `bookspec/examples/cash-flow.*.toml`, checked by
  `tests/bookspec/` on every run):
  `defect1_reversed_contributions_foot_regression` (the minimal
  reproduction: a property contribution reversed, which broke footing by
  the contribution's amount), `defect1_two_member_llc_first_year_regression`
  and `defect1_two_member_llc_as_of_march_18_regression` (a replica of
  the 23 entries defect 1 was found in: the same shape, order, accounts
  and roles, Member A and B and generic vendors, every amount and date
  made up, so none is the real books'; to 2026-03-31, operating -596.24,
  investing 0.00, financing +2,216.40, the change in cash +1,620.16, and
  to 2026-03-18, operating -549.86, financing +2,549.86, worked by hand
  in the test's doc comment).
- **The rule, case by case** (same file; each oracle worked by hand from
  its paragraph in the test's doc comment): disposals at a gain, a loss
  and before any depreciation (`disposal_proceeds_all_investing`); a sale
  on an IOU (disclosed, flagged, with the fix); property contributed;
  what a member or lender pays or receives for the company (D-42,
  BS-statement-3 statement 16): an expense through Due to Members, equipment a bank paid for, an
  expense paid into capital, a financing card, part cash and part a
  member's, a refund to a member, a customer paying a member, a payment
  made for the company and its reversal (in the period and alone, a
  prepaid and equipment too), the reimbursement, the uses' order (BS-statement-3 statement
  16's convention); and what stays noncash: property a member owned (with
  members configured and without), the seller's credit (flagged), interest
  and guaranteed payments charged to a creditor, a fee withheld on a
  contra-liability. From the second review: odd shapes (two cash accounts
  in one entry, one account on both sides, a reversal chain across the
  period start, a close: `odd_shapes_foot_and_net`) and taxes and
  government fees as other payments, (g); reversals in the
  period, alone, taking their root's sections and class, and reversals of
  reversals (review item 1); part cash (50-5); a fee withheld from a loan;
  interest with principal, paid and received; one entry per operating
  class (a)-(g); depreciation; cash spent on a depreciation expense account
  (D1-e); the reconciliation tying to operating; closes; the start date;
  transfers between cash accounts; debt converted to capital, a note
  received for equipment, a trade-in (review item 2); the bill split
  (D-35, through a bill restored as a later version would journal it),
  and a bill payment reversed in the period; a card purchase of
  equipment, on an operating and a financing card; each member's kinds;
  the five role refusals and `foot` directly. From the P3 review: interest
  classed apart from the rest of an entry's operating cash
  (`operating_cash_is_classed_kind_by_kind`) and kept operating in a
  disposal; a loss on disposal on a revenue-typed or an expense-typed
  account; an investment sold at a gain; a reversal three levels down;
  and both of BS-statement-3 statement 4's conventions pinned (the sections' order, the kinds'
  order).
- **Properties, 5,000 cases each** (`CF_CASES`, default 5,000, about 16 s):
  `prop_cash_flow_laws` over random books of 33 templates (every shape
  the statement names, BS-statement-3 statement 16's included) and reversals of any earlier entry,
  reversals included: the sections are the change in cash and the
  model's; each section is its lines and kinds; the reconciliation is
  operating; an entry's lines are its cash, what was handled for it
  netting to zero, each line's cash part with the entry's sign; every
  disclosure is its parts' positive sum or its exchange; an entry and its
  reversal in the period change nothing; periods split and add; closing
  every month changes nothing; scaling scales every figure.
  `prop_pure_entries_sections_are_movements`: for pure entries, each
  section is minus its accounts' movement over the entries that touch
  cash or that a member or lender settled whole for the company (the
  plan's wording, with BS-statement-3 statement 16 modelled apart from the engine; review
  item 7's definition of pure). The older properties in `spec_reports.rs`
  are kept with new oracles (financing is the cash part of equity and
  designated debt plus what the loan or capital paid or received for the
  company, by an independent model of BS-statement-3 statements 4 and 16).
- **Bridge:** `entry_flows_agree`, `apply_cash_and_exchanged_agree`,
  `constructive_agrees`.
- **Proofs:** Kani `entry_flows_sum_to_cash`,
  `entry_flows_pure_are_movements`, `entry_flows_are_bounded`,
  `no_cash_no_flow` (entries of up to three lines), the reversal's mirror
  (`entry_movements_of_a_reversal_mirror` and `flows_of_mirrors` at three
  lines, `entry_flows_of_a_reversal_mirror` end to end at two, since the
  P3 surface review), `take_is_odd_and_bounded`, `apply_cash_mirrors`,
  `apply_cash_spends_exactly`, `exchanged_is_bounded`,
  `constructive_nets_to_zero`, `constructive_mirrors`; Lean
  `cashflow_sections_sum_to_cash_change`, `entry_flows_sum`,
  `flows_reversal`, `constructive_nets`, `constructive_neg`,
  `constructive_sections_net`, `stmt_flows_sum`, `stmt_flows_reversal`,
  `operating_reconciliation_ties(_all)`, `cashflow_reversal_nets`,
  `Reachable.cashflow_foots`, `Reachable.cashflow_is_change_in_cash`
  (docs/verification.md, law 10).
- **Sensitivity (P3 review, by hand, no mutation run):** 18 deliberate
  breaks to `cashflow.rs` and `kernel/` (a dropped reversal
  flip, no netting, financing read as operating, no BS-statement-3 statement 5's disposal rule, no exchange
  disclosure, no interest class, no warnings, the bill's payments
  ignored, the label's depth parity, repeated codes allowed, depreciation
  disclosed, the sections' or kinds' order reversed, the customer party
  ignored, accumulated depreciation in the exchange, the interest
  exception dropped, BS-statement-3 statement 5 for investing accounts): 17 fail a test (4
  of them only since the review's tests); one is equivalent today
  (`mirrors` ignoring amounts: every reversal mirrors its original until
  P4's drafts).
- **Sensitivity, second round (after D-42, by hand, no mutation run):**
  17 breaks to BS-statement-3 statement 16 and the kernel's `constructive` (no lender pass, no
  member pass, no receipts for the company, a reversal not mirrored, a
  lender paying for no investing, capital paying for property, receipts
  for property, receivables not received, guaranteed payments or
  interest paid for, `on_behalf` not reported, the exchange on the net
  flow, owners' equity read as a lender, pairing that ignores
  `on_behalf`, the kernel's received sign, `max` for `min`, the uses'
  order reversed): 16 fail a test; one is equivalent today (pairing that
  ignores `on_behalf`: a mirrored reversal's real and constructive parts
  are each proved to mirror, Kani `entry_movements_of_a_reversal_mirror`,
  `flows_of_mirrors`, `entry_flows_of_a_reversal_mirror` and
  `constructive_mirrors`, so the check is defensive, for P4's drafts).
  The first round's 18 breaks, re-run on the reworked code (four
  adapted where the code moved), and one more for the taxes class: 18
  fail a test, `mirrors` ignoring amounts still the one equivalent.
- **End to end:** the printed statement's footing, schedules and rows as
  the engine's (`cash_flow_foots_and_reconciles`,
  `cash_flow_adjustments_appear_only_when_there_are_some`, ledger-import);
  the CPA package's statement with both schedules
  (`the_cash_flow_carries_both_schedules`); the MCP tool and its exports
  field for field against the core (`cash_flow_exports_equal_the_core_statement`),
  the CSV's warnings, the settings' roles and a member-paid expense through the server
  (`cash_flow_reads_its_account_roles_from_the_books_settings`), refusals
  naming the setting (`cash_flow_refuses_contradictory_roles`), the
  settings' problems from the same check; the viewer's statement as the
  server's, a loan the setting leaves out operating in both, a refusal
  shown as a reason and no number, and the page painted
  (`the_cash_flow_page_is_the_servers_statement`,
  `a_refused_cash_flow_shows_why_and_no_number`,
  `the_cash_flow_page_paints_its_schedules`; with `SHOT_DIR`, a PNG); the
  statement's warnings as Needs attention items
  (`cash_flow_warnings_are_items`);
  every old-books fixture's statement computed or refused, never an
  engine error (`every_figure_over_old_books_is_computed_or_refused`).

**For P12** (D-33): `cargo mutants` on `ledger-core`'s `cashflow.rs`
(`cash_flow`, `analyse`, `pairs`, `label`, `class_of`, `reconcile`,
`warnings`, `bill_splits`, `role_problems`, `foot`, `on_behalf`) and
`kernel/`'s `take`, `apply_cash`, `entry_flows`, `constructive`,
`exchanged`; `ledger-import`'s
`report::cash_flow`; `ledger-mcp`'s `cash_flow_out`, `cash_flow_csv`,
`export_cash_flow` and `settings_problems`; zero unexplained survivors
(plan P3 accept). Likely equivalent, to adjudicate: `min` against `max`
in `take` where both bounds coincide, and the kind order's tie-breaks.
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P3: rename, defaults and tax categories (2026-10-20)

Defects 15, 16 and 8 (`plan/served.md` P3; BS-period-3, BS-ledger-10, BS-ledger-11).
Every fixture is fictional (Fernhill Labs LLC, its members and vendors);
no mutation run (D-33): the targets are listed for P12 below.

**Named regressions**, from the brief's reproductions:
- `ledger-cli` `tests/oracle_mcp.rs`: `show_refuses_start_after_end_defect_15`
  (1.1.1-1.1.2: refused, nothing reaches the viewer),
  `show_refuses_a_derived_inverted_range_defect_15` (1.1.3: a start after
  today with no end, the message saying the end was defaulted),
  `show_sends_the_dates_it_names_defect_16` (1.1.4: only an end covers its
  fiscal year to it; "as of" and "for" wording; the viewer gets the pair
  `shown` names), `show_refuses_options_its_target_ignores_defect_15`, and
  `show_writes_the_viewer_command_for_each_target` (resolved dates; a
  split never compared).
- `ledger-cli` `tests/mcp_journeys.rs`: `one_default_period_everywhere_defect_16`
  (a July fiscal year, a first entry the year before: P&L, by class, cash
  flow, the exported tax summary, members' equity, general ledger and
  journal (csv, json: the period's entries only) and the CPA package all
  give 2025-07-01 through 2026-03-31 for that end; with no dates every one
  gives today's fiscal year to date, the clock read before and after, R14),
  `rename_account_end_to_end_defect_15` (the chart, a past period's P&L,
  the IIF's full names, verify, two journal lines, refusals write nothing,
  a restart keeps the name); `mcp_period_statements`'s old pin
  (no start = the first entry) now pins the fiscal year (02-01) that holds
  the end.
- `ledger-cli` `tests/spec_tax_policy.rs`: `add_account_warns_without_tax_category_defect_8`
  (1.4.1), `require_tax_category_refuses_defect_8` (refused without,
  created with, the import refused whole, clearing refused, a bill's 6999
  created and named in its warnings and the digest),
  `a_new_account_named_like_a_sibling_is_refused`.
- `ledger-gui` `tests/view_model.rs`: `needs_attention_flags_every_uncategorized_pl_account_defect_8`
  (1.4.2-1.4.3: unused and last-year-only accounts listed, headers and
  categorized ones not; Info under warn, Todo under refuse), and
  `the_overview_numbers_are_the_books_numbers` now pins that the viewer's
  default report range, its register's default and the server's resolver
  agree on random books and fiscal years.
- `ledger-gui` `tests/show.rs`: `show_never_swaps_an_inverted_target_defect_15`,
  `show_report_with_only_end_uses_that_years_start_defect_16`,
  `show_all_dates_is_one_click_from_a_shown_register` (review R4).
- `ledger-store` `tests/store.rs`: `rename_account_changes_only_the_name_defect_15`
  (every figure, entry and earlier journal line, every projection row but
  `accounts.name`; refusals append nothing; reopen, rebuild and viewer),
  `a_journaled_rename_replays_past_the_command_rules` and
  `a_journaled_clear_replays_under_refuse` (BS-entry-4's pairs, review R5),
  `the_tax_category_policy_refuses_only_what_it_says`,
  `books_written_under_p3_keep_their_names` (fixture `old-books/p3_rename`,
  written once by `write_p3_rename_fixture`, `--ignored`; its figures are
  also in `books_an_earlier_version_wrote_open_to_its_figures`).
- `ledger-store` `tests/format.rs`: `p3_features_wait_for_the_upgrade_and_are_declared_once`,
  `an_unknown_feature_before_a_rename_is_newer_at_the_declaration`.

**Properties:** `prop_period_defaults_resolve` (`ledger-core`, 5,000
cases: every fiscal year start replay admits, every today and every mix of
given and omitted dates, the calendar's edges weighted);
`prop_rename_changes_no_figure` and `prop_tax_policy_refuses_exactly`
(`ledger-store`, `STORE_CASES`, 64 by default); the refusal law
(`refused_commands_never_reach_the_journal`) gains renames, accounts added
with a category, and the policy turned on and off; the core model
(`tests/model.rs`) gains `Cmd::Rename`, its model keeping a name per
account.

**Unit tests:** `calendar.rs` (each `PeriodDefaults` invariant and scenario:
fiscal years 01-01, 07-01, 12-01 and a lenient 07-15; the start day and
the day before; year 1 under a July year, clamped; 9999-12-31; a one-day
period; a start one day late; no month-day or chrono date panics);
`settings.rs` (`the_tax_category_policy_is_warn_or_refuse`); `ledger-config`
`codec.rs` (`the_tax_category_policy_round_trips`); `ledger-core`
`tests/spec_ledger.rs` (`rename_account_changes_only_the_name`,
`rename_account_refusals_leave_the_books_unchanged`,
`a_closed_period_or_a_role_never_blocks_a_rename`,
`a_journaled_rename_replays_past_the_command_rules`,
`a_new_account_named_like_a_sibling_or_holding_a_tin_is_refused`,
`a_rename_reason_is_bounded_text_without_a_tin`) and `tests/tax.rs`
(`needs_category`'s and the policy's truth tables, the catalog fitting
every account a tool requires on every return, tax-exempt income at 0%);
`ledger-mcp` `server.rs` `period_tools_describe_the_one_default` (every
report tool's description ends with its kind's sentence and each date
parameter is the shared constant; "all time", "beginning of time" and
"first entry" are gone from every tool and schema; the resources say
their period) and `show_reads_each_reports_dates_as_the_viewer_does`;
`handbook.rs` (the period rule rendered from the same constant);
`ledger-cli` `hostile_args.rs` `hostile_renames_ranges_and_categories_are_answered`.

Test fixtures that gave two accounts one name under one parent
(`ledger-core` `invariants.rs` and `spec_roles.rs`, the store's refusal
law) now name each for its code: the sibling rule is the commands', and
existing charts and journals are untouched (replay takes any name). The
viewer's `spec_gui.rs` small books give their one expense account a
category, so "empty books have nothing" still holds now that an unused
uncategorized expense account is listed.

**Adversarial review (2026-10-21).** Each finding has a test that failed
before its fix (checked by breaking the code and watching it fail):
- `ledger-core` `tests/tax.rs` `a_gain_on_business_property_is_figured_on_form_4797_on_every_return`,
  `ledger-import` `tests/spec_import.rs` `tax_summary_lists_form_4797_apart`,
  `ledger-cli` `tests/spec_tax_policy.rs` `a_gain_on_business_property_is_exported_apart`:
  a `form_4797_gain_loss` amount was ordinary income on every return
  (Schedule C included, whose instructions send it to Form 4797; on a
  partnership net section 1231 gain is Schedule K line 10), its Tax column
  the book gain; it is now `TaxSummary::form_4797`, book only, in no
  total.
- `ledger-core` `tests/spec_ledger.rs` `a_new_name_is_one_trimmed_line_of_bounded_length`,
  `ledger-store` `tests/store.rs` `a_new_accounts_name_is_journaled_trimmed`,
  `hostile_args.rs` (the 100,000-character name now refused): a new
  account's name was journaled untrimmed while a rename's was trimmed,
  and names had no bound and could hold a line break or tab.
- `ledger-gui` `tests/view_model.rs` `all_dates_holds_an_entry_dated_after_today`:
  "Show all dates" and "All time" ended today, leaving out entries dated
  after it.
- `ledger-cli` `tests/oracle_mcp.rs` `show_refuses_options_its_target_ignores_defect_15`
  (a split past 240 columns): `books.show` sent a split the viewer shows
  as one total.
- `ledger-cli` `tests/mcp_journeys.rs` `rename_says_what_the_new_name_moves_defect_15`:
  the notes for the name-picked cash and card sets and conventions had no
  test of their own.
- `ledger-store` `tests/store.rs` `rename_account_changes_only_the_name_defect_15`
  now reads the projection's renamed name itself (its comparison blanked
  that column); `tests/format.rs` lost a check that recomputed the gate's
  answer itself.

**Landing on main (2026-10-21),** beside odd cents, the IIF and the
cash flow statement:
- `ledger-cli` `tests/mcp_journeys.rs` `the_default_period_never_shortens_the_iif_or_the_package`:
  on a July fiscal year with entries before it, the general journal asked
  without dates is the fiscal year to date, while the IIF without dates
  holds every posted entry from the first through today under
  `general_journal`, `journal` and any capitals, refuses `start` and
  `end`, and the CPA package's IIF holds the entry before the package's
  fiscal year.
- `ledger-core` `tests/bookspec/`: the three examples are in the
  loader's one shape, and the loader gained what they need (bookspec
  `README.md`): `setup.today` and omitted dates resolved by BS-period-3,
  `header` and `tax_category` on an account, a `bill` event, `[[changes]]`
  (a rename, the policy) made after an event's expectations, the queries
  `period`, `day`, `calendar_year`, `account_names` and
  `uncategorized_accounts`, and the commands `rename_account`,
  `add_account` and `set_tax_category`, tried on a copy and accepted or
  refused for a named reason. Each new key has a refusal test
  (`a_period_other_than_the_rules_is_refused`,
  `a_refusal_for_another_reason_is_refused`,
  `an_omitted_date_without_today_is_refused`,
  `account_names_leaving_an_account_out_is_refused`,
  `a_change_is_made_after_its_events_expectations`,
  `a_command_runs_under_the_policy_in_force`,
  `a_command_with_values_is_refused`).
- `ledger-import` `tests/spec_import.rs`: the IIF's tests
  (`iif_names_never_clash_and_every_change_is_listed`,
  `iif_distinct_accounts_never_share_a_name`,
  `iif_writes_plain_ascii_and_lists_every_change`,
  `iif_warnings_never_hold_a_tin`) make their siblings of one name, names
  with a tab and names holding a TIN by replay (`replay_add_account`), as
  books written before P3 hold them: BS-ledger-10 refuses them in a new name, and
  the file must still keep them apart, write them on one line and mask
  them.
- `books.cash_flow`'s description is the direct method's, shortened to
  fit the 700-character cap with its dates sentence
  (`tool_descriptions_fit_700_characters`,
  `period_tools_describe_the_one_default`).

**For P12** (D-33; none run): `ledger-core` `calendar::{fiscal_year_start_unclamped,
fiscal_year_unclamped, fiscal_year_start_on, period_defaults}`,
`PeriodDefaults::{statement, statement_range, as_of, calendar_year}`,
`PeriodKind::describe`, `Company::fiscal_year_containing`,
`ChartOfAccounts::set_name`, `Ledger::{add_account (its new name checks),
add_control_account, check_account_name, rename_account,
check_rename_account, replay_rename_account, check_rename_reason,
check_tax_category_required, check_tax_category_kept}`,
`tax::{needs_category, account_needs_category, uncategorized_accounts,
on_form_4797}` and `tax_summary`'s Form 4797 section,
`Settings::require_tax_category`; `ledger-store` `Store::{ensure_feature,
ensure_features, journal_settings (its feature), add_account,
add_account_with_tax, journal_account_added, ensure_control_account,
rename_account, set_account_tax, journal_account_tax}`, the
`account.renamed` replay and projection arms, `format::setting_feature`,
`ops::report_columns`;
`ledger-package` `statement_range`, `as_of_date`, `pnl_statement`,
`bs_statement`, `cash_flow_statement`, `year_earnings`, `build_package`'s
fiscal year; `ledger-mcp` `show` (the option refusals, the resolve, the
`shown` wording), `show_report_dates`, `rename_account` (its notes),
`add_account`, `import_chart_csv` (both loops), `profit_and_loss_by_class`'s
range, `export_journal`'s period, `described`, `uncategorized_warning`,
`created_uncategorized`, the digest's `uncategorized_accounts`,
`handbook::period_rule`. The viewer is not mutated (owner, 2026-10-18):
`view_model.rs` and `show.rs` cover it.
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P3: parties (defects 14, 24, 11; 2026-10-20)

A party's part of an entry is signed as a line on its own account, with a
direction and its money and property; party totals take a basis; money is
cash, cards and the financing accounts; a credit to a liability a party is
owed itself never pays it; the directory's TIN last four comes from TIN or
W-9 facts (BS-partner-3, BS-partner-2). Built, reviewed and checked under D-33:
no mutation run here; what P12 must cover is at the end.

| What | Where | Oracle |
|---|---|---|
| The audit's table (F36, F37), row by row: resolved, direction, cash, in kind; reversals the exact opposite; bills and invoices signed; totals on both bases | `ledger-core/tests/spec_party_totals.rs` `defect14_shares_take_the_partys_side_and_reversals_flip` | BS-partner-3, by hand |
| Basis all is the members' equity statement, cash the K-1's cash contributions | `basis_all_is_the_members_equity_statement_and_cash_the_k1s`; property `member_totals_are_the_members_equity_statement` (members contributing and taking out money and property, alone and jointly, subject to a loan, through 2100 then converted, through their distributions accounts, depreciated property with money, declared to distributions payable and paid later, reversed later in the year; checked over every span from the year's start and, received less paid, over every span) | `reports::members_equity`, `k1::k1_detail` |
| A reversed member card payment nets to zero (brief §1.4) | `defect14_a_reversed_member_card_payment_nets_to_zero` | BS-ledger-5 |
| Accruals through another liability count once (defect 24) | `defect24_an_accrual_through_another_liability_counts_once` | BS-partner-3 statement 7 |
| A credit to a party's own liability never pays it: a card fee, a distribution owed, a seller's note, property subject to a loan | `defect24_a_credit_to_a_partys_own_liability_never_pays_it`; the documented limit, pinned: `a_distribution_owed_counts_twice_until_the_members_are_named_its_creditors` | BS-partner-3 statement 8; Treas. Reg. §1.704-1(b)(2)(iv)(b)(2); Helvering v. Price |
| Review, 2026-10-21: a distribution declared to distributions payable counts once, when paid (it counted twice); a distribution of money and depreciated property splits by what moved (the money read as property); a gift card sold is received once (it was a "card": twice); a refund is received; tin_last4 never shows more than four digits | `defect24_a_distribution_declared_to_a_payable_counts_once_when_paid`, `a_distribution_of_money_and_depreciated_property_splits_by_what_moved`, `defect24_a_gift_card_sold_is_received_once`, `a_refund_is_received_from_the_vendor`, `defect11_a_partys_tin_last4_is_its_tin_facts_else_its_w9s` (SCENARIO 6) | BS-partner-3 statements 3 and 7; BS-partner-2 |
| A mixed contribution splits as the K-1 does, ties to the first member | `a_members_mixed_entry_splits_as_the_k1_does` | k1 INVARIANTS 3, 4 |
| Read from journaled facts: an archived member, a one-member company | `a_members_entry_keeps_its_reading_after_they_leave` | review R2 |
| A close is neither; a basis is cash or all; creditor_of's checks; tin_last4's five scenarios; the kernel's cases | `a_close_tagged_with_its_members_is_neither`, `a_basis_is_cash_or_all`, `a_creditor_is_named_only_on_a_liability_with_one_owner`, `defect11_a_partys_tin_last4_is_its_tin_facts_else_its_w9s`, `party_target_cases_by_hand` | specs |
| Properties: a reversal's target, parts and flow are the original's negated; parts sum to the target, each with its sign; a sole party's money part is the flow as before P3; tin_last4 is every source present | `a_reversal_is_the_exact_opposite`, `a_sole_partys_money_part_is_the_flow_as_before`, `tin_last4_is_every_source_present` (`PROPTEST_CASES`, default 256; 5,000 run clean) | BS-partner-3, BS-ledger-5 |
| Decimal and i64 agree on party_target and reverse_target | `kernel_bridge/` `party_target_agrees` | the bridge |
| Kani: the direction is the sign, the target is odd, reverse_target an involution | `proofs/` `party_target_direction_is_its_sign`, `party_target_is_odd`, `reverse_target_is_an_involution` | the kernel spec |
| The journal: party.creditor_set one line each, under the feature the books declared when created; in books an older version wrote, refused (FormatUpgradePending, nothing journaled) until the format upgrade; refusals journal nothing; books without creditors never change, in either format; corrupt lines refused | `ledger-store/tests/party_creditors.rs` | the format gate |
| Over the MCP: get_entry's direction, cash, in_kind; party totals by basis, echoed, others refused; basis all equals members' equity; creditor_of round trips and a card fee isn't a payment; the post_entry preview's parts are what it posts | `ledger-cli/tests/spec_party_totals.rs` | the tool docs |
| Defect 11 over the MCP: a member's TIN last four in the directory, a W-9's, none, after a purge | `ledger-cli/tests/spec_vault.rs` `defect11_the_directory_shows_a_members_tin_last4` | BS-partner-2 |
| The viewer shows the tools' numbers, labelled cash basis, with the in-kind line; its what-for reads a reversal as `parties::flow` does | `ledger-gui/tests/parties.rs` `the_party_page_shows_the_basis_and_in_kind`, `a_reversed_member_card_payment_is_nothing_on_the_issuers_page` | `activity_with`, `flow` |
| bookspec | `bookspec/examples/p3-party-*.toml` | the same cases, by hand |

**For P12 (mutation targets, none run, D-33):** `kernel::party_target`
(each branch, the `!= 0` and `< 0` tests, the property and money clamps,
the neither-when-nothing-counts test), `kernel::reverse_target` and
`Direction::{flip, of}`; `shares::target` (the closing check, the reversal
arm and its parity, members_only, the equity filter and the retained
earnings exclusion, the property test, the own sums),
`shares::split` (the member-order tie-break, the cash shortcut, the zero
sign); `parties::{flow, root_original, money_accounts, card_accounts,
MoneyAccounts::for_parties}` (the negation of what_for, the walk's
guard, cards and financing as money, the gift-card exclusion); `activity_with` (the target before
the split, the skip of nothing-counts, the bucket by side and basis, the
overflow checks); `Activity::totals`; `Basis::parse`;
`Ledger::{set_party_creditor, check_set_party_creditor, creditors_of,
is_closing_entry}`; `Store::{set_party_creditor, ensure_feature}`; the
server's `parse_basis`, `party_activity`, `entry_parties_out` (direction,
cash, in_kind) and `update_party`'s creditor_of diff; the viewer's
`party_what_for` and `share_text`. Expected equivalent:
`Party::tin_last4`'s `or_else` order swapped (TIN facts and W-9 facts
never disagree, parties INVARIANT 2a, enforced on replay).
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P3: 1099s (defects 23, 12 and 18; 2026-10-20)

The 1099 decision kept as a decision (nec, misc, not_reportable with its
reason kind and words, undetermined), with who decided and the date it
takes effect (D-40); payment methods and the tag on each payment; one
report for the server, the package and the viewer (BS-1099-1). No
mutation run (D-33); the list P12 must cover is at the end.

| Law (BS-1099-1) | Tests |
|---|---|
| Undecided is not "not reportable" (defect 18) | `undecided_is_not_not_reportable` |
| "No 1099" is a decision with who and when; "none" refused (defect 23) | `a_vendor_marked_no_1099_is_not_undecided`, `the_cutovers_reasons_are_recorded_as_given`, `set_vendor_1099_says_what_a_decision_needs` (`ledger-cli` `spec_1099.rs`) |
| A member's card is excluded, their check counts, unknown is undetermined (defect 12) | `a_members_personal_card_payment_is_not_a_1099_payment`, `payments_come_from_cash_and_financing_only` |
| Card-account payments are listed, not dropped | `card_account_payments_are_listed_not_dropped` |
| A bank payment counts unless tagged with a card (D-40) | `a_debit_card_payment_from_the_bank_is_excluded_when_tagged` |
| A tag describes one account (review R2) | `a_tag_naming_another_account_is_undetermined` |
| Money between the company's own sources pays no one (R1) | `paying_down_a_financing_liability_pays_no_vendor`, `paying_the_card_bill_pays_no_vendor` |
| Unknowns never settle the status (R3) | `a_negative_unknown_keeps_a_reportable_vendor_undetermined` |
| Money from a vendor for anything but a refund doesn't lower its 1099: a sale, its invoice paid, a disposal, a loan (R6) | `a_sale_to_a_contractor_does_not_lower_its_1099`, `money_from_a_vendor_that_is_no_refund_does_not_lower_its_1099`, unit `the_other_receipts_note_says_what_each_entry_did` (`ledger-package`) |
| Cash accounts named, dollars (R5, R16) | `the_report_needs_the_cash_accounts_and_dollars` |
| A shared payment splits across buckets to the cent (R12) | `a_shared_payment_splits_across_buckets_to_the_cent`, unit `a_vendor_share_splits_across_buckets_to_the_cent` |
| Dated decisions (D-40) | `a_status_change_mid_year_applies_by_payment_date`, `an_incorporation_on_december_30_is_a_new_vendor`, `an_llc_electing_corporate_taxation_keeps_its_vendor`, `a_dated_decision_records_a_change`, `a_decision_change_names_the_payments_it_reaches`, `an_undated_old_decision_is_in_force_from_the_beginning`, `two_status_changes_in_a_year_and_a_reversal_across_them`, unit `dated_decisions_take_effect_on_their_dates` |
| A change for a closed or due year warns (D-40, R15) | `a_change_reaching_a_filed_year_warns` (`spec_1099.rs`) |
| The bucket table, all 16 cases; splitting and netting exact | `payment_bucket_is_the_table_in_all_16_cases`, `buckets_net_money_moved_between_the_companys_sources`, Kani `payment_bucket_is_the_table`, `payment_split_is_exact`, `net_buckets_keeps_the_total`, bridge `payment_buckets_agree` |
| Properties | `no_instruments_no_financing_is_the_old_report` (the regression: with cash named and no methods or financing, the old figure exactly), `buckets_partition_each_payment`, `a_reversal_nets_every_bucket_to_zero`, `the_worksheet_ties_to_the_ledger` (paid + excluded + undetermined + not reportable + receipts for something else = every payment line in the year, dated decisions, sales and receipts included; the payment lists sum to their columns) |
| Payment methods: refusals, the reversal chain | `a_payment_method_is_refused_unless_sound`, `a_payment_method_tags_the_whole_reversal_chain`, unit tests in `instruments.rs` |
| W-9 flag kept apart from the decision (brief 1.5, R8) | `set_vendor_1099_keeps_the_w9_flag_when_omitted`, `set_w9_keeps_the_1099_decision_and_its_source`, `set_w9_asks_for_the_w9_flags_feature_before_its_first_line` (`spec_1099.rs`: refused whole in P2's books until their upgrade), `marking_a_w9_keeps_who_decided_the_1099` (`ledger-store` `tests/form1099.rs`) |
| Journal: lines written only under their features (refused, nothing journaled, in books an older version wrote until the format upgrade; never declared on the way); replay and projection exact; refusals and no-ops journal nothing; newer values newer; old books as they always meant | `ledger-store` `tests/form1099.rs` (`each_feature_waits_for_the_upgrade_and_is_never_declared_on_the_way`, `decisions_and_methods_replay_and_project`, `refusals_and_no_ops_journal_nothing`, `an_unknown_1099_value_is_newer_not_corrupt`, `books_written_before_decisions_read_as_they_always_meant`), unit tests in `ledger-store` `form1099.rs`, the op model (`refused_commands_never_reach_the_journal` with `SetVendor1099`, `SetW9Flag`, `AddInstrument`, `SetEntryInstrument`; an accepted command journals or changes nothing), `books_an_earlier_version_wrote_open_to_its_figures` (fixture `p2_vendor_1099`) |
| Records change no entry (verification 13a) | `decision_and_method_records_change_no_entry` |
| The quieter untagged note (R7) | `the_untagged_note_counts_only_money_out` (`ledger-package`) |
| One builder: the package CSV is the worksheet CSV for the package's accounts; README wording | `ledger-package` `tests/package.rs` (the zip's CSV equals `vendor_1099_csv` for the request's accounts, else the settings', through as_of: `payments_to_a_vendor_come_from_the_packages_accounts`, `one_list_of_cash_accounts_per_package`, `the_1099_worksheet_stops_at_as_of`; the README line pinned); over the MCP, the package's CSV is `books.vendor_1099`'s for the same `cash_accounts`, `financing_accounts` and `through` (`ledger-cli` `oracle_mcp.rs` `cpa_package_holds_the_year_and_its_evidence`) |
| The viewer counts as the server does (brief 1.4) | `the_viewer_counts_the_1099_as_the_server_does` (`ledger-gui` `tests/parties.rs`) |
| End to end, restarting between steps | `payment_methods_round_trip_and_classify_payments` (`spec_1099.rs`), `mcp_vendor_1099`, `spec_mcp.rs` (every tool exercised and schema-checked, `books.instruments` read-only) |
| bookspec | `bookspec/examples/1099-*.toml` |

**For P12 (mutation targets, none run):** `ledger-core` `form1099.rs`
(`plan_decision`, `apply_decision`, `check_new_decision`'s decided-before
test, `in_force`/`in_force_before` (`<` against `<=`), `vendor_1099_report`'s
status branches (each `>=`, `<`, `max(.,0)`, `min(.,0)`), the listing
filter, the not-reportable and undetermined routing, the R6 test
(`< 0`, credit side, `refund_accounts` per account type), `Roles::new`
(which methods' accounts are financing, which a card's), `split_share` (the floor corrections,
the sign), `vendor_part`, the unresolved fallback, `decisions_during`,
`untagged_payments` (`> 0`, each skip, each debit kind), `decision_changes`);
`kernel/` (`payment_bucket`, `split_payment`, `net_buckets`);
`instruments.rs` and `Ledger::check_add_instrument` (each refusal),
`set_entry_instrument` (the chain), the reversal step's copy,
`set_vendor_w9_flag`; `ledger-store` `form1099.rs` (each decode check,
`newer_content`), `store.rs` (`ensure_feature`, `set_vendor_1099`'s
unchanged path, `set_vendor_w9_flag`, `add_instrument`,
`set_entry_instrument`'s no-op, the replay and projection arms,
`sqlite_reversal_chain`); `ledger-mcp` `tools/instruments.rs`
(`decision_in`'s refusals, `filed_year_warnings`' closed and due tests,
`resolve_instrument`, `add_instrument`'s warnings), `server.rs`'s
`set_vendor_1099` (the W-9-only path) and `set_w9` (the feature declared
first, only when the flag changes); `ledger-package` `vendor_1099.rs` (the CSV columns, every note's
guard, `may_file`, `missing_w9`'s suffix) and `package.rs` (tin_gaps, the
README line). The viewer has no mutation job (its musts are tested).
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P3: parties and 1099s landed together (2026-10-21)

The two pieces above, stacked on the IIF, cash flow and rename pieces, and
reconciled where they meet. Built under D-33 (no mutation run); what P12
must cover is at the end.

| What | Where | Oracle |
|---|---|---|
| One rule for what a card is: the recorded business cards' liabilities, else (none recorded) liabilities named "card", not "gift"; never a member's card, a member's check or a platform; a debit card on the bank is none; money follows it | `ledger-core` `tests/spec_party_totals.rs` `a_card_is_a_recorded_business_card_else_a_liability_named_card` | BS-partner-3 statement 7, `parties::card_accounts` INVARIANTS 1-4 |
| Party totals and the 1099 worksheet never contradict: paid less received is the worksheet's paid + excluded_card + undetermined + not_reportable plus its other receipts, for a vendor named alone, whatever the methods, refunds and reversals | property `party_totals_are_the_1099s_buckets` (`ledger-core` `tests/form1099.rs`; `PROPTEST_CASES`, default 256; 2,000 run clean; dropping a bucket from the sum fails at once) | BS-partner-3 statement 11, by hand |
| The same, one year by hand: a member's check, a member's card, a member's payment of unknown method, a company card charge and a company check to one contractor, then the member reimbursed | `bookspec/examples/1099-and-party-totals-for-a-members-payment.toml` | BS-partner-3 statement 11; Treas. Reg. §1.6041-1(e)(1), (a)(1)(iv) |
| The CPA package's 1099 worksheet is `books.vendor_1099`'s CSV for the package's accounts (the request's, else the settings', R18) through its as_of, byte for byte; without `through` the files differ; a `through` outside the year and an unknown account are refused | `ledger-cli` `oracle_mcp.rs` `cpa_package_holds_the_year_and_its_evidence`; `ledger-package` `tests/package.rs` `payments_to_a_vendor_come_from_the_packages_accounts`, `one_list_of_cash_accounts_per_package`, `the_1099_worksheet_stops_at_as_of` | BS-statement-4; mcp-interface.md |
| A feature is asked for before a command's first line: `books.update_party` with a field and the first creditor, in P2's books waiting for their format upgrade, is refused whole (nothing journaled, never the field without the creditor); once upgraded, as in books this version made, it journals the field, then the creditor, declaring nothing | `ledger-cli` `tests/spec_party_totals.rs` `update_party_asks_for_the_creditor_feature_before_its_first_line` | BS-format-1 |
| One bookspec loader for every example, the parties' and the 1099s' with them: `setup.parties`, `setup.members` (`distributions_account`), `setup.payees` (a party's vendor record), `setup.status_changes`, `setup.instruments`, events' `parties` and `instrument`, and the queries `vendor_1099`, `k1`, `party_part`, `party_totals`, `party_tin_last4`; refused: a party or payment method not in the setup, a reversal naming parties, party totals without a basis, a 1099 line leaving a figure out, a wrong direction or status | `ledger-core` `tests/bookspec/` (`every_bookspec_example_holds`, `a_party_not_in_the_setup_is_refused`, `a_party_parts_direction_is_checked`, `a_reversal_naming_parties_is_refused`, `party_totals_without_a_basis_are_refused`, `a_vendor_1099_line_leaving_a_figure_out_is_refused`, `a_vendor_1099_status_is_checked`, `a_payment_method_not_in_the_setup_is_refused`) | bookspec/README.md |

**For P12 (mutation targets, none run, D-33):** `parties::card_accounts`
(the recorded-cards branch, the gift and the other-instruments
exclusions); `ledger_package::Settings::with_accounts` (each list's
fallback); the server's `vendor_1099` (`through`'s year check, the
unknown-code check, the accounts passed) and `update_party`'s feature
declaration; the bookspec loader's party, payee, decision and payment
method setup.
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P3: depreciation and schedules (defects 22 and 9, 2026-10-20)

Every expected figure below was worked by hand from the rule (BS-asset-1, BS-prepaid-1) and is written out in the test's doc comment; the fixtures are
made up (asset X: 12,000.00 over 12 months from 2026-01-01; a 1,200.00
policy from March 15). Each regression that is an accounting rule is also
a bookspec example (`bookspec/examples/`, P13, D-34).

| Law | Test |
|---|---|
| Through a day of the life's final month, depreciation is prorated by days, never plugged (repro A: December 483.87, accumulated 11,483.87) | `ledger-core` `spec_assets_payroll.rs` `defect22_depreciation_through_mid_final_month_is_prorated_not_plugged`; `spec_asset_tags.rs` `register_as_of_a_day_before_a_same_month_disposal_is_prorated` |
| A mid-month life's drift is spread over the final month's days (repro D: through Apr 13, 920.00; Apr 14, 930.00) | `defect22_final_month_drift_is_spread_by_days`; `spec_replayed_extremes.rs` `depreciation_reaches_chronos_last_month` (1,185.92 through Dec 10 of year 262142) |
| A disposed asset's schedule stops at its disposal day, held, and equals what the disposal took (repro B) | `defect22_a_disposed_assets_schedule_stops_at_its_disposal_day`, property `prop_disposed_schedule_equals_what_disposal_computed`; `ledger-cli` `spec_assets.rs` `a_disposed_asset_lists_what_it_depreciated_through_its_disposal` |
| A disposal in the final month posts depreciation by days (repro C: 322.58, gain 322.58) | `ledger-store` `tests/assets.rs` `defect22_a_disposal_in_the_final_month_posts_depreciation_by_days` |
| A disposal inside a month already run takes back the days after it (R2: excess 500.00, book value 6,500.00) | `defect22_a_disposal_inside_a_posted_month_takes_back_the_extra_days` (store and `ledger-cli` `spec_assets.rs`) |
| A month skipped is caught up in the month the run is made; a later run for it posts nothing (settled in design, P3) | core `a_skipped_month_is_caught_up_in_the_month_run`, store `a_skipped_month_is_caught_up_in_the_month_run`, MCP `a_skipped_month_is_caught_up_and_said` |
| A reversed run is un-posted and runs again (feature month_reposting); re-instating a run whose month ran again is refused; a disposal, and a run its disposal took as final, can't be reversed; a reversed run before a disposal leaves nothing behind (R3) | store `a_reversed_depreciation_month_can_be_run_again`, `a_disposal_entry_cannot_be_reversed`, `a_reversed_run_before_a_disposal_leaves_nothing_behind`; core `a_reversed_schedule_month_is_due_again` |
| What the books carry is read entry by entry, each in its own month: a run reversed after its month ended isn't run twice (its month posts nothing; the reversal's month catches it up), for depreciation; a schedule month reversed after it ended is left for a human, listed with why (P3 review) | store `a_run_reversed_after_its_month_is_caught_up_in_the_reversals_month`; GUI `a_run_reversed_after_its_month_leaves_the_reversals_month_due`; core `schedules.rs` `a_schedule_month_reversed_after_it_ended_is_left_for_a_human`; store `format.rs` `a_schedule_month_posted_again_waits_for_month_reposting_and_replays` |
| Re-instating a run (reversing its reversal) never carries the books past the schedule, nor past cost less salvage (P3 review) | store `reinstating_a_run_a_later_run_caught_up_is_refused` |
| What the books carry is each run and each reversal in its own month, alternately adding and taking away (P3 review) | core `spec_assets_payroll.rs` `depreciation_effects_read_each_entry_in_its_month` |
| A schedule month that rounds to nothing is never a posting: left out of a daily plan, never due in an equal-months one (P3 review; no test held it before) | core `schedules.rs` `a_month_that_rounds_to_nothing_is_never_a_posting` |
| A disposal is refused while a later month's run stands, or while an earlier run's reversal is dated after the disposal's month; once undone, the disposal month ends at 0.00 accumulated and its expense whole (P3 review) | store `a_disposal_before_a_later_months_run_is_refused_until_it_is_reversed`, `a_disposal_before_a_later_reversal_of_an_earlier_run_is_refused` |
| A disposed asset's figures in the viewer are what its disposal took (its excess or catch-up from the disposal entry) and none of its months is Due (P3 review) | GUI `a_disposed_assets_figures_are_what_its_disposal_took` |
| The final month is C + (D − C) × k / d, rounded half up, against arithmetic written in the test (P3 review) | property `prop_the_final_month_takes_the_remainder_by_its_days` (500 cases) |
| A month that rounds to nothing posts and journals nothing (R10) | store `run_depreciation_posts_nothing_for_a_month_that_rounds_to_nothing`, MCP `run_depreciation_skips_a_month_that_rounds_to_nothing` |
| Depreciation and daily schedules round to the currency's minor unit (R1: yen, dinars) | `jpy_depreciation_posts_whole_yen`, store `jpy_depreciation_runs_post_whole_yen`, `schedules.rs` `a_jpy_daily_schedule_posts_whole_yen`, `a_kwd_daily_schedule_rounds_to_the_fils`; `money.rs` `steps_are_the_currencys_minor_unit` |
| A new schedule spreads by the day (1,200.00 from March 15: 54.84, eleven 100.00, 45.16); deferred revenue is earned by the day (290.32, 333.34, 333.33, 43.01) | `schedules.rs` `defect9_a_new_schedule_spreads_by_the_day`, `defect9_deferred_revenue_daily_is_earned_to_the_cent`; `schedules.rs` unit `a_daily_plan_spreads_by_the_day`; `ledger-cli` `mcp_journeys.rs` `mcp_daily_schedule` |
| Schedules from before P3 stay equal months, forever | `defect9_legacy_schedules_stay_monthly_even`, property `prop_monthly_even_plan_is_unchanged`; every old-books fixture (`books_an_earlier_version_wrote_open_to_its_figures`) |
| An equal-months schedule starts on the 1st (D-37); a daily one's last day is in the calendar | `an_equal_months_schedule_starts_on_the_first`, `spec_bounds.rs` `a_daily_schedule_whose_last_day_passes_9999_is_refused` |
| chrono's month-end clamping is pinned for daily plans (Jan 29, 30, 31; Feb 29) | `schedules.rs` unit `daily_plans_pin_month_end_clamping` |
| A new asset's cost and salvage are in the minor unit (replay takes finer ones, computed); a life ending 9999-12-31 is taken, a day later refused | `spec_bounds.rs` `an_asset_cost_finer_than_a_cent_is_refused`, `a_life_ending_on_9999_12_31_is_accepted`, `a_life_ending_after_it_is_refused` |
| A daily schedule needs feature schedule_convention (books an older version wrote wait for the upgrade); an older reader stops at its declaration; monthly_even needs none; an unknown convention is newer, never corrupt | `ledger-store` `tests/format.rs` `a_daily_schedule_waits_for_its_feature_and_an_older_reader_stops_there`, `a_monthly_even_schedule_declares_no_feature`, `an_unknown_schedule_convention_is_newer_not_corrupt`; `format.rs` unit `an_older_reader_stops_at_p3s_features` |
| Accumulated depreciation never falls, never exceeds cost − salvage, is 0 before service and the whole from the last day (sampled days: the first and final months, two between, a dozen month ends; R9) | property `prop_depreciation_is_monotone_and_bounded` (500 cases) |
| No posted month moves but a half-cent tie's cent (old Decimal arithmetic as the oracle) | property `prop_month_end_schedules_match_the_legacy_arithmetic_except_half_cent_ties` (500 cases) |
| A daily plan sums exactly, lands on month ends, each amount > 0; from the 1st, `months` postings within a cent of total/months | property `prop_daily_plan_sums_exactly_and_lands_on_month_ends` (2,000 cases) |
| Refused commands never reach the journal, now with daily and monthly_even schedules and zero-month runs | `ledger-store` `tests/store.rs` `refused_commands_never_reach_the_journal` |
| Every order of runs, reversals (any day, before an entry's own included), re-runs, re-instatements, disposals and closes on one asset keeps the books right: refusals journal nothing; at every month end before the disposal the expense is the accumulated depreciation and within the schedule; one run in effect per month; a disposal's month and the end at the schedule through its day, accumulated 0.00, the gain proceeds less book value; an active asset run month by month past its life takes exactly cost less salvage (P3 review round 2) | store `asset_orders.rs` `every_order_of_runs_reversals_disposals_and_closes_keeps_the_books_right` (exhaustive, three commands deep; four and five with `WB_ORDERS_DEPTH`, run clean 2026-10-21), `prop_any_sequence_keeps_the_books_right` (64 cases, up to 9 commands, any day) |
| The viewer reads an asset as the store does, whatever the runs, reversals and disposals: what the books carry, each finished month's status against a run of it, what is unposted (P3 review round 2) | GUI `prop_the_viewer_reads_an_asset_as_the_store_does` (48 cases), `the_viewer_counts_a_run_reinstated_after_its_rerun_was_reversed` |
| A run re-instated after its month was run again and that run reversed still counts: in the store, the disposal and the viewer (P3 review round 2; before, the projection's row named the reversed re-run) | store `a_run_reinstated_after_its_rerun_was_reversed_still_counts`; GUI `the_viewer_counts_a_run_reinstated_after_its_rerun_was_reversed` |
| Every reversal is dated on or after its original, any kind of entry (D-73); a journal holding an earlier-dated one still opens with the same figures (BS-entry-4): store `reversal_dates.rs` `a_plain_entrys_reversal_is_not_dated_before_it`, `a_journal_with_an_earlier_dated_reversal_opens_as_it_was` |
| A depreciation run's or schedule month's reversal can't be dated before the entry it reverses (P3 review round 2: a run of March reversed on Jan 31, then a disposal on Feb 15, ended February with a 1,000.00 debit in accumulated depreciation) | store `a_reversal_dated_before_the_entry_it_reverses_is_refused` |
| A disposal waits only until what the runs carry at its month's end is what they carry now, so a late change undone after its month closed lets it through (P3 review round 2; round 1 refused it for ever) | store `a_disposal_is_taken_once_a_late_change_is_undone_after_its_month_closed` |
| Depreciation still due when the disposal's month has a run is charged in the disposal entry, never as a second run of the month (P3 review round 2; no store test held it) | store `a_disposal_whose_month_has_run_charges_what_is_still_due_in_its_entry` |
| A command that needs a journal feature asks for it before its first journaled line: in books waiting for the format upgrade it is refused and journals nothing, and after the upgrade it is taken | store `format.rs` `a_write_waiting_for_the_upgrade_journals_nothing` |
| What a viewer's one pass says a run of each month posts is run_amount's for that month | property `prop_run_amounts_are_each_months_run_amount` (500 cases); Kani `catch_ups_is_every_suffixs_catch_up` |
| The kernel on i64 and i32 (Kani's) is the kernel on i128 and Decimal (the engine's) | `kernel_bridge/` `prorate_agrees_at_i64_and_i128`, `prorated_through_agrees_at_i32_and_i128`, `catch_up_and_true_up_agree` |
| The charge never falls and is continuous at month ends, over every 1-to-3-month span from every day of a common and a leap year | `kernel/` unit `the_charge_never_falls_and_is_continuous_over_real_calendars` (exhaustive) |
| Proofs | Kani `prorate_parts_sum_to_total`, `prorate_last_part_absorbs_the_remainder`, `a_months_charge_is_within_half_a_cent`, `a_months_charge_in_tenths_is_within_half_a_cent`, `the_last_months_charge_is_within_half_a_cent`, `the_last_months_charge_in_tenths_is_within_half_a_cent`, `prorated_through_refuses_malformed_input`, `catch_up_never_overtakes_the_schedule`, `catch_ups_is_every_suffixs_catch_up`, `true_up_reaches_the_target`; Lean `Prorate.lean` (`cum_mono`, `cum_le`, `cum_full`, `parts_telescope`, `prorate_total`, `prorate_nonneg`, `part_within_a_unit`, `roundUnit_near`, `roundUnit_scale`, `cum_near`, `part_near`, `chargeMid_eq_cum`, `chargeLast_eq_cum`, `chargeLast_start`, `chargeLast_mono`, `kernel_parts_total`, `kernel_parts_nonneg`; `docs/verification.md`) |

**Mutation targets for P12** (none run in P3, D-33): `kernel/`
`prorated_through` (the last/not-last branch, the rounding comparison
`r >= step - r` against `>`, the `k == days && last` shortcut, the cap at
the total, every refusal), `round_to_unit`, `prorate_by_days`,
`part_weight`, `MonthPart::is_valid`, the three `Units` impls, `catch_up`,
`catch_ups`, `true_up`; `calendar.rs` `month_parts`, `days_in_month`,
`next_month_start`; `money.rs` `Steps::of`, `Steps::decimal`; `assets.rs`
`schedule_months` (the stop date's `min` with the disposal day, the
inclusive `+ 1`, the partial-month break), `life_end`, `check_disposal`,
`run_amount`, `catch_up_room`, `depreciation_effects` (the chain's
alternating signs), `run_amounts` (its stop past the life), `cumulatives`;
`ledger.rs` `check_new_asset` (the minor-unit checks, the `pred()`
bound), `check_reversal` SCENARIO 5, `in_effect`, `reverse_entry_steps`'
schedule un-posting, `schedule_month_posted_before`,
`schedule_month_reversed_after`, `schedule_month_hold`; `schedules.rs`
`daily_plan`, `plan_for`, `validate_schedule` (the 1st rule, the daily
bound, the minor-unit plan check), `first_day`, `last_day`, `next`, `due`'s
zero months, `ScheduleConvention::parse`/`key`; `settings.rs` the new key
and `schedule_convention()`'s default; `store.rs` `run_depreciation`
(nothing due, the feature on a re-run), `live_runs`,
`Ledger::depreciation_runs` (was `depreciation_runs_ever`), `dispose_preview` (true-up split, `in_month`),
`check_nothing_after_disposal`, `disposal_lines`, `check_reverse_entry`
(the re-instatement room),
`register_schedule` (the feature only for daily), `ensure_feature`,
`post_schedule_month`'s feature, `run_schedules`' held months, the
`schedule.registered` replay arm's convention, the `asset.depreciation_posted`
projection upsert, `period_month`; `format.rs` `KNOWN_FEATURES`,
`declared_knowing`; `server.rs` `create_schedule`'s default resolution,
`schedule_out`'s new fields, `run_depreciation`'s skips, `list_assets`'
`schedule_error`, `dispose_asset`'s debits, `run_schedules`' held months;
`ledger-gui` `books.rs` `disposal_true_up`, `pages/assets.rs` `unposted`
and `schedule`'s disposed months. Equivalent mutants foreseen:
none (`r >= step - r` against `>` is killed by `half_a_unit_rounds_up`).

## P3: the format upgrade (2026-10-20)

D-39 and plan/served.md 3.9 (`format_upgrade_pending`): books an older
wanderbooks wrote wait for the owner's go-ahead before they move to this
version's journal format (BS-format-1). Mutation testing waits for P12
(D-33); the targets are listed at the end.

- `ledger-store` `format.rs` unit tests: this version's format is the
  newest with every known feature; books wait exactly when behind (a
  synthetic version with features covers what main can't yet: features
  missing one at a time, all added at once, a format ahead never
  "behind"); a write needs what the books declared, and the refusal
  names the guard, says nothing changed, and that only the owner can
  agree; a reader that doesn't know a declared feature still refuses it
  as newer.
- `ledger-store` `tests/format_upgrade.rs`: new books declare the format
  as they are created; older books open without a byte changing, a change
  needing format 2 (settings, a convention, an open item) is refused
  journaling nothing while a change needing nothing new is made, the
  upgrade is one line with the whole format, again nothing, the figures
  unchanged; every old-books fixture (30) upgrades, verifies as it did and
  replays to its expected.json in the writer, reopened, and the viewer; a
  declared newer feature is still refused as newer. `tests/settings.rs`
  (`a_change_needs_journal_format_2`, the lazy declaration it replaces),
  `tests/root.rs` (an adoption's copy moves to this version's format; the
  source keeps its own), `tests/format.rs` (its books are format 1, as
  before the gate).
- `ledger-store` `tests/schema_files.rs` (each projection schema in a file
  of its own, the lead's decision of 2026-10-21): a P2-shaped books dir
  (`tests/fixtures/p2-books`, its `wanderbooks.db` at schema 12, written by
  `write_the_p2_fixture` while this code's schema was P2's) used as it is
  at its schema and left byte for byte, and whole, past it; a legacy file
  one schema older than this version's, on every version, left byte for
  byte and whole for its schema while this version's is built from the
  journal and kept up, the report and the viewer naming the one in use; a
  newer schema's file, under its own name or the legacy one, left alone,
  never refused; this version's own damaged (not a database, or holding
  another schema) kept aside and rebuilt, a damaged legacy one left; new
  books' file named for its schema. Checked by breaking it (the legacy
  file always taken, the schema check dropped): three tests fail. The
  store's other tests use `db_file()`, this version's file.
- `ledger-store` `tests/backup.rs`: `the_local_backup_proves_to_hold_the_book_as_it_is_keys_and_all`
  (a changed or extra key, a changed vault record, books that moved on:
  each refused; the scratch folder always removed).
- `ledger-mcp` `local.rs`: `format_upgrade_waits_for_consent` (listed as
  waiting; no passphrase set, a wrong one or none refused before anything
  is done, no backup, no line, still served; with it, the backup is the
  local backup's latest, holding the journal as it was and the key; one
  line, the whole format; on the backup record; again, nothing; new books
  wait for nothing, and asking for their upgrade makes not even a local
  backup), `no_upgrade_without_a_backup` (a backup refused: nothing
  upgraded, still waiting, recorded) and
  `no_upgrade_unless_the_backup_is_proven` (a local backup with a piece
  damaged proves nothing whole: nothing upgraded, recorded; put right, the
  backup, which already holds the books, is proven and the upgrade made). Each checked by breaking the code it guards (the
  proof skipped, the made-is-proven check dropped, the early return for
  books that wait for nothing removed): the test fails, then passes once
  restored.
- `ledger-cli` `tests/format_upgrade.rs` (the plan's
  `format_upgrade_waits_for_consent`, from end to end through the one
  executable): a command not at a terminal says the books wait; `books
  list` and `doctor` say so; `books.start` names it and puts the handbook's
  format-upgrade section first; `books.set_setting` refused with the
  guard, journaling nothing, while adding an account works; no tool's name
  could consent, and no call moved the format; `books upgrade` refused off
  a terminal; the lease intent with a wrong passphrase refused; at a
  terminal an empty passphrase declines, and `books list` asks at each of
  two opens, while one whose output goes to a file only notes it on the
  terminal and asks nothing, its output its own; with the passphrase, the
  backup (journal as it was, the key)
  then one line, the agent's same session then sets the setting and
  verifies; asked again, nothing.
- `ledger-gui` `tests/format_upgrade.rs`: the dialog at open and at the
  next open, "Not now" leaving the standing notice (whose button, and the
  Books menu, ask again), the viewer writing nothing; nothing sent without
  a passphrase, the one typed handed to the owner as typed, a refusal said
  in the dialog, which stays, the right one closing it; books in this
  version's format and older books dirs never asked; an upgrade whose
  worker dies without an answer is said in the dialog, which can then be
  closed (never left at work, holding the window). Screenshots looked
  at (`SHOT_DIR=... cargo test -p ledger-gui --test format_upgrade
  screenshots`): the dialog over the overview, at work, refused, the
  notice, the menu item, done.
- Unit tests in `admin.rs` (the passphrase never in Debug; the request's
  shape), `ledger-host` `lease.rs` (`a_consent_never_shows_its_passphrase`:
  the lease intent's Debug, and the line's, name no passphrase), and
  `owner_menu.rs`'s fake owner takes the new call.

**For P12:** `ledger-store` `format.rs` (`current`, `upgrade_to`, `adds`,
`require_format`, `require_feature`), `store.rs` (`create_in_format`,
`ensure_format`, `ensure_feature`, `upgrade_format`), `root.rs`
(adoption's upgrade and its verify), `backup/read.rs` (`prove_local`); `ledger-mcp` `backup.rs` (`upgrade_format`,
`UpgradeFailed::parts`), `local.rs` (`upgrade_format`, the List's
`format_upgrade`, `waiting`), `server.rs` (`with_store_mut`),
`tools/kept.rs` (the first next step, `format_upgrade`), `admin.rs`;
`ledger-host` `host.rs` (`consent`, `consented`), `commands.rs`
(`consent_now`, `upgrade_format`, `offer_upgrades`, `offer_upgrade`,
`upgrade`, `book_line`, `upgraded_lines`, `upgrade_explained`,
`ASKED_UPGRADES`). None run.
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P3: asset basis and tax-basis capital (2026-10-20)

Defect 13 (assets: posted vs scheduled, the in-service and acquired dates,
the contributed property's bases) and D-41's K-1 worksheet on the tax
basis. Mutation runs wait for P12 (D-33); none was run.

- **Named regressions** (the brief's reproductions, anonymized):
  `list_assets_book_value_is_what_the_books_carry` and
  `a_reversed_run_is_not_posted` (`ledger-cli/tests/spec_assets.rs`),
  `an_asset_bought_before_it_is_in_service_is_on_the_register_from_acquisition`,
  `personal_use_contribution_keeps_its_723_basis_apart_from_depreciable_basis`,
  `built_in_gain_is_fixed_at_contribution_not_book_cost`
  (`ledger-core/tests/spec_asset_basis.rs`, which replaces
  `spec_tax_basis.rs`). Each is also a bookspec example
  (`bookspec/examples/assets-*.toml`).
- **ledger-core:** `spec_asset_basis.rs` (every `AssetBasis::check`
  refusal and its replay pairs, the figure table for each rule, legacy
  records giving the figures they gave, the four-contributed-devices
  shape, the acquired date from the link and its refusals, the disposal
  floor, `accumulated_posted` and its edges: a run dated after `as_of`, a
  reversal dated after it, a reversal dated before its run, a reinstated
  run, disposal on and after `as_of`, `check_depreciation_run` and
  `record_depreciation_run`); `tax_capital.rs` (tax-basis capital per
  member with a cash contribution, a contribution of property, a
  distribution and a year of depreciation; next year's beginning; cash-only
  books, whose tax income is still the return's; property without a basis;
  property distributed; the roll-forward and reconciliation over spans;
  and, from the P3 review, four devices and a prepaid plan by hand (two
  worth less than basis, one more, one equal; the plan at book with its
  note; the gain property's disposal flagged with its built-in gain),
  property subject to a liability (negative tax property), and three
  members with unequal shares, one contributing nothing; and, from the
  owner's ask of 2026-10-22 (BS-partner-4 with D-38), three odd-cent devices
  contributed 50/50 whose built-in loss runs cumulatively, a cent apart
  for the year and from June on a beginning carried from January
  (`tied_odd_cents_of_property_basis_run_cumulatively`; it fails with
  the per-entry split, 665.86 / 665.83), and the law
  `a_running_split_never_drifts_a_cent` (5,000 cases, up to four
  members, two dozen splits each with its own weights, small ratios
  scaled by a cent amount up to ten million, wholes to ten billion
  either sign, a third of them a few cents so the running whole often
  returns to zero: each split sums to its whole, the running totals to
  everything split, each member's running total is the
  largest-remainder rounding of the exact running totals, ties to the
  first, so never a cent from exact, checked in integers, and the run
  with every whole negated gives every part negated; it found the
  Decimal thirds case `RunningSplit` now takes to ten places, kept as a
  regression and as the unit test `thirds_summed_are_the_cents_they_are`;
  with ties given to the later member it fails on the rounding, and
  with a zero running whole rounded as a gain it fails on the mirror);
  from the P4 review (2026-10-22), three worksheet tests:
  `a_member_outside_an_entry_never_takes_its_cents` (three members, a
  later entry by two of them: the third's line is nothing at all, and
  each year's built-in shares and tax property sum to its entries'; it
  fails with one count for all members, the first cut, which gave the
  third −0.01 of tax property), `an_entrys_odd_cent_is_the_same_in_every_span`
  (a reversed contribution across the span's start: the desk's cent is
  the same from January, June, August and October; it fails with the
  count carried span by span, and with the reversal not taken back
  out), and `the_split_runs_in_date_order` (a 2027 entry posted before a
  2026 one: next year's beginning is this year's ending; it fails with
  the count in posting order); the unit tests in `src/tax_capital.rs`
  (one split, tied cents alternating, a member outside a split trued
  up, a loss mirroring a gain at a running whole of zero, a split taken
  back out);
  `spec_asset_basis.rs` `a_duplicated_run_line_is_carried_once`; `properties.rs`
  `prop_basis_figures_laws` (5,000 cases); `kernel_bridge/`
  `basis_figures_agree`; Kani `basis_figures_laws` (`src/proofs/`, 83
  checks, its cover satisfied); `spec_asset_tags.rs` (the register's
  posted and scheduled figures, runs recorded as a store records them).
- **ledger-store:** `asset_tags.rs` (`asset.basis_set` journaled under the
  feature `asset_basis` (new books declare it as they are created),
  replayed, reloaded from the database and rebuilt, and in the viewer; a
  line whose figures disagree with today's formula still replays; an
  unknown rule or method is newer, a malformed figure corrupt; pre-P3
  `asset.tax_basis_set` lines give the figures they gave; P2's v12
  database left as it is while this version builds its v14 file, runs
  keyed by entry (`a_p2_database_is_left_and_this_versions_built_from_the_journal`);
  a v13 file as it shipped before the basis columns left too and v14
  built (`a_v13_file_built_before_the_basis_columns_is_left_and_rebuilt`;
  `schema_files.rs` `a_shipped_migration_never_changes`);
  v9 and v10 databases under this version's name rebuilt). The old books
  (`books_an_earlier_version_wrote_open_to_its_figures`) open to exactly
  their figures.
- **ledger-cli:** `spec_assets.rs` (the aliases `purchase_date`,
  `in_service`, `tax_basis_rule`, `contributor_basis` and the old rule
  names, noted, and refused when they disagree; the acquired date from the
  acquisition entry; a value at contribution required; every refusal
  changing nothing; list_assets as of a date, disposed and not yet
  acquired; the register export's columns and totals).
- **ledger-package:** `package.rs`
  `the_k1_worksheet_reports_tax_basis_capital` (the CSV line by line).
- **bookspec:** the one loader (`ledger-core/tests/bookspec/`) runs the
  assets' examples in the shared shape: `setup.assets` with `acquired_by`
  and `basis`, a `[[changes]]` `correct_asset`, and the queries
  `register_row`, `register_totals`, `asset_basis`, `k1_tax_basis` and
  `k1_reconciliation` (keyed `"<member>.<line>"`, beside `k1`'s book
  figures); refused: a register row before the asset was acquired
  (`a_register_row_before_the_asset_was_acquired_is_refused`), an
  `acquired_by` naming an event with no entry
  (`an_asset_acquired_by_an_event_with_no_entry_is_refused`), a figure for
  a tax line the books can't know (`a_tax_line_the_books_cant_know_is_open`)
  and a member's reconciliation leaving a cause out
  (`a_members_reconciliation_shows_every_cause`).
- **ledger-import:** `asset_register.rs` (`pdf_shows_723_and_depreciable_basis`
  and the other PDF checks) and `spec_import.rs` (XLSX columns, totals,
  reconciliation and notes).
- **ledger-gui:** `tests/assets.rs` (`basis_figures_are_ledger_cores`,
  `journal_text_names_each_basis_figure`, the "Confirm its value" and
  "Choose a §704(c) method" items); `pages/assets.rs`
  (`an_assets_page_shows_its_own_book_value`: cost less posted, the
  schedule beside it); `pages/reports.rs`
  (`asset_register_report_carries_tax_basis`).

**For P12 (mutation targets):** `kernel::basis_figures` (min for max, the
sign of the gain, purchase to a contribution); `Ledger::accumulated_posted`
and `assets::run_chain_entries` (`<=` for `<` on the entry and reversal
dates, the disposed → 0 branch, the alternating sign); `live_depreciation_run`'s
reversal test; `check_depreciation_run`'s arms; the register filter
`acquired <= as_of` and `asset_acquired_date`'s min; `AssetBasis::check`,
`check_journaled` and `check_legacy_journaled` arms; the acquisition and
in-service date refusals; the disposal floor; the MCP `aliased` logic
(both given and differing); `asset_basis_from_journal` (newer vs corrupt);
the projection loader's two key sets; `tax_capital::RunningSplit` (the
sign, its zero case, the snap to ten places, `unsplit`),
`tax_capital::entry_parts` (the member set, the date order, the
reversal's take-back) and
`entry_property` (the mismatch branch, the unknown sum), the open-item
conditions (`in_service`, the disposal window), and the reconciliation's
signs.
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P3: the seams between the pieces (2026-10-21)

One year of fictional books for a two-member LLC, built through the real
`Store` (`ledger-package/tests/seams/books.rs`: cash and property
contributions, member-paid expenses through Due to Members and their
reimbursement, card purchases and payments, a daily prepaid, a 1099
contractor paid by check, card and a member's check whose status changes
mid-year, a refund, a loan, depreciation with a run reversed and caught
up, a disposal that credits back part of a month's run, a distribution
declared then paid, monthly closes with odd cents), checked on June 30,
September 15 and December 31: the same fact from two pieces agrees, or
bookspec's rules / `docs/spec/claims/` say why not. Mutation runs wait for P12 (D-33).

- **Engine** (`ledger-package/tests/p3_seams.rs`):
  `the_members_figures_agree_on_every_date` (members' equity, the K-1
  worksheet, party totals on both bases, the cash flow's contributions,
  advances and distributions, BS-partner-3 statements 6 and 10),
  `a_distribution_declared_then_paid_is_financing_when_paid`,
  `the_1099_worksheet_ties_to_party_totals_and_the_ledger` (BS-partner-3 statement 11,
  BS-1099-1), `depreciation_is_one_figure_everywhere` (the P&L, the cash flow
  add-back, the tax-basis K-1's open item, the IIF, the register posted
  and scheduled, the balance sheet), `every_statement_foots_on_every_date`,
  `the_cpa_package_as_of_each_date_is_the_tools_figures` (BS-statement-4).
- **Viewer** (`ledger-gui/tests/p3_seams.rs`): its capital statements,
  party money, cash flow, register and 1099 worksheet, read from the
  books' folder and settings file as it opens them, are the engine's.
- **Tools** (`ledger-cli/tests/p3_seams.rs`, the books adopted into a
  data root and served by a real books server): `books.cash_flow` line by line, `books.profit_and_loss`,
  `books.export` members_equity and iif, `books.list_assets`,
  `books.vendor_1099` through each date, `books.party` on both bases.
- **Found and fixed** (each test fails before its fix): a distribution
  declared to a payable and paid later read as cash paid to suppliers
  (BS-statement-3 statement 3; `a_distribution_declared_then_paid_is_a_distribution_paid`
  in `ledger-core/tests/spec_cash_flow.rs`, with the property
  `prop_cf_financing_is_equity_plus_designated_debt`'s model extended);
  a disposal's depreciation credit-back was in the cash flow's gain or
  loss, not its depreciation (BS-statement-3 statement 13;
  `a_disposals_depreciation_credit_back_is_depreciation`), and the
  tax-basis K-1's book depreciation left it out (BS-partner-4); `books.list_assets`
  as of a day said "disposed" for a later disposal (BS-asset-1 statement 30).

## P3: the surface review (2026-10-21)

The agent's surface, the docs and the whole proof run, on `main` with all
of P3 landed (first `2f999c6`, then rebased onto `2c5b5a7` with the
seams, asset basis and data safety reviews, and checked again). No
mutation run (D-33). What was run, in this
order, each alone (under `taskset -c 4-15`, four build jobs, on a laptop
other work kept at a load average near 30): `just check` (clean, before
and after the fixes); `just prove` as it stood (it ran past its
30-minute cap at four jobs, 52 of 53 harnesses verified: see
docs/verification.md, "Running it"); `just prove` and `just prove-slow`
after the split, until both passed; the viewer's screenshots on the demo
books; the privacy sweep below.

| What | Where | Oracle |
|---|---|---|
| Every tool the server has is documented in `docs/mcp-interface.md`, and every tool the doc documents exists (115; `books.access_log` had no entry) | `ledger-mcp` `server.rs` `every_tool_is_documented_and_every_documented_tool_exists` (with a check of its own reader) | the doc, read tool by tool against the code |
| The reversal's cash flow mirror at three lines, in two halves: a reversal's movements are its original's negated, and `kernel::flows_of` is odd; end to end at two lines | Kani `entry_movements_of_a_reversal_mirror`, `flows_of_mirrors`, `entry_flows_of_a_reversal_mirror` (`kernel::entry_flows` split into `entry_movements` and `flows_of`, behavior unchanged: every cash flow test, bridge and property passes) | docs/verification.md law 10; Lean `flows_reversal` |
| A closed-list value in a bookspec example (a 1099 form, a payment method's kind, a reason kind, a party totals basis) is spelled exactly as the README spells it; a K-1 query needs `cash_accounts` | `ledger-core` `tests/bookspec/` `a_form_in_another_case_is_refused`, `a_payment_method_kind_in_another_case_is_refused`, `a_reason_kind_in_another_case_is_refused`; `check_k1` | bookspec/README.md |
| Every Kani harness in `src/proofs/` runs in exactly one of `just prove` and `just prove-slow`, each run's count is checked, and a slow-list name that isn't a harness fails | `justfile` `_kani` | docs/verification.md, "Running it" |

**Docs corrected** (each against the code): `docs/mcp-interface.md`, about
60 fixes (parameter names: `search_entries`' `account_id`, `link_receipt`'s
`attachment_id`; outputs: `books.chart`, `books.digest`, `get_receipt`,
`run_recurring`, `label_asset`, `asset_schedule`, `dispose_asset`,
`import_bank_csv`; refusals: `reverse_entry`'s date rule,
`create_schedule`, `renumber_account`, `register_asset`, `correct_asset`,
`set_vendor_1099`, `set_entry_party`, `withdraw_attachment`; the
idempotent list (ten, not seven), the handbook's section list,
`books.start`'s next steps, the receipt policy's keys, the export reports
and formats, the CPA package's files, the close's targets, stale "out of
scope" text); tool and schema text in `server.rs` and `types.rs` where it
said the same wrong things; rules.md cross-references (eight wrong B-rule
numbers in code, tests and one example); bookspec's README (what the
loader takes, the statuses defined) and thirteen examples' statuses (an
example whose figures follow an owner decision is CHOICE and cites it);
docs/verification.md (laws numbered 1 to 31, no gaps; every harness listed
with its law, recipe and time); `README.md`'s tool count.

**Privacy sweep** (after the rebase onto `2c5b5a7`). `scrubber.originals_left`
over every tracked file (626, binaries decoded too): none in any text
file or fixture (the P2 served-books fixture's journal, database and
vault included); the six Inter font files match only a descending digit
run in their TrueType bytecode, a placeholder number the scrub's map also
holds, not a TIN from the books. The first company's people, places and bank, by name
(case-insensitive, LICENSE files aside): none. The eighteen figures from
its books, with and without thousands separators: none.

**The viewer** (the demo books, `cargo test -p ledger-gui --features gpui-tests --test screens`,
every page; PNGs kept outside the repo): the figures tie across pages.
Fixed: a report's notes were drawn on one line and cut (the fixed asset
register's explanation of its tax columns ended mid-word); they wrap over
the table's width now. The Accounts page listed each type's accounts in
the order they were added; it lists them by code, as the reports do.

**For P12 (mutation targets, none run):** `kernel::entry_movements` and
`kernel::flows_of` (the split of `entry_flows`; the same mutants as
before); the bookspec loader's exact-spelling filters and `check_k1`'s
`cash_accounts` check; `documented_tools` (its own sample checks it).
The earlier P3 sections' lists stand (one name corrected:
`Ledger::depreciation_runs`, which was `depreciation_runs_ever`).
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P3: projects (2026-10-21)

The owner's ask: "a Projects page that treats a class as a project ...
Projects are entities too", a company rule to link things to projects
(the convention `link-to-projects`), and the sidebar's links drawn under
the status box in a short window (BS-statement-5). Mutation runs wait for
P12 (D-33); none was run.

- **ledger-core:** `tests/spec_projects.rs`
  (`project_facts_default_for_a_bare_class`,
  `set_project_checks_every_field`,
  `set_project_renames_the_class_and_moves_no_figure`,
  `add_class_refuses_a_duplicate_name`,
  `replay_set_project_takes_what_the_text_rules_would_refuse`,
  `project_figures_are_its_tagged_lines`,
  `project_to_date_ignores_the_start_and_the_projects_dates`,
  `a_tagged_balance_sheet_line_counts_nothing`,
  `closing_entries_are_left_out_of_project_figures`,
  `a_reversal_nets_a_project_to_zero`,
  `unrecovered_cost_only_for_on_spec_and_never_negative`,
  `projects_of_party_lists_them_by_name`,
  `check_decision_refuses_an_unknown_or_repeated_project`,
  `differs_from_names_projects`,
  `names_compare_one_way_for_the_duplicate_check_and_the_lookup`,
  `old_books_duplicates_resolve_to_the_lowest_id_and_change_freely`,
  `an_unchanged_name_is_kept_exactly_and_not_checked_again`,
  `a_name_of_digits_only_is_refused`,
  `a_link_is_read_as_a_web_address_for_a_full_tin`); `properties.rs`
  `prop_project_nets_partition_the_pnl` (random tags on both lines of
  random entries, a random period: the projects plus the untagged lines
  are the P&L, and each project's months sum to its period) and
  `prop_project_entries_sum_to_the_net_to_date` (project_entries' own
  signs: the posted entries' project amounts are the net to date, with
  refunds, reimbursements, tagged cash lines and drafts beside them);
  Kani `unrecovered_cost_laws` (`src/proofs/`, docs/verification.md law
  32, run by `just prove`: never above
  max(expenses, 0) when revenue isn't negative; the earlier "never above
  expenses" fails it, checked).
- **ledger-store:** `tests/projects.rs`
  (`add_project_journals_class_added_then_project_set`,
  `a_name_only_project_journals_class_added_alone`,
  `project_writes_wait_for_the_upgrade_and_journal_nothing`,
  `update_with_nothing_new_journals_nothing`,
  `project_set_replays_verifies_and_reloads`,
  `an_unknown_status_or_kind_is_newer_a_malformed_record_corrupt`,
  `a_decision_without_projects_writes_the_bytes_it_always_did`,
  `attachments_link_to_a_project_and_unlink`,
  `old_books_open_to_their_figures_with_projects_known` (each fixture's
  report snapshot and verify against its expected.json),
  `format_2_books_without_the_feature_wait_for_it_alone` (the live
  books after install: format 2, every earlier feature, not `projects`),
  `old_books_with_a_duplicate_name_change_either_project`,
  `a_fact_only_change_never_renames_an_untrimmed_old_name`, and the proptest
  `prop_project_set_round_trips`); `tests/format.rs`
  `p3_features_wait_for_the_upgrade_and_are_declared_once` gains
  `projects` and a `project.set`.
- **ledger-cli:** `tests/spec_projects.rs`
  (`add_project_then_project_returns_its_facts_and_figures`,
  `a_name_only_project_journals_only_class_added`,
  `update_project_checks_every_field_before_writing`,
  `update_project_with_nothing_new_journals_nothing`,
  `project_figures_match_profit_and_loss_by_class`,
  `project_to_date_counts_lines_before_the_period`,
  `on_spec_project_shows_unrecovered_cost_and_others_null`,
  `project_lists_entries_documents_decisions_and_party`,
  `link_attachment_to_a_project_by_name_and_id`,
  `file_document_with_a_bad_project_files_nothing`,
  `record_decision_names_projects_and_decisions_filter_by_project`,
  `party_lists_its_projects`, `start_lists_active_and_paused_projects`,
  `show_project_sends_its_target`,
  `project_writes_wait_for_the_format_upgrade`,
  `add_line_notes_a_finished_project`,
  `record_payout_notes_a_finished_project`,
  `a_name_resolves_as_the_duplicate_check_compares`,
  `old_books_duplicates_take_fact_only_changes`,
  `a_digit_name_that_shadows_an_id_says_what_to_pass`); `hostile_args.rs`
  `a_project_over_the_whole_calendar_answers_quickly` and
  `books.projects` among the read-only calls; `spec_vault.rs`'s idempotent
  list gains `books.update_project`; the unit tables (`annotations_complete`,
  scopes' table) list 119 tools, `period_tools_describe_the_one_default`
  checks the period tools' wording, and `mcp_journeys.rs`'s `tools/list`
  shows 116; `every_tool_is_documented_and_every_documented_tool_exists`
  holds with the four new tools (on the rebase onto the surface review it
  caught `books.list_classes` written mid-line and a `books.set_line_class`
  the doc named, which is no tool). `ledger-store` `tests/format.rs`
  `the_replay_fuzzer_writes_every_event_type` caught `project.set`
  missing from `fuzz_store_replay`'s types; it and the project fields are
  in them now.
- **ledger-gui:** `tests/projects.rs`
  (`projects_page_lists_every_project_alphabetically`,
  `project_figures_are_ledger_cores`, `unrecovered_cost_shows_only_on_spec`,
  `a_project_row_opens_the_project`, `an_entry_row_opens_the_entry`,
  `a_document_opens_the_document`, `the_party_link_opens_the_party`,
  `profit_by_project_bar_opens_the_project`,
  `party_page_lists_its_projects`, `entry_line_project_opens_the_project`,
  `journal_describes_project_set`, `show_project_target_opens_its_page`,
  `a_long_link_stays_in_its_card` (200 characters, 1440 and 900 wide),
  `a_long_name_keeps_the_page_in_the_window` (with spaces and without),
  `a_long_party_name_keeps_to_its_card`,
  `a_month_bar_opens_nothing_and_margin_keeps_one_place`,
  `an_entry_without_receipts_says_nothing_of_them`; with `SHOT_DIR` set
  the edge pages are saved as PNGs); `charts.rs`
  `a_crowded_chart_keeps_its_years` and
  `a_view_only_chart_shows_figures_and_takes_no_click`;
  `old_books.rs` `old_books_classes_read_as_projects` and every project
  page over the old books; `read_only.rs` renders the Projects list and
  every project page over read-only books (what the brief called
  `visiting_project_pages_changes_nothing`); `breadcrumbs.rs` a project's
  crumbs. The sidebar: `edges.rs`
  `sidebar_links_never_draw_under_the_status_box` (1440x500, scrolled to
  the end: Journal ends above the status box),
  `rail_links_never_draw_under_its_footer` (900x420) and
  `a_normal_window_shows_every_link_unscrolled` (1440x920); both short
  ones fail on the code before the fix (checked by putting it back);
  `a_very_short_window_keeps_one_link` (1440x220, 900x200: a link stays
  whole above the footer, which gives way off the bottom). The
  sidebar links, painted table rows and bars now carry accessible names,
  which the tests find them by. Shots before and after:
  `~/.cache/wanderbooks/shots-p3-projects/` (`before-*`, `after-*`,
  `final-*`, and the project pages light, dark, 1100 and 900 wide).
- **bookspec:** `setup.projects`, a line's `project`, and the query
  `project`; examples `projects-net-is-its-tagged-lines` and
  `projects-on-spec-costs-are-expenses`; refused:
  `a_project_named_twice_is_refused`,
  `a_line_naming_an_unknown_project_is_refused`,
  `a_project_query_leaving_a_value_out_is_refused`.

**For P12 (mutation targets):** `check_set_project`'s arms (ended_on with
active/paused, `<` vs `<=` on the dates, the duplicate name's
self-exception, case folding) and `ProjectFacts::check` (the link limit,
whitespace, duplicates); `kernel::unrecovered_cost` (`max`, the sign);
`project_figures`' class filter, its 240-month window and the
closing-entry exclusion; `project_entries`' normal-side sign and the
balance-sheet zero; `project_set_of` (newer vs corrupt);
`Store::add_project`'s "facts beyond the default" test (one line vs two);
`set_project`'s unchanged short-cut; `subject_feature`; `check_link_to`'s
feature check; the decision `projects` omit-when-empty;
`late_tag_note`'s `is_over`; `remember_footer`'s threshold.
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P3: the project snapshot (2026-10-22)

The owner's ask: a "mini financial snapshot" of one project on its page,
overhead left out, so it shows at a glance whether the project is in the
black or the red, with charts (WB-statement-7: contribution before
overhead, revenue less every traced cost, a segment margin in Garrison's
sense; a presentation choice, not GAAP). Every figure is ledger-core's:
`ProjectToDate::{net, margin_pct, any_tagged, revenue_by_account,
expenses_by_account, revenue_lines, expenses_lines}`,
`ProjectFigures::{months_net_to_date, period_margin_pct, period_lines}`
and `contribution_margin_pct`, which `books.project` and
`books.projects` now return too (`margin_pct`, `to_date.by_account`,
`by_month[].net_to_date`). No mutation run (P12, D-33; none on the GUI);
each test below was checked by breaking what it guards and watching it
fail.

- **ledger-core:** `tests/spec_projects.rs`
  `contribution_margin_is_one_place_and_none_without_revenue` (64.0,
  100.0, -150.0, half to even at 1.25 and 1.35, none at zero or negative
  revenue, none, not a panic, on overflow),
  `months_net_to_date_runs_from_before_the_months` (opens on last year's
  deposit; a reimbursement above its cost leaves the expense below zero;
  no entries: every month zero, no margin),
  `a_reversal_nets_a_project_to_zero` (no account left, two lines
  counted: tagged, breaking even; a period before both counts none) and
  `closing_entries_are_left_out_of_project_figures` (a close's lines
  aren't counted); `properties.rs`
  `prop_project_contribution_is_the_net_to_date` (random tags, sides,
  refunds and reimbursements over two expense accounts and a random
  period: the accounts sum to the totals, the contribution is revenue
  less expenses, each month's net to date is `project_to_date` through
  its end and the last is the net to date, the counted lines are the
  tagged revenue and expense lines to date and in the period, a margin
  exists exactly when revenue is above zero and has the contribution's
  sign, and `project_figures`' to-date is `project_to_date`'s).
  `project_figures` takes the net before its first month from to date
  less the months (one scan fewer); the proptest pins it.
- **ledger-cli:** `tests/spec_projects.rs`
  `project_snapshot_margin_by_account_and_running_net` (the period's and
  to date's margin_pct, to_date.by_account, the 12 months' net_to_date
  opening on the December deposit and ending on to_date.net, a loss's
  negative margin, null without revenue, a project with nothing tagged
  still carrying `to_date.by_account: []`, and books.projects carrying
  the margin but not the accounts). `books.project`'s description stays
  under 700 characters (`tool_descriptions_fit_700_characters`).
- **viewer and server on one book:** ledger-cli
  `tests/projects_parity.rs`
  `a_projects_snapshot_is_the_same_in_the_viewer_and_from_the_server`
  (the books server's `books.project` against the viewer's
  `page_figures` and `Snap` on the same books: to date's revenue,
  expenses, net, margin_pct, unrecovered cost and by_account, every
  month's figures and net_to_date over the chart's span, and the fiscal
  year's; with a refund, a reversal and overhead; gui builds only).
- **ledger-gui:** `tests/projects.rs`
  `a_profitable_projects_snapshot_is_ledger_cores` (and the Contribution
  tile's hover note is `CONTRIBUTION_NOTE`),
  `a_loss_making_project_is_in_the_red` (costs largest first: the
  higher-coded account is the larger),
  `an_on_spec_projects_snapshot_has_its_unrecovered_cost` (each tile's
  own value, read under its label, equal to `Snap::to_date` of
  `project_to_date`, the pill, the margin shown only with revenue,
  overhead never counted),
  `no_revenue_means_no_margin`,
  `a_project_with_no_entries_has_nothing_tagged_yet`,
  `a_cost_repaid_exactly_breaks_even` (no account left: break-even, not
  "nothing tagged", on the page and the list),
  `a_reimbursement_above_its_cost_leaves_costs_below_zero`,
  `a_project_started_this_month_charts_one_month`,
  `the_chart_runs_from_the_start_or_first_entry_and_caps` (the earlier of
  start and first entry, a start after today, 24 months at most),
  `the_running_net_is_each_months_net_to_date` (sweeping the pointer over
  the bars and over the net's own strip shows each month's
  `months_net_to_date`, in order),
  `the_fiscal_year_switch_shows_the_default_period` (BS-period-3's omitted dates,
  as `books.project`, with fiscal-year costs unlike to date's; the pill
  stays to date; switching writes nothing to the journal),
  `a_fiscal_year_with_nothing_says_so`,
  `the_list_cues_in_the_black_and_in_the_red` (each net painted in its
  cue's color, never the names', still alphabetical), and the proptest
  `prop_snapshot_contribution_is_the_net_to_date` (reversals too: a
  reversed tagged line is tagged and breaks even); the earlier tests take
  the new labels (Revenue, Contribution, Contribution margin). With
  `SHOT_DIR` set each snapshot case is saved as a PNG; run them one at a
  time then (`SHOT_DIR=... cargo test -p ledger-gui --test projects --
  --test-threads 1`: rendering from tests run in parallel crashed with
  SIGSEGV, 2026-10-22; without `SHOT_DIR` nothing renders and they run
  side by side). `screens.rs` gains `project-templates`
  (the demo's profitable project). Shots:
  `~/.cache/wanderbooks/shots-p3-snapshot/` (`light/`, `dark/`, `w900/`,
  `tests/`).
- **Every test honors TMPDIR.** `.cargo/config.toml` forced `[env]
  TMPDIR = "/tmp"` for every cargo-run test (for `just mutants*`' speed),
  so a TMPDIR set to keep tests off a small RAM /tmp was overridden;
  it is gone. Every test makes its dirs with `std::env::temp_dir()` or
  `tempfile` (both TMPDIR), and the binaries tests spawn with a cleared
  environment write no temp files. A socket under a long TMPDIR is longer
  than a socket address holds: every test connects through
  `ledger_store::root::SocketPath`, as the servers bind (`raw_admin` in
  `local_server.rs` didn't, and failed with TMPDIR under
  `~/.cache/wanderbooks/p3-snapshot-tmp`). ledger-gui's `exports.rs`
  downloads folder, shared by its tests, is removed as the binary exits
  (`atexit`; `wb-*`, so `sweep-test-tmp` catches a killed run). Checked
  by running `just check` with TMPDIR under `~/.cache/wanderbooks` and
  finding no new test dir in /tmp. Mutation runs (`just mutants*`) now
  put test books under that TMPDIR too, on disk: slower per mutant than
  /tmp was; none is running (P12 paused).

**For P12 (mutation targets):** `contribution_margin_pct`'s `<=` and
rounding strategy; `project_figures`' opening net and running sum;
`profit_and_loss_counted`'s counts; `Standing::of`'s order.
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## Invoices and bills take a project (2026-10-22)

BS-statement-5 statement 6: each invoice and bill line takes an optional project
(`books.create_invoice` / `books.create_bill` `class`); the entry's revenue
or expense side is one line per project (`arap::document_parts`), the
receivable or payable and the payments untagged; journaled as the line's
`class_id` behind the new feature `document_line_projects` (BS-format-1).

- **ledger-core:** `tests/spec_document_projects.rs`
  (`an_invoices_revenue_is_one_line_per_project_and_the_receivable_none`,
  `a_bills_cost_is_one_line_per_project_and_the_payable_none`,
  `an_untagged_document_posts_as_before`,
  `a_line_naming_an_unknown_project_is_refused_whole`,
  `a_finished_project_still_takes_an_invoice`,
  `tags_move_only_the_project_figures` (twin books, tagged and not: the
  P&L, the 1099 worksheet and a party's activity identical; the projects
  with the untagged lines partition the P&L),
  `document_parts_refuse_past_exact_arithmetic`,
  `reversing_a_tagged_document_takes_its_projects_to_zero` (a partial
  payment moves no project figure; the reversal carries each line's
  project, so every project nets to zero), and the proptest
  `prop_document_parts_partition_the_total`); bookspec
  `projects-invoice-and-bill-lines-count-by-project` (the loader gains an
  `invoice` event and a document's `lines` with `project`; loader tests
  `a_document_line_naming_an_unknown_project_is_refused`,
  `a_document_with_an_amount_and_lines_is_refused`,
  `an_invoice_lines_project_is_what_the_project_counts`).
- **ledger-store:** `tests/document_projects.rs`
  (`a_tagged_invoice_journals_each_projects_line_and_replays`: the exact
  lines, then verify, reopen and the viewer's snapshot;
  `a_tagged_bill_tags_its_expense_lines_never_the_payable`;
  `an_untagged_document_journals_as_before`: no `class_id` anywhere;
  `a_document_naming_a_project_waits_for_the_feature`: books with
  `projects` but not this feature refuse, journaling nothing, not even
  the control accounts; `old_invoices_and_bills_replay_unchanged`: an
  earlier version's journal opens, verifies, writes nothing;
  `a_document_lines_class_id_that_isnt_an_id_is_corrupt`;
  `a_reversed_tagged_invoice_replays_with_its_projects_at_zero`: one
  `entry.reversed`, its replay tagged as live); `format.rs`
  `document_line_projects_is_its_own_feature`.
- **ledger-cli:** `tests/spec_projects.rs`
  (`invoice_and_bill_lines_count_toward_their_projects`: by name, id and
  any capitals; `books.get_entry`'s line `project` and `class_id`;
  payments untagged;
  `books.project`, `profit_and_loss_by_class`, `vendor_1099` and
  `books.party` totals; `a_document_naming_an_unknown_project_is_refused_whole`,
  `a_document_for_a_finished_project_says_so`,
  `an_invoice_for_an_on_spec_project_asks_about_an_agreement` (an
  invoice's note, a bill's none),
  `books_without_the_feature_refuse_a_tagged_document` with the
  handbook's text both ways, by `books.handbook` and as the
  `books://handbook/projects` resource); `handbook.rs`
  `document_projects_follow_the_books_feature` (no sentence lets a shared
  cost be split on a document; the allocation convention only when
  `books.conventions` has one).
- **ledger-gui:** `tests/projects.rs`
  (`an_invoice_and_a_bill_show_each_lines_project`: each document line's
  project a link that opens it, untagged lines bare;
  `the_demos_client_work_counts_every_client_invoice`);
  `pages::entry::tests::a_tagged_line_keeps_its_amounts_in_their_column`
  (in a narrow pane a tagged line's name is cut to leave its tag room:
  looking at the demo's invoice page at 1,100 points found the tag pushing
  the credit column past the pane, a fault every tagged entry had);
  `tests/screens.rs` shoots an invoice's and a bill's page.
- **ledger-cli:** `tests/projects_parity.rs`
  (`invoiced_and_billed_project_figures_are_the_same_in_the_viewer_and_from_the_server`:
  made through the server's tools, read by both, the month lists the same
  length and not empty); `tests/format_upgrade.rs`
  `books_p2_served_cut_over_whole` refuses a tagged invoice and bill
  before consent and takes them after.
- **fuzz:** `fuzz_store_replay` can now declare features (this one
  among them), so a document line's `class_id` reaches replay under a
  declared format.

**Broken to confirm (each restored):** the core's revenue/expense line
left untagged (core 4 and store 3 tests fail); `document_parts` one part
per line (4 core, the proptest among them); the store's feature check
dropped (store gate test, MCP `books_without_the_feature_...`, CLI
`books_p2_served_cut_over_whole`); `document_line_json` without
`class_id` (3 store); `parse_document_lines` ignoring it (4 store, the
corrupt-id test among them); the `entry.line_class_set` not journaled (3
store, by verify); the MCP ignoring a line's `class` (4 MCP); no late-tag
notes (1 MCP); the handbook ungated (the handbook unit test and 1 MCP);
the handbook's rule without the owner's decision of D-43 (one project or
none a line, no percentage, a shared cost by the allocation convention:
the handbook unit test);
`books.get_entry` without `project` (2 MCP, the CLI parity test); the
viewer's document lines dropped, or their project not a link (the GUI
tests); no room kept back for the tag (the narrow-pane test); the demo's invoices untagged (the demo test); the bookspec loader
dropping a line's project (`every_bookspec_example_holds`). After
review: the projects handbook's old "split a shared cost across lines"
sentence restored, or the convention made unconditional (the handbook
unit test); no on-spec note, or one on a bill too (the on-spec MCP test);
the handbook resource served as if the feature were declared
(`books_without_the_feature_...`); `books.get_entry`'s `class_id`
dropped (`invoice_and_bill_lines_...`); the server's months cut short
(the parity test, which `zip` alone let pass); a reversal's line tags
dropped (the core and store reversal tests); the bookspec's Harbor made
on spec again (`every_bookspec_example_holds`). A separate
up-front unknown-class check in the core was removed: equivalent to
`set_line_class`'s own refusal inside `atomically`.

**For P12 (mutation targets):** `document_parts` (the first-appearance
order, the `contains` test); `add_document_parts`' tag index;
`ensure_document_lines`' `any`; `document_line_json`'s `if let`;
`parse_document_lines`' arms (null, absent, out of `u32`);
`document_notes`' dedup and its `invoice` flag; `on_spec_invoice_note`'s
kind test; `document_projects_rule`'s branch; the viewer's
`document_of` (invoice before bill).
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## After P3: the cutover review's open points 1 and 2 (2026-10-22)

The P3 cutover review's open points 1 (the IIF left CLASS empty) and 2
(a state filing fee read as cash paid to suppliers). Point 3 (ties in
the tax-basis member split) waits for the owner: nothing is posted
before the year-end close. No mutation run (D-33).

**Point 1, the IIF's classes** (BS-format-2 statements 27-33): `ledger-import`
`tests/spec_import.rs`
`iif_writes_each_lines_class_and_declares_the_classes_first` (the file
exact: the `!CLASS` list after the accounts, before `!TRNS`, every class
declared, each line's class in CLASS, empty where it has none; no list
without classes),
`iif_class_names_fit_quickbooks_and_every_change_is_listed` (a colon and
an accent, a name past 31 characters, two alike once cut, two alike
ignoring case, one another's tagged form, a padded name: each written
form exact, every change listed and said),
`iif_class_names_written_as_the_books_have_them_are_kept` (review of
the follow-ups, finding 4: "Café" beside "Cafe" and "Cafe (1)" is
tagged twice and the two own names kept; own names alike, or changed
names alike, each tagged once; with "Cafe (1) (1)" too, tagged a third
time; a name a tag can't change, cut and ending in its own id, stands
and the own name it meets is tagged),
`iif_refuses_an_undeclared_or_unfit_class`, and the property
`iif_class_names_never_clash` (256 cases of random and clashing names,
old books' duplicates included, "Café" and its twins among them; a name
written as the books have it, no other own name alike, is kept); `check_iif` now takes CLASS lines and
`check_iif_classes` checks every TRNS and SPL line's class. `ledger-package`
`tests/package.rs` `the_package_iif_carries_each_lines_project` (the
package's file, warnings and README) and the bookspec example
`iif-quickbooks-journal-file.toml`, now with two projects (one carried,
one only declared). Broken to confirm: writing CLASS empty again fails
the two exact-file tests, the package test and the bookspec example;
dropping the " (id)" tag fails the names test and the property;
tagging every name that meets (no yielding) fails the kept-names test
and the property. The property found (seed in
`spec_import.proptest-regressions`) that a cap of two tags made an own
name yield to a changed one ("Café" twice beside "Cafe (1)" and "Cafe (1)
(1)"); the cap is gone, a tag that changes nothing is skipped instead.

**Point 2, payments to governments** (BS-statement-3 statement 8): `ledger-core`
`tests/spec_cash_flow.rs` `a_payment_to_a_government_is_other_operating`
(a filing fee on an organization-costs account paid to a government
agency, and a penalty on supplies paid to a tax agency, are (g); the
same account paid to a lawyer, or with no payee named, stays (d); its
reversal next month keeps (g); a refund from the state stays (c)),
`a_government_payee_moves_a_fee_on_any_account` (a `taxes_licenses`
license with no party is still (g); a payment shared half and half
between a government and a printer is split, 50.00 (g) and 50.00 (d),
and named to the government alone is all (g)),
`a_shared_government_payment_splits_to_the_cent` (a third by percent of
100.01 is 33.34 (g) and 66.67 (d), shares by amount split as given, the
reversal mirrors to the cent), `a_payroll_remittance_to_a_tax_agency_stays_pay`
(withheld taxes remitted from a payable holding its payroll role, and pay
on a `salaries_wages` account, stay (d) with the tax agency named; the
employer's tax on its own expense account is (g)) and
`a_government_selling_services_is_a_supplier` (postage to a payee with
the vendor role stays (d); given `government_agency`, it reads (g), the
limit the handbook guards); from the P4 review (2026-10-22),
`a_reversal_takes_its_originals_payee` (a state's fee and its reversal
next month are (g) both; tagging the reversal tags the chain, so both
move to (d), and untagged both stay (d): the books keep a chain's
parties one, Ledger::set_entry_parties INVARIANT 5, so reading the
reversal's own parties instead of the chain root's is an equivalent
mutant) and `a_shared_government_payment_a_member_paid_splits_both_ways`
(a state-and-agent payment a member paid, 37.00 of 137.00 by amount and
a third of 100.01 by percent: each operating part carries its own
on_behalf, financing the whole; it fails with the on-behalf part left
unsplit); `src/cashflow.rs` `tests`
`a_government_part_rounds_half_to_even` and the proptest
`a_government_part_sums_and_mirrors` (the two parts sum to the payment,
the government's within half a cent of exact, a reversal mirrors);
the bookspec example `cash-flow.government-fees.toml`, every figure
derived by hand, including a shared annual-report payment, read through
the new `class.<a..g>` key (bookspec README). Broken to confirm: without
the payee check the five spec tests fail and the example; without the
split for mixed payees the two shared-payment tests and the example
(class.d -549.50) fail; without the payroll exclusion the payroll test
fails; rounding toward zero fails both `cashflow::tests`; without the
tax-category route `operating_classes_follow_asc_230_10_45_25`, the
second test and the example fail.

## One way to serve books (D-44, 2026-10-23)

The stdio server and its binary are gone, and with them the second
harness: every suite that drove it moved to
`crates/ledger-cli/tests/` and drives a real `wanderbooks server` on a
data root of its own, reached as an agent reaches it.

- **The harness** (`tests/common/mod.rs`, `mod common;` in each file):
  `Home` (a `wb-` temp home made by `wanderbooks setup --home`, its admin
  socket, tokens with every scope, `adopt`), `Server` (the server on that
  root with an empty environment but PATH, and HOME and XDG_CONFIG_HOME in
  the home; ended by its own PID), `Wire` (one MCP session, synchronous:
  a message POSTed to `/b/{book}/mcp` with the bearer token, session and
  protocol headers the bridge sends; `fetch` takes a handed file by its
  download and checks its size and SHA-256), `Books` and `Place` (a home,
  its server and the books `acme`; `Place` starts the server again on
  each start, as a new server process read the same books, and lets a
  test write books into the root before the first), the async rmcp
  `connect` and `call`, and `book_files` (the books' files but what every
  call writes by design: the access log, `ops/`, `local-backup/`,
  `exports/`, `uploads/`, SQLite's -wal and -shm). Settings a test gives
  as a settings file's text are set as an agent sets them: the changes
  `ledger_config::codec::import` reads from it, by `books.set_setting`.
- **Moved, every assertion kept:** `mcp_journeys.rs` (was
  `mcp_stdio.rs`), `spec_mcp.rs`, `spec_vault.rs`, `spec_kept.rs`,
  `spec_attachments.rs`, `spec_parties.rs`, `spec_projects.rs`,
  `spec_assets.rs`, `spec_party_totals.rs`, `spec_1099.rs`,
  `spec_tax_policy.rs`, `oracle_mcp.rs`, `hostile_args.rs`,
  `tin_files.rs`, `http_concurrency.rs`, `p3_seams.rs`, `startup.rs`;
  `projects_parity.rs` and `one_executable.rs` drive the server too.
  Files the books make are checked by their download; restarts are the
  server closed and started again on the same root; old books are put in
  the root (or adopted with their settings file, as the owner moves old
  books in); the JSON-RPC framing tests check the server's door (a 4xx,
  and any error it carries -32700 or -32600; an agent's malformed lines
  are the bridge's, `the_agents_input_is_read_message_by_message`).
- **Retargeted:** a held lock and newer books (`startup.rs`) are now a
  book the server reports not open, with why, on its route and in its
  list, while the others are served; a bad receipt threshold is refused
  as it is set (`inv5_bad_threshold_refused_when_set`); a changed and a
  lowered setting take effect on the next call
  (`a_changed_setting_is_read_on_the_next_call`,
  `a_lowered_threshold_is_enforced`); `get_receipt` above 256 KiB gives
  its download (`get_receipt_gives_bytes_up_to_256_kib_and_a_download_above`,
  since D-46 `get_receipt_hands_every_file_over_by_its_download`);
  an unknown tool is a protocol error (`jsonrpc_unknown_tool_is_a_protocol_error`,
  now true of the server itself).
- **Deleted, for what they tested is gone:** startup's
  `help_names_the_options`, `the_default_data_dir_is_under_home`,
  `the_import_root_flag_is_refused_as_unknown`,
  `the_settings_beside_the_books_are_read` and
  `the_cash_roles_beside_the_books_are_read` (the stdio binary's flags and
  its settings file; the rules stay covered by
  `mcp_receipts_always_required_when_threshold_is_zero` and
  `cash_flow_reads_its_account_roles_from_the_books_settings`);
  `a_restarted_server_waits_for_the_old_one_to_let_go` (its lock wait;
  the server's is `local_server.rs` `a_second_server_waits_for_the_first`);
  spec_vault's `a_key_file_inside_the_books_is_refused` and
  `books_in_git_must_ignore_the_vault` (a books dir's key and git; a book
  in the root keeps its own: `a_book_in_the_root_keeps_its_vault_and_key_inside_its_own_folder`);
  spec_kept's `an_import_that_reads_differently_is_refused`,
  `an_import_needs_the_vault_key_on_the_command_line` and the settings
  file's half of the others; spec_mcp's `a_broken_edit_keeps_the_last_good_settings`
  (a settings file's reload); `dev_stdio_is_the_books_server` (the
  command is gone, no name kept: it is an unknown mode, as any other
  word is); the unit tests of `wire.rs`, of
  `paths.rs` (the key-inside-the-books check's path resolution) and of
  the settings file's watching in `settings.rs`.
- **The owner's three decisions (2026-10-23).** (a) `books.import_settings`
  is gone: deleted spec_kept's import half of
  `books_keeping_their_settings_take_no_settings_file` (now: the tool is
  not listed, and a call to it is a protocol error), the import calls in
  spec_mcp's every-tool walk and spec_vault's idempotent list, and the
  scope rule's unit test of imports (`scopes.rs`); ledger-config's
  `load_missing_path_errors` and `load_matches_parse` (`load` is gone:
  adoption reads the file's text), `tests/effective_policy.rs` now on
  `config.json`'s text. `books.chart_template` gives its settings as
  changes, which `mcp_journeys.rs` sets by `books.set_setting`.
  (b) The viewer's loose-books-folder mode is gone: deleted `live.rs`
  `a_settings_file_made_later_is_followed` (replaced by
  `a_setting_changed_while_it_runs_is_followed`: a journaled change is
  followed, a file beside the books never read),
  `vault_key_flag.rs` `the_key_named_on_the_command_line_wins` (the file
  is `command_line.rs`: an unknown argument, and each gone flag, exits
  2), `tin_copy.rs` `a_key_inside_the_books_is_refused` (a book keeps its
  key inside its own folder), `old_books.rs`
  `books_that_keep_no_settings_read_their_file_only_outside_a_root` and
  `an_older_books_dirs_config_json_sets_its_receipt_rule` (now one test,
  `books_that_keep_no_settings_read_no_file_beside_them`), and
  `exports.rs` `the_menu_reads_an_older_books_dirs_settings_file` (now
  `the_menu_reads_the_books_own_settings`). The TIN tests open the
  vault where a book of the data root keeps it; `one_executable.rs`'s
  windowless viewer opens empty books in a root and home of its own. (c) `wanderbooks dev-stdio` has no
  stub: it is an unknown command.
- **Review of the move (2026-10-23).** The windowless viewer opened the
  demo, whose build alone took over its minute under load: it opens
  empty books in a data root of the test's own, with an empty
  environment but PATH and a temp HOME, as `ledger-gui`'s
  `command_line.rs` now runs too (neither can reach this account's
  books or preferences). `old_books_name_each_closes_rule_and_true_up_at_the_next_close`
  had lost the refusal it was written for: its books are now P1's
  journal in P2's format (declared offline, as P2's upgrade did), so
  the close names `members_cumulative` in its `format_upgrade_pending`
  refusal, and closes once the owner upgrades. `hostile_args.rs`'s old
  books take the fixture company's settings only where their format
  keeps settings: each change must be taken, or refused as
  `format_upgrade_pending` (all of them, then, and the books are served
  on the defaults), or, for the fiscal year, refused under periods
  already closed on the calendar year; any other answer fails when the
  books are first served. spec_vault's full-TIN scans
  skip only the bytes of the exports the test was handed (their
  records are scanned, and nothing else may be in `exports/`). The
  harness fails on a stream line or JSON body from the server that
  isn't JSON, instead of dropping it. `settings_live_in_the_books_and_the_ein_leaves_masked`
  reads the timezone and the new EIN back after its restart, and
  `inv5_bad_threshold_refused_when_set` compares the journal itself.
- **Unit tests** of the tools build their server the one way the books
  server does (`Served::open` on books in a data root of their own), with
  any settings they need journaled first as `books.set_setting` journals
  them (`Store::change_settings`), so no test-only serving mode or
  settings are left.
- **Time:** `just server-only` runs the one executable's own suites; the
  tool suites run once, in `check`. Mutation of `ledger-mcp` runs the
  ledger-cli suites too, without the viewer (`just mutants-mcp`).

## Files only by handle (D-46, 2026-10-23)

No file passes through an agent's context, in either direction: the
inline arguments are gone (`content_base64`, `sha256`, `csv_text`,
`w9_content_base64`, `w9_sha256`, the 256 KiB limit), and every file a
tool gave inline is handed over (`books.export` in every format,
`books.asset_labels`, `books.get_receipt` view `bytes`).

- **The harness** (`tests/common/mod.rs`, its INVARIANT 5): a test files
  a file as an agent does. `Wire::begin_and_send` calls
  `books.begin_upload` and PUTs the bytes to `/b/{book}/u/{upload}` with
  the session's token, as `wanderbooks upload` sends them (nothing sent
  when it names an `existing_attachment_id`); `Wire::upload` gives the
  `upload_id`; `upload_on` does the same for an rmcp session;
  `upload_args` and `answer_of` are its pieces; `Wire::fetch_text` reads a
  handed file as text. `backups.rs` and `open_while_held.rs` keep their
  own harnesses: `backups.rs`'s `Agent` uploads the same way, and
  `open_while_held.rs`'s bridge agent runs the very `wanderbooks upload`
  command books.begin_upload returns.
- **Migrated to uploads** (every assertion kept): every receipt, document,
  W-9 and CSV given inline in `mcp_journeys.rs`, `spec_mcp.rs` (its
  every-tool walk and the random walk, whose attach is now an upload, an
  upload there is none of, or the removed inline argument),
  `spec_vault.rs`, `spec_attachments.rs`, `spec_assets.rs`,
  `spec_projects.rs`, `spec_tax_policy.rs`, `oracle_mcp.rs`,
  `hostile_args.rs` (its fixture; the generator's file payloads now give
  begin_upload's sha256), `tin_files.rs`, `local_server.rs`,
  `backups.rs`, `http_concurrency.rs` and `open_while_held.rs`. A call
  refused after taking an upload leaves it for the next, so a refusal
  loop names one upload throughout (`tin_files.rs` keeps them by SHA-256,
  so its refusals never pile up past a token's 16 uploads). Bytes stored
  already are named by begin_upload, not uploaded again, so entries
  posted in a loop get receipts of their own bytes (`receipt {n}`), and
  `tin_files.rs`'s `accepted_everywhere` withdraws the copy filed the
  other way before filing the same bytes again; the refused-W-9 test
  withdraws the scan it filed before the W-9 marked it, then shows the
  bytes refused.
- **Migrated to downloads:** every read of an export's `content` or
  `content_encoding`, of the label sheet's `content_base64`, and of
  `get_receipt`'s `content_base64` or attachment-route `download`, now
  reads the handed file by its download (`Wire::fetch`, which checks its
  size and SHA-256): `mcp_journeys.rs`, `oracle_mcp.rs` (`export`,
  `export_text`), `spec_assets.rs`, `spec_tax_policy.rs`,
  `spec_party_totals.rs`, `p3_seams.rs`, `spec_vault.rs` (whose TIN scan
  now also scans the journal's two exports: six files),
  `local_server.rs` and `open_while_held.rs` (the saved copy of a
  receipt is the export's, under the receipt's name).
- **Rewritten, for what they tested changed:**
  `oracle_mcp.rs` `inline_bytes_come_with_their_own_sha256_or_as_an_upload`
  is `a_filing_tool_takes_its_file_only_as_an_upload` (no upload refused;
  each inline argument, alone or beside an upload, refused as unknown,
  pointing at books.begin_upload; begin_upload's naming of stored bytes
  kept); `inline_files_up_to_256_kib_are_accepted_and_no_more` is
  `files_past_the_old_inline_limit_go_by_upload_and_come_back_by_download`;
  `get_receipt_gives_bytes_up_to_256_kib_and_a_download_above` is
  `get_receipt_hands_every_file_over_by_its_download`;
  `local_server.rs` `bytes_given_inline_are_small_and_carry_their_hash` is
  `a_file_comes_only_by_its_upload_and_goes_back_by_its_download` (the
  name and type checks kept, given beside an upload);
  `spec_vault.rs`'s W-9 refusals keep the type, unknown upload and name
  cases, add an upload of another purpose and the inline arguments.
- **Removed, for what they tested is gone:** the inline cases only
  (sha256 missing or another file's, base64 that isn't, both given, the
  256 KiB limit and the length check before decoding: guard
  `base64_corrupt`), in the tests above; `ledger-mcp`'s
  `the_file_limits_are_the_plans` lost its `INLINE_MAX` assertion;
  `ledger-store`'s `a_files_bytes_are_hashed_as_they_are_even_where_they_spell_digits`
  is `digits_inside_any_text_are_masked` (no argument is a file's bytes,
  so the access log's digest masks a TIN in any text).
- **Added:** `tools/files.rs` `an_inline_file_argument_is_refused_on_every_tool`
  (each inline name on any tool, naming itself and books.begin_upload;
  begin_upload's own sha256 and the upload ids pass);
  `mcp_journeys.rs` `files_pass_only_by_handle_in_and_out` (the five
  filing tools' schemas closed, with an upload and no inline field; the
  output schemas of export, asset_labels and get_receipt carry `file`;
  an inline receipt and an inline CSV refused as unknown, storing
  nothing; csv, json, xlsx, pdf and iif exports, the label sheet and a
  receipt's bytes each handed over, its download the bytes, size and
  SHA-256 stated, no bytes in the answer); the lint
  `tool_text_lint` refuses `content_base64`, `csv_text`, `base64` and
  `256 KiB` in every agent text.

## Benchmarks (baseline 2026-10-13)

No budget, by decision (the owner, 2026-10-13: the books do little work
and are fast enough). The numbers are a baseline to spot a regression.

40-account chart, two-line entries across a year, on the development
laptop:

| | 1k entries | 10k entries |
|---|---|---|
| clone the ledger (store rehearsal, per command) | 56 µs | 1.0 ms |
| post one more entry | 1.0 µs | 5.8 µs |
| trial balance | 44 µs | 1.07 ms |
| balance sheet | 47 µs | 1.04 ms |
| one month's P&L | 25 µs | 248 µs |

The store, 10k two-line entries on the laptop's disk (every journal
append is synced; `benches/store.rs` in ledger-store):

| | 10k entries |
|---|---|
| open the books (verify the chain, replay, catch the database up) | 249 ms |
| the viewer loading them | 616 ms |
| a full verify (replay, projection, every table) | 809 ms |
| post one entry (create, two lines, post: four synced appends) | 62 ms |

## Formerly assumed: checked against the standards (2026-10-13)

The owner isn't an accountant and won't adjudicate these; each was checked
against published sources instead (rank: FASB ASC via the Deloitte DART
reproduction, SEC, IRS; then textbooks; software practice is evidence of
convention only). Verdicts: CONFIRMED (a source supports it), CONVENTION
(no standard governs; matches mainstream practice), DESIGN (not an
accounting question), CHANGE (a source says otherwise; work pending).

| # | Behavior | Verdict | Source / note |
|---|---|---|---|
| 1 | A P&L whose start is after its end is refused | DESIGN | No standard governs a reversed range; refusing beats silently swapping a typo |
| 2 | A balance sheet omits zero-balance accounts | CONFIRMED | Reg. S-X 210.4-03(a): "No caption should be shown ... as to which the items and conditions are not present." A comparative statement must still show a zero beside a non-zero prior column |
| 3 | The lifetime `profit_and_loss` counts closing entries | CONFIRMED | Used as earnings not yet closed on the balance sheet; closed income is already in capital (OpenStax Principles of Financial Accounting 5.1). Renamed `unclosed_earnings` (2026-10-14) |
| 4 | Closing a period with nothing to close still locks it | CONVENTION | A close is a lock (BS-period-2); a dormant month must still lock and count for close-in-order |
| 5 | Draws and distributions are closed into capital at period end | CONFIRMED | OpenStax 5.1: dividends "are closed to the permanent account"; drawing accounts close to owner's capital. Monthly closes mean the year's K-1 Item L withdrawals sum across months |
| 6 | Reconciliation balances | CONFIRMED | Signed by the account's normal side (a card reads as owed), as statements show it; `reconciling_a_card_reads_its_normal_side_...` |
| 7 | A member's ending on one equity statement may differ by a cent from the next statement's beginning | CHANGED 2026-10-13; CHANGED P3 | A capital account is one running balance (Treas. Reg. §1.704-1(b)(2)(iv)(b); the Item L quote this row once gave was misread, P3 review R-4). Undistributed earnings now split cumulatively as of each date, so each member's capital chains exactly (`each_members_capital_chains_across_statements`; it fails on the old code); since P3 the split is what the count's next close would give, so a date's capital never moves when its month is closed (D-38; `each_members_capital_chains_and_holds_through_closes`); BS-partner-1 |
| 8 | Cash flow nets one line per account; investing comes only from registered assets | CHANGED 2026-10-13 | ASC 230-10-45-7: gross receipts and payments "more relevant" than net; 45-8 limits netting to quick-turnover items. Financing and investing are now gross; loans made and investments bought are investing (230-10-20, 45-13) via `[books] investing_accounts`. Owner-advanced expenses: PwC 6.9.3.1 constructive treatment via `[books] financing_accounts` (BS-statement-3) |
| 8a | Cash flow by the indirect method; member-paid expenses as constructive receipts | CHANGED 2026-10-20 | The direct method with the reconciliation as a separate schedule (ASC 230-10-45-25, 45-30); noncash investing and financing activities disclosed, only the cash portion reported (50-3, 50-5). Member-paid expenses stay constructive receipts and disbursements, now gross and on each payment's date, and the same for a lender's payments and an expense paid into capital: a choice (D-42, after a day as noncash under D-35), since ASC 230 doesn't address payments made on the entity's behalf and the firm guides present them so (PwC 6.9.3.1, DART 7.2, BDO 3.4, EY 4.6.2; KPMG Q8.3.10 also accepts noncash for property a lender pays for). BS-statement-3 statement 16, P3 defect 1 |
| 9 | An asset's life ends at purchase + life months, that day not held; day-count proration | CONVENTION | Exactly N months of service; day proration and the mid-month convention are both accepted book policies (ASC 360-10-35-4, read 2026-10-14: any systematic and rational allocation) |
| 10 | A payroll entry has one line per account total | CONFIRMED | The per-employee detail the IRS requires ("Amounts and dates of all wage ... payments", Employment Tax Recordkeeping) is kept in the run; a summary entry is standard |
| 11 | A period with exactly the dates of an existing one is allowed | DESIGN | Nothing governs duplicate periods; harmless (the second close locks only). Refusing exact duplicates is an option |
| 12 | Each close into members' capital rounds on its own (ties to the earlier member) | CHANGED 2026-10-13; CHANGED P3 | Twelve monthly 50/50 closes could leave one member several cents ahead. A run of members closes split cumulatively from 2026-10-13 (Lean `runPart_telescopes`; property `each_member_stays_within_a_cent_of_their_share` fails on the per-close rule), but any other close restarted the run. Since P3 a count of members closes runs from the company's first close (D-10), skipping closes to anything else and ignoring the members' order, so no member is ever a cent from their share (`the_audit_odd_cent_never_piles_up_across_closes` fails on the run rule; Kani `cumulative_close_never_drifts_a_unit_at_*`, Lean `allocW_cumulative_drift`); journaled `"cumulative_since"`, older closes replay as booked (BS-partner-1) |

Questions are settled from the sources, not by any one company's CPA
(wanderbooks is general software). Where the standards leave a real
choice, it is a per-company setting with a sourced default, for that
company's accountant to review: the cash flow account roles (BS-statement-3) are the first.

## Gap list: what isn't covered, and what would bring it in

| Technique | Status | Trigger |
|---|---|---|
| Fault injection | SKIP for the core (no I/O, clock, or network); DONE for the store's journal (full disk, cut-off append) | the first I/O or clock in `ledger-core` |
| Integration | SKIP for the core (no collaborators) | the core gains one; covered at the store and MCP layers |
| End-to-end | SKIP for the core (a library) | the MCP tests through a real books server (ledger-cli) cover the journeys |
| Security properties | SKIP for the core (no roles, no secrets) | the first permission concept, or a secret-bearing field |
| Concurrency stress | SKIP for the core (no shared state); DONE for the store's writer + viewer (found the false "differs") | the first `Arc`, atomic, or lock in the core; the MCP server's HTTP transport shares one store across sessions (next) |
| Lean: apportion's sum law for any n | DONE (2026-10-14) | bookspec/lean/Bookspec/Apportion.lean (once `verify/lean/Wanderbooks/Apportion.lean`; D-69): ranks are a permutation of 0..n-1 (strict total order + pigeonhole, core Lean only), so exactly u parts get a unit and one the fraction; `apportion_sum` and `apportion_sum_of_shortfall`, standard axioms only |
| ASC paragraphs not yet read | DONE (2026-10-14) | read in the ASC basic view (`docs/spec/sources/fasb-asc.md`): all confirm the rules; one citation fixed (230-10-45-14(b), not (2)) |
| GnuCash's own close | OPEN | the oracle books closes as ordinary entries; comparing GnuCash's Close Book needs its Scheme API |
| Import: spec-blind suite, footing properties, mutation | DONE | sources vendored (Intuit bank CSV and IIF, ECMA-376/Excel numbers, IRS form lines); specs on every module; tests/spec_import.rs (spec-blind, footing and round-trip properties, XLSX read back from its XML, layout and styles); fuzz_import_csv; templates checked against the engine's control accounts; mutation one equivalent left |
| MCP, config, GUI crates | DONE (2026-10-14) | the same playbook: sourced module specs (config: Pub 538, Treas. Reg. 301.7701-3; MCP: the MCP tool spec and JSON-RPC 2.0); spec-blind suites `spec_config.rs`, `spec_mcp.rs`, `spec_gui.rs`; the MCP oracle `oracle_mcp.rs` (every export against ledger-core); startup, HTTP concurrency, and the viewer's read-only promise (`read_only.rs`) tested; `fuzz_config_parse`; mutation above |

## P4b S1, part A: documents read their figures from standing lines (2026-10-23)

BS-arap-2 (plan P4b, D-45): every line on receivables or payables
carries its document (`Ledger.line_docs`); what a document owes, was paid
and is (Open, Partly paid, Paid, Void) is read from those lines as of a
day; hand lines on the control accounts are refused; a reversal is
bounded so no document is overpaid or owes more than its total; a void is
the reversal of its entry; a payment carries its method and reference;
`Ledger::control_check` ties each control account to its documents. The
journal feature `document_standing` marks a payment accepted only because
an earlier one was reversed. The MCP layer (`books.void_document`,
`books.control_check`, the payment tools' `instrument` and `reference`,
the wiring into verify, the digest and Needs attention) is part B.

- **Goldens first.** `ledger-store/tests/fixtures/p4-arap-before`: books
  written by main at 0df7f52a (before S1) through the store's commands,
  with `figures.json`, what that version reported for them (agings at
  Jan 22, Jan 31 and Mar 31; each document's balance and status; the
  trial balance). `arap_standing.rs` `write_the_p4_arap_fixture` is how
  (only a version before S1 can: S1 refuses its hand line). Adjudicated
  in `legacy_reversal_now_counts`: the trial balance is the golden's
  line for line; Jan 22 unchanged; Jan 31 Fernhill owes 100.00 and Tobin
  80.00 again (their payments' reversals); Mar 31 the voided invoice
  leaves the aging and the reopened ones age at 31-60.
- **ledger-core:** `tests/spec_documents.rs`, one test per BS-arap-2 scenario
  (`reversing_a_payment_reopens_the_invoice`,
  `a_voided_invoice_never_ages`, `void_refused_while_paid`,
  `aging_as_of_ignores_a_later_reversal`,
  `a_corrected_payment_after_reversing_the_wrong_one`,
  `hand_line_on_control_refused`, `reversing_a_legacy_hand_line_is_allowed`,
  `deposit_account_must_be_cash_like`), and
  `reinstating_a_payment_beside_its_replacement_is_refused`,
  `reversal_before_original_refused_for_documents`,
  `a_payment_carries_its_method_and_reference`, `status_follows_the_figures`,
  `a_document_after_the_day_has_no_state`,
  `role_reassigned_mid_stream_tags_the_role_then`,
  `several_payment_events_on_one_entry_tag_its_lines_in_order`; from the
  reviews of part A, `standing_payments_never_names_a_reversal`,
  `a_payment_into_the_control_account_tags_its_credit`,
  `a_void_never_reads_as_paid_in_the_record`,
  `moving_a_document_role_keeps_the_guard`,
  `a_chart_whose_1200_is_not_receivables`,
  `out_of_bounds_documents_are_listed_not_aged`,
  `putting_back_a_removed_hand_line_is_refused`,
  `a_void_of_a_closed_periods_invoice_lands_in_the_open_period`,
  `payments_recorded_counts_every_event`, `a_chain_counts_in_order`;
  proptests `subledger_equals_control` (random creates, payments, voids,
  reversals of any entry and refused hand lines: at every day no
  difference, nothing unattached, 0 <= owed <= total, every refusal
  changes nothing), `aging_partitions_what_documents_owe`,
  `reversal_twice_restores_state` (the move is read from the entry
  reversed, not its mirror, so a lost tag copy is caught; reversing a
  standing payment must be accepted, so the property is never vacuous
  there). `spec_roles.rs` models assign_role SCENARIO 6 (a document role
  never moves onto hand lines) and the narrowed balance rule. Tests
  whose fixtures post by hand to 1200 or 2000 (report, cash flow, 1099,
  role and K-1 fixtures, the bookspec examples marked `older = true`)
  post those lines as replay does (`parties::replaying`): books an
  earlier version wrote hold such lines, and every report must still
  read them; where the code was incidental (a card at 2000, equipment at
  1200) the account was renumbered instead.
- **ledger-store:** `tests/arap_standing.rs`
  (`legacy_reversal_now_counts`,
  `repaying_after_a_reversal_waits_for_document_standing`: refused,
  journaling nothing, until the upgrade; replay equals live after;
  `the_store_refuses_hand_lines_and_a_void_under_a_payment`,
  `a_void_is_journaled_as_its_reversal`,
  `a_payment_journals_its_method_and_reference` (a plain payment's
  payload field for field as before), `legacy_documents_replay_with_tags`);
  `tests/arap_props.rs` `status_is_a_function_of_journal_and_date` (BS-arap-2
  invariant 7: random invoices, bills, payments with and without a
  method and reference, voids, reversals of any entry, closed months and
  refused hand lines through `Store`; at half time and at the end the
  books are reopened and read by a `Snapshot`, and `differs_from`, every
  document's state, the control check and both agings agree at every
  date); the store fuzz test (`tests/store.rs`, refusals journal nothing)
  gains `void_document` and the payments with details;
  `format.rs` `document_standing_is_its_own_feature`. Schema 15 drops the
  projection's `amount_paid` and `status` (they summed payment events, a
  reversed one included); `verify` compares the rest.
- **Kani:** `bounds_check_matches_definition` (`kernel::running_bounds`
  is the definition), `bounds_kept_is_the_definition_on_books_in_bounds`
  (the command's check is the definition on books in bounds, and never
  lets a day get worse on books out of bounds).
- **Lean:** `bookspec/lean/Bookspec/Documents.lean`: `control_agrees` (GL = Σ docs
  + unattached, for any lines, and through any day), `Step.document_unattached`,
  `Step.reverse_moves`, `reverse_twice`, `Reachable.unattached_zero`,
  `Reachable.control_is_documents`. The steps include assigning a
  document role (only onto an account whose lines are all documents',
  `check_assign_role` SCENARIO 6) and releasing an account no document
  posted to. What the model leaves out, so the proofs aren't read as
  covering it: it starts from empty books, so legacy hand lines (and the
  reversal-mirror exemption that cleans them up) are covered only by the
  identity `control_agrees`; documents are one `Nat` id space (an
  injective coding of `DocRef`); an account that becomes a control
  account by its first document (the default code), holding lines from
  before, is outside it (`control_check` lists those lines).

**For P12 (mutation targets):** `stands_on`'s count and its in-order
`take_while`;
`doc_state`'s movement arms and `overdue_days`; `doc_status`'s order;
`check_hand_line`/`check_control_lines` (the reversal-mirror exemption);
`control_role_of`'s two clauses and the exemption's even-depth test;
`check_assign_role`'s SCENARIO 6 and its `controls` filter;
`standing_payments`' `!reversal`; `holds_role`'s type check;
`bounds_kept`'s `>`; `payment_room`'s `from`; `tag_replayed`'s side,
amount match and one-line rule; `refresh_doc`'s settled sum;
`doc_status`'s Overpaid and Unattached arms; the aging's `<= 0`;
`ensure_payment_features`' comparison; `check_document_reversal`'s date
check; `control_check`'s chain netting.
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P4b S1, part B: void, control check, and each payment's details (2026-10-24)

The MCP layer of BS-arap-2 (plan P4b S1, part B). Part A (above) is
the engine: the tags, the derived figures, the guards. Part B puts it on
the wire: `books.void_document` reverses a document's own entry with the
reason, `books.control_check` ties each control account to its documents,
and `books.receive_payment` and `books.pay_bill` take `instrument` and
`reference` and answer the document's derived `remaining` and `status`.
It adds no engine rule, kernel function, Kani harness or Lean theorem:
it calls what part A proved and tested.

- **Over the wire, `crates/ledger-cli/tests/spec_mcp.rs`:**
  `documents_void_and_tie_out_over_the_wire`. A payment of 200.00 against
  a 500.00 invoice, recorded with instrument "Harbor checking" and
  reference "tr_8812", answers `remaining` 300.00 and `status` partial,
  and its entry carries both (the instrument, and a description ending
  "(ref tr_8812)"). Voiding that invoice is refused and the refusal names
  the payment entry; an invoice entered twice is voided and reads
  "void"; a hand line to 1200 is refused. `books.control_check` at
  2026-06-30 agrees: receivables 1200 has balance 300.00,
  `documents_total` 300.00 and `difference` 0.00; `books.digest` has no
  `control_problems` and `books.verify` names the control check it made.
  The happy-path journey (`happy_path`) voids an invoice and runs the
  check, so both output schemas are exercised on every run.
- **The tool surface, `crates/ledger-mcp/src/server.rs`'s tests:**
  `annotations_complete` pins `books.void_document` destructive and
  posting, `books.control_check` read-only, and counts the 30
  destructive tools the doc names; `period_tools_describe_the_one_default`
  holds `books.control_check` to the one `as_of` sentence. The generic
  lints cover the rest without a change of their own:
  `every_tool_is_documented_and_every_documented_tool_exists`,
  `tool_text_lint`, `tool_descriptions_fit_700_characters`. `scopes.rs`'s
  table and `crates/ledger-cli/tests/mcp_journeys.rs::mcp_end_to_end`
  both count every tool (120 when part B landed, 122 with S2's two).
- **Handbook:** `revenue-and-payouts` says what a payment carries, that a
  document that should never have existed is voided and never deleted,
  and that `books.control_check`'s findings go to the human.

**For P12 (mutation targets):** `PaymentDetails::check` (the newline test,
the 200-character bound, a blank reference as none);
`PaymentDetails::description` (the " (ref R)" suffix, the trim, a blank
reference leaving the base); the server's `payment_details` (id or label resolution, an
unknown instrument refused); `payment_out` (as of the end of the books,
`remaining` from outstanding, `status` from `key()`); `doc_ref` (trim and
case, the two kinds, anything else refused); the `void_document` handler
(the status it answers, `map_or("void", ..)` after the day); `control_check`
and `control_check_out` (`agrees` as zero difference and no unattached
line and nothing needing attention, each field's mapping, the
invoice/bill kind); `control_problems` (one message per unattached line
and per document, both loops); the `digest` that includes it and the
`verify` check that refuses a nonzero difference.
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P4b S2: reading documents, in the tools and in the viewer (2026-10-24)

`books.documents` and `books.document` (`7d2bf0b7`) and the viewer's
Money in and Money out lists and a document's page (`b7b7f171`). No
format change and no engine rule: both read the figures part A derives
(BS-arap-2), and the viewer reads the same ledger directly (I-8).

The plan calls the timeline's reversed items "struck through"; as built
they are labelled: a payment reversed later reads "Payment (reversed
later)" and its reversal "Payment reversed". The viewer draws no
strikethrough, and the test asserts the labels.

- **Over the wire, `crates/ledger-cli/tests/spec_mcp.rs`:**
  `documents_list_and_timeline_over_the_wire`. Two invoices (500.00 due
  Mar 1, 80.00 due Apr 30), a 200.00 payment against the first, and that
  payment reversed. `books.documents` at 2026-03-15 lists both as open,
  due date first, `outstanding_total` 580.00, the first 14 days overdue;
  `status` overdue keeps one, `due_by` 2026-03-31 keeps one, and the
  bills list is empty. `books.document` as of that day owes 500.00, paid
  0.00, status open, and its timeline is three moves in posting order:
  the origin standing, the payment not standing, and its reversal
  standing. A bad ref ("invoice") and a bad status ("late") are refused.
  The happy-path journey lists and reads one, so both output schemas are
  exercised on every run.
- **The tool surface:** `annotations_complete` pins both read-only
  (table, now 123 tools); `period_tools_describe_the_one_default` holds
  both to the `as_of` sentence;
  `every_tool_is_documented_and_every_documented_tool_exists` and the
  text lints cover the doc; `scopes.rs`'s table and
  `mcp_journeys.rs::mcp_end_to_end` count 123.
- **The viewer, `crates/ledger-gui/tests/invoices.rs`:**
  `the_list_shows_the_ledgers_figures` (the reversed payment no longer
  counts: $580 owed, $500 of it late; "Invoice 1, Harbor Client, 14 days
  late, owes 500.00"; the paid invoice under All; the list ties to 1200;
  the payables list); `a_documents_page_shows_its_timeline` (the payment
  "(reversed later)", its reversal "Payment reversed", received $0.00,
  and a row opens its entry); `the_overview_shows_what_is_owed_both_ways`
  ("Owed to you", "You owe on bills", "1 invoice overdue");
  `books_without_documents_show_no_overview_tiles_for_them` (no tiles, no
  list). Each page is drawn for `SHOT_DIR`.

**For P12 (mutation targets):** the `documents` handler's status arms
(`"all"`; `"open"` as `!st.outstanding.is_zero() && key != "void"`;
`"overdue"` as `st.overdue_days > 0`; `key == other`), the party compare,
`due_by`'s `>` (due on or before the day), the `(due, id)` sort and the
`outstanding_total` sum; the `document` handler's
`l.date <= as_of` timeline filter,
`stands`/`reversal` from `stands_on`, `movement_key`'s arms, and
`parse_doc_ref`'s split, parse and kind; `DocStatus::key`'s arms, which
four of the filters compare against; the viewer's
`Filter::keeps` arms (Open's `!outstanding.is_zero() && != Void`,
Overdue's `overdue_days > 0`, Paid, Void, All), a document after the day
shown only under All (`Ok(None)`), the list's `(due, date, name)` sort
and the timeline's movement×reversal labels with their `(reversed later)`
condition (`!t.reversal && !stands_on(t.entry, b.today)`).
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P4b S3: the invoice PDF (2026-10-24)

An invoice as a PDF: `ledger_import::invoice_pdf::invoice_pdf` typesets
`templates/invoice.typ` with the bundled fonts, and
`ledger_package::invoice::invoice_document` builds what it prints from the
books once, so the server's download and the viewer's Save give the same
bytes for the same books. `books.document { pdf: true }` hands the file
over; a bill's PDF is the vendor's, so it is refused. No format change
and no engine rule: the figures are part A's (BS-arap-2) and the template does
no arithmetic.

- **`crates/ledger-import/src/invoice_pdf.rs`:**
  `an_invoice_renders_deterministically` (the same document renders to
  the same `%PDF` bytes twice; saved under `SHOT_DIR` to look at);
  `text_is_data_and_money_is_formatted_here` (the total, the balance and
  a settled line as printed, and a description that is Typst markup
  printed literally); `stamps_render_and_no_lines_is_refused` (every
  `InvoiceStamp` renders, and an invoice with no lines is refused).
- **`crates/ledger-package/src/invoice.rs`:**
  `an_invoice_prints_its_figures_as_of_a_day` (before and after the
  payment: the balance, the one settled line, PAID with the day, the
  seller's address lines, the bill-to, the printed issue date, and the
  re-created note's day);
  `the_sample_invoice_in_each_state` (through the books: part paid and
  past due, its settled line reading "Payment Oct 6, 2026 · ACH · ref
  tr_8812"; paid in full with PAID and its day; void; each saved under
  `SHOT_DIR`).
- **Over the wire:** `spec_mcp.rs::documents_list_and_timeline_over_the_wire`
  grew the PDF block: `pdf: true` answers a handed file whose download
  starts `%PDF` and is named `invoice-<id>.pdf`, and `pdf: true` on a
  bill is refused.
- **The viewer:**
  `crates/ledger-gui/tests/invoices.rs::a_documents_page_shows_its_timeline`
  also asserts an invoice's page offers "Save invoice PDF" (a bill's page
  offers none: the file filed with it is the vendor's copy).

**For P12 (mutation targets):** `InvoiceStamp::text`'s five arms and
`template_data`'s `stamp_draft` test (`== Draft`); `invoice_document`'s
stamp match (Void, then Paid with `last_paid`, then `overdue_days > 0`
before PartiallyPaid, then none); the settled loop (`movement ==
Payment`, `!reversal`, `l.date > as_of`, `!stands_on`, the negated
amount, the method and the " · ref " suffix parsed back out of the
description, and `last_paid`); the re-created-copy (legacy) branch:
`number: format!("Invoice {id}")`, `terms: None`, and the `note` that
names `today`, which S4 replaces when the issued copy is kept; `dollars`'
sign handling and `format_amount`'s parenthesized negatives, which the
settled lines print; `template_data`'s no-lines refusal. Two arms no test
asserts from `invoice_document` today, so expect survivors there until
one does: `PartiallyPaid` (no sample is part paid and not yet due) and
`Draft` (only S4's preview reaches it; the renderer's own test renders
it but asserts only that it succeeds).
## P7: the TIN scanner's separators (2026-10-26)
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

BS-partner-2; plan 8.2 P7, with vault v2 closed by D-48 (nothing of
HPKE, keyslots or human pages is built here). The scanner
(`ledger_core::parties::has_full_tin`, `redact_full_tins`) reads the
commas, parentheses and any run of spaces that a TIN's groups can be
written with: `123,45,6789`, `(123) 45-6789`, `12    3456789`. A run of
spaces counts once however long it is; a comma or a parenthesis
separates only a 3-2-4 or 2-7 group, so an amount's comma-grouped
thousands (`1,234,567.89`, 1-3-3-2) stay an amount. The legacy run
reading is unchanged for everything it found (the property asserts it
never forgets one), and replay still reads a journaled line as P2 did
(`parties::replaying`, BS-entry-4). The access log's masking and digest use
the same function; the filing scan keeps its narrow printed shapes
(BS-partner-2: a bank export's routing numbers must go in) and gains the comma
renderings.

Tests: `tin_shapes_with_any_separator_are_found`
(`crates/ledger-core/tests/properties.rs`: generated separators on a
3-2-4 and a 2-7 shape, found and masked to nine bullets; no false
positive on an amount or on `company.duns`'s nine-digit D-U-N-S number);
`has_full_tin_truth_table`, `has_full_tin_reads_every_script_and_separator`
and `has_full_tin_never_forgets_a_tin` (`spec_parties.rs`, updated where
they pinned the old separator set); `access_log_masks_a_comma_separated_tin`
(`crates/ledger-store/src/access.rs`: a client's texts and a digest);
`a_file_with_a_comma_separated_tin_is_refused`
(`crates/ledger-mcp/src/tin_files.rs`, every encoding, vault locked and
open, and an amount still filed). The TIN canaries in
`crates/ledger-cli/tests/spec_vault.rs` still pass.

**For P12 (mutation targets):** `tin_gap` (the space-run arm, so four
spaces count once; `count <= MAX_TIN_GAP`; the invisible skip; the
`grouped` arm), `tin_space`, `grouped_tin_separator` (each of `,`, `(`
and `)`), `grouped_tin_runs` (each shape, the `n > 0` join, and the
nine-digit check), `full_tin_runs`'s `extend(grouped_tin_runs(..))`;
`tin_files::tin_shaped`'s comma in each rendering and
`holds_printed_tin`'s comma join; `access::masked`'s string arm.
Deleting any one of them leaves a TIN that the old scanner passed
either readable or unmasked, which the truth table and the property
catch.
## P13: bookspec, the checker crate and the runner (2026-10-26)
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

bookspec's example schema moved out of the loader into
`bookspec/checker`, its own Cargo workspace inside the repository (P13
step 1, D-34). `crates/ledger-core/tests/bookspec/` is now the
wanderbooks adapter: it imports `Example`, `Setup`, `Event`, `Expect`,
`Query`, `Refusal` and the rest from the checker by a path dev-dependency,
and it is unchanged in what it proves. The loader parses every example
with `Example::from_toml` (the parser plus the schema's own cross-field
checks), so a malformed example fails before an engine sees it.

Step 2 adds the `Engine` trait (`bookspec/checker/src/engine.rs`: `load`,
`apply`, `query`, `claims`, and `change` for a `[[changes]]` entry), the
runner (`bookspec/runner`), and the adapter's implementation over `Store`.
The runner runs all 56 examples, one fresh engine each, compares every
answer with the example's exact values and every refusal with the reason
the example names, and reports per rule: pass, fail or not claimed. The
adapter claims the rules the catalogue gives an example; a rule with no
example is not claimed, never silently passed.

Step 3 adds the rule identifiers: `BS-<area>-<n>` for the eleven areas,
`bookspec/spec/rules-index.md` as the table covering all 45 rules in `docs/spec/rules.md`'s index. `DECISION`
there is bookspec's `CHOICE`: the specification names the options, an
engine declares its pick (`Claims::with_choice`). BS-arap-3, BS-arap-4, BS-arap-5, BS-arap-6, BS-entry-5, BS-ledger-12 and BS-ledger-13 are
allocated (`plan/served.md` 8.0.3) and not yet stated; they carry an id and
an area and no status.

- **`bookspec/checker` `tests/schema.rs`:** `every_seed_example_parses_and_validates`
  (all 56, the file named for its id, ids unique), `an_unknown_key_is_refused`,
  `the_status_is_authority_convention_or_choice`, `a_line_amount_is_exact_and_positive`,
  `an_event_is_exactly_one_kind`, `reverses_counts_events_from_one`,
  `the_members_shares_sum_to_one`, `a_share_is_a_fraction_above_zero`,
  `every_refusal_reason_names_a_rule`, `an_unknown_query_is_refused`,
  `a_period_may_be_refused`, `a_command_shows_no_values`,
  `a_figure_query_takes_exact_decimals`, `a_query_does_not_carry_its_expected_values`,
  `a_format_query_is_of_the_formats_appendix`, `the_rule_index_lists_every_stated_rule`.
- **`bookspec/checker` `tests/rules.rs`:** `every_b_rule_has_one_id`,
  `the_index_matches_the_catalogue`, `every_example_is_listed_under_a_rule`,
  `a_claimed_rule_has_an_example`, `an_id_has_one_spelling`,
  `a_choice_rule_declares_its_option`.
- **`bookspec/checker` `tests/docs.rs`:** `rules_md_carries_every_id`.
- **`bookspec/runner` `tests/runner.rs`:** `a_passing_engine_passes`,
  `a_wrong_answer_fails`, `an_engine_that_claims_nothing_is_not_claimed`,
  `a_claim_without_an_example_fails`, `a_refused_query_fails`,
  `an_example_listed_under_no_rule_fails`, `a_refused_change_fails`. The
  fake engine proves the runner judges answers, not the engine's belief.
- **`ledger-core` `tests/bookspec/`:** `the_runner_reports_every_claimed_rule_green`
  (all 56 examples through the trait, every claimed rule pass) and
  `every_bookspec_example_holds` (unchanged: the loader's own checks).
- **`ledger-package` `tests/package.rs`:** `the_bookspec_iif_example_matches_the_engine`
  unchanged; the adapter answers the formats appendix through
  `ledger_package::export_iif`, the same code the package test checks.

**For P12 (mutation targets):** `rules::build`'s area ordinals (a rule in
the wrong area); `RuleId::parse`'s prefix, area, digit, leading-zero and
zero checks; `rule_for_refusal`'s mapping arms; `schema::is_exact_decimal`
(each character class and the single point), `is_date`, `is_month`,
`is_month_day` and `check_amount`'s positivity; `Example::validate`'s
closed-list arms, the one-kind rule, `reverses < n`, the shares summing to
1, `after` bounds, the command's accepted-or-refused exclusivity and the
`only` table; `Query::is_complete`'s membership; `Refusal::of_reason`'s
fallback; the runner's `compare` (key equality, missing and extra keys,
list and row equality), `Outcome`'s mapping and `run`'s "claimed but no
example" arm; the adapter's `event_of`, its `depreciation_schedule` month
span (acquisition through as-of, 0.00 where the schedule reaches no month)
and every `answer_*` figure against the loader's same check (the two must
agree on all 56 examples).
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P13 steps 4 and 5: the specification text, the laws, the derivation, GnuCash (2026-10-29)

Step 4 writes the first edition (`bookspec/spec/*.md`, 667 lines of the 3,300
its 60 pages allow), puts the five laws in Lean (`bookspec/lean`, ported from
`verify/lean`: debits equal credits, the accounting equation, the trial
balance balances, net income articulates to equity, the cash-flow sections
sum to the change in cash) and adds eight examples for the laws that had
none (`entry-an-unbalanced-entry-is-refused`,
`entry-a-line-amount-is-positive`, `entry-cents-add-exactly`,
`ledger-a-fraction-of-a-cent-is-refused`,
`ledger-a-child-account-has-its-parents-type`,
`ledger-a-mistake-is-reversed-never-erased`,
`statement-the-books-balance-and-the-equation-holds`,
`period-a-close-sweeps-the-year-into-capital`); every figure is worked by
hand in the file and the adapter checks the engine against it. Step 5 adds
the checker's own derivation (`bookspec/checker/src/derive.rs`) and GnuCash
as a second engine (`bookspec/gnucash`). Not done: step 6 (the repository of
its own), and the examples for rules whose events or queries the schema does
not have (BS-entry-4, BS-ledger-7, -9, -12, BS-asset-2, -3, BS-revenue-1,
BS-arap-1, -6, BS-format-1); each says so in its section.

- **`bookspec/checker` `tests/spec.rs`:** `every_rule_has_its_section` (45
  sections, in the file of their area, headed with the B-number),
  `every_stated_rule_is_complete` (status agrees with the catalogue, MUST /
  SHOULD / MAY, a symbolic form, applicability; a reserved rule says so),
  `the_examples_are_the_catalogues` (a section lists exactly the catalogue's
  examples; "none yet" says why), `every_citation_resolves` (every vendored
  source exists and every quoted pin is verbatim in it, after whitespace and
  typographic quotes; an external reference is exact), `the_edition_fits_its_page_budget`,
  `rules_without_examples_are_not_claimable`.
- **`bookspec/checker` `tests/lean.rs`:** `the_five_laws_are_stated_and_audited`
  (no `sorry`), `the_laws_use_standard_axioms_only` (runs `lake build` and
  `lake env lean Audit.lean` when Lean is installed; skips with a message
  otherwise).
- **`bookspec/checker` `tests/derive.rs`:** `no_example_disagrees_with_its_derivation`,
  `the_law_examples_are_derived_in_full` (no skipped result),
  `a_wrong_expectation_is_caught` (one cent moved; a refusal the rules do not
  justify).
- **`bookspec/gnucash` `tests/gnucash.rs`** (ignored: needs Docker and the
  image `just oracle` builds; run with `cargo test -p bookspec-gnucash --
  --ignored`): `gnucash_differs_only_where_it_was_adjudicated` (the three
  differences, no others, and BS-entry-3, BS-ledger-3, BS-statement-1 and
  BS-statement-2 pass) and
  `what_gnucash_did_with_the_entries_the_specification_refuses` (the
  evidence: ten dollars and 200.00 parked in an Imbalance account, 10.005
  rounded to 10.01).
- **`ledger-core` `tests/bookspec/`:** `every_bookspec_example_holds` and
  `the_runner_reports_every_claimed_rule_green`, unchanged in what they
  prove, now over 66 examples; `BS-entry-1` to `BS-entry-3`, `BS-ledger-1` to
  `-6`, `BS-ledger-8`, `BS-statement-1`, `-2`, `BS-period-1` and `-2` are now
  claimed. The adapter's `refusal` maps eight more engine errors to the
  examples' words.

**For P12 (mutation targets, none run, D-33):** the adapter's `refusal` arms
(`UnbalancedEntry`, `NegativeAmountLine`, `ZeroAmountLine`,
`FinerThanMinorUnit`, `ParentTypeMismatch`, `EntryAlreadyReversed`,
`ClosedPeriod`), each pinned by the example that expects it, and the
`money` closure's positivity test for an accepted entry; `rule_for_refusal`'s
new arms; `schema::check_amount`'s `positive` flag for a refused entry;
`derive`'s `refusal_justified` arms (each reason against its symbolic
condition), `Model::post`'s close (a debit-normal balance credits, the
equity line's sign), `signed`'s date window and `closings` flag, and the
accounting-equation check; the spec test's pin search (a mutant that skips
the quote check passes only if `every_citation_resolves` has no bad pin).
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## U0b: one attention engine over `PackageBooks` (2026-10-26)

Needs attention moved out of the viewer into `ledger-package::attention`
(D-53): one function, `find`/`find_with(books, today, settings, integrity)`,
over the `PackageBooks` trait (`Store` and `Snapshot`). The viewer's
`ledger-gui::attention::find` is now a mapping (`Target` → `Route`,
`Severity` → the viewer's); `books.start` turns the same items into next
steps, `why` equal to the title, at most 12. `PackageBooks` gained
`settings`, `journal`, `statements`, `reconciliations` and `disk_check`, so
the engine can read an entry's origin from the journal's event types (as
the viewer's builder did) and the same statements, reconciliations and
database check through either view. Like the viewer, `books.start` and the
checkpoint reminders use an incremental read-only snapshot and recheck
the database and changed files. The parity test also changes a file and
a database row without touching the journal and checks the digest count
before calling `books.start` again.

- **ledger-package (unit tests in `src/attention.rs`):** none of its own
  (the engine's conditions are exercised end to end); the crate's tests
  (`cargo test -p ledger-package`) keep the package over `Store` and
  `Snapshot` equal.
- **ledger-gui:** `tests/view_model.rs` passes unchanged (the viewer's
  list is the engine's); `src/attention.rs`'s unit tests
  (`cash_flow_warnings_are_items`,
  `a_stale_rule_asks_for_the_authority_and_the_humans_confirmation`) move
  with it and pass; `tests/assets.rs`, `tests/attachments.rs`,
  `tests/edges.rs`, `tests/old_books.rs`, `tests/parties.rs`,
  `tests/spec_gui.rs` exercise the items through the viewer's wrapper.
- **ledger-cli:** `tests/attention_parity.rs`
  `the_viewer_and_books_start_see_the_same_attention` (the demo books, a
  book written entry by entry, and that book after its stored file is
  removed and its database is changed from outside: the viewer's titles,
  in order, are exactly `books.start`'s attention steps, and both name the
  `stored_files` and `database` items). The demo half measures
  `books.start` with the real check (138 attachments and blobs: about
  0.26 s warm on a debug build).
- **unchanged:** `crates/ledger-cli/tests/spec_kept.rs`'s `books.start`
  tests (the fixed steps keep their order; attention items sit between the
  backup step and the focus).

**For P12 (mutation targets, none run, D-33):**
`ledger-package attention`: `origin`'s arm order (a reversal before its
schedule, a bill before its payment) and `entry_refs`' keys;
`missing_receipt`'s conjunction (the `Journal entry | Recurring` origin,
`reversal_of` none, no receipts, the policy); the `> 3` combine and its
`try_fold`; `w9_missing`'s three clauses (no W-9, files a 1099, the vendor
not marked on file) and `files_1099`'s `any`; `paid_this_year`'s `max`
(today) and `min` (Dec 31) and its `paid - received`; `depreciation_due`'s
`in_effect` filter, its `period_month` (`1..=12`) and its `!is_zero`;
`period_month`'s split; the severity arms (undetermined 1099, refuse
tax category, parties require); `dollars`' thousands grouping and its
negative-zero test; `filter(|a| a.tool.is_some()).take(12)` and
`step_title`'s 160-character cut in `start_out`; `Integrity::check`'s
intact-blob set (a damaged blob reported per attachment) and `Store::
disk_check`'s snapshot load and `Unreadable` arm; the viewer wrapper's
`Target` arms.
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P9a: self-host, the move, and the static bearer over a tunnel (2026-10-26)

Plan 8.2 P9a, D-51. The books on a machine of the owner's own: the same
server as a dedicated account (`deploy/wanderbooks-server.service`), a
data root only that account can read, `books.start` saying
`service_user (enforced)` when the unit passes `--isolation enforced`, the
move by `books adopt` with its head check, and the same MCP service on a
loopback door (`--http`) for Caddy or a tunnel.

- **ledger-mcp:** `server::Isolation` (`label`, `parse`), carried from
  `--isolation` through `Served::open_with` into `BooksServer`, and read by
  `books.start`'s `start_out` (`tools/kept.rs`); `--http` binds a second
  `axum::serve` listener over the same router and the same door, before the
  ready line, and closes with the same graceful shutdown (a failed bind is
  said and is not fatal, 3.9). `common/mod.rs`'s harness is unchanged; the
  local flag test starts its own server (`two_user.rs::FlaggedServer`)
  because `common::Server` takes no extra flags.
- **ledger-host:** `serve --isolation/--http` → `Opener::starting_with` →
  `start::start_host` → `host::Args` → the server's command line. A host
  already running keeps the flags it was started with (documented in
  `deploy/README.md` and the opener's comment).
- **`crates/ledger-cli/tests/two_user.rs`:**
  `the_tunnel_door_binds_loopback_only` (a network address — `0.0.0.0`,
  a public sample address, `[::]` — is refused by `server` with a message
  naming loopback, before any socket or lock exists, and by `serve` before
  a host starts; a loopback address still starts and answers with the
  bearer);
  `isolation_label_is_enforced_under_the_unit` (a server with no flag says
  `same_user (advisory)`; with `--isolation enforced --http` it says
  `service_user (enforced)` over the Unix socket and over the loopback
  door, and both report the same head; the unit file itself is read to
  require the `--isolation enforced`, `--http` and `IPAddress*` lines the
  test exercises);
  `agent_uid_cannot_read_tenant` and `self_host_adopt_same_head` (two
  accounts, run by `.github/workflows/two-user.yml`; they skip with a line
  when `WB_TWO_USER` is unset, so a laptop's suite stays green). The first
  proves `read_dir` and a journal `open` are refused with
  `PermissionDenied`, then reads (`books.chart`), writes
  (`books.add_account`), uploads (`books.begin_upload` + the `u/` route),
  exports (`books.export` + the `x/` route, checked against its SHA-256)
  and verifies (`books.verify {blobs:true}`) with the bearer over HTTP, in
  a second book so the moved books' head is never advanced; the second
  reads the source clone's journal, computes its head from the last line's
  canonical bytes, and requires the moved books' `books.start` and
  `books.verify` to report the same seq, hash and event count.
- **The job:** `.github/workflows/two-user.yml` makes the accounts, adopts
  the repository's `p2-served` fixture into a desktop root at this version,
  copies the book as the transport (D-31), adopts it into
  `/srv/wanderbooks` behind `--isolation enforced --http`, mints a token
  with `token create` as on a real server (the knob that once kept it in a
  file is gone, U0e: D-63), and runs the test as the runner. `deploy/README.md` is the same recipe by
  hand; the job does not install the systemd unit (it drives `serve` with
  the same flags), so the unit's lines are checked by the test's file read
  and by review, not executed as a unit.
- **Not covered:** the recipe walked on a clean VM by someone other than
  its author (Done when 2), a real TLS tunnel (Tailscale Funnel or Caddy)
  and a headless server of the owner's own. Those are the owner's
  and the EM's checks; the As-built block says so.
- **Docs:** `docs/architecture.md` "Self-host", `docs/mcp-interface.md`
  (`books.start`'s two `isolation` values), `docs/parity.md` (no semantic
  row moved; the floor stands), the handbook's `self-host` section, and
  `deploy/README.md`.

**For P12 (mutation targets, none run, D-33):** `Isolation::parse`'s
`same_user`/`advisory` and `service_user`/`enforced` arms (a wrong arm
would report the advisory truth on the enforced machine);
`Isolation::label`'s two strings; `start_out`'s `self.isolation.label()`
(it replaced a literal, and a mutant that restores a literal must fail the
two-door test); `local::tunnel_address`'s `is_loopback` test (a mutant
that accepts any address must fail `the_tunnel_door_binds_loopback_only`,
and one that rejects loopback must fail its second half); the `--http`
arm's `args.peek()` guard and the default `127.0.0.1:7411` (binding the
wrong interface, or consuming the next flag, must fail); `tunnel.is_some()`
and the bind failure path (ready must still come after the try, and a
failed bind must not be fatal); `open_with`'s `isolation` into `Served`
and `BooksServer::new`'s copy (a dropped field must fail
`isolation_label_is_enforced_under_the_unit`); the host's `server_flags`
extension and `parse_args`' passthrough of `--isolation` and its optional
`--http` value.
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P4b S4.5: the issued PDF, the viewer and the handbook (2026-10-29)

The page a customer pays from carries what the books know of the invoice
and nothing internal (no account code, project or id). `InvoiceDoc` gains
the quantity and unit price per line, the customer's reference, memo,
footer, the ways to pay (a QR code through `labels::qr_svg` when a method
has a link and asks for one), the seller's email and website, a Ship-to
block, and `InvoiceVersion` (`Issued`, or `Current { as_of }` whose
"Re-created on" note prints `as_of`, never the wall clock).
`ledger_package::page_of` builds every copy from the invoice's own
snapshots, so the issued copy, the DRAFT and the current copy cannot
disagree. No journal shape changed, so 8.0.6 does not apply and no golden
moved.

- **`ledger-import` unit tests (`src/invoice_pdf.rs`):**
  `an_invoice_renders_deterministically` (two renders, equal bytes; the
  plan's "golden sha updated once" has nothing to update: this test never
  held a hash, it compares two renders), `labels_are_data` (an item
  description `#import "x"`, a memo, footer, reference and a payment
  method's label and lines print literally and break nothing),
  `a_quantity_prints_beside_its_price` ("3 × $11.50"; a price of $0.125
  prints exactly), `only_the_current_copy_says_it_was_re_created`,
  `two_hundred_lines_paginate` (more than one page, a valid PDF).
- **`ledger-import` `tests/spec_import.rs`:** `invoice_pdf_prints_what_it_should`
  reads the PDF back with the hayro text reader: number, both dates, the
  total, terms, the PO, the seller's email and website, the quantity
  detail, each payment method's label and lines, the Ship-to, memo and
  footer, a CJK name and a right-to-left name; no stamp and no
  "Re-created" on the issued copy; no project, account code or id.
- **`ledger-package` unit tests (`src/invoice.rs`):**
  `an_invoice_prints_its_figures_as_of_a_day` now asserts the version
  (`Current { as_of }`) instead of the wall-clock note, and
  `the_sample_invoice_in_each_state` still renders every state.
- **`ledger-gui` `tests/invoices.rs`:**
  `a_numbered_invoice_shows_its_number_terms_bill_to_and_po` (screenshot
  `invoice-numbered`; the list names the invoice by number; the page offers
  Save issued copy beside Save invoice PDF; a legacy invoice keeps
  "Invoice {id}", shows no Details card and has no issued copy to save).
  `the_list_shows_the_ledgers_figures` and `a_documents_page_shows_its_timeline`
  pass unchanged.
- **`ledger-gui` `tests/view_model.rs`:**
  `the_viewer_holds_a_numbered_invoice_as_the_store_does` (the viewer's
  replay equals the live store's invoice: number, terms, bill-to, PO, memo,
  quantity).
- **`ledger-mcp/src/handbook.rs`:** `documents_v2_follows_the_books_feature`
  (the placeholder says what waits before the upgrade and what is on after;
  the six steps are in order either way; no other section changes);
  `handbook_sections_render_the_rule_in_force` also checks no placeholder
  is left.

**For P12 (mutation targets):** `invoice_pdf::dollars` (the negative arm)
and `unit_price` (`scale() <= 2`, the exact arm), `quantity_detail`'s
both-or-neither match, `note_text`'s three arms (re-created, both, note
only); `ledger_package::invoice::payment_methods` (the `qr` flag read,
`link` appended as a last line, the QR only when a link exists);
`page_of`'s snapshot-else-party choice for the bill-to, the contact, address,
phone, email order of the bill-to lines, the seller email's snapshot-else-
company fallback, and the blank-footer filter; `invoice_document`'s stamp
arms and `InvoiceVersion::Current { as_of }`; the viewer's `details`
(each field's presence test, the bill-to join order), `invoice_name`'s
number-else-id and `issued_copy`'s PDF-and-description match; the
handbook's `documents_v2_rule` both arms and the server's `documents_v2`
feature test.
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P4b S5: sent tracking (2026-10-27)

The books record that an invoice went out; they never send it (A-4). A
send is `invoice.sent`, under `documents_v2` (D-52), and moves no figure:
`Ledger::mark_sent` pushes a `Sent` onto the invoice, the store journals
one line and no entry, replay restores it and the projection keeps it in
`schema` v17's `invoice_sends` (S4.3 took 16).

- **`ledger-store` `tests/arap_standing.rs`:** `mark_sent_waits_for_documents_v2`
  (books with no features: refused, nothing journaled; after `upgrade`,
  taken, and the reopen equals what was live), `sends_replay_and_project`
  (two sends: the journal's `invoice.sent` carries the whole record in
  order, `verify` passes, the reopened invoice holds both),
  `a_send_changes_no_figure` (on the `p4-arap-before` fixture: the report
  snapshot, the invoice's `DocState` and every derived cache are equal
  before and after), `mark_sent_on_void_refused` (`DocumentVoid`,
  nothing journaled; a send dated before the void is taken).
- **`ledger-store` `tests/arap_props.rs`:** `status_is_a_function_of_journal_and_date`
  gains `Op::MarkSent` (random sends on invoices, skipped on bills): every
  figure, the control check and both agings still agree across live,
  replay and snapshot.
- **`ledger-store` `tests/format.rs`:** `an_older_version_stops_at_invoice_sent`
  (`invoice.sent` is this version's, a reader without `documents_v2` waits,
  and the books declare the feature before the first send line).
- **8.0.6:** `books_written_under_older_rules_still_open` hand-writes an
  `invoice.sent` and still opens; the fixture `old-books/p4_s5_before`
  was written by eeee9658 (the revision before this unit) and opens to
  the same figures; `books_p2_served_cut_over_whole` refuses a send before
  consent and takes it after.
- **`ledger-cli` `tests/documents.rs`:** `mark_sent_records_who_and_how`
  (two sends over the wire: the token's name, email and original by
  default, then a reminder with a message id; `books.documents` shows
  `last_sent`, `books.document` both sends, and the invoice still owes its
  total).
- **`ledger-mcp/src/handbook.rs`:** the new `invoices-and-bills` section
  renders, and its id is unique (the existing handbook tests).
- **Step 4, Attention (R-F):** `ledger-gui/tests/invoices.rs`:
  `an_unsent_invoice_is_listed_until_a_send_clears_it` (an issued invoice
  past `invoicing.unsent_days` is one to-do opening the invoice; the
  overview draws it, `attention-unsent-invoice.png`; a send clears it),
  `a_legacy_invoice_with_no_number_is_never_listed_as_unsent` (exempt),
  `an_overdue_invoice_with_an_old_send_is_asked_to_remind` (due Mar 1,
  last sent Feb 20: 14 days overdue, target the invoice, prompt names
  `books.mark_sent`). `ledger-cli/tests/attention_parity.rs`:
  `an_unsent_invoice_is_on_both_lists` (the viewer's list and `books.start`
  both carry the item, and the step is `books.mark_sent` on `invoice:1`).
  `the_viewer_and_books_start_see_the_same_attention` stays green.

**For P12 (mutation targets):** `Ledger::mark_sent`'s refusals (unknown
invoice, a send dated before it, `DocumentVoid`, empty `to`, and each of
the three `check_text` calls; the note's check is stricter than the plan's
list, to keep a full TIN out of the journal); `SentVia::parse`'s arms and
its `other:` prefix; `SendKind::parse`'s two arms; `sent_via`'s arms and
its empty fallback; `send_kind`'s error arm; the handler's `kind` default
(`original` when `sends` is empty, `reminder` after), its `to` fallback
(bill-to, then party, then refused) and its `by` fallback; `invoice_id`'s
`invoice:` strip; `last_sent`'s `max`; the replay reader's
`newer_content` arms for an unknown channel or kind; and the two attention
predicates in `ledger-package::attention`: `invoice.number.is_some()`
(the legacy exemption), `Open | Partial`, `sends.is_empty()`, the
`checked_add_days` `unsent_days` comparison (`>`), `overdue_days > 0`, the
`sends.max()` last send, and the `reminder_days` comparison (`>`), plus
each item's target (`Target::Invoice`) and `books.mark_sent` step args.
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P4b S6: paying on terms (2026-10-27)

BS-arap-6; plan 8.2 P4b S6. One payment settles several documents of
one party, with the early-payment discounts their terms allow, the
processor's fee posted gross, a bills-due list, the agings' detail and
tie-out, and the aging exports.

- **Core (`crates/ledger-core/tests/spec_documents.rs`):**
  `bill_on_terms_with_discount` (the gross-method entry for a bill on
  "2/10 net 30", and a 3% discount refused without a reason, taken with
  one), `late_discount_needs_a_reason` (after the discount date, and the
  asset-line refusal's unchanged books),
  `discount_on_an_asset_bill_is_refused_with_the_remedy` (D-49: the code
  and both remedies), `a_fee_posts_gross_to_receivables_and_net_to_the_bank`
  (Dr bank 97, Dr 6060 3, Cr A/R 100),
  `a_settlement_names_its_lines_and_refuses_a_document_twice` (control
  lines in application order; one document twice refused).
  `spec_cash_flow.rs::equipment_bill_payment_is_investing_cash` keeps
  D-35 through a settlement.
- **Kernel:** `kernel_bridge/main.rs::settle_agrees`; Kani
  `settle_is_exact` (a nonzero discount and a nonzero fee covered).
- **Store (`crates/ledger-store/tests/arap_standing.rs`):**
  `a_settlement_names_its_lines_and_replays` (one entry, two invoices, a
  discount and a fee; each event's `line`, `discount_line` and `fee_line`
  point at the rows the plan posts; replay equals live);
  `settlement_waits_for_documents_v2` (refused with the feature remedy and
  no journal line, then accepted after the upgrade);
  `legacy_payment_events_keep_the_positional_rule` (the old fixture's
  events carry no `line`, and replay still tags in order).
  `arap_props.rs`'s history gains `Settle` (two documents, a discount and,
  on invoices, a fee), so `subledger_equals_control`, the bounds and
  replay-equals-live run over settlements.
- **Store's older shapes:** `tests/store.rs::books_written_under_older_rules_still_open`
  writes a payment event of S6's shape by hand through `JournalWriter`
  and opens the books, the invoice reading paid and discounted.
- **Over the wire (`crates/ledger-cli/tests/documents.rs`):**
  `one_payment_settles_two_invoices`, `late_discount_needs_a_reason`,
  `a_fee_posts_gross_to_receivables_and_net_to_the_bank`,
  `card_paid_bill_is_not_1099_nec`,
  `multi_document_payment_counts_once_for_1099_and_party_totals`,
  `overpayment_refused_with_the_excess`,
  `bills_due_orders_by_due_and_discount` (the list and its running total;
  no terms, so no discount fields), `the_aging_export_ties_out` (the CSV
  header, row and `TOTAL` tie-out).
- **CPA package (`crates/ledger-package/tests/package.rs`):**
  `the_aging_csvs_tie_to_the_control_check`.
- **Viewer (`crates/ledger-gui/tests/invoices.rs`):**
  `the_list_shows_the_ledgers_figures` re-renders the Money out list's
  screenshot with the new "Discount by" column (blank until S4.3
  journals terms).
- **Not yet possible through the MCP (depends on S4.3/S4.4):**
  `bill_on_terms_with_discount` and `bills_due_orders_by_due_and_discount`'s
  discount half need a journaled `terms` field (S4.3) and
  `equipment_bill_payment_is_investing_cash` needs a bill line's account
  in `books.create_bill` (S4.4). The core tests named for them stand in
  until those land; see the unit's report.
- **Older books (8.0.6):** the pre-S1 fixture
  `tests/fixtures/p4-arap-before` is also pre-S6 and holds payments; its
  golden figures still hold (`legacy_reversal_now_counts`), and S6 moves
  no figure. Its journal has no declared `documents_v2`, so the store test
  above proves the refusal and the upgrade.

**For P12 (mutation targets):** `kernel::settle`'s length check, each
negative check, the fee-above-cash test and both checked adds;
`Ledger::settlement_lines`'s kind/party checks, the duplicate-document
check, the per-application `cash + discount` bound, the discount window
(`<= max`, `<= by`, "has a reason"), the asset-bill loop, the fee-on-bill
refusal and the row order (payment lines, discounts, fee, cash);
`check_discount`'s `within` conjunction and its `because` arms;
`replay_*_payment_at`'s line/amount/account/side match and the discount
line's tag; the store's `documents_v2` condition (more than one
application, any discount, a fee) and the `line`/`discount_line`/`fee_line`
arithmetic; `bills_due`'s `through` filter, the discount-window test and
the running-total grouping; `aging_documents`'s outstanding filter and
bucket; `aging_csv`'s tie-out columns and `aging_statement`'s totals; the
viewer's `discount_by` and `days_overdue` flags.
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P4b S7: bad debts (write-offs), 2026-10-27

The write-off (plan 8.2 S7; BS-arap-5): an invoice that will not be
collected leaves the receivables as a deduction, with its evidence filed
in the same call.

- **ledger-core, `tests/spec_documents.rs`:**
  `half_paid_rest_written_off_is_written_off` (BS-arap-2 scenario 7: 50 paid,
  50 written off, one balanced entry Dr 6990 / Cr 1200, the receivable
  line tagged `WriteOff`, receivables down by exactly the write-off);
  `write_off_refused_on_cash_basis` (BS-arap-5 statement 6: refused, the
  snapshot unchanged, no draft left); `write_off_above_outstanding_refused`
  (the bound at the day, a zero and a negative amount, then the exact
  amount owed taken); `write_off_then_recovery_same_year` (D-49: the
  reversal re-instates the debt, the payment settles it, the invoice reads
  Paid and the write-off entry no longer stands). The first test's book
  is also the identity's: `control_check` agrees after the write-off.
- **ledger-store, `tests/arap_standing.rs`:**
  `write_off_waits_for_documents_v2` (R-A: refused with
  `FormatUpgradePending`, journal and head unchanged, in the old-books
  fixture; taken after the upgrade; the evidence filed on the entry and
  linked to the invoice; replay equals live);
  `write_off_replays_and_projects` (the journal holds one
  `invoice.written_off` with its five facts, `receipt.attached` then
  `attachment.linked`; 6990 carries the expense, 1200 is zero, the
  control check agrees, `verify` passes and a reopened store has the same
  books and the same figures); `write_off_without_evidence_is_refused`
  (no evidence, and an attachment that isn't there, journal nothing; one
  already filed is linked to the entry and the invoice).
  `tests/arap_props.rs` gains `Op::WriteOff`: random write-offs (partial
  and over-large, refused ones included) run through the store, which is
  then reopened and read by a `Snapshot`; `status_is_a_function_of_journal_and_date`
  still holds at every date.
- **Over the wire, `crates/ledger-cli/tests/documents.rs`:**
  `write_off_then_recovery` (an upload as the evidence, `confirmed`, the
  invoice reading written_off with its figures and its timeline, the
  receipt on the entry, the reversal and the payment, the control check
  agreeing) and `write_off_needs_evidence` (neither or both evidence
  arguments refused; an already-filed attachment linked to the entry and
  the invoice).
- **The viewer, `crates/ledger-gui/tests/invoices.rs`:**
  `a_write_off_shows_on_the_timeline` (the shipped screenshot
  `invoice-written-off`: status Written off, still owed $0.00, the
  timeline's "Written off" row opening its entry).
  `crates/ledger-gui/tests/view_model.rs`: `a_write_off_is_flagged_for_the_cpa`
  (one item, "Write-off awaiting the CPA's note", the same through the
  server's read of the store and the viewer's snapshot).
- **Lean, `bookspec/lean/Bookspec/Documents.lean`:** `Step.writeOff` (a tagged
  control line and an untagged expense line: a `Step.document` in shape),
  `Step.writeOff_unattached` (it moves nothing unattached, so
  `control_agrees` and `Reachable.control_is_documents` still hold),
  `through_append`, `docSum_writeOffLines`, and `writeOff_within_bounds`
  (a write-off of at most what is owed leaves nothing owed below zero over
  the date-sum). Both theorems are in `Audit.lean`. No kernel function
  was added, so no Kani harness.
- **bookspec:** `bad-debt-direct-write-off` (BS-arap-5, CHOICE: invoice 100,
  two partial write-offs, the balances and the trial balance) and
  `arap-hand-control-posting-refused` (BS-arap-2: an entry an earlier version
  wrote on receivables replays, attempts the control guard now refuses,
  and the books still tie out). The example schema gained the `write_off`
  event and lets a refused `lines` event say so (an entry posts whole or
  not at all); the refusal vocabulary gained `untagged_control_line`,
  which belongs to BS-arap-2.

**For P12 (mutation targets, none run, D-33):** `Ledger::write_off_steps`'
cash-basis comparison (the `eq_ignore_ascii_case`, the early return), its
order of checks (amount before the day, the day before the room), the
`amount > room` bound and its `room < owed` message arm, the `WriteOff`
tag, `least_owed_from`'s `max` and its `min` over later days (the refactor
`payment_room` now shares), `replay_invoice_write_off`'s movement, and
`doc_state`'s `written_off` arm; `Store::write_off_invoice`'s evidence
arms (the `check_linkable` call, the already-linked-to-the-invoice check,
the blob-before-journal order, the `File`/`Existing` link steps) and the
feature gate; the MCP handler's amount default, the exactly-one evidence
check, and the preview's clone; attention's year comparison and its
`stands_on` filter; the bookspec loader's `may_refuse` arm.
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P6: the evidence pipeline (2026-10-27)

Extraction, dedup, annotations and company record categories (plan P6;
BS-ledger-12). One in-process extractor in `ledger-reader`
(`crates/ledger-reader/src/lib.rs`): `pdf_text` and `pdf_lines` (promoted from the PDF
reader test), `page_count`, `page_png` (promoted from the viewer's private
rasterizer), `xlsx_text` (cells as the exact decimal strings the sheet XML
holds), `text_of` (moved from `tin_files`, now reading a PDF's text too)
and `extract`, which reports `ok`, `none` or `failed` under the caps (25
MiB in, 30 pages, 2 MiB of text). A reader panic is caught there, never
reaching the server (D-32: no sandbox, and the plan says so). The viewer
and the server's filing scan both read through it: `ledger-gui/src/receipts.rs`
keeps no `hayro` use of its own.

- **ledger-reader (tests stay in `crates/ledger-import/tests/extract.rs`, which builds its PDFs with `ledger-import`):** `extraction_deterministic` (same
  bytes, same text and PNG bytes; plain text and an image's `none`),
  `xlsx_cells_are_decimal_strings` (proptest: the cell text is the decimal
  string written, never a float), `a_pdf_that_crashes_the_reader_is_failed_not_fatal`
  (garbage and truncated PDFs are `Err`, the too-large cap is refused
  before the reader, page 31 and a zero-size page are refused); unit tests
  in `crates/ledger-reader/src/lib.rs` for the panic catch and the input cap. `tests/spec_import.rs`
  keeps its script/RTL PDF test; its `pdf_lines` helper is now the
  extractor's.
- **ledger-core:** `src/evidence.rs` (`Annotation`, `AnnotationFields`;
  `checked`), `Ledger::{annotate_attachment, next_receipt_number,
  entry_settles, settles_entry, set_entry_settles}`, and `differs_from`
  gains both. No kernel or Lean change: no money moves.
- **ledger-store:** feature `attachment_text` (format gate;
  `attachment_text_is_its_own_feature`), the three event types
  (`format.rs`, `meta.rs` readers, replay and projection arms), schema v16
  (`extractions`, `annotations`, `attachments.duplicate_of`). `attach`
  returns the live record for bytes already stored (linked to the new
  subject), `extract_attachment`, `annotate_attachment`,
  `set_entry_settles`, `withdraw_attachment_duplicate`,
  `attachments_holding_text` and `attachments_with_receipt_number`;
  `verify` checks each extraction's text blob hash and never re-derives it;
  `stored_blob_shas` includes it. `tests/attachments.rs`:
  `extraction_is_journaled_once_per_version`,
  `extract_waits_for_attachment_text` (R-A: refused before the upgrade,
  journaling nothing; accepted after), `same_bytes_one_record_many_links`
  (proptest, eight cases: one record, one extraction, a link per filing),
  `legacy_duplicates_replay_as_written`, `annotations_replay_and_project`,
  `receipt_numbers_run_from_the_max`,
  `reimbursed_is_derived_from_settles_only`. The `p6_evidence` fixture
  (`tests/fixtures/old-books/`) was written by the version before the unit
  and opens to the same figures.
- **ledger-mcp:** `tools/evidence.rs` (`books.find_attachment`,
  `books.annotate_attachment`, `books.set_entry_settles`,
  `books.consolidate_duplicates`), `books.get_receipt`'s `text` and
  `page_image` views (meta carries the first 8 KiB and the page count),
  `books.file_document`'s four new categories, the new store and snapshot
  methods, and the resource reads `books://attachments/{id}` and
  `books://attachments/{id}/page/{n}` (a PNG blob).
- **ledger-package / ledger-gui:** Needs attention gains "extraction
  failed" and "member-paid entry with no settlement recorded" (R-F) over
  `PackageBooks::extractions`; the viewer's Documents page groups by
  category and filters by subject; `Books` carries the extractions.
- **ledger-cli:** `tests/evidence.rs` `get_receipt_default_has_text_and_no_bytes`
  (the default is under 8 KiB, has the text and no file; the resource
  matches), `page_image_is_a_png_of_the_page` (IHDR-checked, page 2
  refused, `bytes` unchanged, the page resource a PNG blob),
  `annotations_and_searches` (the closed fields, the engine number, the
  three searches, a settlement, exactly-one-selector),
  `consolidation_never_removes_an_entrys_only_evidence` (a hand-written
  legacy pair whose kept record is withdrawn: `receipt_required`, journal
  unchanged) and `consolidation_links_the_kept_file_to_every_subject`
  (preview journals nothing; the kept file takes the subject; the other is
  withdrawn with `duplicate_of`; verify ok),
  `every_p2_served_attachment_has_a_small_default_answer` (all 64 of the
  fixture's attachments under 8 KiB), and
  `the_backfill_reads_an_old_fixtures_files_once` (the `p6_evidence`
  fixture upgraded, read through the admin command and then through
  `wanderbooks books extract`, a second run journaling nothing). The
  cutover test `books_p2_served_cut_over_whole` gained the annotation
  call: refused before consent, accepted after.
- **fuzz:** `fuzz_extract_pdf` and `fuzz_extract_xlsx` in
  `fuzz/fuzz_targets/`, in the scheduled workflow's matrix.

**Done when, checked:** (1) the two fixture tests above; (2) no `hayro`
use in `ledger-gui` or `ledger-mcp` (the extract crate is the only one);
(3) the dedup property and the only-evidence refusal pass; (4) the
backfill command test; (5) the PR carries the 8.0.6 checklist; (6)
`just check` green and both fuzz targets run ten minutes clean.

**At merge (2026-10-29, `9351f89d`, `bfd453b6`).** The branch's gate had
been interrupted, so the merge ran it to the end for the first time.
Five tests from before P6 still encoded the invariant its step 4
replaced, or counts from before extraction records existed, and were
brought to the new rule rather than the rule to them:
`blob_dedup_and_hash_verification` expects one attachment row under the
first filing's name; `power_loss_at_any_byte_of_the_last_append_is_recovered`
copies `blobs/` with the journal and the database, since `verify` now
reads an extraction's text blob; `refused_commands_never_reach_the_journal`
allows `AttachReceipt` and `FileDocument` to journal nothing when the
bytes are already on file; the viewer's reconciliation helper files each
statement with its own bytes; and the tall sidebar's shapes golden
(`crates/ledger-gui/tests/goldens/sidenav-1440x920.shapes`, re-blessed
with `SIDENAV_BLESS=1`) carries the fixture's new attention, event and
file counts, no layout change. One interaction with S7 was a defect, not
a test: `write_off_invoice` attached its notice after journaling the
entry, so a notice whose bytes were already on file and linked to
another entry was refused by the one-receipt-one-entry rule after the
money had moved; the store now runs `check_linkable` on the
deduplicated record before the journal line, and
`a_write_off_whose_notice_is_anothers_receipt_is_refused_before_posting`
(`tests/arap_standing.rs`) pins it. The bookspec adapter and the old-books
fixture file each write-off's notice with its own bytes.

**For P12 (mutation targets, none run, D-33):** `ledger-import::extract`:
the caps' comparisons (`MAX_BYTES`, `MAX_PAGES`, `MAX_TEXT_BYTES`, the
`cap_text` boundary walk), `extract`'s order (PDF by type or magic, XLSX
by type or extension, then plain text) and `found`'s blank-text arm;
`pdf_lines`' page `take`, the baseline rounding and the left-to-right
sort; `page_png`'s scale floor and its page bounds; `xlsx_text`'s shared
string index, the `t="s"`/`inlineStr`/`b` arms and the sheet-name filter.
`ledger-core::evidence`: `checked`'s trims, the zero number, the negative
amount and the empty-annotation refusal; `next_receipt_number`'s
`saturating_add`. `ledger-store`: `attach`'s live-record lookup and link
arms, `extract_and_journal`'s text/blob branch and status mapping,
`extraction_for`'s triple (attachment, extractor, version),
`withdraw_attachment_as`'s `duplicate_of` arm and feature check, the
`verify` text-blob loop, and the projection arms' conflict keys.
`ledger-mcp::evidence`: `find_attachment`'s exactly-one selector, the
hex check and the text length floor; `consolidate_duplicates`' grouping
(`< 2`), the keep/dups split, the evidence `left == 0` gate, the keep
`withdrawn` test, the unlink dedup and the `withdrawn` count; the
annotation amount/date parse and the next number; `get_receipt`'s view
arms, the 8 KiB cut, the 64 KiB hand-over threshold and `page - 1`.
`ledger-package::attention`: the extraction `seq` comparison and the
`Failed` filter, the owed-account name test, the credit side and the
`settles_entry` skip.
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P11a step 0: keyring stores for macOS and Windows (2026-10-29)

*Superseded the same day by D-63 (unit U0e, below): the `file_keyring`
knob, the `Items` trait, the OS stores, `os_keyring_keeps_and_forgets`
and the `portable` job's step that ran it are gone; the tests named here
no longer exist.*

No new test body: the keeper's laws are tested once, over the `Items`
trait, through the `file_keyring` knob (`the_test_keyring_keeps_and_forgets`,
`two_items_for_one_token_are_said_never_one_of_them_given`,
`a_locked_or_unreachable_keyring_is_an_error_never_no_token`,
`a_token_kept_is_read_back_or_refused`, all in `ledger-host/src/tokens.rs`),
and the macOS Keychain and Windows Credential Manager stores implement
that same trait. The ignored `os_keyring_keeps_and_forgets` (same file) is
now compiled on all three OSes; the `portable` job of
`.github/workflows/check.yml` runs it on `macos-latest` and
`windows-latest` beside `cargo build --workspace --all-targets` and
`cargo test --workspace`. Not run on the author's machine (Linux only; the
Secret Service run needs a desktop): the CI run is the evidence.

**For P12 (mutation targets, none run, D-33):** `tokens.rs`'s `os` modules
are not reachable by mutation testing (they need the real OS store); the
`Items` logic they share is, through the file store.
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## U0e: tokens in a file, the OS keyring removed (2026-10-29, D-63)

An agent's token is a 0600 file under the root's `run/tokens/`, on every
OS, written atomically (a temporary file made 0600 before any byte is
written, synced, then renamed over the old one). Tests, all in
`crates/ledger-host/src/tokens.rs` unless noted:
`an_account_names_the_root_by_hash_and_the_book_and_token` (kept);
`the_token_file_keeps_and_forgets` (was `the_test_keyring_keeps_and_forgets`,
no knob); `a_token_file_is_owner_only` (new: mode 0600, folder 0700, a
second create for the same name replaces the first, one file and no
temporary left); `an_unreadable_token_file_is_an_error_never_no_token`
(new: a folder in the file's place; replaces
`a_locked_or_unreachable_keyring_is_an_error_never_no_token`). Deleted
because the case cannot exist with one file per token:
`two_items_for_one_token_are_said_never_one_of_them_given`,
`a_token_kept_is_read_back_or_refused` (the read-back is still done by
`commands.rs::make_token`, and the CLI test below covers a token the file
cannot keep) and the ignored `os_keyring_keeps_and_forgets`.
`bridge.rs`: `a_token_file_that_cant_be_read_is_said_never_make_a_token`
and `each_new_session_reads_the_token_file_again` (renamed from the
keyring versions; the unreadable case is a folder in the file's place).
`crates/ledger-cli/tests/open_while_held.rs`:
`token_check_says_where_the_token_file_stands_and_an_unreadable_one_is_said`
(was `token_check_one_item_per_token_and_a_keyring_that_cant_be_read`; the
second-item parts are gone, the file's mode is asserted) and
`connect_makes_anew_a_token_whose_file_is_gone_and_says_when_an_agent_refuses`
(renamed). `knobs.rs`: `file_keyring` is now refused like any unknown knob.
`two-user.yml` mints its tokens with no knob (provable only on GitHub).

**For P12 (mutation targets, none run, D-33):** `tokens.rs`'s `Keeper::set`
(the temporary file's mode and the rename: a mutant that writes the final
file directly or with a wider mode must die on `a_token_file_is_owner_only`),
`Keeper::get`'s `NotFound` arm (a mutant that turns any error into "no
token" must die on `an_unreadable_token_file_is_an_error_never_no_token`),
`Keeper::delete`'s `NotFound` arm, and `Account::key`'s three parts
(`an_account_names_the_root_by_hash_and_the_book_and_token`);
`bridge.rs::token_file_refusal`'s `holds_token` guard.
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P4: draft states, the evidence gate, the preview digest (2026-10-29)

A draft has a state (`building`, or `awaiting_evidence` with a note) and a
way out (`books.discard_draft`); one function, `evidence::requirement`,
decides whether an entry needs evidence; every tool with `confirmed` takes
the `preview` digest it returned; `books.digest` can be asked "since a
journal line". Journal feature `drafts_v2`; events `entry.draft_state_set`
and `entry.draft_discarded`; schema 19 (taken as the next after the last,
renumbered at merge): `entries.posted_seq` and the `draft_states` table
(drafts are not rows of `entries`, so the plan's `entries.draft_state`
column became a table).

- **`ledger-core` `tests/invariants.rs`:** `discard_unblocks_close` (a
  period with an open draft can't close, a state changes no figure,
  discarded it closes; balances, order and ids as they were; a posted
  entry is never discarded or given a state).
- **Lean:** `Step.discard` (preservation of `Inv`, including
  `draftsOpen`), `Step.discard_keeps_books`, `Step.discard_drafts`,
  `Step.discard_unblocks_close`, in `Audit.lean`.
- **`ledger-store` `tests/store.rs`:** `draft_states_replay_and_project`
  (both events journaled as written, `draft_states` holds only the waiting
  draft and loses it when it posts, live equals replay, the refusals),
  `drafts_v2_waits_for_the_upgrade`, `posted_seq_is_the_posting_lines_seq`
  (hand, backdated, reversal and closing entries: the number is the line
  that posted them, live, replayed and projected);
  `books_written_under_older_rules_still_open` hand-writes both events.
  `tests/format.rs`: `an_older_version_stops_at_the_draft_events`;
  `format.rs`'s `drafts_v2_is_its_own_feature`.
- **8.0.6:** the fixture `old-books/p4_before` (writer
  `old-books-writer/src/bin/p4_before.rs`, run against 25b52580) holds
  hand entries posted late, a reversal, a document and its payment, a
  schedule month, a recurring draft, two open drafts and a closed month;
  `every_book_an_earlier_version_wrote_upgrades_and_still_verifies` opens
  it to the writer's figures, so no figure moved (serialized entries omit
  a building state). `books_p2_served_cut_over_whole` refuses the two draft
  tools before consent and takes them after.
- **`ledger-cli` `tests/drafts.rs`:** `a_draft_waits_for_its_receipt_and_posts`,
  `the_gate_moved_and_the_mcp_error_is_unchanged`,
  `a_reversal_needs_no_receipt_of_its_own` (D-47),
  `discard_unblocks_the_close_over_the_wire`,
  `report_warns_on_draft_before_as_of` (and `strict`),
  `cpa_package_refuses_open_draft` (and `allow_open_drafts` journaling a
  decision), `stale_preview_refused` (a changed line, a changed argument,
  a write between preview and confirm, no preview), 
  `every_confirm_tool_takes_a_preview`, `digest_since_seq_is_posting_time`
  (with `zero_net_accounts`, `drafts_by_state`, `never_reconciled`),
  `legacy_reversed_replays_identically` (the fixture over the wire),
  `gui_and_server_gate_agree` (three policies over random books; the
  viewer's missing-evidence set equals the engine's and equals the old
  reading of an entry's origin from the journal's events).
- **`ledger-cli` `tests/attention_parity.rs`:**
  `a_waiting_draft_and_a_building_draft_are_two_items_on_both_lists`.
- **The sweep:** every over-the-wire harness confirms the way an agent does
  (`common::tools_call`: the call without `confirmed`, then with the
  `preview`); `books.receive_payment` and `books.pay_bill` gained
  `confirmed`; `ledger-mcp` `scopes.rs` tests pin them as preview-then-post.

**For P12 (mutation targets):** `evidence::requirement`'s exemption arms
(reversal, closing, schedule month, depreciation run, disposal origin,
payroll remittance origin, a tagged document line, a payroll run) and
their order, the split-group branch taken only for a `Draft`, and
`Policy::reason_for`'s three comparisons (required account, `<=` the
threshold, every code exempt); `Ledger::origin_exemption`; the replay
arms that note `AssetDisposal` and `PayrollRemittance`;
`Ledger::discard_draft`'s empty-reason and posted refusals and the side
tables it clears; `set_draft_state`'s `check_text`; `stamp_unstamped` and
`expect_posted_seq` (a mutant that stamps the wrong line shows in
`posted_seq_is_the_posting_lines_seq`); `Preview::operation` (the keys it
drops: `confirmed`, `preview`, nulls) and `Preview::check`'s three arms
(missing, equal, different); `post_entry`'s draft payload (each field of
it); the digest's `since_seq` comparison (`>`), its `as_of` bound, the
`zero_net_accounts` branch and the `never_reconciled` split;
`report_status`'s three open conditions; the open-drafts refusal's
`<= as_of` and its decision; the attention `awaiting_evidence` branch.
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P11c: the native Windows port (2026-10-29, D-62)

The Windows arms were written on Linux and type-checked and linted for
`x86_64-pc-windows-msvc` (`cargo check` and `cargo clippy --workspace
--all-targets --target x86_64-pc-windows-msvc -D warnings`, both clean);
they have not run. The `portable (windows-latest)` job, now a gate, is the
evidence, and its first run is the first run of every test marked
"Windows" below.

- **`ledger-store` `tests/windows_root.rs`** (Windows only):
  `the_default_root_sits_under_local_app_data`,
  `setup_makes_a_private_root_and_its_folders` (the DACL of the root and of
  `books`, `run`, `legacy`), `a_root_others_can_open_is_refused_and_setup_makes_it_private_again`
  (Everyone granted with `icacls`, then refused, then tightened),
  `what_is_made_in_a_private_folder_is_private` (inheritance),
  `a_file_made_owner_only_is_private_and_a_loosened_one_is_not`,
  `a_rename_never_goes_over_what_is_there`,
  `this_process_runs_as_the_account_that_the_token_says`.
- **`ledger-store` `src/ops.rs`:** `a_viewer_s_presence_is_a_shared_lock_others_can_see`
  (every OS; the lock seam).
- **`ledger-mcp` `src/ipc.rs`** (every OS):
  `a_listener_and_a_client_talk_and_each_knows_the_other_is_us`,
  `a_blocking_client_times_out_and_reads_the_end_when_the_server_goes`,
  `many_clients_at_once_all_connect` (48 at once: the idle pool),
  `nothing_listening_is_not_found`; Windows only:
  `a_pipe_is_per_root_and_cannot_be_taken_twice`.
  `admin.rs`'s fake-server tests (`an_answer_is_one_line_of_at_most_four_mib`,
  `no_server_means_nothing_was_sent`) now run over `ipc` on every OS.
- **`ledger-host` `tests/windows_pipe.rs`:** `a_second_user_cannot_open_the_pipe`
  (Windows only). A second account cannot be made on the runner, so it
  checks the two things that keep one out: the pipe's DACL names this
  account alone, and a SYSTEM process (`services.exe`) is not taken for
  this account by the SID check.
- **`ledger-host`:** `start.rs` `windows_tests`, `host.rs`
  `a_folder_the_host_can_write_isnt_a_sandbox` and
  `only_a_file_has_an_identity_and_a_replaced_one_another` (Windows
  variants of the Unix tests of the same names).
- **The over-the-wire suite** (`ledger-cli` `tests/common/mod.rs`) now
  runs on Windows: `Home` finds its root by `default_root`, children get
  `clean_env`, `mcp_http` reaches the server over its pipe, folders are
  made private by `private_folder`. Tests that signal processes
  (`libc::kill`), use Unix sockets, modes, symlinks or `/proc` stay
  `cfg(unix)` / `cfg(target_os = "linux")`. `one_executable.rs`'s
  `without_local_sockets_the_modes_that_hold_the_books_say_so` is gone (the
  modes work); `the_books_server_needs_a_root` runs everywhere.
  `ledger-gui` `read_only` marks files read-only (not folders) on Windows.

**For P12 (mutation targets, none run, D-33):** `winsec::is_private`'s
three refusals (owner, missing DACL, an allow entry for anyone else) and the
ACE types it skips; `ipc::Endpoint::new`'s hash input (a mutant that drops
the lower-casing or the prefix strip splits one root into two pipes: found
only by two processes spelling the path differently); the Windows
`StdStream::read_some`'s deadline comparison and its `BROKEN_PIPE`
arm; `Listener`'s `IDLE_INSTANCES` pool (a mutant that makes it 1 passes
every test but `many_clients_at_once_all_connect`); `start.rs::host_env`'s
list. None of the Windows arms is reachable by `cargo mutants` on Linux:
they run on the Windows job only.
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P11a steps 2 and 3: update, rollback, the Linux packages (2026-10-29)

`wanderbooks update` and `rollback` (`ledger-host/src/update.rs`) are
tested over a local release folder (a `file://` feed) and a minisign key
the test makes, with real programs: each test makes a home, a stripped
copy of the program in its `bin/`, and a manifest naming a newer copy of
it (the same program with a tail, so its hash differs). All in
`crates/ledger-cli/tests/update.rs` (Linux only):

- `an_update_replaces_the_program_keeps_the_old_one_and_rollback_brings_it_back`:
  no key and no feed is refused ("no release key"); the same version is "the
  newest"; an older offer is refused and nothing is kept; an update puts
  the new bytes in place, keeps the old under `updates/previous/` with the
  format it understood, leaves no temporary or staged file; rollback puts
  the old bytes back and consumes what was kept; a second rollback says
  there is nothing to go back to.
- `update_is_atomic`: a reader polling the program file all through the
  update sees, on every read, the old file whole or the new whole.
- `failed_update_rolls_back`: a validly signed file that does not start
  (`exit 3`) is swapped in, fails `--help`, and the old program is put
  back; nothing is staged or left beside the program.
- `unsigned_update_refused`: five bad manifests (a good signature by
  another key; a signature of other bytes; a sha256 that differs; an empty
  signature; a signature that is not one), each refused with the program
  unchanged and nothing kept or staged; `--trusted-key` with an `https`
  feed is refused.
- `package_managed_install_refuses_update`: a
  `share/wanderbooks/install-method` marker beside `bin/` makes both
  commands refuse, naming the manager, with nothing made in the data root.
- `rollback_refuses_after_a_book_consented_to_a_newer_format`: with a
  book that declares this version's format and a kept version that knows
  one feature less, rollback refuses and the program stays; with the kept
  version knowing everything the book declares, it goes back.
- `bridge_survives_update` and `update_waits_for_a_running_call`: an
  agent's bridge session writes without pause while `update` runs and the
  host restarts onto the new file; every write is answered and made once
  (the account is in the chart exactly once), the session needs no
  reconnect, its tool list is unchanged, and the host and server run the
  file now on disk (not a deleted one). The host's own restart laws stay
  `open_while_held.rs`'s (`a_restart_is_not_a_close`).

Step 3's gap and step 4 (same file):

- `a_replaced_appimage_restarts_the_books`: the programs run from one copy
  (a mount's, named by `APPDIR`) while `APPIMAGE` names another (the
  image); `update` replaces only the image; the host restarts onto it (its
  `/proc/PID/exe` is the image), the mount's copy is untouched, the
  session writes on.
- `an_update_never_replaces_another_apps_appimage` (2026-11-10): with
  `APPIMAGE` and `APPDIR` naming another app's image and mount (as a
  terminal or an agent's app that is an AppImage hands them on), `update`
  replaces this program and leaves that file as it was. Before the fix it
  wrote wanderbooks over it. Its pair in `open_while_held.rs`,
  `another_apps_appimage_is_never_run_as_the_host`: the books open, the
  host is this program, the other image is never run. The rule itself
  (`start.rs` INVARIANT 6) is `ledger-host`'s
  `an_appimage_is_ours_only_when_the_program_runs_from_its_mount`.
- `the_host_stages_a_daily_update_and_the_next_start_applies_it`: with a
  local feed named in `updates/feed`, the host stages 9.0.0 by itself;
  the program, the host and the session are unchanged meanwhile; after
  `close`, the next opener applies it (the old program is kept, the staged
  folder gone) and the books are as they were.
- `a_daily_update_that_is_not_ours_is_not_staged`: a signature by another
  key, then a wrong sha256, each looked at and neither staged.
- `update_installs_the_copy_the_host_staged_without_downloading_again`: the
  release's file is deleted; `update` installs from the staged copy.
- `a_staged_update_that_was_tampered_with_is_dropped_not_applied`: a staged
  file edited together with its recorded checksum fails the signature; the
  next start drops it and runs the old program.

Unit tests in `update.rs`: `versions_are_three_numbers_and_order_by_number`,
`a_package_marker_beside_the_program_makes_it_package_managed`,
`a_manifest_address_is_resolved_beside_the_manifest`,
`a_swap_leaves_the_whole_new_file_and_no_temporary`,
`a_public_key_is_read_in_every_form_minisign_and_the_packager_write_it`.
`main.rs`: `only_nothing_at_all_with_no_terminal_is_the_viewer` (the bare
launch an AppImage's launcher makes; it cannot be run as a test, because the
viewer finds the account's real data root from the password database).

Not tests, run by hand on this machine and recorded in `docs/packaging.md`:
the AppImage updating and rolling back itself against a feed signed by
`cargo packager signer` (`just local-release`), which is the check that the
packager's signature format is the one `update` verifies.

**`linux_packages_install_and_upgrade`** is `deploy/packaging/test-linux-packages.sh`
(`just test-linux-packages`, needs docker; not part of `just check`): in a
clean Debian, Fedora and Arch container it installs release 0.1.0 (Debian
and Fedora from an apt and a dnf repository made by `repo-indexes.sh`, the
same script the release workflow runs; Arch by `makepkg` from the
packager's PKGBUILD), makes books as an ordinary user, holds them open,
adds 0.1.1 to the repository and upgrades; then checks the host restarted
onto the new file, `wanderbooks books list` is unchanged, and
`wanderbooks update` refuses and names the package manager. The programs
are built in a `rust:1.100.1-trixie` container (`just release-trixie`):
see `docs/packaging.md` for why the build machine's own binary is not used.

**For P12 (mutation targets, none run, D-33):** `update.rs`'s `verify`
(a mutant that drops the sha check or the signature check must die on
`unsigned_update_refused`'s sha and key cases), `refuse_if_consented`'s
two comparisons (`rollback_refuses_after_a_book_consented_to_a_newer_format`
covers the feature one; a case with a higher format number is a gap to
add), `swap_in`'s temporary-then-rename (`update_is_atomic`), `healthy`
(`failed_update_rolls_back`), `install_kind` (the marker test), and
`parse_version`'s rejections.
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P11a steps 4 and 6: the in-app accept, the viewer's notice, translocation (2026-11-05)

The accept is the host's lease intent `apply_update` (the name
`plan/served.md` 8.0.3 allocates); the viewer's names are
`Owner::update_waiting`, `Owner::check_for_updates` and `Owner::apply_update`,
and the agent's is `books.start`'s `update_waiting`.

- `crates/ledger-cli/tests/update.rs` (Linux):
  `books_start_says_an_update_waits` — a quiet `books.start` has no
  `update_waiting`; after the host stages a signed 9.0.0, `books.start`
  names its version and staged time and says only the owner accepts it,
  its next step says to tell the human, and no path appears in the answer;
  `the_owner_accepts_a_staged_update_in_the_app` — accepting with nothing
  staged is refused and changes nothing; once 9.0.0 is staged, the same
  intent (`opener::ask_once_within` with `Intent::ApplyUpdate`, what the
  viewer's `apply_update` sends) installs it, the program becomes the
  release's bytes, the old version is kept under `updates/previous/`, and
  an agent's bridge writes all through the host's restart onto it: every
  account is in the chart exactly once.
- `crates/ledger-gui/tests/update_notice.rs`:
  `the_menu_checks_for_updates_and_a_waiting_update_shows_a_notice_that_accepts`
  (Books, Check for updates asks the owner and its words show; the standing
  notice names the version; Update now asks the owner to apply it, and the
  notice goes once it is installed) and
  `books_outside_a_data_root_have_no_update_notice`.
- `crates/ledger-cli/tests/translocation.rs`:
  `translocated_app_refuses_to_connect` — with the program's path standing
  in for Gatekeeper's copy (`APPIMAGE` names a file under
  `AppTranslocation`), `connect claude` is refused before a token is made
  or a home is made, and the stand-in agent never runs; the same program at
  an ordinary path connects. `crates/ledger-host/src/start.rs`:
  `only_a_translocated_path_refuses_an_agent` (the marker is a path part,
  not letters in a name).

Not checked here: the real Gatekeeper copy and the `.dmg` (needs a Mac,
the owner's trial); the Windows installer job is P11c's, not on this branch.

**For P12 (mutation targets, none run, D-33):** `update_waiting`'s
"newer than this program" comparison (a mutant that offers the running
version must die on `books_start_says_an_update_waits`'s quiet first
call), `staged_update_in`'s plausibility check (a staged version with a
path separator must not become a notice), and `translocation_refusal`'s
component comparison (a part that merely contains the word must not
refuse).

## P5: the agent surface (2026-10-29)

Every tool result carries the envelope (`next_steps`, `guards`, `warnings`,
`head`), `books.start` is v2, the prompts and resource templates are
served, `books.journal_history` reads the journal in words, and a
convention, decision or open item can have its source corrected. Journal
feature `source_revisions`; events `convention.source_revised`,
`decision.source_revised`, `open_item.source_revised`; no schema change
(the projection updates the rows' existing source columns).

- **`ledger-mcp` `src/server_tests.rs`:**
  `every_mutating_result_has_head_and_next_steps` (every tool of the
  router is given the envelope; the non-read-only ones have `head` equal to
  the journal's and a step each with `why` and `required`; the text block
  says what the structure says),
  `the_envelope_keeps_what_a_tool_said_and_carries_a_refusal_guard`,
  `books_start_is_always_loaded`, `tool_descriptions_fit_700_characters`
  (the allowance list is gone: every description is at most 700
  characters). `guards.rs`: `every_guard_names_an_existing_tool`,
  `a_refusal_becomes_its_guard`. `next_steps.rs`:
  `a_preview_gets_its_confirm_step`, `every_step_a_tool_names_exists`.
  `tools/prompts.rs`: `the_prompts_name_only_tools_that_exist`,
  `an_argument_is_one_token_of_the_right_shape`.
- **`ledger-store`:** `tests/source_revisions.rs`:
  `a_source_only_revision_is_journaled` (the three events, words and
  revision unchanged, live equals replay equals a rebuilt database),
  `a_source_revision_must_change_only_the_source` (other words, the same
  source, no reason, unknown record: refused, journal unchanged),
  `source_revisions_wait_for_the_upgrade` (refused before the go-ahead with
  `format_upgrade_pending`, journaling nothing). `format.rs`:
  `source_revisions_is_its_own_feature`. `describe.rs`:
  `every_event_type_has_a_sentence`, `settings_show_their_keys_never_their_values`,
  `a_full_tin_in_a_description_is_masked`,
  `history_filters_in_order_and_says_when_more_remain`.
- **8.0.6:** `books_written_under_older_rules_still_open` hand-writes the
  three events; the fixture `old-books/p5_before` (writer
  `old-books-writer/src/bin/p5_before.rs`, run against b97234ac, the
  revision before P5: a convention revised once, two decisions, two open
  items, a draft) opens to that version's figures, so no figure moved;
  `books_p2_served_cut_over_whole` refuses `books.raise_item` with `revises`
  before consent and takes it after.
- **`ledger-cli` `tests/agent_surface.rs`:**
  `journal_history_traces_what_the_books_did`,
  `a_source_only_revision_over_the_wire`, `the_prompts_list_and_render`
  (each prompt rendered equals its file with the blanks filled; an
  argument that is not one token of the right shape, a missing or extra
  one, and a struck prompt are refused),
  `the_resource_templates_are_advertised_and_read`,
  `books_start_v2_is_whole_and_fits` (at most 8 KiB on the P2 fixture; the
  agent's self-report in the access log only),
  `a_new_book_is_told_to_onboard`,
  `a_mutating_call_answers_with_the_head_and_a_refusal_names_its_remedy`.
- **`ledger-cli` `tests/agent_evals.rs`** (transcripts in `tests/agent_evals/`):
  `agent_evals_follow_only_next_steps` plays six scripted transcripts (no
  model): onboarding to a first post, a receipt-backed post, a draft that
  waits for its receipt and posts when it arrives, a reversal, a
  reconciliation, a month-end close. After `books.start` a transcript may
  call only a tool (or fetch only a prompt) the previous result's
  `next_steps` named, with the arguments the step gave and the ones the
  agent decides. `setup` calls (the chart, the books an agent finds) are
  not the agent's moves.
- **The sweep:** the `party_id`, `document_id` and `cash_account` aliases of
  `books.create_invoice`, `books.create_bill`, `books.receive_payment` and
  `books.pay_bill` are gone (S4, S6 said "until P5"); the over-the-wire
  tests that used them name `customer`/`vendor`, `invoice`/`bill` and
  `deposit_to`/`paid_from`.

**For P12 (mutation targets):** `next_steps::apply`'s three branches (an
error, a result without an object, the normal path) and the `mutating`
test that gives `head`; `tool_steps`'s confirm branch (`!confirmed` and a
`preview`), the `receipt_missing` pair before it, and each tool's arm;
`attention_steps`'s subject match (entry against invoice) and its
`Problem` severity for `required`; `subject_of`'s precedence;
`guards::from_refusal`'s structured and worded branches and
`Guard::remedy_tool`'s table; `prompts::checked`'s token test and each
`Check` shape (month length and calendar, year length, the word list);
`prompt_get`'s extra-argument and missing-argument refusals;
`describe::subjects`'s per-prefix id choice, `describe`'s `settings.set`
key list and TIN mask, `history`'s `>` on `after_seq`, its `limit` cut and
`more`; `check_convention_source`'s three equalities (title/body/structure,
source, kind), `check_decision_source` and `check_open_item_source`'s
equal-source refusals and the empty-reason refusals; the three
`apply_*_source` arms (a mutant that also bumps `revision` or `seq` shows
in `a_source_only_revision_is_journaled`); `books.start`'s fit order and
`reconciliation` split (`reconciled_through.is_some()`).
## P8: audit and attestations (2026-10-29)
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

An audit run is a deterministic programme of checks over the books through
a day, filed as a JSON and a PDF workpaper; attestations are claims by a
named client that it checked a receipt, an entry or a period, weighed
against `policy.attestation_bar` when asked. Journal feature `audits`;
events `audit.run`, `receipt.attested`, `entry.reviewed`, `period.attested`
(no figure moves); schema 20 (taken as the next after the last, renumbered
at merge): the `audits` and `attestations` tables; settings
`policy.attestation_bar` (a new `Kind::AttestationBar`) and
`policy.cpa_package_requires_audit`. No kernel change, no Kani harness, no
Lean theorem: the audit calls kernel functions and adds none, and the laws
it checks are already theorems.

- **`ledger-core` `tests/audit.rs`:** `audit_detects_each_seeded_defect`
  (the code table `audit::CODES` has a row per check and the test iterates
  it: a seeding fixture for each, exactly that code found, its severity the
  row's; the checks a correct engine never lets happen are seeded through
  the predicate each check is built on, `check_trial_balance`,
  `check_equation`, `check_articulation`, `check_cash_flow`,
  `check_control`, `check_split`, `check_register`),
  `a_whole_book_gives_no_failure_or_warning`,
  `findings_come_in_one_order`, `below_bar_not_counted` (the bar's effort,
  the year-level adversarial check and verifier count, a lowered bar, the
  parse), `amount_mismatch_never_counts`.
- **`ledger-store` `tests/audit.rs`:** `audit_writes_wait_for_audits`
  (R-A: every write refused with `FormatUpgradePending`, nothing
  journaled, taken after `upgrade_format`, replay equal to live),
  `a_run_is_idempotent_on_the_figure_head` (a filing and a run do not move
  the head, an entry does, asking again journals nothing),
  `amount_mismatch_never_counts` (a wrong amount and a wrong date are
  recorded as disagreeing; a receipt not on the entry, a draft and an
  unknown entry are refused), `stale_head_period_attestation_refused`
  (no audit, an audit that stops short of the period, a standing one, an
  entry since), `integrity_detects_each_seeded_defect` (every code of
  `ledger_store::audit::CODES`: a missing and a damaged stored file, a
  missing extraction text, a duplicate file written by an older version,
  a damaged access log, a database that differs from a replay, a damaged
  journal, a stale backup, a failed drill),
  `books_the_version_before_p8_wrote_wait_for_the_upgrade` (8.0.6 item 2).
  `tests/store.rs::books_written_under_older_rules_still_open` hand-writes
  the four events (8.0.6 item 1); `tests/format.rs` and
  `format.rs::audits_is_its_own_feature` (8.0.6 item 4). The four event
  names are now this version's, so the tests that need an event type no
  version has written use `ledger.not_yet_written` instead of
  `period.attested` (`tests/format.rs`, `ledger-gui/tests/newer_journal.rs`).
- **8.0.6:** the fixture `old-books/p8_before` (writer
  `old-books-writer/src/bin/p8_before.rs`, run against b97234ac) holds
  receipted entries, a 40.00 purchase with no receipt, a small one, a
  reversal, an invoice part paid, an open draft and a closed month;
  `books_an_earlier_version_wrote_open_to_its_figures` opens it to that
  version's figures, so no figure moved and no golden changed;
  `books_p2_served_cut_over_whole` refuses `books.audit` and
  `books.review_entry` before consent and takes them after.
- **`ledger-import` `workpaper.rs`:** `workpaper_pdf_is_deterministic`,
  `a_different_finding_is_a_different_document`.
- **`ledger-cli` `tests/audit.rs`:** `audit_is_deterministic` (preview,
  run, the same run and findings again with nothing journaled, the
  workpaper and its PDF hash equal twice, a new entry makes a new audit),
  `attestations_count_against_the_bar_when_asked` (a disagreeing reading,
  a medium effort, no claim, a lowered bar read retroactively),
  `a_period_is_attested_on_a_standing_audit`,
  `cpa_package_refuses_without_a_counted_audit_unless_a_reason_is_given`
  (refused, a reason journaled as a decision, and none journaled when an open
  draft then refuses the same package, an audit alone not enough, a
  year attested below the whole bar not enough, the whole bar, an entry
  since, `warn`), `audits_wait_for_the_upgrade` (the fixture over the
  wire; the package is not held up by an audit it cannot ask for).
- **`ledger-cli` `tests/attention_parity.rs`:**
  `audit_items_are_on_both_lists_once_audits_are_declared`.

**For P12 (mutation targets):** `audit::statements`' order of checks and
`sort` (severity, then code, subject, message); each `check_*` predicate's
comparison (`check_trial_balance`'s `balanced`, `check_articulation`'s
`!=`, `check_split`'s `> unit`, `check_register`'s two conditions,
`check_cash_flow`'s three arms, `check_control`'s `difference`, unattached
and `Overpaid` arms); `evidence`'s three arms (Required, the reversal
exemption and the policy test that lists it, the plain exemption) and its
receipt-set lookup; `closed_net`'s sign for revenue and expense;
`AttestationBar::counts` (each of the four conditions, `>=`, the `full`
branch, the `disagrees` early return) and `parse`; `Scope::full_bar` and
`serves_handoff`; `Store::figure_head` (the `NOT_FIGURES` list: a type
wrongly in it lets a stale audit stand, a type wrongly out of it makes an
audit stale at its own filing), `find_audit_run`'s four equalities,
`record_audit_run`'s idempotence return, `attest_receipt`'s amount rule
(the debit total or any one line) and date equality, `run_for_period`'s
`through_seq == head` and `through >= period.end`;
`integrity_findings`'s eight arms; `backup_findings`' three conditions; the
export gate (`cpa_audit_standing`'s four conditions and its feature test,
the `refuse`/`warn` split, the reason's trim); `audit_items` in Needs
attention (the declared test, the attested set, the last-ended fiscal
year, the three year conditions).
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P10: the re-audit runbook's mirror

`docs/runbooks/re-audit.md` is the owner's acceptance, run on his books
through the MCP alone. What CI can check of it is in
`crates/ledger-cli/tests/defects.rs`:

- `every_defect_reproduction_is_a_named_test`: a table of `(defect, test
  name, file)` for the 2026-10-16 audit's defects 1 to 19, P0's 21 and 22
  and P3's 23 and 24 (23 rows); each named function exists in its file, is
  a `#[test]` (or inside `proptest!`) and is not `#[ignore]`d. Defect 2 is
  closed by D-12 and D-47, so its row is the rule as it now stands
  (`a_reversal_needs_no_receipt_of_its_own`).
- `defect_20_no_migration_tool_exists`: defect 20 (the migration scripts)
  was retired at the cutover; no tool of that kind is in the scopes table.
- `the_re_audit_runbook_names_only_what_exists`: every `books.<name>` in
  the runbook is in `crates/ledger-mcp/src/scopes.rs`, the commands it
  names are dispatched by `main.rs`, and its eight steps are present.

The mirror proves the tests exist, not that they pass; the runbook's step 4
runs them by name. No CI job was added: the test runs in the existing
`check` job's `cargo test --workspace`. The run itself (a counted
attestation on every receipt and entry, the two CPA packages equal, the
sign-off) is the owner's and has no CI equivalent.

**For P12 (mutation targets):** the `DEFECTS` table's file/name lookup (a
`starts_with` on `fn <name>(`; the `#[test]`/`#[ignore]` window of eight
lines above it) and the scopes-line scan in `defect_20_*`. A mutant that
widens the window or drops the `ignore` check survives only if no ignored
or untested name is in the table; the table is the oracle.
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## P13 step 6: the specification in its own repository (2026-10-29)

The specification (text, examples, checker, runner, Lean, GnuCash adapter)
lives at https://git.swaits.com/swaits/bookspec (CC BY 4.0 for `spec/` and `examples/`, MIT OR Apache-2.0 for the
code) and is pinned by commit in `crates/ledger-core/Cargo.toml` and
`crates/ledger-package/Cargo.toml`. `just check` runs the examples exactly as
before: `cargo test --workspace` includes `ledger-core` `tests/bookspec/`
(`every_bookspec_example_holds`, `the_runner_reports_every_claimed_rule_green`),
which reads them through `bookspec_checker::examples()`, and `ledger-package`
`tests/package.rs` reads the IIF example the same way. Two checks that need
this repository's files live in `tests/bookspec/`: `every_vendored_pin_is_verbatim`
(each vendored pin in the spec is verbatim in `docs/spec/sources`) and
`rules_md_carries_every_id`. The examples named `bookspec/examples/...` in the
older sections above are files of that repository. The checker's, the
runner's and the derivation tests run in its own CI.

## P11b: books homes, the agent dock, the first run (2026-10-29)

Three layers, none touching the owner's books or data root: a home is made
under a scratch "documents" folder the test gives (`make_books_home_in`
takes it as an argument, so no test writes in an account's real
`~/Documents`); the dock runs a stand-in `claude` (a bash script) on a real
PTY under the viewer's harness; the first run is driven page by page
against an owner over a real scratch data root.

`crates/ledger-host/tests/books_home.rs`:

- `books_home_holds_no_books_data`: exactly four files
  (`.claude/settings.json`, `.mcp.json`, `AGENTS.md`, `CLAUDE.md`); none
  names the data root (a root with a journal sits beside the home), a token,
  a key, a vault or a journal; `AGENTS.md` is three lines and names the
  company and `books.start`; `.mcp.json` holds `wanderbooks-acme` running
  `<exe> mcp --book acme` and no `--root`; the settings allow
  `mcp__wanderbooks-acme__*`.
- `a_books_home_made_again_keeps_what_a_person_kept`: a person's
  `AGENTS.md`, their other MCP server and their other settings stay; the
  entry and the rule are refreshed and appear once.
- `a_books_home_is_never_made_for_a_name_that_is_not_an_id`: `../x`,
  `a/b`, the empty id and `A B` make nothing; a relative documents folder is
  refused.
- `an_agent_is_found_on_the_path_or_where_its_installer_puts_it`
  (`agent_missing_offers_the_installer`'s host half): not found gives the
  vendor's installer; found on the PATH, a file that cannot be run is not
  the agent, `~/.local/bin` is searched; `start_agent_in` returns the books
  home as the directory and marks nothing trusted (Q-7).
- `a_first_run_reads_where_it_stands_and_sets_the_first_passphrase_once`.

`crates/ledger-gui/tests/dock.rs` (Linux and macOS; a PTY):

- `dock_runs_the_chosen_agent`: closed, nothing runs; opened, the owner is
  asked for Claude Code on book `acme`, the program starts in the books
  home (its own `pwd`), its output reaches the panel, typed text and Enter
  reach it, a Ctrl-C key reaches it as an interrupt (`got-interrupt`; the
  agent goes on), narrowing the window resizes the terminal and the program
  is told the new size (`stty size` on its `WINCH` matches `Dock::cells`);
  the journal is byte for byte as it was.
- `agent_missing_offers_the_installer`: the page names the agent, shows the
  vendor's install command with a Copy button and starts nothing.
- `a_chosen_agent_and_an_open_dock_are_kept`: the preferences round trip,
  Claude Code the default.
- Unit tests in `dock.rs`: `keys_become_what_a_terminal_sends`,
  `colors_follow_the_terminals_palette`.

`crates/ledger-gui/tests/welcome.rs`:

- `first_run_onboards_with_no_terminal`: from nothing, "Set it up" makes the
  private folder, two matching passphrase fields set the passphrase (the
  owner is handed 20 characters, once), "Make the books" makes `acme` and
  holds it, Codex is refused with its reason and Claude Code connects,
  "Open the books" shows the books (Needs attention) and the page is gone;
  the owner was asked exactly: set up, passphrase, new, hold, connect
  Codex, connect Claude.
- `first_run_starts_at_the_first_step_missing_and_asks_nothing_done_again`.
- `a_passphrase_too_short_or_not_repeated_is_not_sent_and_can_wait`.

Existing tests that cover the unchanged parts: `owner_menu.rs` (the menu
still hands each action to the owner), `read_only.rs`, `sidenav.rs` (the
sidebar's shape golden is unchanged: the dock sits right of the sidebar).

**Not tested here:** macOS and Windows (no machine); the real `claude` and
`codex` (not installed on CI); the real `wanderbooks gui` first run
through the AppImage on a clean machine (the EM's).

**For P12 (mutation targets):** `commands::make_books_home_in` (the
`!path.exists()` test that keeps a person's `AGENTS.md`; the merge that
dedupes the allow rule; `BookId::parse` before any path is joined);
`find_agent_in` (the order PATH then the installer folders; `is_program`'s
mode test); `start_agent_in` (the `Missing` arm); `first_run_state`'s three
fields; `set_first_passphrase`'s already-set refusal; `dock::key_bytes` (the
modifier parameter's arithmetic, the Ctrl-letter byte, the app-cursor
switch, the Alt escape); `dock::color`'s cube and gray ramps and its bold
brightening; `Session::resize`'s equality early return; the panel's
open/closed ids (a remembered size must not leak between them);
`Welcome::steps`' choice of `now` (each arm), the passphrase length and
equality gates, the `agent_later` flag.
*(Consolidated, with the other units' targets, in "P12: the checklists" at the end of this file.)*

## V-D2: tests where coverage was thinnest (2026-11-09)

The V-D report (`docs/coverage-floor.md`) named the holes; V-D2 wrote 94
tests that reach them. Each goes through the public API, names the rule it
encodes in its doc comment (a `BS-` id, or a `WB-` product rule), and where
it drives a command shows that a refusal changes nothing (the whole `Ledger`
equals its clone; `Ledger: PartialEq`) and a success moves the numbers its
rule says.

| Area | File (tests) | Rules it encodes |
|---|---|---|
| `ledger-store` `reconcilable.rs` (0% -> 100%) | `ledger-store/tests/reconcilable.rs` (9) | the module's own INVARIANTS 1 and 2 and its SOURCE (`docs/parties-and-attachments.md` "Reconciliations"; no `BS-`/`WB-` id covers it yet, see the finding below): which accounts are reconciled (cash by name or by configured code, cards by the recorded method else the name, liabilities with a statement), and when one is due (a posted line through last month's end, no standing reconciliation reaching it; a voided one reaches nothing) |
| `evidence.rs` (34% -> 100%, branches 9% -> 96%) | `ledger-core/tests/evidence_gate.rs` (19) | BS-entry-5, WB-entry-5, WB-entry-6 (strictly above the threshold, required and exempt accounts, the split-group rule, each exempt origin with its source, debits past exact arithmetic never a panic); WB-ledger-15 (an annotation's closed list of fields, trimmed, a positive number, a non-negative amount, a date in the calendar) |
| `conventions.rs` (78% -> 97%) | `ledger-core/tests/conventions_refusals.rs` (18) | WB-ledger-5, -6, -9, -10 and the module's INVARIANTS 1 to 6: slug ids and no TIN, revisions and retirement, template shares summing to exactly 1, approval rules and the fingerprint, decisions and open items in order, source corrections, drafting from a template |
| `settings.rs` (91% -> 98%) | `ledger-core/tests/settings_refusals.rs` (10) | WB-ledger-5, -6, -8, BS-entry-4 and the module's INVARIANTS 1 to 8: members, payment methods, replay's shapes, a change all or nothing, defaults |
| `audit.rs` (80% -> 94%, branches 61% -> 84%) | `ledger-core/tests/audit_branches.rs` (14) | BS-ledger-13 / WB-ledger-16, BS-partner-1, BS-entry-5, D-9: severities and subjects, the cash flow and control checks, a split drifts only past a minor unit, evidence only through the date, the bar's parse and edges |
| `ledger.rs` command steps (86% -> 97%) | `ledger-core/tests/document_commands.rs` (10), `ledger_edits.rs` (8), `replay_documents.rs` (6) | BS-arap-2, -5, -6 (send, settle, write-off, aging), BS-entry-4 (replay never refuses a line it cannot match), BS-ledger-19 / WB-ledger-10 (renumbering), BS-partner-8 / WB-partner-4 (party text), BS-asset-1 (disposal), the fiscal-year rule (Form 1128), WB-ledger-15 (annotations, `entry.settles`) |

Coverage, from `just coverage` before and after (`docs/coverage-floor.md`
has the per-file table): `ledger-core` 89.79% -> 95.49% lines, 82.26% ->
88.98% branches; `ledger-store` 92.09% -> 92.45% lines. The floors are
those numbers (the store's is 0.13 pp under the first run's: see the coverage-floor note).

**Finding (fixed in its own commit).** `reconcilable::cash_accounts` returned
the name-matched cash accounts in `HashMap` order (`ChartOfAccounts::all` is
"order unspecified"), so `books.digest`'s `unreconciled_accounts` could list
the same books' accounts in a different order from run to run; `card_accounts`
beside it sorts by account id. The test that found it
(`cash_accounts_by_name_come_in_ascending_account_id`) was committed `#[ignore]`d with the
finding in its reason; the fix sorts the list and is the commit after the
tests, so it can be dropped without touching them.

**Not reached, by design.** The "cannot be made" arms of the audit's
equation, control and register checks need a sum past `Decimal`'s range; a
journal line is capped at 1e15 (`kernel::MAX_LINE_AMOUNT`), so no posted
book reaches them, and a draft is not read by those statements. The same
holds for most of the roughly 190 lines left in `ledger.rs`: replay-only and
overflow refusals.

**For P12 (mutation targets).** `evidence::Policy::reason_for` (the strict
`<=` and the exempt-all test), `Policy::split_group` (the three equalities
that make a group, the reversal skip, the `total > threshold` end),
`conventions::check_template` (the share bounds and the sum), `check_rule`
(the amount bound), `Ledger::settlement_lines` (each refusal's order),
`Ledger::mark_sent_steps` (the day of the send against a later void),
`audit::check_split` (`> unit`, not `>=`), `AttestationBar::parse`'s range
(1..=64), `reconcilable::reconciliation_due` (`<=` through, `<` reconciled).

## P15 A1: open and close one book, and who is connected (2026-11-20)

The server opens and closes one book while it runs (`ledger-mcp/src/local.rs`
INVARIANTS 3, 10 to 12; `admin.rs` INVARIANTS 8 and 9; `sessions.rs`). The
rule the tests prove: for every call, either it ran completely and is in
the journal, or it was refused and nothing of it is; after a close is
answered no call on that book runs until it is opened again; and a close of
one book never refuses or holds up a call on another.

| Test | What it proves |
|---|---|
| `local::tests::a_closed_book_is_refused_as_closed_and_the_other_still_serves` | a closed book's door says `closed` with the words an agent can relay, a name that is no book says `no-such-books`, the other book still passes the door, the list shows closed (not a problem), closing twice is `was_not_open`, opening is `opened` then `already_open`, a name that is no book is `no_such_book` |
| `local::tests::a_closed_book_can_be_opened_by_another_program_and_not_by_two` | a close releases the store's writer lock (another `Store::open` succeeds); while another holds it, opening says `another program has these books open` and the book is listed with that problem; once it lets go it opens |
| `local::tests::a_close_waits_for_the_requests_inside_and_refuses_the_next` | a close answers only after a request already inside the book's gate has left; a request arriving meanwhile is refused as closed at once; another book's door is not held up |
| `local::tests::the_books_open_at_the_start_are_chosen_by_option` | `--open` takes `all`, `none`, or ids, and refuses a bad id |
| `local::tests::the_sessions_request_says_who_is_connected_and_never_their_token` | the sessions list: the token's name, the client from `initialize` (known before any call), the agent's self-report, the last call; no token text; an ended session is not listed; a book's sessions end with it and a reopened book has none |
| `sessions::tests` (3) | the running count rides in the call's guard; the last call, the client and the agent are kept, masked of any full TIN; a note for an ended session is dropped |
| `book_open_close::books_left_closed_at_the_start_say_so_and_open_when_asked` | a real server started with `--open BOOK`: the other book is listed closed and says so on the MCP, download, export and upload routes; a name that is no book is 404; opening serves |
| `book_open_close::the_open_option_takes_none_and_refuses_a_book_that_doesnt_exist` | `--open none` leaves every book closed; `--open nobody` exits 2 before opening anything |
| `book_open_close::the_sessions_request_names_each_connection_and_never_its_token` | over the real socket: two tokens, two clients, an agent's report, neither token's text nor SHA-256 in the answer, an ended session gone, a close ends the book's sessions |
| `book_open_close::closing_and_opening_a_book_over_and_over_loses_and_duplicates_nothing` | the hammer: 6 agents on one book (which has a backup target, every timer at 10 ms, and two clients sending bad tokens so refusals are being recorded) and 4 on another make journaled drafts and reads while the first is closed and reopened 12 times, and a maker thread creates up to eight new books and closes and opens a third over and over (every one must be answered as asked: a close of the first never stops, refuses or fails an admin job on another book; a probabilistic check, the deterministic one is `closing_and_opening_one_book_never_…`); every file of the closed book (journal, access log, every ops log, stored files, the backup's repository) is hashed when the close is answered and compared just before the reopening, every cycle; "the other book progressed" waits on that condition, not a sleep; the logs end as whole chains; both journals are replayed afterwards: every acknowledged draft is in its journal exactly once under the id it was told, no refused call left anything, the closed book's journal and access log never moved between the close answer and the reopening, the other book never refused a call and kept answering while the first was closed, and the books replay with gapless ids |
| `book_open_close::a_close_doesnt_wait_for_a_clients_open_event_stream` | a client keeps its standalone event stream (a GET) open (known open: its response head has come; no sleep): closing its book still answers at once, not after the grace for answers on their way out (it took 12 s while the stream was counted as an answer, which stalled the bridge in a hand demonstration) |
| `local::tests::a_refusal_being_recorded_keeps_its_place_when_its_client_hangs_up` | a request refused at the door has its access record written by a task that keeps its place inside the book's door: with the only blocking thread held and the request's future dropped, the door stays counted, a close waits, and the record is written before it empties (it was uncounted: the record could land after the close, and after a reopening) |
| `local::tests::handles_from_before_a_close_do_nothing_after_the_book_is_open_again` | the access log, uploads, exports and backups taken before a close, used after the same book is opened again (a late record, a sweep, a grant, an export, a run, a drill, a format upgrade), write nothing: the reopened book's tree is byte for byte what its own upgrade left, and its backup record is a whole chain (fails when the backups' shut flag and record close are removed) |
| `ledger-store` `access::tests::a_closed_log_writes_nothing_and_a_reopened_one_stays_whole`, `uploads::tests::closed_uploads_change_nothing`, `exports::tests::closed_exports_change_nothing_and_give_nothing`, `backup::tests::a_cancelled_git_stops_what_runs_and_starts_nothing` | the closed state of each handle (under the lock its writes go in under), and git's cancel flag (a running command is stopped with all it started, none starts) |
| `book_open_close::a_client_that_never_reads_its_answer_cannot_hold_a_close_nor_break_the_log` | a client asks for the 500 KB tools list and never reads it (the answer is stuck in the socket): the close waits the answer grace (shortened to 700 ms) and then answers; the folder doesn't move afterwards; after the reopening the access log is one whole chain |
| `book_open_close::a_stalled_upload_body_cannot_hold_a_close_and_leaves_no_part_file` | an upload stops sending half way: the close waits the grace (600 ms), cuts it (connection closed, no part file, no bytes kept, record `cut_by_close`) and answers; the folder stands still; one whole access chain across the reopening (hung before the change) |
| `book_open_close::a_stalled_mcp_body_cannot_hold_a_close_and_nothing_of_it_is_journaled` | a `tools/call` whose body stops half way is cut by the close: connection closed, the call is not in the journal, record `cut_by_close` (hung before the change) |
| `book_open_close::a_restore_over_an_open_book_is_not_held_by_a_stalled_upload` | a restore over an open book with an upload stalled half way: the upload is cut after the grace, no part file in `legacy/`, the replaced book's log records `cut_by_close`, the restore is answered |
| `book_open_close::a_restore_over_an_open_book_waits_for_what_is_inside_it` | (extended) every call while the restore waits for a half-received upload gets 503 and the closed words, never 404 `no such books` (fails when the restore takes the book out of the list before it shuts the door) |
| `ledger-store` `uploads::tests::a_close_in_the_middle_of_a_file_stops_it_at_the_next_chunk`, `uploads::tests::a_close_between_the_last_byte_and_the_rename_keeps_nothing`, `exports::tests::a_close_waits_for_a_fetch_that_is_reading` | the types' own claims (INVARIANT 6 of uploads, 5 of exports): a close in the middle of a file stops it at the next chunk (no read after, no part left), a close between the last byte and the rename keeps nothing, and a fetch reads under the lock a close takes (a named pipe holds it inside its read; `close` must not return); each fails with its guard removed |
| `book_open_close::a_slow_upload_that_finishes_within_the_grace_is_not_cut` | (made deterministic) the grace is a minute and the rest of the bytes go only after the book is listed closed: the cut waits for the grace (fails with the cut set to fire at once) |
| `book_open_close::an_upload_still_arriving_when_the_grace_runs_out_is_cut_however_active_it_is` | the mirror: a client sending 8 KB every 25 ms (not stalled) of a 3 MB body with a 600 ms grace is cut (`cut_by_close`, no part, no bytes kept) and the close answered; driven by the client's condition (it sends until the connection is closed), fails with the cut removed |
| `book_open_close::the_servers_own_close_cuts_stalled_requests_and_exits_zero_in_time` | one upload stalled on one book and one MCP body stalled on another, the server's stdin closed: exit code 0 within the bound, both cut after the grace, no part file, nothing journaled, two `cut_by_close` records, every log whole |
| `book_open_close::a_backup_and_a_sweep_that_took_their_handles_before_a_close_do_nothing_after_it`, `…a_drill_and_a_sweep…` | `--timer-hold` holds a timer between taking a book's handles and acting; the book is closed meanwhile, stray files planted, the timers go on: the closed book's tree doesn't move; opened again the sweep works (fail with the handles' closed state, the gate's check and the backups' shut flag removed) |
| `book_open_close::a_close_stops_a_slow_drill_instead_of_waiting_for_it` | `--slow-steps` makes each phase of a drill wait a minute: the close answers plain `closed` (the last backup was made), within the stated sum, with the drill's scratch clone removed (fails without `hurry`: `closed_backup_incomplete`) |
| `book_open_close::a_close_is_not_answered_while_its_backup_still_runs` | a backup held at each phase (`--slow-steps` and the book's `ops/slow-backup` file) when a close begins: the close is answered at its bound, saying the backup wasn't whole; the destination still proves whole at its previous manifest and nothing in it or in the book moves after the answer, with the stall lifted |
| `local::tests::a_close_stops_a_format_upgrade_before_it_is_journaled` | an upgrade held in its backup's proof: the close stops it, it says nothing was upgraded, the journal is byte for byte as before |
| `local::tests::a_body_read_to_its_end_is_never_cut_and_one_not_yet_is` | the line of the cut: a body read to its end is never cut (the cut firing, the body asked again), one not read to its end is cut even with bytes on the way |
| `ledger-store` `tests/backup.rs` `a_program_that_dies_at_any_write_leaves_what_proved_whole_before`, `a_stopped_backup_leaves_what_proved_whole_before` | a death at each of a backup's write points, and a stop asked before it: what is left proves whole at the previous manifest or the new one, and the next run goes on (replaces the tests of a git stopped by SIGTERM or killed, and of the locks it left) |
| `ledger-store` `tests/backup.rs` `a_drill_stops_inside_the_phase_it_is_told_to_stop_in` | for each phase (fetch, replay, verify, blobs, vault, prefix) a stop set as the phase begins ends the drill inside it (the observer sees no later phase), scratch removed |
| `book_open_close::a_running_call_is_never_cut_when_the_grace_runs_out` | an ordinary call (`books.attach_receipt`, held inside its read of its file, a named pipe) past the grace (body whole) is not cut: it finishes when fed, is answered and recorded `ok`, and then the close is answered (a backup asked for is no longer this call: it is stoppable) |
| `book_open_close::a_close_stops_a_running_backup_call_and_says_so` | `books.back_up_now` held at a phase of its copy (never lifted until the call answers): the close stops it, the call is answered that it was stopped because the books are closing, its access record is `refused: stopped_by_close` with no head, the backup record says `stopped` and no result of the run's own; the close's own last backup is made as always |
| `book_open_close::a_close_stops_a_running_verification_and_a_running_package_and_says_so` | `books.verify` and `books.export_cpa_package` held as they begin by `--timer-hold` (`call:...`), which the close releases: each is stopped at its first look, answers it was stopped, is recorded `refused: stopped_by_close`, the journal is unchanged |
| `book_open_close::a_close_stops_the_restore_and_the_open_of_its_own_book_leaving_the_root_as_it_was` | a restore over a book and the open of a book, each held inside a phase (`restore:copy`, `open:start`): its scratch or staging folder is there while held; a close of THAT book stops it, it answers it was stopped, the root's `books/` and `legacy/` are byte for byte as before; asked again it goes through |
| `book_open_close::the_servers_close_stops_every_running_admin_job_leaving_the_root_as_it_was` | restore (a new book, and over `acme`), adopt, create and open, each held inside a phase, the server closed with nothing lifting the hold: each answers it was stopped, the root as it was, exit 0; asked again on a new server the first goes through |
| `book_open_close::closing_and_opening_one_book_never_stops_waits_for_or_refuses_another_books_jobs` | a restore over `beta`, a create of `epsilon` and an adoption of `delta` in flight (they make books one at a time, so the later two queue for their turn, and each is held in its phase in its time), `acme` closed (its backup's git stalled, so the close is slow) and opened again around each; during each close `cedar` is opened and closed and answers while the close of `acme` is still not answered; all three finish (`Restored`, `Created`, `Adopted`, no problem), none was stopped. Mutations: a close that raises a server-wide stop fails it (a queued job stopped); one global lock around open and close fails it (the open waits for the close) |
| `book_open_close::a_close_never_leaves_a_decision_on_record_for_a_package_that_was_not_made` | `books.export_cpa_package` with `allow_open_drafts`: held as it begins and the book closed, it is stopped and the journal holds no decision; held right after its decision is journaled and the book closed, it is made, handed over (`ok`), one decision. Mutations: no look before the journaling fails the first; a build still stoppable after it fails the second |
| `ledger-store` `tests/root.rs::a_job_stopped_at_any_phase_before_its_point_of_no_return_leaves_the_root_as_it_was` | create, adopt, restore (over existing books) and the restore preview stopped at each phase they ask: `Stopped`, the root (`books/`, `legacy/`) byte for byte as before; never stopped, `place` is the last phase asked (nothing after the point of no return) |
| `ledger-store` `tests/root.rs::an_adoption_that_does_not_finish_leaves_no_lock_file_in_the_source` | a source with no lock file: the adoption stopped at each of its seven phases, refused after taking the lock (a stale preview head), and panicking in the middle leaves the source folder name for name, byte for byte and mode for mode as it was; a lock file swapped in by someone else during the adoption is not removed; a source that had its lock keeps it (stopped or adopted, `source_lock_created` false); a success of a source with none leaves the one it made and says so. Mutation: no removal fails it |
| `ledger-store` `tests/root.rs::a_job_waiting_for_its_turn_stops_when_asked_and_otherwise_waits_for_it` | the turn at making books held (as another process would): a create that isn't asked to stop waits, and stops within seconds once asked (`Stopped`, nothing made); not asked, it goes through when the turn is let go. Mutation: a blocking wait for the turn fails it |
| `book_open_close::a_call_whose_answer_was_never_read_is_on_record_as_having_run` | a journaled draft whose client goes without reading: after the close the access log has its record, outcome `ok`, with the head it wrote (INVARIANT 14: a retry isn't made safe by anything; the record says it ran) |
| `book_open_close::a_close_is_not_answered_while_its_backup_still_runs` | a book with a backup folder whose backup waits at each phase: the close isn't answered before its backup bound (1.2 s), then answers `closed_backup_incomplete`; the folder still proves whole at the backup before, and lifting the stall makes nothing resume; the reopened book's backup record is a whole chain and it backs up (fails when `shut` is removed: the copy still runs after the answer) |
| `book_open_close::a_close_whose_backup_fails_says_so_and_leaves_nothing_running` | a target whose disk isn't there: `closed_backup_incomplete` naming the failure, quickly, nothing run afterwards; the same book with its disk back is answered plainly `closed` |
| `book_open_close::an_upload_in_flight_finishes_before_the_close_is_answered` | an upload half received when the close begins: the close isn't answered until it is complete (200), its bytes are kept, its record is written, no `.part` is left, nothing moves afterwards |
| `book_open_close::a_restore_over_an_open_book_waits_for_what_is_inside_it` | a replacing restore over a book with an upload half received isn't answered for five seconds (a restore that doesn't wait takes about one); the upload then completes, the replaced book's log in `legacy/` holds it, is whole, no `.part` is left in `legacy/`, and it stands still (fails when the restore lets the store go without the drain) |
| `book_open_close::downloads_during_a_close_complete_or_are_refused` | four clients download a 300 KB file in a loop while the book closes: each answer is a whole 200 or a refusal, the number of 200s is the number of download records, and nothing moves after the answer |
| `book_open_close::the_timers_never_touch_a_closed_book` | `--timers 5` (sweep, backup look, drill look every 5 ms) on a book with a backup target, closed and opened 8 times: while closed, with strays planted for a sweep to take, not one file moves; open, it is backed up and drilled; the logs end as whole chains |
| `commands::tests::doctor_says_who_is_connected` | the doctor's lines for sessions |

**Waiting on conditions, not on guesses (review of 2026-11-20).** A test of
this branch that slept for a fixed time to let "the other side get there"
now waits on the condition: `exports::tests::a_close_waits_for_a_fetch_that_is_reading`
(it slept 300 ms assuming its thread had reached the named pipe; it now
opens a non-blocking writer on the pipe, which succeeds only once a reader
has it open); the two MCP bodies that stop half way
(`a_stalled_mcp_body_cannot_hold_a_close_…`, the server's-own-close test, the
second of which slept 200 ms and the first nothing at all) send their head
with `Expect: 100-continue` and their body only on the server's `100
Continue`, which the server sends when its handler first reads the body,
inside the book's door (`raw::Raw::start_inside`); the late-timer test no
longer sleeps 300 ms before its 800 ms window in which nothing may move;
`a_close_whose_backup_fails_…` waits out the backup the opening makes by
asking for one itself (it could be stopped by the close and leave a lock). The
sleeps that remain are negative windows (a close must NOT have been answered;
nothing must move), which can only fail when the property is broken, never
because the machine is slow, and pacing of a stimulus (the hammer's jitter,
a client trickling an upload on purpose).

**For P12 (mutation targets).** `Gate::enter` (count before looking at `shut`),
`Books::release`'s order (the store's close, the gate emptied, sessions ended, the last backup, `Backups::shut`, the logs and files closed, `let_go`) and `Backups::begin`'s count-before-flag, `Backups::shut` (the flag, the turn, the steps drained, the record closed), `ChainLog::close`, `refused_at_door` taking the request's place into its task, the sweep taking the gate, `door`'s entering
before it touches the book, and the gate's riding in the upload and
download tasks.

## P15 A3a: a tab per company (2026-11-20, D-78)

The viewer was a window on one company. It is now one window with a tab
per open company (`app.rs`, `company.rs`, `tabs.rs`). The work here is
the refactor and the tab bar; nothing starts or stops the books server and
no File menu is added. The tests look for exactly the failure a refactor
like this has: it compiles, the old tests pass, and two tabs share state.
Everything runs on scratch data roots that `Root::setup` makes in a temp
folder; no test touches an account's real books.

`crates/ledger-gui/tests/tabs.rs` (the bar's pictures run where there is a
renderer, as the sidebar's do):

- `each_tab_shows_its_own_company_and_figures`: two companies, cash
  8,765.44 and 24,222.23, open in two tabs; each shows its own cash on the
  overview, its own rent (1,234.56 / 777.77) in the profit and loss and
  in the rent account's register, and never the other's; the tab opens on
  its overview, not on the page the other was on; the window's title names
  the company in front.
- `what_is_done_in_one_tab_changes_nothing_in_another`: in one tab a page,
  a search, a report's period, columns and comparison are set; in the
  other the page, the search and the period are as they were and every
  text it paints is the same as before (and the other way round).
- `a_scrolled_sidebar_in_one_tab_is_not_scrolled_in_another`: egui's own
  memory. In a short window the sidebar's links scroll; one tab's is
  scrolled a page on, the other's is at the top, and the first is still
  scrolled when it comes back. Fails (checked) when the view is not
  drawn inside `push_id`.
- `no_two_views_have_the_same_id_or_key`.
- `a_background_tab_follows_its_journal_and_is_current_when_shown`: an
  entry posted to the company of the tab behind is read while another tab
  is in front (nothing is brought forward); when shown, its cash is the
  new one on the first frames, with no reload.
- `books_show_waits_for_view_in_the_right_tab` checks that a post updates the
  second company's cash while both pages and the active tab stay put. Only
  that company's View button opens its journal. Mouse Back returns to Overview.
- `books_show_waits_for_a_click_and_ignores_invalid_requests` exercises all
  ten kinds of suggestion, including replacement and dismissal. The top bar
  stays the same height from phone to desktop widths.
- `closing_a_tab_releases_its_lock_its_threads_and_its_agent` (Unix): the
  second tab's owner is its own (`set_owner` on the view; no process
  global), its dock runs a stand-in agent (`sh -c 'echo $$ > pid; exec
  sleep 600'`); closing the tab with its close control, the company's
  viewer lock (`ops::viewer_open`) is released, its loader's thread has
  ended (`Loader::watch`), the agent's process is gone; the other tab's
  lock and loader are held and running; the company opens again with a new
  lock.
- `plus_lists_only_the_companies_not_open_and_none_opens_twice`: "+" lists
  `gamma` and neither open company; choosing it opens a third tab, in
  front; the list then says every company is open; `App::open` and
  `add_view` of an open company show its tab and add none.
- `start_up_restores_the_open_tabs_their_order_and_the_one_in_front`:
  `gamma,gone,alpha,gamma,not a book!,beta` kept with `alpha` in front
  opens gamma, alpha, beta with alpha in front, no error; no record, or a
  record of companies that are all gone, opens the data root's first; a
  front company not among the open ones leaves the first in front; a
  company named on the command line is the only tab.
- `the_open_tabs_and_each_ones_page_and_period_are_kept_and_come_back`:
  `save` writes `open_companies`, `active_company`, the old per-app keys
  and each company's page, period, columns and comparison; a second start
  from them restores all of it, each tab's own; a tab closed and opened
  again comes back as it was left; with every tab closed the next start
  opens the first company.
- `closing_the_front_tab_shows_a_neighbour_and_the_last_leaves_an_empty_window`:
  the tab after, else before; the last leaves "No company is open" and
  "Open a company with the + at the top of the window.", the bar still
  there, and "+" opens a company from it.
- `the_tab_in_front_is_marked_by_more_than_colour`: the tab in front is
  "selected" to assistive technology, the others are not; each has a close
  control named for its company.
- `every_tab_never_writes_into_its_books_in_front_or_not`: `read_only.rs`'s
  guarantee on two demo companies made read-only on disk: one follows live
  behind the other, then every page is rendered in it (as `read_only.rs`
  does), then the tabs are shown in turn; afterwards every file holds the
  same bytes, size and time in both.
- `the_tab_bar_with_one_two_and_many_tabs`: pictures of the bar, light and
  dark (`tests/snapshots/tabs_one_*`, `tabs_two_*`, `tabs_many_*`); with
  ten tabs the bar scrolls, the tab in front is scrolled into view, and
  the "+" is whole in the bar.
- `the_empty_window_and_the_plus_list`: pictures of the empty window and of
  the "+" list open, light and dark (`tabs_empty_*`, `tabs_plus_*`).
- `the_bar_spans_the_window_above_the_sidebar`: on the laid-out rectangles,
  the bar's fill is the window's width and `BAR_H` high at its top, every
  tab is inside it, the first is over the sidebar's column, and the
  sidebar's links and panel start below it.
- `the_plus_follows_the_last_tab_and_stays_whole_when_the_tabs_overflow`:
  with two tabs the "+" is just after the last; with nine it is at the right
  edge, whole, with the step controls shown and the tab in front left of it.
- `a_name_is_remembered_and_shown_in_the_plus_list_and_on_a_loading_tab`:
  a closed company is listed by name with its id beside it, one never
  opened by its id alone; the name is saved as `company.<id>.name`, and an
  app started from it titles a tab whose books aren't loaded by that name
  (else by the id).
- `the_plus_list_says_so_when_every_company_is_open`: "Every company is
  already open." and no heading.
- `nothing_in_the_top_of_the_window_but_the_tab_shows_the_company_name`:
  per theme, on the Overview, Cash and the Journal, no painted text or
  widget in the tree below the bar and above 120 points names the company
  (the tab and its close control are in the bar), and the status card
  names the company in front once.
- `the_status_card_shows_the_company_in_front_and_follows_the_tab`: the
  card's heading is the tab in front's name and its badge, small, in that
  company's hue (the other's is not on the card), and both change when
  another tab is shown; the window's title is unchanged.
- `the_rail_shows_the_badge_alone_with_the_name_on_hover`.
- `a_hue_is_the_books_id_alone_on_the_tab_and_the_card_in_both_themes_and_after_a_restart`:
  the hue a tab and a card draw is the one the id gives, light and dark,
  the same after a restart and in another order of opening, and pinned
  for three ids (a change recolours every company).
- `the_overview_opens_with_its_summary_sentence_and_never_names_the_company`
  and `the_overview_of_books_with_no_transactions_opens_the_same_way`: the
  first text of the page is the sentence ("You have $8,765.44 in cash …",
  or "No transactions yet. …"), set bigger than body text and smaller than
  a page title, and no text on the page names the company (no sentence
  there used the name).
- In `theme.rs`: `every_badge_hue_reads_in_both_themes` computes, for each
  of the eight hues in each theme, the letter's contrast on the badge
  (4.5:1, WCAG AA) and the badge's on the surface, sidebar, page and hover
  colours (3:1); `a_hue_is_a_function_of_the_book_id_alone` pins the hash
  and that every hue is used.
- `pictures` (ignored; `SHOT_DIR`): the whole window with one company, each
  of two tabs in front, eight tabs, the "+" list, the empty window, the
  rail with two companies, the smallest window and the Overview at its
  top, light and dark, for a person to look at.

Unit tests moved with the code they test: the sidebar's fit tests, now
in `company.rs`; the scheme tests, in `scheme_menu.rs`. The tab bar runs
across the top of the window *above* the sidebar (D-78): a tab is the
top level, and the layout shows that the sidebar belongs to the company in
it. The bar takes `tabs::BAR_H` (36 points) of the window's height, which
the sidebar had to spare nowhere at the owner's 519 points. The status
card gave the height back (see "The sidebar tests' window sizes are
restored" below); the golden's crop and shapes hash cover only what is below
the bar. In `tabs.rs`, the
three tests that click a closed company in the "+" list by its id now click
it by its name, which the list shows once the company has been open; the
list's empty words are now "Every company is already open." The ten
`tabs_*` snapshots were regenerated for the new bar.

The company's name once, not three times (the owner's review of the bar):
the sidebar's header (badge, name, "Books") is gone, and so is the
Overview's heading, whose summary sentence is now the page's lead; the
status card's new heading row carries the company instead, with its hue.
That removed 28 points and the gap under the header from the top of the
sidebar and added a row to the card, so the sidebar has more room at every
height (at 1479x519 the links' viewport is 331 points, was 311, and the
rows 23 high, were 22); no `sidenav.rs` assertion or window changed. The
tall sidebar's shapes golden and pixel golden (`sidenav-1440x920`) were
regenerated (the header gone and the links moved up, the card's heading
row, the badge's hue), and the `tabs_*` snapshots again (hue, no
Overview heading, the rail's badge); `tabs_empty_*` are as they were.

**Not tested here:** the window title reaching the window system (the
harness has none: `window_title()` is what is tested); a company opened
from the viewer while its books are being created by the server (the
loader's retry loop is `live.rs`'s); macOS and Windows.

**For P12 (mutation targets):** `App::close`'s active-index arithmetic (the
`i < active` and `active >= len` arms); `App::add_view`'s duplicate key
test; `start_with`'s skip of a missing or repeated id and its choice of the
front tab; `CompanyView::pump`'s `shown` flag (a background tab must still
apply `Update::Books` and `Update::Show`); `Loader`'s drop wake-up and its
`gone` check after waking; the `push_id` in `CompanyView::ui` (the sidebar
test above kills its removal); `Dock::closed_with` (a new tab's dock opens
closed); `route_from_key` and the period codes in `CompanyView::restore`
(a start after the end is never restored).

## P15 A3a, the review's faults: threads, kept state, the dock (2026-11-20)

An independent review of the tab work confirmed the viewer writes nothing
and no figure crosses tabs, and found six faults. Each is fixed and each
fix has a test that was seen to fail with the fix switched off (the
mutation column says what was switched off).

1. **Jobs outlived their tab** (`jobs.rs`, `menu.rs`, `owner.rs`,
   `dock.rs`, `receipts.rs`, `data.rs`). Every thread a tab starts is one
   of a per-view registry that the view's drop tells to stop and that says,
   on a condition, when the last has ended.
2. **Kept state was filed under the id alone** (`app.rs`, `company.rs`).
   It is filed under the data root's hash and the id, with the books'
   identity (the SHA-256 of the journal's first line).
3. **A named start erased the remembered tabs** (`app.rs`).
4. **The dock's height** is the app's one layout, said and tested; every
   other id egui keys by a raw name was found and ruled on.
5. **Prompt release on close** (`data.rs`, `receipts.rs`).
6. **The sidebar tests' window sizes**: see below.

`crates/ledger-gui/tests/tabs.rs` (sections 14 to 17), `format_upgrade.rs`,
`exports.rs`, `live.rs` and unit tests in `jobs.rs` and `receipts.rs`:

- `closing_a_tab_releases_its_lock_its_threads_and_its_agent` (changed): the
  tab's registry counts the loader, the receipts' and thumbnails' workers
  and the dock's agent; after the close the test waits on the registry
  (`Watch::wait_ended`, its limit a failure guard, 120 s, never what the
  test relies on) and then asserts the viewer lock is free, the loader's
  thread has ended and the agent's process is gone. It no longer polls.
- `a_restore_under_way_holds_its_tab_and_the_window_open`,
  `an_upgrade_under_way_holds_its_tab_and_the_window_open`
  (`format_upgrade.rs`): the owner's call is held in the test; while it
  runs the tab's close control is disabled to assistive technology, a
  click and `App::close` leave the tab, the window's close request is
  cancelled and the dialog names the company and what runs and offers only
  to wait; with nothing running the same request goes through; when the
  call ends the dialog goes and the result is in the tab.
- `a_backup_only_reads_so_its_tab_closes_and_its_thread_ends`: a read-only
  owner job holds nothing, its tab closes, its thread ends when the
  owner's call does.
- `an_export_is_stopped_when_its_tab_closes` (the job is told) and
  `a_stopped_export_leaves_no_file_whenever_it_is_told` (`exports.rs`: a
  signal given after 0, 1, 2 and 3 looks, each leaving no file, the fifth
  look none, which saves).
- `a_tab_closed_while_its_agent_is_starting_leaves_no_child_and_no_thread`
  and `a_tab_closed_with_its_agent_running_ends_the_child_even_if_it_ignores_the_hangup`
  (Unix): the start is one of the tab's threads and its answer, arriving
  after the close, starts nothing; an agent that ignores the hang-up is
  killed after `AGENT_GRACE` and reaped, and the registry says so.
- `another_data_root_with_a_company_of_the_same_id_inherits_nothing`,
  `books_made_again_under_an_id_start_fresh_and_a_restart_of_the_same_books_does_not`,
  `books_outside_any_data_root_are_kept_under_their_folder`,
  `preferences_written_before_the_keys_had_a_root_are_read_and_not_used`:
  the kept-state keys. (A set of books' identity says when it was made to
  the second, so a test that makes other books under an id waits for the
  clock's next second first.)
- `a_start_with_a_named_company_never_writes_the_list_of_open_companies`.
- `the_docks_height_and_layout_are_the_apps_one_for_every_tab`,
  `no_panel_but_the_apps_own_is_keyed_by_an_id_every_tab_shares`,
  `the_color_scheme_is_the_windows_one_for_every_tab`: what the tabs share
  on purpose, and that nothing else is.
- `live.rs`: `a_loader_whose_books_cant_be_read_tries_no_more_once_it_is_dropped`
  (counts `Snapshot::load` tries), `a_dropped_loader_lets_go_of_its_presence_at_once`
  (no waiting for the thread).
- `receipts.rs`: `a_thumbnail_is_not_written_for_a_tab_that_has_closed`.
- `jobs.rs`: the registry itself (a count lives until the thread ends,
  also on a panic; a kept job is what a tab is held for).

**Each fix was switched off to see its test fail** (a temporary
`WB_MUT=<name>` switch at each fix, removed again): the held owner jobs (two
switches: the hold, and the cancel of the window's close; the tab's off
control and `App::close`'s guard each), the stop signal, the thumbnail
write, the export's checks, the dock start's registration, the kill of an
agent that ignores its hang-up, the dock's raw panel id (scoped, the test
fails), the viewer presence's release in `Loader::drop`, the loader's gone
check and wake before a retry, the books' identity check, the root in the
key, the named start's write of the list, the panel ids of the sidebar,
and the receipts' workers' registration: each of the tests above that
covers it failed, and passed with the fix in. Not switchable and so not
shown to fail: `preferences_written_before_the_keys_had_a_root_are_read_and_not_used`
(it passes before and after: no migration is the rule) and
`books_outside_any_data_root_are_kept_under_their_folder`, whose second
folder is also told apart by its books' identity.

**The sidebar tests' window sizes are restored.** The status card gave back
the bar's height: its heading carries the live dot and word ("Live",
"Snapshot") at the card's right edge, the heading row is its badge's 16 high
(not a button's) and the card's vertical padding is 8. The event is not
printed in the card: it is the heading's hover ("name", "Live · event N",
the checks) and the live word's accessible label. The three check lines are
as they were before, with no event. The four `sidenav.rs` tests are at their
original sizes (1479x519, the rail at 519, the grid at 520 px, the tall
sidebar at 1440x920) with every assertion unchanged; at 1479x519 the links
have 6 px to spare in the common footers and 2 px in the failing-check ones
(where the rows tighten). The minimum window height is 400.
`the_status_card_never_wraps_in_any_state` (in `company.rs`) lays the card
out in each state (live, snapshot, each check passing, warning and failing,
folded and not) with a very long name and event 1,234,567 at the sidebar's
width (224, fixed, not resizable) and 200, and asserts every text is one row,
none runs out of the card, and the card's height is its rows plus its
padding. In `tabs.rs` the status-card test now asserts the live word sits at
the right of the name's row, no card text contains "event", and the
live word's label is "Live · event N" (it asserted the visible
"· event N" on the journal chain line); the rail test also asserts the name
leads the hover. In `sidenav.rs`, `the_folded_card_shows_its_checks_on_hover`
and the `"event "` locators still find the event, now through the live
word's label, unchanged.

## P12: the checklists

The **For P12** paragraphs above (kept where they were written, with their
units' histories) consolidated into one checklist per crate, so the run
(step 2 of P12, D-33) walks a crate at a time. Each item names a target and
the mutants worth thinking about; its origin unit is in brackets. "None run"
holds for all of them: every survivor is killed by a test or recorded below
as equivalent, with its reason, when the run is made. The recipes are
`just mutants`, `mutants-store`, `mutants-import`, `mutants-config`,
`mutants-mcp`, and (P12 step 1) `mutants-host`, `mutants-package`,
`mutants-vault`, `mutants-cli`: each runs the crate's own tests and
`ledger-cli`'s end-to-end suites without the viewer, `-j 4` by default, one
run at a time, local only (D-59). `ledger-gui` has no mutation run (its two
musts are `tests/read_only.rs` and `tests/view_model.rs`). The `bookspec`
items are for that repository's own check (D-34 step 6). The whole diff to mutate: from `168494b` (main before P2 slice 3).

The fuzz targets P12 step 1 added: `fuzz_http_mcp_request` (arbitrary method,
path, headers and body into the in-process router, `ledger-mcp`'s
`local::fuzz_door`, behind its `fuzzing` feature: no token live for the book
is never a 2xx, a valid one never makes the door fail) and `fuzz_upload_put`
(bytes come in only if they are the declared ones, from the token the upload
was granted to, once). `fuzz_op_sequence::Op` gained the invoice, bill,
payment, settlement, write-off, void and draft-state ops and a control-check
invariant (control accounts equal their documents).

### Running P12 step 2

One night runs, in order: every fuzz target side by side (one build first,
then each through `just fuzz <target> <seconds>`), `just prove-all`,
`just oracle` (skipped as failed when Docker is unavailable), the property
tests at the maxima below, then one mutation recipe per crate (`mutants`,
`mutants-store`, `mutants-import`, `mutants-config`, `mutants-mcp`,
`mutants-host`, `mutants-package`, `mutants-vault`, `mutants-cli`), one at
a time. A crash or a failed step does not stop the night; it is recorded
and the next step runs. At the deadline the running step's process group
is stopped and marked partial, so the machine is free in the morning.

```sh
just p12-night    # start detached; prints the summary and log paths
just p12-status   # the summary and whether a runner is live
just p12-stop     # stop a live runner the way the deadline does
```

State is in `${XDG_CACHE_HOME:-$HOME/.cache}/wanderbooks/p12/`:
`summary.md` (rewritten after every step: status, start, end, duration,
result), `logs/<step>.log` (and `logs/fuzz-<target>.log`), `done/<step>`
markers, and `mutants/<step>/` with that run's cargo-mutants output files
(`caught.txt`, `missed.txt`, `timeout.txt`, `unviable.txt`, ...). A step with
a done marker is skipped, so a night
resumes where the last one stopped; a failed step has no marker and reruns
from scratch next night. A mutation step cut off by the deadline or by
`just p12-stop` is marked partial and keeps its output directory: the next
night reruns it with cargo-mutants' `--iterate`, which reads the `caught.txt`,
`unviable.txt` and `previously_caught.txt` that the cut-off run wrote as it
went and skips those mutants, while retesting the missed, timed-out and
never-reached ones. The step's result says it resumed and how many mutants
were already tested. The runner sets `P12_MUTANTS_ITERATE=--iterate` for that
rerun; the mutation recipes forward that variable to cargo-mutants, so
`P12_MUTANTS_ITERATE=--iterate just mutants` resumes by hand the same way. A
run that finished is done, with or without misses: cargo-mutants exits 2
when mutants were missed and 3 when some timed out, and the runner records
those as findings to triage, not failures, so the crate isn't redone every
night. Only another exit (a usage error, a failing baseline) is a failure,
and a failed step starts fresh the next night.

The knobs: `P12_FUZZ_SECONDS` (per target, default 3600), `P12_STOP`
(local time, default 07:00, the next occurrence after the start),
`P12_STEPS` (a space-separated list, e.g. `"fuzz props-max"`),
`P12_DRY_RUN=1` (every step becomes a sleep and a fake result, no cargo),
and `P12_DRY_SLEEP` (that sleep, default 2 seconds).

The property maxima step is the documented ones, with their tests:
`STORE_CASES=5000` on `ledger-store` `tests/store.rs`
`refused_commands_never_reach_the_journal`; `WB_ORDERS_DEPTH=6` on
`tests/asset_orders.rs`
`every_order_of_runs_reversals_disposals_and_closes_keeps_the_books_right`
(plan 8.2 P12; `plan/STATUS.md` says six is P12's); `CF_CASES=5000` on
`ledger-core` `tests/spec_cash_flow.rs`; `PROPTEST_CASES=5000` on
`tests/spec_party_totals.rs`; `PROPTEST_CASES=2000` on `ledger-store`
`tests/settings.rs` `settings_replay_is_pure`. One documented maximum has
no knob: `tests/form1099.rs`'s `party_totals_are_the_1099s_buckets` is
described above as `PROPTEST_CASES` with 2,000 clean, but the test
hard-codes 256; P12 must either give it the knob or record the smaller
count.

### ledger-core

- [P2 slices 3 to 8] `settings.rs` from scratch.
- [P3 odd cents] `kernel::apportion_cumulative` (length and range guards;
  `checked_sub` for `checked_add`; the subtraction skipped);
  `periods::allocate_cumulative` (the sign; `given` not negated for a loss;
  `places` ignored; the exactness filter, zero products included);
  `Ledger::members_regime` and `regime_where` (skip versus break at a close to
  anything else; the order-free compare made ordered; `<=` for `<` in the date
  filter; `given` added to the wrong member; the count's order);
  `Regime::allocate` (the order); `Ledger::members_split` and
  `close_period_to_steps` (the start check; the `posts` gate; the recorded
  rule; the sweeps before the parts); `member_close_run`; `member_close_split`;
  `reports::members_equity` (`allocate(C)` replaced by `given`; `places`;
  "other"'s order); `k1::share_property`; `Currency::allocation_places`.
  Accept counts for `ledger-core` and `ledger-import` are R-6.
- [P3 cash flow] `cashflow.rs` (`cash_flow`, `analyse`, `pairs`, `label`,
  `class_of`, `reconcile`, `warnings`, `bill_splits`, `role_problems`, `foot`,
  `on_behalf`); `kernel/`'s `take`, `apply_cash`, `entry_flows`,
  `constructive`, `exchanged`. Likely equivalent, to adjudicate: `min` against
  `max` in `take` where both bounds coincide; the kind order's tie-breaks.
- [P3 rename and defaults] `calendar::{fiscal_year_start_unclamped,
  fiscal_year_unclamped, fiscal_year_start_on, period_defaults}`,
  `PeriodDefaults::{statement, statement_range, as_of, calendar_year}`,
  `PeriodKind::describe`, `Company::fiscal_year_containing`,
  `ChartOfAccounts::set_name`, `Ledger::{add_account (its new-name checks),
  add_control_account, check_account_name, rename_account,
  check_rename_account, replay_rename_account, check_rename_reason,
  check_tax_category_required, check_tax_category_kept}`,
  `tax::{needs_category, account_needs_category, uncategorized_accounts,
  on_form_4797}` and `tax_summary`'s Form 4797 section,
  `Settings::require_tax_category`.
- [P3 parties] `kernel::party_target` (each branch, the `!= 0` and `< 0`
  tests, the property and money clamps, the neither-when-nothing-counts test),
  `kernel::reverse_target`, `Direction::{flip, of}`; `shares::target` (the
  closing check, the reversal arm and its parity, members_only, the equity
  filter and the retained-earnings exclusion, the property test, the own
  sums); `shares::split` (the member-order tie-break, the cash shortcut, the
  zero sign); `parties::{flow, root_original, money_accounts, card_accounts,
  MoneyAccounts::for_parties}` (the negation of what_for, the walk's guard,
  cards and financing as money, the gift-card exclusion); `activity_with`
  (the target before the split, the skip of nothing-counts, the bucket by side
  and basis, the overflow checks); `Activity::totals`; `Basis::parse`;
  `Ledger::{set_party_creditor, check_set_party_creditor, creditors_of,
  is_closing_entry}`. Expected equivalent: `Party::tin_last4`'s `or_else`
  order swapped (TIN and W-9 facts never disagree, parties INVARIANT 2a,
  enforced on replay).
- [P3 1099s] `form1099.rs` (`plan_decision`, `apply_decision`,
  `check_new_decision`'s decided-before test, `in_force`/`in_force_before`
  (`<` against `<=`), `vendor_1099_report`'s status branches (each `>=`, `<`,
  `max(.,0)`, `min(.,0)`), the listing filter, the not-reportable and
  undetermined routing, the R6 test (`< 0`, credit side, `refund_accounts` per
  account type), `Roles::new` (which methods' accounts are financing, which a
  card's), `split_share` (the floor corrections, the sign), `vendor_part`, the
  unresolved fallback, `decisions_during`, `untagged_payments` (`> 0`, each
  skip, each debit kind), `decision_changes`); `kernel/` (`payment_bucket`,
  `split_payment`, `net_buckets`); `instruments.rs`,
  `Ledger::check_add_instrument` (each refusal), `set_entry_instrument` (the
  chain), the reversal step's copy, `set_vendor_w9_flag`.
- [P3 parties and 1099s landed together] `parties::card_accounts` (the
  recorded-cards branch, the gift and other-instruments exclusions).
- [P3 asset basis] `kernel::basis_figures` (min for max, the sign of the gain,
  purchase to a contribution); `Ledger::accumulated_posted` and
  `assets::run_chain_entries` (`<=` for `<` on the entry and reversal dates,
  the disposed-to-0 branch, the alternating sign); `live_depreciation_run`'s
  reversal test; `check_depreciation_run`'s arms; the register filter
  `acquired <= as_of` and `asset_acquired_date`'s min; `AssetBasis::check`,
  `check_journaled`, `check_legacy_journaled`; the acquisition and in-service
  date refusals; the disposal floor; `tax_capital::RunningSplit` (the sign, the
  zero case, the snap to ten places, `unsplit`), `tax_capital::entry_parts`
  (the member set, the date order, the reversal's take-back), `entry_property`
  (the mismatch branch, the unknown sum); the open-item conditions
  (`in_service`, the disposal window); the reconciliation's signs.
- [P3 surface review] `kernel::entry_movements` and `kernel::flows_of` (the
  split of `entry_flows`; the same mutants as before; the earlier P3 lists
  stand, `Ledger::depreciation_runs` was `depreciation_runs_ever`).
- [P3 projects] `check_set_project`'s arms (ended_on with active/paused, `<`
  vs `<=` on the dates, the duplicate name's self-exception, case folding),
  `ProjectFacts::check` (the link limit, whitespace, duplicates);
  `kernel::unrecovered_cost` (`max`, the sign); `project_figures`' class
  filter, 240-month window and closing-entry exclusion; `project_entries`'
  normal-side sign and balance-sheet zero; `check_link_to`'s feature check.
- [P3 project snapshot] `contribution_margin_pct`'s `<=` and rounding
  strategy; `project_figures`' opening net and running sum;
  `profit_and_loss_counted`'s counts; `Standing::of`'s order.
- [Documents take a project] `document_parts` (first-appearance order, the
  `contains` test); `ensure_document_lines`' `any`;
  `parse_document_lines`' arms (null, absent, out of `u32`);
  `document_projects_rule`'s branch.
- [P4b S1 A] `stands_on`'s count and in-order `take_while`; `doc_state`'s
  movement arms and `overdue_days`; `doc_status`'s order and its Overpaid and
  Unattached arms; `check_hand_line`/`check_control_lines` (the
  reversal-mirror exemption); `control_role_of`'s two clauses and the
  exemption's even-depth test; `check_assign_role`'s SCENARIO 6 and its
  `controls` filter; `standing_payments`' `!reversal`; `holds_role`'s type
  check; `bounds_kept`'s `>`; `payment_room`'s `from`; `tag_replayed`'s side,
  amount match and one-line rule; `refresh_doc`'s settled sum; the aging's
  `<= 0`; `check_document_reversal`'s date check; `control_check`'s chain
  netting.
- [P4b S1 B] `PaymentDetails::check` (the newline test, the 200-character
  bound, a blank reference as none); `PaymentDetails::description` (the
  " (ref R)" suffix, the trim, a blank reference leaving the base).
- [P4b S5] `Ledger::mark_sent`'s refusals (unknown invoice, a send dated
  before it, `DocumentVoid`, empty `to`, each of the three `check_text` calls;
  the note's check is stricter than the plan, to keep a full TIN out of the
  journal); `SentVia::parse`'s arms and `other:` prefix; `SendKind::parse`;
  `last_sent`'s `max`.
- [P4b S6] `kernel::settle`'s length check, each negative check, the
  fee-above-cash test and both checked adds; `Ledger::settlement_lines`'s
  kind/party checks, duplicate-document check, per-application `cash +
  discount` bound, discount window (`<= max`, `<= by`, "has a reason"),
  asset-bill loop, fee-on-bill refusal and row order (payment lines,
  discounts, fee, cash); `check_discount`'s `within` conjunction and `because`
  arms; `replay_*_payment_at`'s line/amount/account/side match and the discount
  line's tag; `bills_due`'s `through` filter, discount-window test and
  running-total grouping; `aging_documents`'s outstanding filter and bucket.
- [P4b S7] `Ledger::write_off_steps`' cash-basis comparison
  (`eq_ignore_ascii_case`, the early return), order of checks (amount before
  the day, the day before the room), the `amount > room` bound and its `room <
  owed` message arm, the `WriteOff` tag, `least_owed_from`'s `max` and its
  `min` over later days (shared with `payment_room`),
  `replay_invoice_write_off`'s movement, `doc_state`'s `written_off` arm.
- [P4] `evidence::requirement`'s exemption arms (reversal, closing, schedule
  month, depreciation run, disposal origin, payroll remittance origin, a
  tagged document line, a payroll run) and their order, the split-group branch
  taken only for a `Draft`, `Policy::reason_for`'s three comparisons (required
  account, `<=` the threshold, every code exempt); `Ledger::origin_exemption`;
  the replay arms that note `AssetDisposal` and `PayrollRemittance`;
  `Ledger::discard_draft`'s empty-reason and posted refusals and the side
  tables it clears; `set_draft_state`'s `check_text`; `stamp_unstamped` and
  `expect_posted_seq` (a mutant that stamps the wrong line shows in
  `posted_seq_is_the_posting_lines_seq`).
- [P6] `ledger-core::evidence`: `checked`'s trims, the zero number, the
  negative amount and the empty-annotation refusal; `next_receipt_number`'s
  `saturating_add`.
- [P7] `parties.rs` `tin_gap` (the space-run arm, so four spaces count once;
  `count <= MAX_TIN_GAP`; the invisible skip; the `grouped` arm), `tin_space`,
  `grouped_tin_separator` (each of `,`, `(` and `)`), `grouped_tin_runs` (each
  shape, the `n > 0` join, the nine-digit check), `full_tin_runs`'s
  `extend(grouped_tin_runs(..))`.
- [P3 IIF] `form1099.rs`'s `through` bound; `parties.rs` `tin_separator`'s
  arms and `tin_invisible`, and the gap that doesn't count them (with [P7]'s
  scanner items above).
- [P13] the bookspec loader's party, payee, decision and payment-method
  setup; its exact-spelling filters; `check_k1`'s `cash_accounts` check;
  `documented_tools` (its own sample checks it); `may_refuse` for write-offs.

### ledger-store

- [P2 slices 3 to 8] its 34 triaged survivors; slices 7 and 8 from scratch:
  `backup.rs`, `root.rs`.
- [P3 odd cents] `close_to_from_journal` and `close_period_to` (the tag
  mapping; `since_seq`'s parse; a tag that isn't text; the feature
  declaration); `format::declared_knowing`.
- [P3 rename and defaults] `Store::{ensure_feature, ensure_features,
  journal_settings (its feature), add_account, add_account_with_tax,
  journal_account_added, ensure_control_account, rename_account,
  set_account_tax, journal_account_tax}`, the `account.renamed` replay and
  projection arms, `format::setting_feature`, `ops::report_columns`.
- [P3 parties] `Store::{set_party_creditor, ensure_feature}`.
- [P3 1099s] `form1099.rs` (each decode check, `newer_content`), `store.rs`
  (`ensure_feature`, `set_vendor_1099`'s unchanged path, `set_vendor_w9_flag`,
  `add_instrument`, `set_entry_instrument`'s no-op, the replay and projection
  arms, `sqlite_reversal_chain`).
- [P3 format upgrade] `format.rs` (`current`, `upgrade_to`, `adds`,
  `require_format`, `require_feature`), `store.rs` (`create_in_format`,
  `ensure_format`, `ensure_feature`, `upgrade_format`), `root.rs` (adoption's
  upgrade and its verify), `backup/read.rs` (`prove_local`).
- [P3 asset basis] `asset_basis_from_journal` (newer vs corrupt); the
  projection loader's two key sets.
- [P3 projects] `project_set_of` (newer vs corrupt); `Store::add_project`'s
  "facts beyond the default" test (one line vs two); `set_project`'s unchanged
  short-cut; `subject_feature`.
- [Documents take a project] `add_document_parts`' tag index.
- [P4b S6] the `documents_v2` condition (more than one application, any
  discount, a fee) and the `line`/`discount_line`/`fee_line` arithmetic.
- [P4b S7] `Store::write_off_invoice`'s evidence arms (the `check_linkable`
  call, the already-linked-to-the-invoice check, the blob-before-journal
  order, the `File`/`Existing` link steps) and the feature gate.
- [P6] `attach`'s live-record lookup and link arms, `extract_and_journal`'s
  text/blob branch and status mapping, `extraction_for`'s triple (attachment,
  extractor, version), `withdraw_attachment_as`'s `duplicate_of` arm and
  feature check, the `verify` text-blob loop, the projection arms' conflict
  keys.
- [P8] `Store::figure_head` (the `NOT_FIGURES` list: a type wrongly in it
  lets a stale audit stand, a type wrongly out of it makes an audit stale at
  its own filing), `find_audit_run`'s four equalities, `record_audit_run`'s
  idempotence return, `attest_receipt`'s amount rule (the debit total or any
  one line) and date equality, `run_for_period`'s `through_seq == head` and
  `through >= period.end`; `Integrity::check`'s intact-blob set and
  `Store::disk_check`'s snapshot load and `Unreadable` arm [U0b].

### ledger-import

- [P3 IIF and as-of] `iif.rs` (each `breaks` arm, the control, quote and
  `None` arms of `each_piece`, the deunicode post-mapping, `segment`'s colon,
  trim, cut and "?" fallback, `tag`, `with_tag`'s room, the clash loop's depth
  bound, rounds and tag, `journal_to_iif`'s clash and length refusals, the
  number rules, the memo cut, each `changes` comparison and its order,
  `warnings`' grouping, order and masks, `shown`, DOCNUM, `EOL`); `pdf.rs`'s
  fallback font; `iif_accounts`' type filter on parents and `apart_from`,
  `parents_first`, the `AtTopLevel` change, the TIN note's condition and
  `receivable_payable`; `fonts.rs`.
- [P3 cash flow] `report::cash_flow`.
- [P6] `extract`: the caps' comparisons (`MAX_BYTES`, `MAX_PAGES`,
  `MAX_TEXT_BYTES`, the `cap_text` boundary walk), `extract`'s order (PDF by
  type or magic, XLSX by type or extension, then plain text), `found`'s
  blank-text arm; `pdf_lines`' page `take`, baseline rounding and
  left-to-right sort; `page_png`'s scale floor and page bounds; `xlsx_text`'s
  shared-string index, the `t="s"`/`inlineStr`/`b` arms and the sheet-name
  filter.

### ledger-config

- No unit recorded a target for this crate since its 2026-10-14 run (55 caught
  of 55 viable); the run (`just mutants-config`) confirms it still holds.

### ledger-mcp

- [P2 slices 3 to 8] `local.rs` (45 survivors) and `server.rs` (31); slices 7
  and 8 from scratch: `backup.rs`, `tools/backup.rs`, `local.rs`, `admin.rs`.
- [P3 odd cents] the MCP's `close_period` and `list_periods` fields.
- [P3 IIF and as-of] `server.rs` (the iif report, range and as_of checks,
  `warnings`, the package note).
- [P3 cash flow] `cash_flow_out`, `cash_flow_csv`, `export_cash_flow`,
  `settings_problems`.
- [P3 rename and defaults] `show` (the option refusals, the resolve, the
  `shown` wording), `show_report_dates`, `rename_account` (its notes),
  `add_account`, `import_chart_csv` (both loops), `profit_and_loss_by_class`'s
  range, `export_journal`'s period, `described`, `uncategorized_warning`,
  `created_uncategorized`, the digest's `uncategorized_accounts`,
  `handbook::period_rule`.
- [P3 parties] the server's `parse_basis`, `party_activity`,
  `entry_parties_out` (direction, cash, in_kind) and `update_party`'s
  creditor_of diff.
- [P3 1099s] `tools/instruments.rs` (`decision_in`'s refusals,
  `filed_year_warnings`' closed and due tests, `resolve_instrument`,
  `add_instrument`'s warnings), `server.rs`'s `set_vendor_1099` (the W-9-only
  path) and `set_w9` (the feature declared first, only when the flag changes).
- [P3 parties and 1099s together] the server's `vendor_1099` (`through`'s
  year check, the unknown-code check, the accounts passed) and `update_party`'s
  feature declaration.
- [P3 format upgrade] `backup.rs` (`upgrade_format`,
  `UpgradeFailed::parts`), `local.rs` (`upgrade_format`, the List's
  `format_upgrade`, `waiting`), `server.rs` (`with_store_mut`),
  `tools/kept.rs` (the first next step, `format_upgrade`), `admin.rs`.
- [P3 asset basis] the MCP `aliased` logic (both given and differing).
- [P3 projects] the decision `projects` omit-when-empty; `late_tag_note`'s
  `is_over`; `remember_footer`'s threshold.
- [Documents take a project] `document_notes`' dedup and its `invoice` flag;
  `on_spec_invoice_note`'s kind test; `document_line_json`'s `if let`.
- [P4b S1 B] the server's `payment_details` (id or label resolution, an
  unknown instrument refused); `payment_out` (as of the end of the books,
  `remaining` from outstanding, `status` from `key()`); `doc_ref` (trim and
  case, the two kinds, anything else refused); the `void_document` handler
  (the status it answers, `map_or("void", ..)` after the day);
  `control_check_out` (`agrees` as zero difference and no unattached line and
  nothing needing attention, each field's mapping, the invoice/bill kind);
  `control_problems` (one message per unattached line and per document, both
  loops); the digest that includes it and the `verify` check that refuses a
  nonzero difference.
- [P4b S2] the `documents` handler's status arms (`"all"`; `"open"` as
  `!st.outstanding.is_zero() && key != "void"`; `"overdue"` as
  `st.overdue_days > 0`; `key == other`), the party compare, `due_by`'s `>`,
  the `(due, id)` sort, the `outstanding_total` sum; the `document` handler's
  `l.date <= as_of` timeline filter, `stands`/`reversal` from `stands_on`,
  `movement_key`'s arms, `parse_doc_ref`'s split, parse and kind;
  `DocStatus::key`'s arms.
- [P4b S4.5] the handbook's `documents_v2_rule` both arms and the server's
  `documents_v2` feature test.
- [P4b S5] the handler's `kind` default (`original` when `sends` is empty,
  `reminder` after), its `to` fallback (bill-to, then party, then refused) and
  `by` fallback; `sent_via`'s arms and empty fallback; `send_kind`'s error
  arm; `invoice_id`'s `invoice:` strip; the replay reader's `newer_content`
  arms for an unknown channel or kind.
- [P4b S6] `aging_csv`'s tie-out columns and `aging_statement`'s totals.
- [P4b S7] the handler's amount default, exactly-one evidence check, and the
  preview's clone.
- [P6] `evidence`: `find_attachment`'s exactly-one selector, the hex check and
  the text length floor; `consolidate_duplicates`' grouping (`< 2`), the
  keep/dups split, the evidence `left == 0` gate, the keep `withdrawn` test,
  the unlink dedup and the `withdrawn` count; the annotation amount/date parse
  and the next number; `get_receipt`'s view arms, the 8 KiB cut, the 64 KiB
  hand-over threshold and `page - 1`.
- [P7] `tin_files::tin_shaped`'s comma in each rendering and
  `holds_printed_tin`'s comma join; `access::masked`'s string arm. A deleted
  arm leaves a TIN the old scanner passed readable or unmasked; the truth
  table and the property catch it.
- [P9a] `Isolation::parse`'s `same_user`/`advisory` and
  `service_user`/`enforced` arms; `Isolation::label`'s two strings;
  `start_out`'s `self.isolation.label()` (a mutant restoring a literal must
  fail the two-door test); `local::tunnel_address`'s `is_loopback` test (must
  fail `the_tunnel_door_binds_loopback_only`, in both halves); the `--http`
  arm's `args.peek()` guard and default `127.0.0.1:7411`; `tunnel.is_some()`
  and the bind failure path (ready after the try; a failed bind not fatal);
  `open_with`'s `isolation` into `Served` and `BooksServer::new`'s copy (must
  fail `isolation_label_is_enforced_under_the_unit`).
- [P4] `Preview::operation` (the keys it drops: `confirmed`, `preview`,
  nulls) and `Preview::check`'s three arms (missing, equal, different);
  `post_entry`'s draft payload (each field); the digest's `since_seq`
  comparison (`>`), its `as_of` bound, the `zero_net_accounts` branch and the
  `never_reconciled` split; `report_status`'s three open conditions; the
  open-drafts refusal's `<= as_of` and its decision.
- [P5] `next_steps::apply`'s three branches (an error, a result without an
  object, the normal path) and the `mutating` test that gives `head`;
  `tool_steps`'s confirm branch (`!confirmed` and a `preview`), the
  `receipt_missing` pair before it, each tool's arm; `attention_steps`'s
  subject match (entry against invoice) and its `Problem` severity for
  `required`; `subject_of`'s precedence; `guards::from_refusal`'s structured
  and worded branches and `Guard::remedy_tool`'s table; `prompts::checked`'s
  token test and each `Check` shape (month length and calendar, year length,
  the word list); `prompt_get`'s extra-argument and missing-argument
  refusals; `describe::subjects`'s per-prefix id choice, `describe`'s
  `settings.set` key list and TIN mask, `history`'s `>` on `after_seq`, its
  `limit` cut and `more`; `check_convention_source`'s three equalities,
  `check_decision_source` and `check_open_item_source`'s equal-source and
  empty-reason refusals; the three `apply_*_source` arms (a mutant that also
  bumps `revision` or `seq` shows in `a_source_only_revision_is_journaled`);
  `books.start`'s fit order and `reconciliation` split.
- [P8] `audit::statements`' order of checks and `sort`; each `check_*`
  predicate's comparison (`check_trial_balance`'s `balanced`,
  `check_articulation`'s `!=`, `check_split`'s `> unit`, `check_register`'s two
  conditions, `check_cash_flow`'s three arms, `check_control`'s `difference`,
  unattached and `Overpaid` arms); `evidence`'s three arms (Required, the
  reversal exemption and the policy test that lists it, the plain exemption)
  and its receipt-set lookup; `closed_net`'s sign for revenue and expense;
  `AttestationBar::counts` (each of the four conditions, `>=`, the `full`
  branch, the `disagrees` early return) and `parse`; `Scope::full_bar` and
  `serves_handoff`; `integrity_findings`'s eight arms; `backup_findings`'
  three conditions; the export gate (`cpa_audit_standing`'s four conditions
  and its feature test, the `refuse`/`warn` split, the reason's trim).
- [P10] the `DEFECTS` table's file/name lookup (a `starts_with` on
  `fn <name>(`; the `#[test]`/`#[ignore]` window of eight lines above it) and
  the scopes-line scan in `defect_20_*`: a mutant that widens the window or
  drops the `ignore` check survives only if no ignored or untested name is in
  the table, so the table is the oracle.

### ledger-package

- [P3 IIF and as-of] `iif.rs` (`<=` in the as_of filter, the closes filter,
  the FIXASSET date filter); `package.rs` (the cash and financing resolution,
  the register's presence, the 1099 `through`, the README's IIF line, closes
  sentence, warnings block and 1099 wording).
- [P3 rename and defaults] `statement_range`, `as_of_date`, `pnl_statement`,
  `bs_statement`, `cash_flow_statement`, `year_earnings`, `build_package`'s
  fiscal year.
- [P3 1099s] `vendor_1099.rs` (the CSV columns, every note's guard,
  `may_file`, `missing_w9`'s suffix), `package.rs` (tin_gaps, the README line).
- [P3 parties and 1099s together] `Settings::with_accounts` (each list's
  fallback).
- [P4b S4.5] `invoice::payment_methods` (the `qr` flag read, `link` appended
  as a last line, the QR only when a link exists); `page_of`'s
  snapshot-else-party choice for the bill-to, the contact, address, phone,
  email order of the bill-to lines, the seller email's snapshot-else-company
  fallback, the blank-footer filter; `invoice_document`'s stamp arms and
  `InvoiceVersion::Current { as_of }`.
- [P4b S3] `InvoiceStamp::text`'s five arms and `template_data`'s
  `stamp_draft` test (`== Draft`); `invoice_document`'s stamp match (Void, then
  Paid with `last_paid`, then `overdue_days > 0` before PartiallyPaid, then
  none); the settled loop (`movement == Payment`, `!reversal`, `l.date >
  as_of`, `!stands_on`, the negated amount, the method and " · ref " suffix
  parsed back out of the description, `last_paid`); the re-created-copy branch
  (`number: format!("Invoice {id}")`, `terms: None`, the `note` naming
  `today`); `dollars`' sign handling and `format_amount`'s parenthesized
  negatives; `template_data`'s no-lines refusal. Expect survivors in
  `PartiallyPaid` (no sample is part paid and not yet due) and `Draft` (only
  S4's preview reaches it) until a test asserts them.
- [P4b S4.5] `invoice_pdf::dollars` (the negative arm) and `unit_price`
  (`scale() <= 2`, the exact arm), `quantity_detail`'s both-or-neither match,
  `note_text`'s three arms (re-created, both, note only).
- [P4b S5] attention: `invoice.number.is_some()` (the legacy exemption),
  `Open | Partial`, `sends.is_empty()`, the `checked_add_days` `unsent_days`
  comparison (`>`), `overdue_days > 0`, the `sends.max()` last send, the
  `reminder_days` comparison (`>`), each item's target (`Target::Invoice`) and
  its `books.mark_sent` step args.
- [P6] attention: the extraction `seq` comparison and the `Failed` filter, the
  owed-account name test, the credit side and the `settles_entry` skip.
- [U0b] `attention`: `origin`'s arm order (a reversal before its schedule, a
  bill before its payment) and `entry_refs`' keys; `missing_receipt`'s
  conjunction (the `Journal entry | Recurring` origin, `reversal_of` none, no
  receipts, the policy); the `> 3` combine and its `try_fold`; `w9_missing`'s
  three clauses (no W-9, files a 1099, the vendor not marked on file) and
  `files_1099`'s `any`; `paid_this_year`'s `max` (today) and `min` (Dec 31) and
  its `paid - received`; `depreciation_due`'s `in_effect` filter,
  `period_month` (`1..=12`) and `!is_zero`; `period_month`'s split; the
  severity arms (undetermined 1099, refuse tax category, parties require);
  `dollars`' thousands grouping and negative-zero test.

### ledger-host

- [P2 slices 3 to 8] pass 2; `commands.rs`.
- [P3 format upgrade] `host.rs` (`consent`, `consented`), `commands.rs`
  (`consent_now`, `upgrade_format`, `offer_upgrades`, `offer_upgrade`,
  `upgrade`, `book_line`, `upgraded_lines`, `upgrade_explained`,
  `ASKED_UPGRADES`).
- [P9a] the host's `server_flags` extension and `parse_args`' passthrough of
  `--isolation` and its optional `--http` value.
- [P11a step 0] `tokens.rs`'s `os` modules are not reachable by mutation
  testing (they need the real OS store); the `Items` logic they share is,
  through the file store.
- [U0e] `tokens.rs`'s `Keeper::set` (the temporary file's mode and the
  rename: a mutant that writes the final file directly or wider must die on
  `a_token_file_is_owner_only`), `Keeper::get`'s `NotFound` arm (must die on
  `an_unreadable_token_file_is_an_error_never_no_token`), `Keeper::delete`'s
  `NotFound` arm, `Account::key`'s three parts
  (`an_account_names_the_root_by_hash_and_the_book_and_token`);
  `bridge.rs::token_file_refusal`'s `holds_token` guard.
- [P11c] `winsec::is_private`'s three refusals (owner, missing DACL, an allow
  entry for anyone else) and the ACE types it skips; `ipc::Endpoint::new`'s
  hash input (a mutant that drops the lower-casing or the prefix strip splits
  one root into two pipes: found only by two processes spelling the path
  differently); the Windows `StdStream::read_some`'s deadline comparison and
  `BROKEN_PIPE` arm; `Listener`'s `IDLE_INSTANCES` pool (a mutant making it 1
  passes every test but `many_clients_at_once_all_connect`);
  `start.rs::host_env`'s list. None of the Windows arms is reachable by
  `cargo mutants` on Linux: they run on the Windows job only.
- [P11a steps 2 and 3] `update.rs`'s `verify` (a mutant that drops the sha or
  signature check must die on `unsigned_update_refused`'s sha and key cases),
  `refuse_if_consented`'s two comparisons (the feature one is covered by
  `rollback_refuses_after_a_book_consented_to_a_newer_format`; a case with a
  higher format number is a gap to add), `swap_in`'s temporary-then-rename
  (`update_is_atomic`), `healthy` (`failed_update_rolls_back`),
  `install_kind` (the marker test), `parse_version`'s rejections.
- [P11b] `commands::make_books_home_in` (the `!path.exists()` test that keeps
  a person's `AGENTS.md`; the merge that dedupes the allow rule;
  `BookId::parse` before any path is joined); `find_agent_in` (the order PATH
  then the installer folders; `is_program`'s mode test); `start_agent_in` (the
  `Missing` arm); `first_run_state`'s three fields; `set_first_passphrase`'s
  already-set refusal.

### ledger-vault

- No target of its own was recorded by any unit. The recipe `mutants-vault`
  runs the crate's `tests/vault.rs` and the `ledger-cli` suites that reach the
  vault (`spec_vault.rs`, `tin_files.rs`); whatever survives is judged in the
  run.

### ledger-cli

- [P2 slices 3 to 8] `ledger-cli` from scratch (the argument handling, the
  server and bridge modes). The run is `just mutants-cli`.
- [P9a] the `--isolation` and `--http` flags as the executable passes them on.

### Not mutated

- [P11b] `ledger-gui`: `dock::key_bytes` (the modifier parameter's arithmetic,
  the Ctrl-letter byte, the app-cursor switch, the Alt escape), `dock::color`'s
  cube and gray ramps and its bold brightening, `Session::resize`'s equality
  early return, `Welcome::steps`' choice of `now` (each arm), the passphrase
  length and equality gates, the `agent_later` flag. The viewer has no
  mutation run (owner, 2026-10-18); these are for the viewer's own tests.
- [P3 rename and defaults, P3 1099s, P3 IIF, P4b S2 to S4.5, P7] the viewer
  items (`view_model.rs`, `show.rs`, `owed_to_member`, `party_what_for`,
  `share_text`, `Filter::keeps` and its sorts and labels, `document_of`,
  `details`, `invoice_name`, `issued_copy`, `viewer discount_by` and
  `days_overdue`, `menu.rs`'s note, `ui/theme.rs` `bundled_fonts`): covered by
  `view_model.rs`, `show.rs` and `read_only.rs`, not mutated.

### bookspec (its own repository since P13 step 6)

- [P13] `rules::build`'s area ordinals; `RuleId::parse`'s prefix, area,
  digit, leading-zero and zero checks; `rule_for_refusal`'s mapping arms;
  `schema::is_exact_decimal`, `is_date`, `is_month`, `is_month_day`,
  `check_amount`'s positivity; `Example::validate`'s closed-list arms, the
  one-kind rule, `reverses < n`, shares summing to 1, `after` bounds, the
  command's accepted-or-refused exclusivity, the `only` table;
  `Query::is_complete`'s membership; `Refusal::of_reason`'s fallback; the
  runner's `compare`, `Outcome`'s mapping and `run`'s "claimed but no example"
  arm; the adapter's `event_of`, its `depreciation_schedule` month span and
  every `answer_*` figure against the loader's same check (the two must agree
  on all examples).
- [P13 steps 4 and 5] the adapter's `refusal` arms (`UnbalancedEntry`,
  `NegativeAmountLine`, `ZeroAmountLine`, `FinerThanMinorUnit`,
  `ParentTypeMismatch`, `EntryAlreadyReversed`, `ClosedPeriod`), each pinned by
  the example that expects it, and the `money` closure's positivity test;
  `rule_for_refusal`'s new arms; `check_amount`'s `positive` flag; `derive`'s
  `refusal_justified` arms, `Model::post`'s close, `signed`'s date window and
  `closings` flag, the accounting-equation check; the spec test's pin search.


## Backups in plain folders (P15 section 9, D-91, D-92)

The form is files written once (docs/backups.md), so what is tested is what
the files promise, in four layers.

- `ledger-store` `tests/backup.rs` (22 tests, about 35 s): the form on disk
  and that a second backup only adds files; other or newer history never
  written; a disk that is gone never made again; two writers; a loser of a
  manifest number; a death at every write point of a second backup (the
  program is made to die at each write point in turn: what is left restores,
  and the next run goes on); a stop; a flipped, cut or emptied piece, sealed or
  not; a damaged newest backup falling back to the one before and saying so; the
  passphrase (counts and sizes only, a wrong one never yields books and is
  told from damage, a changed one a new set beside the old, the key private);
  the single file; the removed tests' promises (a purged vault, a scratch file
  left behind, a stored file that doesn't match its name, a drill of this book's
  history only, the local backup proof, a link never followed, a drill stopping
  inside its phase).
- `ledger-store` `tests/backup_props.rs` (5 properties, 5 cases each, about
  30 s): a destination only grows; the destination as of any manifest restores
  to a prefix of the books; random interleavings of two writers; any flipped or
  cut piece is found; no wrong passphrase yields books.
- `ledger-cli` `tests/backups.rs` and `tests/book_open_close.rs`: the server and
  the admin socket on a real root of its own.
- `ledger-mcp` `backup.rs`, `local.rs` (the format upgrade's proven local
  backup), `ledger-store` `tests/root.rs` (restore's phases).

What each removed test of the git form is now (git, its locks and its output
are gone; a promise is either held by a new test or named as gone):

| Removed | Now |
|---|---|
| `a_missing_git_says_how_to_get_it`, `the_mac_stub_is_not_a_git_until_the_developer_tools_are_there` | gone: nothing is installed for backups; `no_package_depends_on_another_program_for_backups` |
| `a_backup_is_the_book_and_proves_whole` | `a_backup_is_the_book_and_proves_whole` |
| `a_folder_targets_hooks_never_run`, `the_archives_own_hooks_never_run`, `the_owners_git_configuration_never_spoils_a_backup`, `no_attributes_rule_changes_a_byte`, `no_ignore_rule_leaves_a_file_out`, `a_file_git_wont_take_fails_the_backup`, `what_git_said_keeps_whole_lines_and_drops_its_progress`, `what_git_said_cut_short_ends_at_its_last_whole_line`, `local_addresses_are_told_from_networked_ones`, `a_repository_with_settings_of_its_own_is_never_pushed_to_or_read` | gone: no program runs, no rule or setting of anyone's can change a file, and there are no addresses; bytes are held by `any_whole_manifest_restores_a_prefix_of_the_books` |
| `a_target_that_moved_on_is_never_overwritten` | `a_destination_of_other_books_or_another_history_is_never_written` |
| `a_missing_folder_or_a_strange_address_is_said_plainly`, `a_backup_folder_gone_from_a_connected_disk_is_never_made_again` | `a_disk_that_is_gone_is_never_made_again_where_it_should_be` |
| `a_purged_vault_leaves_the_next_backup` | `a_purged_vault_leaves_the_next_backup_and_not_the_earlier_ones` |
| `a_lock_left_behind_never_stops_the_next_backup`, `the_archives_age_rule_at_open`, `removal_after_a_stop_goes_through_the_handle_opened_before_the_command`, `a_lock_left_in_a_folder_target_by_a_kill_is_never_removed_but_reported`, the `git_locks.rs` tests | gone: the form has no lock to leave; `a_scratch_file_left_by_a_dead_program_never_stops_the_next_backup` |
| `a_backup_with_a_changed_stored_file_or_a_busy_scratch_is_refused` | `a_stored_file_that_does_not_match_its_name_is_refused_and_nothing_is_written` |
| `a_drill_proves_this_books_history_only` | `a_drill_proves_this_books_history_only` |
| `the_archive_proves_to_hold_the_book_as_it_is_keys_and_all` | `the_local_backup_proves_to_hold_the_book_as_it_is_keys_and_all` |
| `a_backup_holding_a_link_or_a_stranger_is_refused_before_checkout` | `a_link_in_a_backup_is_never_followed`; the names in a manifest are checked on read |
| the five tests of a git stopped by SIGTERM, killed after the grace, left quiet or cancelled, and `a_push_stopped_during_the_pack_transfer_leaves_both_repositories_whole` | gone: no process is stopped; `a_program_that_dies_at_any_write_leaves_what_proved_whole_before`, `a_stopped_backup_leaves_what_proved_whole_before` |
| `a_drill_stops_inside_the_phase_it_is_told_to_stop_in` | `a_drill_stops_inside_the_phase_it_is_told_to_stop_in` |
| the `drain.rs` tests (a pipe another process holds) | gone: nothing is piped |
| `book_open_close` `a_close_that_stops_git_in_a_commit_or_a_push_...`, `a_lock_a_kill_leaves_in_the_backup_folder_is_reported_and_never_removed_by_the_server` | `a_close_is_not_answered_while_its_backup_still_runs`; the lock one is gone with locks |
| `ledger-cli` `backups.rs` `books_restored_beside_their_original_leave_its_repository_alone` | `restore_beside_existing_books_and_on_a_clean_install` (a copy backs up to a folder of its own) |
| `a_failing_target_waits_while_the_others_carry_on` | `a_failing_destination_is_not_tried_again_after_each_write` (one destination) |
