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
//! ```

use super::app::{Tab, WbApp, section_key};
use super::kit;
use super::page;
use super::theme::{Mode, Palette, RAIL_W, SIDEBAR_W};
use crate::nav::{Route, Section};
use egui_phosphor::regular as icon;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Role,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Window, div, point, px,
};
use std::cell::Cell;

/// The navigation's own state, held by [`WbApp`].
pub struct NavUi {
    /// The sidebar's links.
    pub(crate) links: ScrollHandle,
    /// The section last scrolled into view (INVARIANT 2).
    shown: Cell<Option<Section>>,
    /// The search palette, while open.
    pub(crate) palette: Option<super::palette::PaletteUi>,
    /// The color scheme in force and its menu.
    pub(crate) schemes: super::scheme_menu::SchemeUi,
}

impl Default for NavUi {
    fn default() -> Self {
        NavUi {
            links: ScrollHandle::new(),
            shown: Cell::new(None),
            palette: None,
            schemes: super::scheme_menu::SchemeUi::default(),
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
pub fn sidebar(app: &WbApp, p: &Palette, compact: bool, cx: &mut Context<WbApp>) -> AnyElement {
    let tab = app.tab();
    let current = tab.map(|t| t.nav.current.section());
    let ui = app.nav_ui();
    if ui.shown.get() != current {
        ui.shown.set(current);
        if let Some(i) = current.and_then(|c| Section::ALL.iter().position(|&s| s == c)) {
            ui.links.scroll_to_item(i);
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
            div()
                .id(SharedString::from(format!("nav-{}", section_key(s))))
                .debug_selector(move || format!("nav-{}", section_key(s)))
                .role(Role::Link)
                .aria_label(s.title())
                .aria_selected(on)
                .w_full()
                .h(px(34.0))
                .flex_shrink_0()
                .px(px(if compact { 0.0 } else { 10.0 }))
                .rounded(px(8.0))
                .when(on, |d| d.bg(p.surface).border_1().border_color(p.border))
                .when(!on, |d| d.hover(move |st| st.bg(hover)))
                .cursor_pointer()
                .flex()
                .flex_row()
                .items_center()
                .when(compact, |d| d.justify_center())
                .gap(px(10.0))
                .on_click(cx.listener(move |this, _, _, cx| this.go(s.home(), cx)))
                .child(kit::icon(
                    s.icon(),
                    16.0,
                    if on { p.accent } else { p.muted },
                ))
                .when(!compact, |d| {
                    d.child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .whitespace_nowrap()
                            .overflow_x_hidden()
                            .text_ellipsis()
                            .text_size(px(13.5))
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
    // The chevrons (INVARIANT 2): last frame's scroll, as egui's.
    let off = ui.links.offset();
    let max = ui.links.max_offset();
    let above = off.y < px(-0.5);
    let below = max.y > px(0.5) && off.y > -max.y + px(0.5);
    let chevron = |down: bool, cx: &mut Context<WbApp>| {
        let key = if down { "nav-more-down" } else { "nav-more-up" };
        let sb = p.sidebar;
        div()
            .id(key)
            .debug_selector(move || key.to_string())
            .role(Role::Button)
            .aria_label(if down {
                "More sections below"
            } else {
                "More sections above"
            })
            .absolute()
            .left_0()
            .right_0()
            .when(down, |d| d.bottom_0())
            .when(!down, |d| d.top_0())
            .h(px(18.0))
            .bg(sb.opacity(0.92))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .child(kit::icon(
                if down {
                    icon::CARET_DOWN
                } else {
                    icon::CARET_UP
                },
                12.0,
                p.muted,
            ))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                let h = this.nav_ui().links.bounds().size.height * 0.8;
                let max = this.nav_ui().links.max_offset().y;
                let y = this.nav_ui().links.offset().y + if down { -h } else { h };
                let y = y.max(-max).min(px(0.0));
                this.nav_ui().links.set_offset(point(px(0.0), y));
                cx.notify();
            }))
    };
    let up = above.then(|| chevron(false, cx));
    let down = below.then(|| chevron(true, cx));
    let footer = footer(app, p, compact, cx);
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
        .px(px(if compact { 8.0 } else { 12.0 }))
        .py(px(if compact { 10.0 } else { 16.0 }))
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            div()
                .flex()
                .flex_row()
                .flex_shrink_0()
                .items_center()
                .when(compact, |d| d.justify_center())
                .gap(px(10.0))
                .mb(px(if compact { 8.0 } else { 12.0 }))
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
                }),
        )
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
                        .gap(px(2.0))
                        .children(rows),
                )
                .children(up)
                .children(down),
        )
        .child(footer)
        .into_any_element()
}

/// The sidebar's foot: light/dark, the scheme, and (wide) the status and
/// integrity checks; narrow, icons only (INVARIANT 2, 3).
fn footer(app: &WbApp, p: &Palette, compact: bool, cx: &mut Context<WbApp>) -> AnyElement {
    let mode = app.mode();
    let tab = app.tab();
    let checks = tab.map(checks).unwrap_or_default();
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
    let toggle = if compact {
        kit::icon_button(
            "theme-toggle",
            toggle_glyph,
            toggle_label,
            true,
            p,
            on_toggle,
        )
        .into_any_element()
    } else {
        div()
            .id("theme-toggle")
            .debug_selector(|| "theme-toggle".to_string())
            .role(Role::Button)
            .aria_label(toggle_label)
            .h(px(28.0))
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
    let picker = super::scheme_menu::button(app, p, compact, cx);
    let integrity = tab.and_then(|t| t.books.as_ref().map(|_| t)).map(|t| {
        if compact {
            let ok = failed.is_empty();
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
                .h(px(24.0))
                .flex()
                .items_center()
                .justify_center()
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
        } else {
            div()
                .id("integrity")
                .debug_selector(|| "integrity".to_string())
                .role(Role::List)
                .aria_label("Integrity checks")
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(live_status(t, p))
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
        tab.filter(|t| t.books.is_none()).map(|t| live_status(t, p))
    };
    div()
        .flex_shrink_0()
        .pt(px(8.0))
        .flex()
        .flex_col()
        .when(compact, |d| d.items_center())
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .when(compact, |d| d.flex_col().items_center())
                .when(!compact, |d| d.flex_row().items_center())
                .gap(px(6.0))
                .child(toggle)
                .child(picker),
        )
        .child(
            div()
                .flex()
                .when(compact, |d| d.flex_col().items_center())
                .when(!compact, |d| d.flex_row().flex_wrap().items_center())
                .gap(px(6.0))
                .children(super::menu::buttons(app, p, compact, cx)),
        )
        .children(status.map(IntoElement::into_any_element))
        .children(integrity)
        .into_any_element()
}

/// "Live", or not following, as of when (the egui sidebar's heading).
fn live_status(t: &Tab, p: &Palette) -> impl IntoElement {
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
    div()
        .id("live-status")
        .debug_selector(|| "live-status".to_string())
        .role(Role::Status)
        .aria_label(text.clone())
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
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

/// What is drawn over the window: the search palette, the scheme menu.
pub fn overlays(
    app: &WbApp,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<WbApp>,
) -> Vec<AnyElement> {
    let mut out = Vec::new();
    out.extend(super::scheme_menu::menu(app, p, window, cx));
    out.extend(super::palette::render(app, p, window, cx));
    out
}

/// Go to `r` and close every overlay (the palette's pick).
pub fn go_from_overlay(app: &mut WbApp, r: Route, window: &mut Window, cx: &mut Context<WbApp>) {
    super::palette::close(app, window, cx);
    app.go(r, cx);
}
