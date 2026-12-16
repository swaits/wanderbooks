//! The GPUI viewer's navigation chrome, ported from the egui viewer's
//! company.rs: the sidebar (full, or a rail of icons when narrow) with its
//! scroll chevrons, its current section kept in view, its light/dark and
//! color-scheme controls and its integrity checks; the top bar with Back,
//! Forward, clickable breadcrumbs (palette.rs `crumbs`), search (Ctrl+K)
//! and today's date; and the overlays (the search palette, the scheme
//! menu) drawn over the window.
//!
//! ```text
//! GOAL: the egui viewer's navigation, drawn natively, over the same
//!       books and the same history.
//! SOURCE: WB-app (the viewer's product rules: docs/spec/claims/);
//!         CONVENTION (browser history and breadcrumbs: nav.rs, palette.rs).
//! INVARIANTS:
//!   1. Every crumb but the last is a link to its route (palette::crumbs);
//!      narrow, the last crumb alone is shown.
//!   2. No sidebar control wraps: the rail shows icons only, with a
//!      chevron at each clipped edge of its links; the current section
//!      is scrolled into view when it changes.
//!   3. The integrity checks say what the books say (company::checks),
//!      a failure always shown, never folded away.
//!   4. Down to a 300px window at twice the scale one link shows whole above
//!      the footer, and every footer control stays inside the window.
//! ```

use super::app::{Tab, WbApp, section_key};
use super::kit;
use super::page;
use super::theme::{COMPACT_BELOW, Mode, Palette, RAIL_W, SIDEBAR_W, ui_font};
use crate::icons as icon;
use crate::nav::{Route, Section};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, AnyView, App, AppContext, ClipboardItem, Context, FontWeight, Hsla,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Render, Role, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, Window, div, linear_color_stop,
    linear_gradient, point, px,
};
use std::cell::Cell;

const ROW_FULL: f32 = 34.0;
const ROW_MIN: f32 = 22.0;
const GAP_FULL: f32 = 2.0;
const GAP_MIN: f32 = 1.0;
const FADE_H: f32 = 28.0;

/// How the sidebar's links and footer share the window's height: each step
/// is taken only when the previous isn't enough (company.rs `Fit`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct SidebarFit {
    /// 1. Integrity checks folded into the summary line.
    folded: bool,
    /// 2. Footer controls, padding, and link gaps/heights tightened.
    tight: bool,
    row: f32,
    gap: f32,
    /// 3. Even tightened to `ROW_MIN`, the links scroll with fade + chevrons.
    scroll: bool,
    /// Scrolling in less than two fade bands: the chevrons sit beside the
    /// link, unfaded, so nothing covers it.
    beside: bool,
    /// 4. Not even one link fits above the stacked footer: its controls
    ///    sit side by side.
    cramped: bool,
    /// 5. Still no room: the company header is left out.
    headless: bool,
}

fn links_height(row: f32, gap: f32) -> f32 {
    let n = Section::ALL.len() as f32;
    n * row + (n - 1.0) * gap
}

fn fit_sidebar(
    avail_win: f32,
    compact: bool,
    has_tab: bool,
    has_books: bool,
    n_menus: usize,
    has_failed: bool,
) -> SidebarFit {
    let col_gaps = 4.0;
    let py_full = if compact { 10.0 } else { 16.0 };
    let hdr_full = 26.0 + if compact { 8.0 } else { 12.0 };
    let menus_full = if n_menus == 0 {
        0.0
    } else if compact {
        n_menus as f32 * 28.0 + (n_menus.saturating_sub(1) as f32) * 6.0 + 6.0
    } else {
        28.0 + 6.0
    };
    let toggle_full = if compact { 28.0 + 6.0 + 28.0 } else { 28.0 };
    let status_full = if compact {
        if has_books { 24.0 + 6.0 } else { 0.0 }
    } else if has_tab {
        if has_books {
            20.0 + 2.0 + 3.0 * 18.0 + 2.0 * 2.0 + 6.0
        } else {
            20.0 + 6.0
        }
    } else {
        0.0
    };
    let footer_full = 8.0 + toggle_full + menus_full + status_full;
    let full_links = links_height(ROW_FULL, GAP_FULL);
    if avail_win - (2.0 * py_full + hdr_full + col_gaps + footer_full) + 0.5 >= full_links {
        return SidebarFit {
            folded: false,
            tight: false,
            row: ROW_FULL,
            gap: GAP_FULL,
            scroll: false,
            beside: false,
            cramped: false,
            headless: false,
        };
    }

    if !compact {
        let status_folded = if has_tab {
            if has_books && has_failed {
                20.0 + 2.0 + 20.0 + 6.0
            } else {
                20.0 + 6.0
            }
        } else {
            0.0
        };
        let footer_folded = 8.0 + toggle_full + menus_full + status_folded;
        if avail_win - (2.0 * py_full + hdr_full + col_gaps + footer_folded) + 0.5 >= full_links {
            return SidebarFit {
                folded: true,
                tight: false,
                row: ROW_FULL,
                gap: GAP_FULL,
                scroll: false,
                beside: false,
                cramped: false,
                headless: false,
            };
        }
    }

    let py_tight = if compact { 6.0 } else { 8.0 };
    let hdr_tight = 26.0 + if compact { 2.0 } else { 6.0 };
    let pt_tight = if compact { 2.0 } else { 4.0 };
    let toggle_tight = if compact { 24.0 + 4.0 + 28.0 } else { 28.0 };
    let menus_tight = if n_menus == 0 {
        0.0
    } else if compact {
        n_menus as f32 * 24.0 + (n_menus.saturating_sub(1) as f32) * 4.0 + 4.0
    } else {
        24.0 + 4.0
    };
    let status_tight = if compact {
        if has_books { 20.0 + 4.0 } else { 0.0 }
    } else if has_tab {
        if has_books && has_failed {
            20.0 + 2.0 + 20.0 + 4.0
        } else {
            20.0 + 4.0
        }
    } else {
        0.0
    };
    let footer_tight = pt_tight + toggle_tight + menus_tight + status_tight;
    let room = avail_win - (2.0 * py_tight + hdr_tight + col_gaps + footer_tight) + 0.5;
    let n = Section::ALL.len() as f32;
    let gap = ((room - n * ROW_FULL) / (n - 1.0)).floor();
    if gap >= GAP_MIN {
        return SidebarFit {
            folded: !compact,
            tight: true,
            row: ROW_FULL,
            gap: gap.min(GAP_FULL),
            scroll: false,
            beside: false,
            cramped: false,
            headless: false,
        };
    }
    let row = ((room - (n - 1.0) * GAP_MIN) / n).floor();
    if row >= ROW_MIN {
        return SidebarFit {
            folded: !compact,
            tight: true,
            row: row.min(ROW_FULL),
            gap: GAP_MIN,
            scroll: false,
            beside: false,
            cramped: false,
            headless: false,
        };
    }
    let cramped = room < ROW_MIN;
    let (actual_room, headless) = if !cramped {
        (room, false)
    } else {
        // The footer side by side: the picker's 28px row and, on the rail,
        // a row each for the menus and the checks.
        let footer = if compact {
            let menus = if n_menus == 0 { 0.0 } else { 24.0 + 2.0 };
            let status = if has_books { 20.0 + 2.0 } else { 0.0 };
            2.0 + 28.0 + menus + status
        } else {
            pt_tight + 28.0
        };
        let py = if compact { 4.0 } else { py_tight };
        let with_hdr = avail_win - (2.0 * py + hdr_tight + col_gaps + footer) + 0.5;
        let headless = with_hdr < ROW_MIN;
        let actual = if headless {
            avail_win - (2.0 * py + col_gaps + footer) + 0.5
        } else {
            with_hdr
        };
        (actual, headless)
    };
    SidebarFit {
        folded: !compact,
        tight: true,
        row: ROW_MIN,
        gap: GAP_MIN,
        scroll: true,
        beside: actual_room < 2.0 * FADE_H,
        cramped,
        headless,
    }
}

struct TooltipLine {
    icon: Option<&'static str>,
    text: SharedString,
    color: Hsla,
    semibold: bool,
}

struct TooltipBox {
    id: &'static str,
    aria: SharedString,
    lines: Vec<TooltipLine>,
    p: Palette,
}

impl Render for TooltipBox {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p = self.p;
        div()
            .id(self.id)
            .debug_selector({
                let id = self.id;
                move || id.to_string()
            })
            .role(Role::Tooltip)
            .aria_label(self.aria.clone())
            .max_w(px(300.0))
            .px(px(10.0))
            .py(px(6.0))
            .rounded(px(8.0))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .shadow_md()
            .font(ui_font(FontWeight::NORMAL))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .children(self.lines.iter().map(|line| {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .children(line.icon.map(|g| kit::icon(g, 11.5, line.color)))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(if line.semibold {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(line.color)
                            .child(line.text.clone()),
                    )
            }))
    }
}

/// Plain single-text tooltip builder for shell controls.
pub(crate) fn text_tooltip(
    text: impl Into<SharedString>,
    p: Palette,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text: SharedString = text.into();
    move |_, cx| {
        let t = text.clone();
        cx.new(|_| TooltipBox {
            id: "tooltip",
            aria: t.clone(),
            lines: vec![TooltipLine {
                icon: None,
                text: t,
                color: p.text,
                semibold: false,
            }],
            p,
        })
        .into()
    }
}

fn status_tooltip_builder(
    title: String,
    status_line: String,
    checks: Vec<(bool, String, String)>,
    p: Palette,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |_, cx| {
        let mut aria_parts = vec![title.clone(), status_line.clone()];
        let mut lines = vec![
            TooltipLine {
                icon: None,
                text: title.clone().into(),
                color: p.text,
                semibold: true,
            },
            TooltipLine {
                icon: None,
                text: status_line.clone().into(),
                color: p.muted,
                semibold: false,
            },
        ];
        for (ok, text, _) in &checks {
            aria_parts.push(text.clone());
            lines.push(TooltipLine {
                icon: Some(if *ok {
                    icon::SEAL_CHECK
                } else {
                    icon::WARNING_CIRCLE
                }),
                text: text.clone().into(),
                color: if *ok { p.muted } else { p.negative },
                semibold: false,
            });
        }
        cx.new(|_| TooltipBox {
            id: "status-tooltip",
            aria: aria_parts.join("\n").into(),
            lines,
            p,
        })
        .into()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ShownKey {
    section: Option<Section>,
    compact: bool,
    scroll: bool,
    avail: i32,
}

/// The navigation's own state, held by [`WbApp`].
pub struct NavUi {
    /// The sidebar's links.
    pub(crate) links: ScrollHandle,
    /// Last (section, compact, scroll, avail) scrolled into view (INVARIANT 2).
    shown: Cell<Option<ShownKey>>,
    /// The search palette, while open.
    pub(crate) palette: Option<super::palette::PaletteUi>,
    /// The color scheme in force and its menu.
    pub(crate) schemes: super::scheme_menu::SchemeUi,
    /// Whether the status right-click copy menu is open.
    pub(crate) status_menu: bool,
    /// Which status item was last copied ("head" or "dir").
    pub(crate) status_copied: Option<&'static str>,
}

impl Default for NavUi {
    fn default() -> Self {
        NavUi {
            links: ScrollHandle::new(),
            shown: Cell::new(None),
            palette: None,
            schemes: super::scheme_menu::SchemeUi::default(),
            status_menu: false,
            status_copied: None,
        }
    }
}

impl NavUi {
    /// The palette the window paints with: the scheme in force when it is
    /// of `mode`, else the viewer's own of `mode`.
    pub fn palette(&self, mode: Mode) -> Palette {
        self.schemes.palette(mode)
    }

    /// The search palette, while open.
    pub fn search(&self) -> Option<&super::palette::PaletteUi> {
        self.palette.as_ref()
    }

    /// The color scheme in force and its menu.
    pub fn schemes(&self) -> &super::scheme_menu::SchemeUi {
        &self.schemes
    }
}

/// The integrity checks of the front tab's books: (ok, label, why).
pub fn checks(t: &Tab) -> Vec<(bool, String, String)> {
    t.books
        .as_deref()
        .map(crate::company::checks)
        .unwrap_or_default()
}

/// The sidebar (INVARIANT 2, 3).
pub fn sidebar(
    app: &WbApp,
    p: &Palette,
    compact: bool,
    window: &mut Window,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let tab = app.tab();
    let current = tab.map(|t| t.nav.current.section());
    let vh = f32::from(window.viewport_size().height);
    let avail_win = (vh - if app.has_tab_bar() { 36.0 } else { 0.0 }).max(0.0);
    let has_books_menu = super::owner_dialogs::menu_target(app).is_some();
    let has_export_menu = tab.is_some_and(|t| t.books.is_some());
    let n_menus = usize::from(has_books_menu) + usize::from(has_export_menu);
    let checks = tab.map(checks).unwrap_or_default();
    let has_failed = checks.iter().any(|c| !c.0);
    let fit = fit_sidebar(
        avail_win,
        compact,
        tab.is_some(),
        tab.is_some_and(|t| t.books.is_some()),
        n_menus,
        has_failed,
    );
    let ui = app.nav_ui();
    let shown_key = ShownKey {
        section: current,
        compact,
        scroll: fit.scroll,
        avail: avail_win.round() as i32,
    };
    if ui.shown.get() != Some(shown_key) {
        ui.shown.set(Some(shown_key));
        if let Some(i) = current.and_then(|c| Section::ALL.iter().position(|&s| s == c)) {
            ui.links.scroll_to_item(i);
            let entity = cx.entity().downgrade();
            window.on_next_frame(move |_, cx| {
                let _ = entity.update(cx, |_, cx| cx.notify());
            });
        }
    }
    let attention = tab
        .and_then(|t| t.books.as_ref())
        .map_or(0, |b| b.attention.len());
    let name = tab.map(Tab::title).unwrap_or_default();
    let initial: String = name
        .chars()
        .next()
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default();
    let rows: Vec<_> = Section::ALL
        .iter()
        .map(|&s| {
            let on = Some(s) == current;
            let hover = p.hover;
            let tip = if s == Section::Overview && attention > 0 {
                format!("{} · {attention} need attention", s.title())
            } else {
                s.title().to_string()
            };
            div()
                .id(SharedString::from(format!("nav-{}", section_key(s))))
                .debug_selector(move || format!("nav-{}", section_key(s)))
                .role(Role::Link)
                .aria_label(s.title())
                .aria_selected(on)
                .w_full()
                .h(px(fit.row))
                .flex_shrink_0()
                .px(px(if compact { 0.0 } else { 10.0 }))
                .rounded(px(8.0))
                .when(on, |d| d.bg(p.surface).border_1().border_color(p.border))
                .when(!on, |d| d.hover(move |st| st.bg(hover)))
                .cursor_pointer()
                .flex()
                .flex_row()
                .items_center()
                .when(compact, |d| d.justify_center().relative())
                .gap(px(10.0))
                .when(compact, |d| d.tooltip(text_tooltip(tip, *p)))
                .on_click(cx.listener(move |this, _, _, cx| this.go(s.home(), cx)))
                .child(kit::icon(
                    s.icon(),
                    if fit.tight && compact { 15.0 } else { 16.0 },
                    if on { p.accent } else { p.muted },
                ))
                .when(compact && s == Section::Overview && attention > 0, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(4.0))
                            .right(px(6.0))
                            .w(px(6.0))
                            .h(px(6.0))
                            .rounded(px(99.0))
                            .bg(p.warning),
                    )
                })
                .when(!compact, |d| {
                    d.child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .whitespace_nowrap()
                            .overflow_x_hidden()
                            .text_ellipsis()
                            .text_size(px(if fit.tight && fit.row < 28.0 {
                                12.5
                            } else {
                                13.5
                            }))
                            .font_weight(if on {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if on { p.text } else { p.muted })
                            .child(s.title()),
                    )
                    .when(s == Section::Overview && attention > 0, |d| {
                        d.child(kit::pill(attention.to_string(), p.warning, p.warning_soft))
                    })
                })
        })
        .collect();
    // The chevrons and fade bands (INVARIANT 2): last frame's scroll, as egui's.
    let off = ui.links.offset();
    let max = ui.links.max_offset();
    let above = off.y < px(-0.5);
    let below = max.y > px(0.5) && off.y > -max.y + px(0.5);
    let fade = |down: bool| {
        let bg = if down {
            linear_gradient(
                180.0,
                linear_color_stop(p.sidebar.opacity(0.0), 0.0),
                linear_color_stop(p.sidebar, 1.0),
            )
        } else {
            linear_gradient(
                180.0,
                linear_color_stop(p.sidebar, 0.0),
                linear_color_stop(p.sidebar.opacity(0.0), 1.0),
            )
        };
        div()
            .absolute()
            .left_0()
            .right_0()
            .when(down, |d| d.bottom_0())
            .when(!down, |d| d.top_0())
            .h(px(FADE_H))
            .bg(bg)
    };
    let step_row = fit.row;
    let step_gap = fit.gap;
    let beside = fit.beside;
    let arrow_h = if beside {
        0.0
    } else if compact {
        14.0
    } else {
        16.0
    };
    let chevron = |down: bool, cx: &mut Context<WbApp>| {
        let key = if down { "nav-more-down" } else { "nav-more-up" };
        let label = if down {
            "More sections below"
        } else {
            "More sections above"
        };
        let hover = p.hover;
        let button = div()
            .id(key)
            .debug_selector(move || key.to_string())
            .role(Role::Button)
            .aria_label(label)
            .when(compact, |d| {
                d.w(px(26.0))
                    .h(px(14.0))
                    .rounded(px(7.0))
                    .bg(p.sidebar)
                    .border_1()
                    .border_color(p.border)
            })
            .when(!compact, |d| {
                d.w(px(24.0)).h(px(16.0)).rounded(px(6.0)).bg(p.sidebar)
            })
            // Beside: at the edges of the rail, clear of the link's icon.
            .when(beside && compact, |d| d.w(px(12.0)).h_full())
            .when(beside && !compact, |d| d.w(px(16.0)))
            .hover(move |s| s.bg(hover))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .tooltip(text_tooltip(label, *p))
            .child(kit::icon(
                if down {
                    icon::CARET_DOWN
                } else {
                    icon::CARET_UP
                },
                if compact { 11.0 } else { 13.0 },
                p.muted,
            ))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                let h = f32::from(this.nav_ui().links.bounds().size.height);
                // Account for both arrow heights, gap, and one whole row so no
                // link can hide under a chevron or fall into the step gap.
                let step = px((h - 2.0 * arrow_h - step_row - step_gap).max(1.0));
                let max = this.nav_ui().links.max_offset().y;
                let y = this.nav_ui().links.offset().y + if down { -step } else { step };
                let y = y.max(-max).min(px(0.0));
                this.nav_ui().links.set_offset(point(px(0.0), y));
                cx.notify();
            }));
        div()
            .absolute()
            .when(!beside, |d| {
                d.left_0()
                    .right_0()
                    .when(down, |d| d.bottom_0())
                    .when(!down, |d| d.top_0())
                    .when(compact, |d| d.justify_center())
                    .when(!compact, |d| d.justify_end().pr(px(2.0)))
            })
            .when(beside, |d| {
                d.top_0()
                    .bottom_0()
                    .items_center()
                    .when(compact && down, |d| d.right_0())
                    .when(compact && !down, |d| d.left_0())
                    .when(!compact, |d| d.right(px(if down { 0.0 } else { 18.0 })))
            })
            .flex()
            .flex_row()
            .child(button)
    };
    let up_fade = (above && !beside).then(|| fade(false));
    let down_fade = (below && !beside).then(|| fade(true));
    let up = above.then(|| chevron(false, cx));
    let down = below.then(|| chevron(true, cx));
    let footer = footer(app, p, compact, fit, &checks, window, cx);
    let py = if fit.cramped && compact {
        4.0
    } else if fit.tight {
        if compact { 6.0 } else { 8.0 }
    } else if compact {
        10.0
    } else {
        16.0
    };
    let hdr_mb = if fit.tight {
        if compact { 2.0 } else { 6.0 }
    } else if compact {
        8.0
    } else {
        12.0
    };
    let header = (!fit.headless).then(|| {
        div()
            .flex()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .when(compact, |d| d.justify_center())
            .gap(px(10.0))
            .mb(px(hdr_mb))
            .child(
                div()
                    .w(px(26.0))
                    .h(px(26.0))
                    .flex_shrink_0()
                    .rounded(px(7.0))
                    .bg(p.accent)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(gpui::white())
                    .child(initial),
            )
            .when(!compact, |d| {
                d.child(
                    div()
                        .id("company-name")
                        .role(Role::Heading)
                        .aria_level(1)
                        .aria_label(name.clone())
                        .flex_1()
                        .min_w(px(0.0))
                        .overflow_x_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(name.clone()),
                )
            })
    });
    div()
        .id("sidebar")
        .debug_selector(|| "sidebar".to_string())
        .role(Role::Navigation)
        .aria_label("Sections")
        .w(px(if compact { RAIL_W } else { SIDEBAR_W }))
        .h_full()
        .flex_shrink_0()
        .bg(p.sidebar)
        .border_r_1()
        .border_color(p.border)
        .px(px(match (compact, fit.cramped) {
            (true, true) => 4.0,
            (true, false) => 8.0,
            (false, _) => 12.0,
        }))
        .py(px(py))
        .flex()
        .flex_col()
        .gap(px(2.0))
        .children(header)
        .child(
            div()
                .relative()
                .flex_1()
                .min_h(px(0.0))
                .child(
                    div()
                        .id("sidebar-links")
                        .debug_selector(|| "sidebar-links".to_string())
                        .track_scroll(&ui.links)
                        .size_full()
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(fit.gap))
                        .children(rows),
                )
                .children(up_fade)
                .children(down_fade)
                .children(up)
                .children(down),
        )
        .child(footer)
        .into_any_element()
}

fn folded_summaries(failed: &[&str]) -> Vec<String> {
    let named = failed.join(", ");
    let counted = match failed.len() {
        1 => "check failed".to_string(),
        n => format!("{n} checks failed"),
    };
    let short = match failed.len() {
        1 => "failed".to_string(),
        n => format!("{n} failed"),
    };
    vec![named, counted, short]
}

fn status_summary_line(t: &Tab) -> String {
    match (&t.books, &t.error) {
        (_, Some(_)) => "Not reading".to_string(),
        (None, None) => "Loading…".to_string(),
        (Some(b), None) => format!(
            "{} · event {} · as of {}",
            if t.following() {
                "Live"
            } else {
                "Not following"
            },
            b.seq(),
            crate::fmt::date_short(b.today)
        ),
    }
}

/// The sidebar's foot: light/dark, the scheme, and (wide) the status and
/// integrity checks; narrow, icons only (INVARIANT 2, 3).
fn footer(
    app: &WbApp,
    p: &Palette,
    compact: bool,
    fit: SidebarFit,
    checks: &[(bool, String, String)],
    window: &mut Window,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let mode = app.mode();
    let tab = app.tab();
    let failed: Vec<&str> = checks
        .iter()
        .filter(|c| !c.0)
        .map(|c| c.1.as_str())
        .collect();
    let toggle_label = format!(
        "Color mode: {}. Switch to {}.",
        match mode {
            Mode::Light => "light",
            Mode::Dark => "dark",
        },
        match mode {
            Mode::Light => "dark",
            Mode::Dark => "light",
        }
    );
    let toggle_glyph = match mode {
        Mode::Light => icon::SUN,
        Mode::Dark => icon::MOON,
    };
    let on_toggle = cx.listener(move |this, _, _, cx| {
        let to = mode.toggle();
        this.nav_ui_mut().schemes.wear_own(to);
        this.set_mode(to, cx);
    });
    // Cramped, the wide footer wears the rail's icon controls in one row.
    let icons = compact || fit.cramped;
    let btn_h = if fit.cramped {
        22.0
    } else if fit.tight {
        24.0
    } else {
        28.0
    };
    let toggle = if icons {
        div()
            .id("theme-toggle")
            .debug_selector(|| "theme-toggle".to_string())
            .role(Role::Button)
            .aria_label(toggle_label.clone())
            .w(px(btn_h))
            .h(px(btn_h))
            .flex_shrink_0()
            .rounded(px(6.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover({
                let h = p.hover;
                move |s| s.bg(h)
            })
            .tooltip(text_tooltip(toggle_label, *p))
            .on_click(on_toggle)
            .child(kit::icon(toggle_glyph, 16.0, p.text))
            .into_any_element()
    } else {
        div()
            .id("theme-toggle")
            .debug_selector(|| "theme-toggle".to_string())
            .role(Role::Button)
            .aria_label(toggle_label)
            .h(px(btn_h))
            .px(px(8.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .flex()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .gap(px(6.0))
            .cursor_pointer()
            .hover({
                let h = p.hover;
                move |s| s.bg(h)
            })
            .on_click(on_toggle)
            .child(kit::icon(toggle_glyph, 14.0, p.muted))
            .child(
                div()
                    .whitespace_nowrap()
                    .text_size(px(12.5))
                    .text_color(p.text)
                    .child(match mode {
                        Mode::Light => "Light",
                        Mode::Dark => "Dark",
                    }),
            )
            .into_any_element()
    };
    let picker = super::scheme_menu::button(app, p, icons, cx);
    let menu_btns = super::menu::buttons(app, p, icons, fit.tight, cx);
    let integrity = tab.and_then(|t| t.books.as_ref().map(|_| t)).map(|t| {
        let title = t.title();
        let status_line = status_summary_line(t);
        let tip_checks = checks.to_vec();
        let ok = failed.is_empty();
        if icons {
            let label = if ok {
                "Integrity checks passed".to_string()
            } else {
                format!("Integrity: {}", failed.join(", "))
            };
            div()
                .id("integrity")
                .debug_selector(|| "integrity".to_string())
                .role(Role::Status)
                .aria_label(label)
                .h(px(if fit.tight { 20.0 } else { 24.0 }))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .tooltip(status_tooltip_builder(title, status_line, tip_checks, *p))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.close_menus();
                        let ui = this.nav_ui_mut();
                        ui.status_menu = !ui.status_menu;
                        ui.status_copied = None;
                        cx.notify();
                    }),
                )
                .child(kit::icon(
                    if ok {
                        icon::SEAL_CHECK
                    } else {
                        icon::WARNING_CIRCLE
                    },
                    14.0,
                    if ok { p.muted } else { p.negative },
                ))
                .into_any_element()
        } else if fit.folded {
            let room = px(SIDEBAR_W - 24.0 - 18.0);
            let run = gpui::TextRun {
                len: 0,
                font: ui_font(FontWeight::NORMAL),
                color: p.negative,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let fail_line = (!ok).then(|| {
                let candidates = folded_summaries(&failed);
                candidates
                    .iter()
                    .find(|s| {
                        let mut r = run.clone();
                        r.len = s.len();
                        window
                            .text_system()
                            .layout_line(s.as_str(), px(11.5), &[r], None)
                            .width
                            <= room
                    })
                    .cloned()
                    .unwrap_or_else(|| candidates.last().expect("summary").clone())
            });
            div()
                .id("integrity")
                .debug_selector(|| "integrity".to_string())
                .role(Role::Status)
                .aria_label(
                    fail_line
                        .clone()
                        .unwrap_or_else(|| "Integrity checks passed".to_string()),
                )
                .aria_description(failed.join(", "))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .child(live_status(t, checks, p, cx)),
                        )
                        .when(ok, |d| d.child(kit::icon(icon::SEAL_CHECK, 12.0, p.muted))),
                )
                .when_some(fail_line, |d, line| {
                    d.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .min_w(px(0.0))
                            .child(kit::icon(icon::WARNING_CIRCLE, 12.0, p.negative))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .whitespace_nowrap()
                                    .overflow_x_hidden()
                                    .text_ellipsis()
                                    .text_size(px(11.5))
                                    .text_color(p.negative)
                                    .child(line),
                            ),
                    )
                })
                .into_any_element()
        } else {
            div()
                .id("integrity")
                .debug_selector(|| "integrity".to_string())
                .role(Role::List)
                .aria_label("Integrity checks")
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(live_status(t, checks, p, cx))
                .children(checks.iter().enumerate().map(|(i, (ok, text, why))| {
                    let ok = *ok;
                    div()
                        .id(("check", i))
                        .debug_selector(move || format!("check-{i}"))
                        .role(Role::ListItem)
                        .aria_label(format!("{}: {text}", if ok { "Passed" } else { "Failed" }))
                        .aria_description(why.clone())
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .min_w(px(0.0))
                        .tooltip(text_tooltip(why.clone(), *p))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.close_menus();
                                let ui = this.nav_ui_mut();
                                ui.status_menu = !ui.status_menu;
                                ui.status_copied = None;
                                cx.notify();
                            }),
                        )
                        .child(kit::icon(
                            if ok {
                                icon::SEAL_CHECK
                            } else {
                                icon::WARNING_CIRCLE
                            },
                            12.0,
                            if ok { p.muted } else { p.negative },
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .whitespace_nowrap()
                                .overflow_x_hidden()
                                .text_ellipsis()
                                .text_size(px(11.5))
                                .text_color(if ok { p.muted } else { p.negative })
                                .child(text.clone()),
                        )
                }))
                .into_any_element()
        }
    });
    let status = if compact {
        None
    } else {
        tab.filter(|t| t.books.is_none())
            .map(|t| live_status(t, checks, p, cx))
    };
    let foot_gap = if fit.cramped {
        2.0
    } else if fit.tight {
        4.0
    } else {
        6.0
    };
    // The rail stacks its controls, unless cramped: then side by side.
    let stack = compact && !fit.cramped;
    let one_row = !compact && fit.cramped;
    let group = || {
        div()
            .flex()
            .when(stack, |d| d.flex_col().items_center())
            .when(!stack, |d| d.flex_row().items_center())
            .gap(px(foot_gap))
    };
    let controls = group().child(toggle).child(picker);
    let menus = (!menu_btns.is_empty()).then(|| {
        group()
            .when(!compact && !fit.cramped, |d| d.flex_wrap())
            .children(menu_btns)
    });
    div()
        .flex_shrink_0()
        .pt(px(if fit.tight {
            if compact { 2.0 } else { 4.0 }
        } else {
            8.0
        }))
        .flex()
        .when(!one_row, |d| d.flex_col())
        .when(one_row, |d| d.flex_row().items_center())
        .when(compact, |d| d.items_center())
        .gap(px(foot_gap))
        .child(controls)
        .children(menus)
        .children(status.map(IntoElement::into_any_element))
        .children(integrity)
        .into_any_element()
}

/// "Live", or not following, as of when (the egui sidebar's heading).
fn live_status(
    t: &Tab,
    checks: &[(bool, String, String)],
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> impl IntoElement {
    let (dot, text) = match (&t.books, &t.error) {
        (_, Some(_)) => (p.negative, "Not reading".to_string()),
        (None, None) => (p.faint, "Loading…".to_string()),
        (Some(b), None) => (
            if t.following() { p.positive } else { p.faint },
            format!(
                "{} · as of {}",
                if t.following() {
                    "Live"
                } else {
                    "Not following"
                },
                crate::fmt::date_short(b.today)
            ),
        ),
    };
    let has_books = t.books.is_some();
    let title = t.title();
    let status_line = status_summary_line(t);
    let tip_checks = checks.to_vec();
    div()
        .id("live-status")
        .debug_selector(|| "live-status".to_string())
        .role(Role::Status)
        .aria_label(text.clone())
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .when(has_books, |d| {
            d.cursor_pointer()
                .tooltip(status_tooltip_builder(title, status_line, tip_checks, *p))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.close_menus();
                        let ui = this.nav_ui_mut();
                        ui.status_menu = !ui.status_menu;
                        ui.status_copied = None;
                        cx.notify();
                    }),
                )
        })
        .child(
            div()
                .w(px(7.0))
                .h(px(7.0))
                .flex_shrink_0()
                .rounded(px(99.0))
                .bg(dot),
        )
        .child(
            div()
                .whitespace_nowrap()
                .overflow_x_hidden()
                .text_ellipsis()
                .text_size(px(11.5))
                .text_color(p.muted)
                .child(text),
        )
}

/// The top bar: Back, Forward, the breadcrumbs (INVARIANT 1), search,
/// today, reload. `width`: the bar's.
pub fn topbar(app: &WbApp, p: &Palette, width: f32, cx: &mut Context<WbApp>) -> AnyElement {
    let tab = app.tab();
    let (can_back, can_fwd) =
        tab.map_or((false, false), |t| (t.nav.can_back(), t.nav.can_forward()));
    let crumbs = tab.map_or_else(Vec::new, |t| {
        let mut c = crate::palette::crumbs(t.books.as_deref(), &t.nav.current);
        // A section's own page with no description: the page's title.
        if c.len() == 1 && t.books.is_some() {
            c[0].0 = page::title(&t.nav.current, t.books.as_deref());
        }
        c
    });
    let today = tab
        .and_then(|t| t.books.as_ref())
        .filter(|_| width >= 860.0)
        .map(|b| format!("Today {}", crate::fmt::date(b.today)));
    let search_text = if width >= 640.0 {
        Some(("Search everything…", true))
    } else if width >= 420.0 {
        Some(("Search", false))
    } else {
        None
    };
    // Narrow, the last crumb alone says where you are.
    let crumb_room = width - 28.0 * 3.0 - 32.0 - if width >= 640.0 { 260.0 } else { 90.0 };
    let skip = if crumb_room >= 260.0 {
        0
    } else {
        crumbs.len().saturating_sub(1)
    };
    let last = crumbs.len().saturating_sub(1);
    let crumb_row = div()
        .id("crumb")
        .debug_selector(|| "crumb".to_string())
        .role(Role::Navigation)
        .aria_label("Breadcrumb")
        .ml(px(6.0))
        .flex_1()
        .min_w(px(0.0))
        .overflow_x_hidden()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .children(
            crumbs
                .into_iter()
                .enumerate()
                .skip(skip)
                .map(|(i, (text, to))| {
                    let sep = (i > skip).then(|| kit::icon(icon::CARET_RIGHT, 12.0, p.faint));
                    let strong = i == last;
                    let key = if strong {
                        "crumb-here".to_string()
                    } else {
                        format!("crumb-{i}")
                    };
                    let k2 = key.clone();
                    let text: SharedString = text.into();
                    let label = div()
                        .id(SharedString::from(key))
                        .debug_selector(move || k2.clone())
                        .min_w(px(0.0))
                        .when(!strong, |d| d.flex_shrink_0())
                        .whitespace_nowrap()
                        .overflow_x_hidden()
                        .text_ellipsis()
                        .text_size(px(13.5))
                        .font_weight(if strong {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if strong { p.text } else { p.muted })
                        .child(text.clone());
                    let label = match to {
                        Some(to) => {
                            let hover = p.text;
                            label
                                .role(Role::Link)
                                .aria_label(text.clone())
                                .aria_description(format!("Go to {text}"))
                                .cursor_pointer()
                                .hover(move |s| s.text_color(hover))
                                .on_click(
                                    cx.listener(move |this, _, _, cx| this.go(to.clone(), cx)),
                                )
                        }
                        None => label.role(Role::Heading).aria_level(1).aria_label(text),
                    };
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .min_w(px(0.0))
                        .when(!strong, |d| d.flex_shrink_0())
                        .children(sep)
                        .child(label)
                }),
        );
    let hover = p.hover;
    let offer = tab.and_then(|t| t.offer.as_ref()).map(|o| {
        let label: SharedString = format!("View {}", o.label).into();
        let word: SharedString = if width >= 560.0 {
            label.clone()
        } else {
            "View".into()
        };
        div()
            .flex_shrink_0()
            .flex()
            .flex_row()
            .items_center()
            .child(
                div()
                    .id("view-offer")
                    .debug_selector(|| "view-offer".to_string())
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .aria_description(format!(
                        "The assistant suggests {}. Opens it; your place stays until you click.",
                        o.label
                    ))
                    .h(px(26.0))
                    .max_w(px(if width >= 760.0 { 220.0 } else { 150.0 }))
                    .px(px(8.0))
                    .rounded(px(6.0))
                    .bg(p.accent_soft)
                    .flex()
                    .items_center()
                    .whitespace_nowrap()
                    .overflow_x_hidden()
                    .text_ellipsis()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.accent)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(t) = this.tab_mut() {
                            t.view();
                        }
                        cx.notify();
                    }))
                    .child(word),
            )
            .child(kit::icon_button(
                "view-dismiss",
                icon::X,
                "Dismiss the suggestion",
                true,
                p,
                cx.listener(|this, _, _, cx| {
                    if let Some(t) = this.tab_mut() {
                        t.offer = None;
                    }
                    cx.notify();
                }),
            ))
    });
    let search = div()
        .id("search")
        .debug_selector(|| "search".to_string())
        .role(Role::Button)
        .aria_label("Search everything (Ctrl+K)")
        .h(px(30.0))
        .when(search_text.is_some_and(|s| s.1), |d| d.min_w(px(260.0)))
        .when(search_text.is_none(), |d| d.w(px(30.0)).justify_center())
        .px(px(if search_text.is_some() { 10.0 } else { 0.0 }))
        .flex_shrink_0()
        .rounded(px(8.0))
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(cx.listener(|this, _, window, cx| super::palette::open(this, window, cx)))
        .child(kit::icon(icon::MAGNIFYING_GLASS, 14.0, p.faint))
        .when_some(search_text, |d, (t, wide)| {
            d.child(
                div()
                    .flex_1()
                    .whitespace_nowrap()
                    .text_size(px(13.0))
                    .text_color(p.faint)
                    .child(t),
            )
            .when(wide, |d| {
                d.child(
                    div()
                        .whitespace_nowrap()
                        .text_size(px(11.5))
                        .text_color(p.faint)
                        .child("Ctrl K"),
                )
            })
        });
    div()
        .id("top-bar")
        .debug_selector(|| "top-bar".to_string())
        .role(Role::Toolbar)
        .aria_label("Navigation")
        .w_full()
        .h(px(52.0))
        .flex_shrink_0()
        .px(px(if width < 560.0 { 8.0 } else { 16.0 }))
        .bg(p.bg)
        .border_b_1()
        .border_color(p.border)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .child(kit::icon_button(
            "nav-back",
            icon::ARROW_LEFT,
            "Back (Alt+Left)",
            can_back,
            p,
            cx.listener(|this, _, _, cx| this.back(cx)),
        ))
        .child(kit::icon_button(
            "nav-forward",
            icon::ARROW_RIGHT,
            "Forward (Alt+Right)",
            can_fwd,
            p,
            cx.listener(|this, _, _, cx| this.forward(cx)),
        ))
        .child(crumb_row)
        .when_some(today, |d, t| {
            d.child(
                div()
                    .id("today")
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .mr(px(8.0))
                    .text_size(px(12.5))
                    .text_color(p.muted)
                    .child(t),
            )
        })
        .children(offer)
        .children(app.assistant_chip(p, width, cx))
        .child(search)
        .child(kit::icon_button(
            "reload",
            icon::ARROW_CLOCKWISE,
            "Reload the books (Ctrl+R)",
            tab.is_some_and(|t| t.following() || t.error.is_some()),
            p,
            cx.listener(|this, _, _, cx| this.reload(cx)),
        ))
        .into_any_element()
}

fn status_copy_menu(
    app: &WbApp,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<WbApp>,
) -> Option<AnyElement> {
    if !app.nav_ui().status_menu {
        return None;
    }
    let books = app.tab().and_then(|t| t.books.as_ref())?;
    let head = books.head.clone();
    let dir = books.data_dir.display().to_string();
    let copied = app.nav_ui().status_copied;
    let vp = window.viewport_size();
    let vw = f32::from(vp.width);
    let side = if vw < COMPACT_BELOW {
        RAIL_W
    } else {
        SIDEBAR_W
    };
    let w = 210.0_f32.min(vw - 16.0).max(150.0);
    let left = (side + 6.0).min(vw - w - 8.0).max(8.0);
    let hover = p.hover;
    let row = |id: &'static str, key: &'static str, label: &'static str, value: String| {
        let done = copied == Some(key);
        div()
            .id(id)
            .debug_selector(move || id.to_string())
            .role(Role::MenuItem)
            .aria_label(if done {
                format!("{label} (copied)")
            } else {
                label.to_string()
            })
            .px(px(10.0))
            .py(px(6.0))
            .rounded(px(6.0))
            .text_size(px(13.0))
            .text_color(if done { p.positive } else { p.text })
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
                this.nav_ui_mut().status_copied = Some(key);
                cx.notify();
            }))
            .child(if done {
                format!("{label} ✓")
            } else {
                label.to_string()
            })
    };
    Some(
        div()
            .id("status-copy-scrim")
            .debug_selector(|| "status-copy-scrim".to_string())
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.nav_ui_mut().status_menu = false;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("status-copy-menu")
                    .debug_selector(|| "status-copy-menu".to_string())
                    .role(Role::Menu)
                    .aria_label("Copy status details")
                    .absolute()
                    .bottom(px(12.0))
                    .left(px(left))
                    .w(px(w))
                    .p(px(6.0))
                    .rounded(px(10.0))
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border)
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(row("status-copy-head", "head", "Copy journal head", head))
                    .child(row("status-copy-dir", "dir", "Copy data folder", dir)),
            )
            .into_any_element(),
    )
}

/// What is drawn over the window: the search palette, the scheme menu,
/// and any status copy menu.
pub fn overlays(
    app: &WbApp,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<WbApp>,
) -> Vec<AnyElement> {
    let mut out = Vec::new();
    out.extend(super::scheme_menu::menu(app, p, window, cx));
    out.extend(status_copy_menu(app, p, window, cx));
    out.extend(super::palette::render(app, p, window, cx));
    out
}

/// Go to `r` and close every overlay (the palette's pick).
pub fn go_from_overlay(app: &mut WbApp, r: Route, window: &mut Window, cx: &mut Context<WbApp>) {
    super::palette::close(app, window, cx);
    app.go(r, cx);
}
