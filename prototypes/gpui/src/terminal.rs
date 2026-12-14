//! Terminal rendering and keyboard/focus routing experiment backed by
//! `alacritty_terminal`.
//!
//! Safety: pure in-memory local echo and fixed read-only command interpreter
//! (`help`, `summary`, `accounts`, `status`, `clear`, `echo ...`). Spawns NO
//! shell, NO PTY subprocess, and touches NO disk or live books.

use crate::model::{OverviewModel, fmt_dollars};
use crate::theme::{Palette, mono_font};
use alacritty_terminal::event::{Event as TermEvent, EventListener};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::vte::ansi::{Color as TermColor, NamedColor, Processor};
use gpui::prelude::FluentBuilder;
use gpui::{
    Context, FocusHandle, Focusable, Hsla, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Render, Role, StatefulInteractiveElement, Styled, Window, div, px, rgb,
};
use std::sync::Arc;

#[derive(Clone, Copy, Debug)]
struct GridSize {
    cols: usize,
    rows: usize,
}

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

#[derive(Default)]
struct NoopListener;

impl EventListener for NoopListener {
    fn send_event(&self, _event: TermEvent) {}
}

struct StyledRow {
    index: usize,
    runs: Vec<(String, Hsla)>,
    cursor_col: Option<usize>,
}

/// Interactive `alacritty_terminal`-backed local console with safe fixed commands.
pub struct TerminalPane {
    focus_handle: FocusHandle,
    term: Term<NoopListener>,
    parser: Processor,
    input_buf: String,
    history: Vec<String>,
    history_pos: Option<usize>,
    model: Arc<OverviewModel>,
    palette: Palette,
}

impl TerminalPane {
    pub fn new(model: Arc<OverviewModel>, palette: Palette, cx: &mut Context<Self>) -> Self {
        let size = GridSize { cols: 76, rows: 9 };
        let term = Term::new(Config::default(), &size, NoopListener);
        let mut pane = Self {
            focus_handle: cx.focus_handle(),
            term,
            parser: Processor::new(),
            input_buf: String::new(),
            history: Vec::new(),
            history_pos: None,
            model,
            palette,
        };
        pane.feed("\x1b[36mWanderbooks demo terminal\x1b[0m\r\n");
        pane.feed("Try \x1b[32msummary\x1b[0m or \x1b[32mhelp\x1b[0m. Esc to unfocus.\r\n");
        pane.write_prompt();
        pane
    }

    pub fn set_palette(&mut self, palette: Palette) {
        self.palette = palette;
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    /// Feed raw VT/ANSI bytes into `alacritty_terminal`.
    fn feed(&mut self, s: &str) {
        self.parser.advance(&mut self.term, s.as_bytes());
    }

    fn write_prompt(&mut self) {
        self.feed("\x1b[34mwanderbooks>\x1b[0m ");
    }

    /// Current visible screen lines extracted directly from `alacritty_terminal`'s grid.
    pub fn visible_text(&self) -> String {
        let content = self.term.renderable_content();
        let cols = self.term.columns();
        let rows = self.term.screen_lines();
        let mut lines = vec![vec![' '; cols]; rows];
        for cell in content.display_iter {
            let r = cell.point.line.0;
            let c = cell.point.column.0;
            if r >= 0 && (r as usize) < rows && c < cols {
                lines[r as usize][c] = cell.cell.c;
            }
        }
        lines
            .into_iter()
            .map(|row| row.into_iter().collect::<String>().trim_end().to_string())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Extract styled rows from `alacritty_terminal` for rendering in GPUI.
    fn styled_rows(&self) -> Vec<StyledRow> {
        let content = self.term.renderable_content();
        let cols = self.term.columns();
        let rows = self.term.screen_lines();
        let cursor_point = content.cursor.point;
        let mut grid: Vec<Vec<(char, Hsla)>> = vec![vec![(' ', self.palette.term_fg); cols]; rows];

        for indexed in content.display_iter {
            let r = indexed.point.line.0;
            let c = indexed.point.column.0;
            if r >= 0 && (r as usize) < rows && c < cols {
                let fg = map_term_color(indexed.cell.fg, &self.palette);
                grid[r as usize][c] = (indexed.cell.c, fg);
            }
        }

        grid.into_iter()
            .enumerate()
            .map(|(r, row)| {
                let cursor_col =
                    if cursor_point.line == Line(r as i32) && cursor_point.column < Column(cols) {
                        Some(cursor_point.column.0)
                    } else {
                        None
                    };
                // Merge adjacent cells with the same color into runs for fast rendering.
                let mut runs: Vec<(String, Hsla)> = Vec::new();
                for (ch, color) in row {
                    if let Some((last_text, last_color)) = runs.last_mut()
                        && *last_color == color
                    {
                        last_text.push(ch);
                    } else {
                        runs.push((ch.to_string(), color));
                    }
                }
                // Trim trailing spaces from the last run unless the cursor sits there.
                if cursor_col.is_none()
                    && let Some((last_text, _)) = runs.last_mut()
                {
                    let trimmed = last_text.trim_end().to_string();
                    *last_text = trimmed;
                }
                StyledRow {
                    index: r,
                    runs,
                    cursor_col,
                }
            })
            .collect()
    }

    fn execute_command(&mut self, cmd: &str) {
        let trimmed = cmd.trim();
        if !trimmed.is_empty() {
            self.history.push(trimmed.to_string());
        }
        self.history_pos = None;
        self.feed("\r\n");

        match trimmed {
            "" => {}
            "help" => {
                self.feed("Built-in read-only commands:\r\n");
                self.feed("  \x1b[32msummary\x1b[0m   — cash, liabilities, and YTD net income from ledger-core\r\n");
                self.feed(
                    "  \x1b[32maccounts\x1b[0m  — list chart of accounts codes and names\r\n",
                );
                self.feed(
                    "  \x1b[32mstatus\x1b[0m    — company name, date, and attention count\r\n",
                );
                self.feed("  \x1b[32mecho ...\x1b[0m  — echo local text through VTE parser\r\n");
                self.feed("  \x1b[32mclear\x1b[0m     — clear terminal viewport\r\n");
            }
            "summary" => {
                let cash = fmt_dollars(self.model.cash_on_hand);
                let liab = fmt_dollars(self.model.liabilities);
                let net = fmt_dollars(self.model.net_ytd);
                self.feed(&format!(
                    "\x1b[32mCash:\x1b[0m {cash}  \x1b[33mLiabilities:\x1b[0m {liab}  \x1b[36mNet YTD:\x1b[0m {net}\r\n"
                ));
            }
            "accounts" => {
                let mut accts: Vec<(String, String)> = self
                    .model
                    .books
                    .ledger
                    .chart()
                    .all()
                    .map(|a| (a.code.clone(), a.name.clone()))
                    .collect();
                accts.sort_by(|a, b| a.0.cmp(&b.0));
                let count = accts.len();
                self.feed(&format!("Chart of accounts ({count} accounts):\r\n"));
                for chunk in accts.chunks(3).take(4) {
                    let row = chunk
                        .iter()
                        .map(|(code, name)| format!("{code} {name}"))
                        .collect::<Vec<_>>()
                        .join(" · ");
                    self.feed(&format!("  {row}\r\n"));
                }
            }
            "status" => {
                self.feed(&format!(
                    "{} · as of {} · {} attention items · {} recent entries\r\n",
                    self.model.books.company_name,
                    self.model.books.today,
                    self.model.attention.len(),
                    self.model.recent.len()
                ));
            }
            "clear" => {
                self.feed("\x1b[2J\x1b[H");
            }
            other if other.starts_with("echo ") => {
                let rest = &other[5..];
                self.feed(&format!("{rest}\r\n"));
            }
            other => {
                self.feed(&format!(
                    "\x1b[31munknown command:\x1b[0m {other} (try \x1b[32mhelp\x1b[0m)\r\n"
                ));
            }
        }
        self.write_prompt();
    }

    fn clear_input_line(&mut self) {
        let len = self.input_buf.chars().count();
        for _ in 0..len {
            self.feed("\x08 \x08");
        }
        self.input_buf.clear();
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;

        // Escape leaves terminal focus cleanly so Overview shortcuts resume.
        if key == "escape" {
            window.blur(cx);
            cx.notify();
            return;
        }

        // Ctrl-C interrupts current input line (matches dock.rs INVARIANT 4).
        if mods.control && key.eq_ignore_ascii_case("c") {
            self.input_buf.clear();
            self.history_pos = None;
            self.feed("^C\r\n");
            self.write_prompt();
            cx.stop_propagation();
            cx.notify();
            return;
        }

        // Ctrl-L clears viewport.
        if mods.control && key.eq_ignore_ascii_case("l") {
            let saved = self.input_buf.clone();
            self.feed("\x1b[2J\x1b[H");
            self.write_prompt();
            self.feed(&saved);
            cx.stop_propagation();
            cx.notify();
            return;
        }

        match key {
            "enter" => {
                let cmd = std::mem::take(&mut self.input_buf);
                self.execute_command(&cmd);
                cx.stop_propagation();
                cx.notify();
            }
            "backspace" => {
                if self.input_buf.pop().is_some() {
                    self.feed("\x08 \x08");
                }
                cx.stop_propagation();
                cx.notify();
            }
            "up" => {
                if !self.history.is_empty() {
                    let next_idx = match self.history_pos {
                        None => self.history.len() - 1,
                        Some(0) => 0,
                        Some(i) => i - 1,
                    };
                    self.history_pos = Some(next_idx);
                    let entry = self.history[next_idx].clone();
                    self.clear_input_line();
                    self.input_buf = entry.clone();
                    self.feed(&entry);
                }
                cx.stop_propagation();
                cx.notify();
            }
            "down" => {
                if let Some(i) = self.history_pos {
                    self.clear_input_line();
                    if i + 1 < self.history.len() {
                        let next_idx = i + 1;
                        self.history_pos = Some(next_idx);
                        let entry = self.history[next_idx].clone();
                        self.input_buf = entry.clone();
                        self.feed(&entry);
                    } else {
                        self.history_pos = None;
                    }
                }
                cx.stop_propagation();
                cx.notify();
            }
            "space" => {
                self.input_buf.push(' ');
                self.feed(" ");
                cx.stop_propagation();
                cx.notify();
            }
            _ => {
                if !mods.control && !mods.alt && !mods.platform {
                    let text = event
                        .keystroke
                        .key_char
                        .as_deref()
                        .or_else(|| (key.chars().count() == 1).then_some(key));
                    if let Some(ch_str) = text
                        && !ch_str.is_empty()
                        && ch_str.chars().all(|c| !c.is_control())
                    {
                        self.input_buf.push_str(ch_str);
                        self.feed(ch_str);
                        cx.stop_propagation();
                        cx.notify();
                    }
                }
            }
        }
    }
}

impl Focusable for TerminalPane {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TerminalPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        let width = f32::from(window.viewport_size().width);
        let narrow = width < 810.0;
        // Leave room for the outer gutters, border and padding. A Hack cell
        // occupies just under 8 logical pixels at the dock's font size.
        let gutters = if width < 560.0 { 20.0 } else { 40.0 };
        let cols = ((width - gutters - 26.0) / 8.0).clamp(20.0, 76.0) as usize;
        let rows = if window.viewport_size().height < px(520.0) {
            3
        } else {
            9
        };
        if cols != self.term.columns() || rows != self.term.screen_lines() {
            self.term.resize(GridSize { cols, rows });
        }
        let p = self.palette;
        let rows = self.styled_rows();
        let border_color = if focused { p.accent } else { p.border };
        let title = if narrow {
            "Terminal"
        } else {
            "Assistant Terminal (alacritty_terminal)"
        };
        let status = match (focused, narrow) {
            (true, true) => "Focused (Esc releases)",
            (true, false) => "Focused · keyboard routed to terminal (Esc to release)",
            (false, true) => "Click to focus",
            (false, false) => {
                "Click terminal to focus · Overview shortcuts active (t theme, d dock)"
            }
        };

        div()
            .id("terminal-dock")
            .debug_selector(|| "terminal-dock".to_string())
            .role(Role::Terminal)
            .aria_label("Assistant terminal sandbox")
            .aria_description(status)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _ev, window, cx| {
                    window.focus(&this.focus_handle, cx);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .w_full()
            .rounded(px(12.0))
            .border_1()
            .border_color(border_color)
            .bg(p.term_bg)
            .p(px(12.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_between()
                    .items_center()
                    .pb(px(6.0))
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(p.term_fg)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(if focused { p.accent } else { p.faint })
                            .child(status),
                    ),
            )
            .child(
                div()
                    .id("terminal-grid")
                    .font(mono_font())
                    .text_size(px(12.5))
                    .line_height(px(17.0))
                    .flex()
                    .flex_col()
                    .overflow_x_hidden()
                    .children(rows.into_iter().map(|row| {
                        let row_idx = row.index;
                        div()
                            .id(("term-row", row_idx))
                            .flex()
                            .flex_row()
                            .min_h(px(17.0))
                            .whitespace_nowrap()
                            .children(row.runs.into_iter().enumerate().map(
                                |(run_idx, (text, color))| {
                                    div()
                                        .id(("term-run", row_idx * 100 + run_idx))
                                        .text_color(color)
                                        .child(text)
                                },
                            ))
                            .when(focused && row.cursor_col.is_some(), |el| {
                                el.child(div().w(px(7.0)).h(px(15.0)).mt(px(1.0)).bg(p.term_cursor))
                            })
                    })),
            )
    }
}

fn map_term_color(color: TermColor, p: &Palette) -> Hsla {
    match color {
        TermColor::Named(named) => match named {
            NamedColor::Red | NamedColor::BrightRed => p.negative,
            NamedColor::Green | NamedColor::BrightGreen => p.positive,
            NamedColor::Yellow | NamedColor::BrightYellow => p.warning,
            NamedColor::Blue | NamedColor::BrightBlue => p.accent,
            NamedColor::Cyan | NamedColor::BrightCyan => p.series[1],
            NamedColor::Magenta | NamedColor::BrightMagenta => p.series[3],
            NamedColor::BrightBlack => p.muted,
            _ => p.term_fg,
        },
        TermColor::Spec(c) => {
            let hex = ((c.r as u32) << 16) | ((c.g as u32) << 8) | (c.b as u32);
            rgb(hex).into()
        }
        TermColor::Indexed(_) => p.term_fg,
    }
}
