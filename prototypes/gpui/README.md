# Wanderbooks GPUI 0.3.0 Evaluation Prototype

Isolated nested Cargo workspace (`prototypes/gpui/`) evaluating a potential port of
Wanderbooks' Overview screen and terminal dock to `gpui = "0.3.0"` + `gpui_platform = "0.3.0"`
from crates.io, while leaving the shipping `egui` viewer (`crates/ledger-gui`) and root
workspace completely untouched.

## What This Prototype Demonstrates

- **Real in-memory demo ledger (`src/demo.rs`, `src/model.rs`)**: Builds 12 months of
  `Juniper Studio LLC` purely in memory via `ledger_core::Ledger` commands (no disk I/O,
  no live books, no copied financial arithmetic). All figures come directly from
  `ledger-core` public APIs (`balance_sheet_as_of`, `profit_and_loss_for_period`,
  `balance_series`, `balance_history`, `pnl_by_interval`, `doc_state`, and `kernel` math).
- **Overview prototype (`src/overview.rs`, `src/charts.rs`, `src/theme.rs`)**:
  - Wanderbooks Light and Dark palettes (exact hex colors from `crates/ledger-gui/src/theme.rs`)
    with live theme toggle (`Light` / `Dark`, or keyboard shortcut `t`).
  - Existing bundled fonts loaded directly from `crates/ledger-gui/assets/fonts/`
    (`InterTab-Regular.ttf`, `InterTab-SemiBold.ttf`, `InterTab-Bold.ttf` as `"InterTab tnum"`,
    plus `Hack-Regular.ttf` as `"Hack"`).
  - Page lead sentence, 8 responsive KPI tiles (with 12-month cash sparkline), full-width
    "Needs attention" card (severity pills, "Show N more" / "Show fewer", copyable prompts),
    "Cash over time" step-line chart (`canvas` + `PathBuilder`), "Income and spending by month"
    grouped bar chart, "Where the money went, this year" horizontal expense bars, and
    "Recent activity" feed.
  - Real click drilldowns (KPIs -> Cash / Balance Sheet / Profit & Loss / AR / AP; grouped bar
    month -> month P&L; expense bar -> Account postings; recent row -> Entry lines; Back to Overview).
  - Responsive layout from **360×400** (phone/tiling narrow) through **1440×920** (desktop).
- **Terminal rendering & focus routing (`src/terminal.rs`)**:
  - Real `alacritty_terminal::Term` + `vte::ansi::Processor` rendered with `"Hack"` monospace
    and ANSI colors.
  - Safe in-memory local echo and fixed read-only commands (`help`, `summary`, `accounts`,
    `status`, `clear`, `echo <text>`) — spawns **no** shell or PTY subprocess.
  - Keyboard/focus isolation matching `crates/ledger-gui/src/dock.rs` INVARIANT 4: Overview
    shortcuts (`t` theme, `d` dock, `r` home) run only when Overview is focused; clicking the
    terminal routes typing, `Enter`, `Backspace`, `Up`/`Down`, `Ctrl-C`, and `Ctrl-L` exclusively
    to the terminal; `Esc` releases focus.
- **Headless tests, AccessKit semantics, and offscreen control screenshots (`tests/prototype.rs`, `tests/screenshot.rs`)**:
  - Deterministic headless interaction, drilldown, terminal focus, responsive bounds (`360×400`
    vs `1440×920`), and AccessKit JSON tree verification (`window.debug_a11y_tree_json()`).
  - True offscreen rendering (Metal on macOS, WGPU on Linux) via `HeadlessAppContext::with_platform` +
    `gpui_platform::current_headless_renderer()` (no visible desktop window). The screenshot
    target has its own `main` (`harness = false`) because macOS creates its platform only on
    the OS main thread; libtest runs tests on worker threads. Keep that shape for any test that
    needs the real platform or renderer.

## Key Technical Findings & Blockers

1. **Rust MSRV blocker (`1.99` -> `1.100+`)**: `gpui-macros 0.3.0` calls `str::trim_prefix`,
   which fails with `E0658` on the repository's pinned Rust `1.99` (`mise.toml`). This
   workspace includes `rust-toolchain.toml` pinned to `1.100.1`. Use `rustup run 1.100.1` to bypass the parent mise pin.
2. **Linux `gpui_platform` feature trap**: `gpui_platform = "0.3.0"` default features do **not**
   enable `wayland` or `x11`. Without them, `gpui_platform_linux` silently falls back to
   `NoopTextSystem`, rendering boxes without glyphs. `Cargo.toml` explicitly enables
   `features = ["wayland", "x11"]` so `CosmicTextSystem` shapes and rasterizes bundled fonts.
3. **macOS text feature**: without `gpui_platform`'s `font-kit` feature, macOS likewise uses
   `NoopTextSystem` and draws no text. `Cargo.toml` enables it, and the screenshot test fails
   if the bundled font families are not listed by the text system.
4. **Dependency & license gate (`deny.toml`)**: Passes `cargo deny` against the repo's exact
   `deny.toml` (`advisories ok, bans ok, licenses ok, sources ok`, 0 errors).

## Commands

Run from `prototypes/gpui/` (uses its own `Cargo.lock` and `prototypes/gpui/target/`):

```bash
# Every test, including the offscreen screenshot (no visible window):
prlimit --core=1:1 -- rustup run 1.100.1 cargo test --locked

# Optional: save offscreen 360x400 and 1440x920 control PNGs to a temporary directory:
shots=$(mktemp -d)
prlimit --core=1:1 -- env WB_GPUI_SCREENSHOT_DIR="$shots" \
  rustup run 1.100.1 cargo test --locked --test screenshot

# Headless CLI summary check (no window opened):
prlimit --core=1:1 -- rustup run 1.100.1 cargo run --locked -- --headless-check

# Format & lint:
prlimit --core=1:1 -- rustup run 1.100.1 cargo fmt --check
prlimit --core=1:1 -- rustup run 1.100.1 cargo clippy --all-targets -- -D warnings

# License/advisory/source gate against repository root deny.toml (run from repo root):
prlimit --core=1:1 -- cargo deny --manifest-path prototypes/gpui/Cargo.toml --config deny.toml check

# Interactive desktop window (human use only):
prlimit --core=1:1 -- rustup run 1.100.1 cargo run --locked
```

The manual GPUI workflow builds and tests on Linux, Windows and macOS, and
cross-builds Intel macOS. GPUI 0.3 has no Windows headless renderer, so on
Windows the screenshot target prints `SKIPPED` and renders nothing.
