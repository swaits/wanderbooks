//! Wanderbooks Overview screen in GPUI 0.3.0:
//! matches `crates/ledger-gui/src/pages/overview.rs` layout, palette, typography,
//! spacing, responsive breakpoints (360x400 through 1440x920), interactions,
//! AccessKit semantics, and integrated `alacritty_terminal` dock.

use crate::charts;
use crate::model::{
    DeltaTone, OverviewModel, Route, Severity, fit_columns, fmt_count, fmt_date_short, fmt_dollars,
};
use crate::terminal::TerminalPane;
use crate::theme::{Palette, ThemeMode, ui_font};
use gpui::prelude::FluentBuilder;
use gpui::{
    AppContext, ClipboardItem, Context, Entity, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, NavigationDirection, ParentElement,
    Render, Role, ScrollHandle, StatefulInteractiveElement, Styled, Window, div, px,
};
use std::sync::Arc;

const ATTENTION_FIRST: usize = 6;

/// Root view of the GPUI prototype.
pub struct OverviewApp {
    model: Arc<OverviewModel>,
    theme_mode: ThemeMode,
    route: Route,
    attention_expanded: bool,
    copied_prompt_id: Option<String>,
    selected_bar_month: Option<usize>,
    dock_open: bool,
    terminal: Entity<TerminalPane>,
    focus_handle: FocusHandle,
    scroll_handle: ScrollHandle,
    cash_history: Arc<Vec<(chrono::NaiveDate, rust_decimal::Decimal)>>,
}

impl OverviewApp {
    pub fn new(model: OverviewModel, cx: &mut Context<Self>) -> Self {
        let cash_history = Arc::new(model.cash_history.clone());
        let model = Arc::new(model);
        let theme_mode = ThemeMode::Light;
        let palette = theme_mode.palette();
        let terminal = cx.new(|cx| TerminalPane::new(model.clone(), palette, cx));

        Self {
            model,
            theme_mode,
            route: Route::Overview,
            attention_expanded: false,
            copied_prompt_id: None,
            selected_bar_month: None,
            dock_open: true,
            terminal,
            focus_handle: cx.focus_handle(),
            scroll_handle: ScrollHandle::new(),
            cash_history,
        }
    }

    pub fn model(&self) -> &OverviewModel {
        &self.model
    }

    pub fn route(&self) -> &Route {
        &self.route
    }

    pub fn theme_mode(&self) -> ThemeMode {
        self.theme_mode
    }

    pub fn attention_expanded(&self) -> bool {
        self.attention_expanded
    }

    pub fn dock_open(&self) -> bool {
        self.dock_open
    }

    pub fn terminal(&self) -> &Entity<TerminalPane> {
        &self.terminal
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    fn set_theme(&mut self, mode: ThemeMode, cx: &mut Context<Self>) {
        self.theme_mode = mode;
        let palette = mode.palette();
        self.terminal.update(cx, |term, cx| {
            term.set_palette(palette);
            cx.notify();
        });
        cx.notify();
    }

    fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.set_theme(self.theme_mode.toggle(), cx);
    }

    fn navigate(&mut self, route: Route, cx: &mut Context<Self>) {
        if route == Route::Overview {
            self.selected_bar_month = None;
        }
        self.route = route;
        cx.notify();
    }

    fn handle_root_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Overview shortcuts fire only when the terminal does NOT hold focus
        // (matching `crates/ledger-gui/src/dock.rs` INVARIANT 4).
        let term_focused = self.terminal.read(cx).focus_handle().is_focused(window);
        if term_focused {
            return;
        }
        let mods = event.keystroke.modifiers;
        if mods.control || mods.alt || mods.platform {
            return;
        }
        match event.keystroke.key.as_str() {
            "t" => self.toggle_theme(cx),
            "d" => {
                self.dock_open = !self.dock_open;
                cx.notify();
            }
            "r" => self.navigate(Route::Overview, cx),
            _ => {}
        }
    }

    fn render_top_bar(&self, p: Palette, narrow: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let theme_label = if narrow {
            match self.theme_mode {
                ThemeMode::Light => "Light",
                ThemeMode::Dark => "Dark",
            }
        } else {
            self.theme_mode.label()
        };
        let dock_label = if self.dock_open {
            if narrow { "Hide term" } else { "Hide terminal" }
        } else if narrow {
            "Terminal"
        } else {
            "Show terminal"
        };

        div()
            .id("top-bar")
            .debug_selector(|| "top-bar".to_string())
            .role(Role::Banner)
            .aria_label("Company header and controls")
            .w_full()
            .bg(p.sidebar)
            .border_b_1()
            .border_color(p.border)
            .px(px(if narrow { 12.0 } else { 24.0 }))
            .py(px(10.0))
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        // Company initial badge matching `theme::paint_badge`
                        div()
                            .w(px(26.0))
                            .h(px(26.0))
                            .rounded(px(7.0))
                            .bg(p.accent)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(gpui::white())
                            .child("J"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .id("company-name")
                                    .role(Role::Heading)
                                    .aria_level(1)
                                    .aria_label(self.model.books.company_name.clone())
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child(self.model.books.company_name.clone()),
                            )
                            .child(div().text_size(px(11.5)).text_color(p.muted).child(format!(
                                "In-memory demo · {}",
                                fmt_date_short(self.model.books.today)
                            ))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id("theme-toggle")
                            .debug_selector(|| "theme-toggle".to_string())
                            .role(Role::Button)
                            .aria_label(format!(
                                "Switch theme (current: {})",
                                self.theme_mode.label()
                            ))
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded(px(8.0))
                            .bg(p.surface)
                            .border_1()
                            .border_color(p.border)
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .cursor_pointer()
                            .hover(|s| s.bg(p.hover))
                            .on_click(cx.listener(|this, _ev, _window, cx| {
                                this.toggle_theme(cx);
                            }))
                            .child(theme_label),
                    )
                    .child(
                        div()
                            .id("dock-toggle")
                            .debug_selector(|| "dock-toggle".to_string())
                            .role(Role::Button)
                            .aria_label(dock_label)
                            .aria_expanded(self.dock_open)
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded(px(8.0))
                            .bg(if self.dock_open {
                                p.accent_soft
                            } else {
                                p.surface
                            })
                            .border_1()
                            .border_color(if self.dock_open { p.accent } else { p.border })
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if self.dock_open { p.accent } else { p.text })
                            .cursor_pointer()
                            .hover(|s| s.bg(p.hover))
                            .on_click(cx.listener(|this, _ev, _window, cx| {
                                this.dock_open = !this.dock_open;
                                cx.notify();
                            }))
                            .child(dock_label),
                    ),
            )
    }

    fn render_drilldown_card(
        &self,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        if self.route == Route::Overview {
            return None;
        }
        let title = self.route.title(&self.model);
        let lines = self.model.drilldown_lines(&self.route);
        Some(
            div()
                .id("drilldown-panel")
                .debug_selector(|| "drilldown-panel".to_string())
                .role(Role::Region)
                .aria_label(format!("Drilldown: {title}"))
                .w_full()
                .rounded(px(12.0))
                .bg(p.surface)
                .border_1()
                .border_color(p.accent)
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(15.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text)
                                .child(title),
                        )
                        .child(
                            div()
                                .id("drilldown-back")
                                .debug_selector(|| "drilldown-back".to_string())
                                .role(Role::Button)
                                .aria_label("Back to Overview")
                                .px(px(10.0))
                                .py(px(4.0))
                                .rounded(px(8.0))
                                .bg(p.accent_soft)
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.accent)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _ev, _window, cx| {
                                    this.navigate(Route::Overview, cx);
                                }))
                                .child("← Back to Overview"),
                        ),
                )
                .child(div().flex().flex_col().gap(px(6.0)).children(
                    lines.into_iter().enumerate().map(|(i, (k, v))| {
                        div()
                            .id(("drill-row", i))
                            .flex()
                            .flex_row()
                            .justify_between()
                            .gap(px(12.0))
                            .py(px(3.0))
                            .border_b_1()
                            .border_color(p.border)
                            .child(div().text_size(px(13.0)).text_color(p.muted).child(k))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child(v),
                            )
                    }),
                )),
        )
    }

    fn render_kpi_grid(
        &self,
        p: Palette,
        content_width: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tiles = &self.model.kpis;
        let fit = fit_columns(content_width, 150.0, 16.0, 6);
        let n = tiles.len().max(1);
        let rows_count = n.div_ceil(fit);
        let per_row = n.div_ceil(rows_count);
        let value_size = if content_width < 420.0 { 18.0 } else { 22.0 };

        let mut row_elements = Vec::new();
        for (row_idx, chunk) in tiles.chunks(per_row).enumerate() {
            let mut row_div = div()
                .id(("kpi-row", row_idx))
                .w_full()
                .flex()
                .flex_row()
                .gap(px(16.0));
            for tile in chunk {
                let route = tile.route.clone();
                let active = self.route == route;
                let sub_el = tile.sub.as_ref().map(|(text, tone)| {
                    let col = match tone {
                        DeltaTone::Positive => p.positive,
                        DeltaTone::Negative => p.negative,
                        DeltaTone::Warning => p.warning,
                        DeltaTone::Muted => p.muted,
                    };
                    div()
                        .text_size(px(12.0))
                        .text_color(col)
                        .child(text.clone())
                });
                let spark_el = tile
                    .spark
                    .as_ref()
                    .map(|vals| charts::sparkline(vals.clone(), p.accent));
                let tile_id = tile.id;
                let a11y_label = format!("{}: {}", tile.label, tile.value);
                row_div = row_div.child(
                    div()
                        .id(tile_id)
                        .debug_selector(move || tile_id.to_string())
                        .role(Role::Button)
                        .aria_label(a11y_label)
                        .aria_description(tile.how)
                        .flex_1()
                        .min_w(px(0.0))
                        .min_h(px(104.0))
                        .p(px(14.0))
                        .rounded(px(12.0))
                        .bg(p.surface)
                        .border_1()
                        .border_color(if active { p.accent } else { p.border })
                        .cursor_pointer()
                        .hover(|s| s.bg(p.hover))
                        .on_click(cx.listener(move |this, _ev, _window, cx| {
                            this.navigate(route.clone(), cx);
                        }))
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(p.muted)
                                .child(tile.label),
                        )
                        .child(
                            div()
                                .text_size(px(value_size))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text)
                                .overflow_x_hidden()
                                .whitespace_nowrap()
                                .child(tile.value.clone()),
                        )
                        .children(sub_el)
                        .children(spark_el),
                );
            }
            // Keep row geometry balanced if last row has fewer tiles.
            for pad in chunk.len()..per_row {
                row_div = row_div.child(div().id(("kpi-pad", row_idx * 10 + pad)).flex_1());
            }
            row_elements.push(row_div);
        }

        div()
            .id("kpi-grid")
            .debug_selector(|| "kpi-grid".to_string())
            .role(Role::Region)
            .aria_label("Key performance indicators")
            .w_full()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .children(row_elements)
    }

    fn render_attention_card(
        &self,
        p: Palette,
        content_width: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let items = &self.model.attention;
        let wide = content_width >= 720.0;
        let count_sev = |s: Severity| items.iter().filter(|a| a.severity == s).count();
        let shown = if self.attention_expanded {
            items.len()
        } else {
            items.len().min(ATTENTION_FIRST)
        };
        let hidden = items.len().saturating_sub(shown);

        let pills = [
            (
                Severity::Problem,
                "problem",
                "problems",
                p.negative,
                p.negative_soft,
            ),
            (Severity::Todo, "to do", "to do", p.warning, p.warning_soft),
            (Severity::Info, "note", "notes", p.muted, p.hover),
        ]
        .into_iter()
        .filter_map(|(sev, one, many, fg, bg)| {
            let n = count_sev(sev);
            (n > 0).then(|| {
                div()
                    .px(px(8.0))
                    .py(px(2.0))
                    .rounded(px(999.0))
                    .bg(bg)
                    .text_size(px(11.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(fg)
                    .child(fmt_count(n, one, many))
            })
        });

        let rows = items.iter().take(shown).enumerate().map(|(i, item)| {
            let (badge_glyph, badge_color) = match item.severity {
                Severity::Problem => ("!", p.negative),
                Severity::Todo => ("○", p.warning),
                Severity::Info => ("i", p.muted),
            };
            let target = item.target.clone();
            let prompt = item.prompt.clone();
            let item_id = item.id.clone();
            let is_copied = self.copied_prompt_id.as_deref() == Some(item.id.as_str());

            let copy_btn = div()
                .id(("copy-prompt", i))
                .debug_selector(move || format!("copy-prompt-{i}"))
                .role(Role::Button)
                .aria_label(format!("Copy assistant prompt for {}", item.title))
                .flex_shrink_0()
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(8.0))
                .bg(if is_copied { p.positive_soft } else { p.hover })
                .border_1()
                .border_color(if is_copied { p.positive } else { p.border })
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if is_copied { p.positive } else { p.text })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _ev, _window, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(prompt.clone()));
                    this.copied_prompt_id = Some(item_id.clone());
                    cx.notify();
                }))
                .child(if is_copied {
                    "Copied ✓"
                } else {
                    "Copy prompt"
                });

            let text_block = div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .id(("attention-item", i))
                        .debug_selector(move || format!("attention-item-{i}"))
                        .role(Role::Button)
                        .aria_label(format!("{}: {}", item.severity.label(), item.title))
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .cursor_pointer()
                        .hover(|s| s.text_color(p.accent))
                        .on_click(cx.listener(move |this, _ev, _window, cx| {
                            if let Some(ref r) = target {
                                this.navigate(r.clone(), cx);
                            }
                        }))
                        .child(item.title.clone()),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(p.muted)
                        .child(item.detail.clone()),
                );

            let mut row = div()
                .id(("attention-row", i))
                .w_full()
                .py(px(8.0))
                .when(i > 0, |el| el.border_t_1().border_color(p.border))
                .flex()
                .gap(px(10.0));

            if wide {
                row = row
                    .flex_row()
                    .items_start()
                    .child(
                        div()
                            .w(px(20.0))
                            .h(px(20.0))
                            .rounded(px(999.0))
                            .border_1()
                            .border_color(badge_color)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(badge_color)
                            .child(badge_glyph),
                    )
                    .child(text_block)
                    .child(copy_btn);
            } else {
                row = row
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_start()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .w(px(18.0))
                                    .h(px(18.0))
                                    .rounded(px(999.0))
                                    .border_1()
                                    .border_color(badge_color)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(badge_color)
                                    .child(badge_glyph),
                            )
                            .child(text_block),
                    )
                    .child(div().pl(px(26.0)).flex().child(copy_btn));
            }
            row
        });

        let expand_toggle =
            (hidden > 0 || (self.attention_expanded && items.len() > ATTENTION_FIRST)).then(|| {
                let label = if hidden > 0 {
                    format!("▾ Show {hidden} more")
                } else {
                    "▴ Show fewer".to_string()
                };
                div()
                    .id("attention-toggle")
                    .debug_selector(|| "attention-toggle".to_string())
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .aria_expanded(self.attention_expanded)
                    .mt(px(6.0))
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.accent)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _ev, _window, cx| {
                        this.attention_expanded = !this.attention_expanded;
                        cx.notify();
                    }))
                    .child(label)
            });

        div()
            .id("attention-card")
            .debug_selector(|| "attention-card".to_string())
            .role(Role::Region)
            .aria_label("Needs attention")
            .w_full()
            .rounded(px(12.0))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id("attention-heading")
                            .role(Role::Heading)
                            .aria_level(2)
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child("Needs attention"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(6.0))
                            .children(pills),
                    ),
            )
            .children(rows)
            .children(expand_toggle)
    }

    fn render_recent_card(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("recent-card")
            .debug_selector(|| "recent-card".to_string())
            .role(Role::Region)
            .aria_label("Recent activity")
            .w_full()
            .rounded(px(12.0))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .mb(px(4.0))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child("Recent activity"),
                    )
                    .child(
                        div()
                            .id("full-journal-link")
                            .debug_selector(|| "full-journal-link".to_string())
                            .role(Role::Link)
                            .aria_label("Full journal")
                            .text_size(px(12.5))
                            .text_color(p.accent)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _ev, _window, cx| {
                                this.navigate(Route::Journal, cx);
                            }))
                            .child("Full journal"),
                    ),
            )
            .children(self.model.recent.iter().enumerate().map(|(i, row)| {
                let entry_id = row.entry_id;
                let amount = fmt_dollars(row.amount);
                let badge = if row.is_draft { "Draft" } else { "Posted" };
                let a11y = format!(
                    "Entry #{}: {}, {} ({})",
                    row.entry_id, row.description, amount, badge
                );
                div()
                    .id(("recent-row", i))
                    .debug_selector(move || format!("recent-row-{i}"))
                    .role(Role::Button)
                    .aria_label(a11y)
                    .w_full()
                    .min_h(px(30.0))
                    .px(px(8.0))
                    .py(px(4.0))
                    .rounded(px(6.0))
                    .cursor_pointer()
                    .hover(|s| s.bg(p.hover))
                    .on_click(cx.listener(move |this, _ev, _window, cx| {
                        this.navigate(Route::Entry(entry_id), cx);
                    }))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .overflow_x_hidden()
                            .whitespace_nowrap()
                            .text_size(px(13.0))
                            .text_color(p.text)
                            .child(format!(
                                "{} · {}",
                                if row.is_draft { "○" } else { "●" },
                                row.description
                            )),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child(amount),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(p.faint)
                                    .child(fmt_date_short(row.date)),
                            ),
                    )
            }))
    }
}

impl Focusable for OverviewApp {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for OverviewApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.theme_mode.palette();
        let viewport = window.viewport_size();
        let vw = f32::from(viewport.width);
        let vh = f32::from(viewport.height);
        let narrow = vw < 560.0;
        let short_viewport = vh < 520.0;
        let side_pad = if narrow { 16.0 } else { 32.0 };
        let content_width = (vw - 2.0 * side_pad).max(200.0);
        let charts_side_by_side = content_width >= 980.0;

        let chart_col_w = if charts_side_by_side {
            (content_width - 16.0) * 0.5
        } else {
            content_width
        };

        let entity = cx.entity().clone();
        let entity_bars = entity.clone();
        let months_for_click = self.model.monthly_bars.clone();
        let income_chart = charts::grouped_bar_chart(
            &self.model.monthly_bars,
            self.selected_bar_month,
            p,
            chart_col_w,
            move |idx, _window, cx| {
                if let Some(m) = months_for_click.get(idx).cloned() {
                    entity_bars.update(cx, |this, cx| {
                        this.selected_bar_month = Some(idx);
                        this.navigate(
                            Route::ProfitAndLoss {
                                range: Some((m.start, m.end)),
                                label: Some(m.full_label),
                            },
                            cx,
                        );
                    });
                }
            },
        );

        let entity_exp = entity.clone();
        let expenses_for_click = self.model.top_expenses.clone();
        let expense_chart =
            charts::expense_hbars(&self.model.top_expenses, p, move |idx, _window, cx| {
                if let Some(exp) = expenses_for_click.get(idx) {
                    let acct_id = exp.account_id;
                    entity_exp.update(cx, |this, cx| {
                        this.navigate(Route::Account(acct_id), cx);
                    });
                }
            });

        let income_card = div()
            .id("chart-income")
            .debug_selector(|| "chart-income".to_string())
            .role(Role::Region)
            .aria_label("Income and spending by month")
            .flex_1()
            .min_w(px(0.0))
            .rounded(px(12.0))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text)
                    .child("Income and spending by month"),
            )
            .child(income_chart);

        let (ytd_start, ytd_end) = self.model.ytd_range;
        let spending_card = div()
            .id("chart-spending")
            .debug_selector(|| "chart-spending".to_string())
            .role(Role::Region)
            .aria_label("Where the money went, this year")
            .flex_1()
            .min_w(px(0.0))
            .rounded(px(12.0))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child("Where the money went, this year"),
                    )
                    .child(div().text_size(px(12.0)).text_color(p.muted).child(format!(
                        "{} – {}",
                        fmt_date_short(ytd_start),
                        fmt_date_short(ytd_end)
                    ))),
            )
            .child(expense_chart);

        let mut charts_split = div()
            .id("charts-split")
            .debug_selector(|| "charts-split".to_string())
            .w_full()
            .flex()
            .gap(px(16.0));
        if charts_side_by_side {
            charts_split = charts_split.flex_row().items_start();
        } else {
            charts_split = charts_split.flex_col();
        }
        charts_split = charts_split.child(income_card).child(spending_card);

        let cash_card = div()
            .id("cash-chart-card")
            .debug_selector(|| "cash-chart-card".to_string())
            .role(Role::Region)
            .aria_label("Cash over time")
            .w_full()
            .rounded(px(12.0))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child("Cash over time"),
                    )
                    .child(
                        div()
                            .id("cash-details-link")
                            .debug_selector(|| "cash-details-link".to_string())
                            .role(Role::Link)
                            .aria_label("Cash details")
                            .text_size(px(12.5))
                            .text_color(p.accent)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _ev, _window, cx| {
                                this.navigate(Route::Cash, cx);
                            }))
                            .child("Cash details"),
                    ),
            )
            .child(charts::cash_step_chart(
                self.cash_history.clone(),
                self.model.books.today,
                p,
                if narrow { 180.0 } else { 220.0 },
            ));

        let lead_size = if narrow { 16.5 } else { 20.0 };

        div()
            .id("page-root")
            .debug_selector(|| "page-root".to_string())
            .role(Role::Main)
            .aria_label("Wanderbooks Overview")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_root_key_down))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, window, cx| {
                    window.focus(&this.focus_handle, cx);
                    cx.notify();
                }),
            )
            // The mouse back button works as "Back to Overview" wherever the
            // pointer is, the terminal dock included.
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _ev, _window, cx| {
                    if this.route != Route::Overview {
                        this.navigate(Route::Overview, cx);
                    }
                }),
            )
            .font(ui_font(FontWeight::NORMAL))
            .size_full()
            .bg(p.bg)
            .text_color(p.text)
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(self.render_top_bar(p, narrow, cx))
            .child(
                div()
                    .id("overview-scroll")
                    .track_scroll(&self.scroll_handle)
                    .flex_1()
                    .w_full()
                    .overflow_y_scroll()
                    .overflow_x_hidden()
                    .child(
                        div()
                            .w_full()
                            .px(px(side_pad))
                            .pt(px(20.0))
                            .pb(px(32.0))
                            .flex()
                            .flex_col()
                            .gap(px(16.0))
                            // Page lead sentence (matching `widgets::page_lead`)
                            .child(
                                div()
                                    .id("page-lead")
                                    .debug_selector(|| "page-lead".to_string())
                                    .max_w(px(860.0))
                                    .text_size(px(lead_size))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child(self.model.headline.clone()),
                            )
                            // Active drilldown panel (if user clicked a KPI / chart / row)
                            .children(self.render_drilldown_card(p, cx))
                            // Responsive KPI grid
                            .child(self.render_kpi_grid(p, content_width, cx))
                            // Needs attention full-width card
                            .child(self.render_attention_card(p, content_width, cx))
                            // Cash over time step chart
                            .child(cash_card)
                            // Income vs spending grouped bars & Where the money went hbars
                            .child(charts_split)
                            // Recent activity
                            .child(self.render_recent_card(p, cx)),
                    ),
            )
            // Optional bottom terminal dock (alacritty_terminal)
            .when(self.dock_open, |el| {
                let dock_wrap = div()
                    .w_full()
                    .flex_shrink_0()
                    .px(px(if narrow { 10.0 } else { 20.0 }))
                    .py(px(if short_viewport { 6.0 } else { 10.0 }))
                    .bg(p.sidebar)
                    .border_t_1()
                    .border_color(p.border)
                    .child(self.terminal.clone());
                el.child(dock_wrap)
            })
    }
}
