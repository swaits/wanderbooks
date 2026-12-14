//! The sidebar's Books and Export menus and the tab bar's "+" (open another
//! company of the data root), in the GPUI viewer.
//!
//! ```text
//! GOAL: crate::owner's Books menu, crate::menu's Export menu and the egui
//!       tab bar's "+" list, drawn natively.
//! SOURCE: crate::owner, crate::menu (plan P2, D-19, D-29), crate::tabs.
//! INVARIANTS:
//!   1. The Books menu is there only with an owner and books of a data
//!      root (owner INVARIANT 4); while a job of it runs, it is off.
//!   2. Exports are crate::menu::Job, run as a tab's job, stopped with it.
//!   3. The "+" lists the data root's companies not open, read when the
//!      list opens (never every frame).
//! ```

use super::app::WbApp;
use super::kit;
use super::navigation::text_tooltip;
use super::owner_dialogs;
use super::theme::{COMPACT_BELOW, Palette, RAIL_W, SIDEBAR_W};
use chrono::Datelike;
use egui_phosphor::regular as icon;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseButton, NavigationDirection,
    ParentElement, Role, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};

/// Which popover is open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Open {
    #[default]
    None,
    Books,
    Export,
    /// The "+" with the companies not open, as read when it opened.
    Companies(Vec<String>),
}

/// The ids of the books in the data root `root`, in order.
pub fn list_books(root: &std::path::Path) -> Vec<String> {
    ledger_store::root::Root::find(Some(root))
        .and_then(|r| r.list_books())
        .map(|ids| ids.iter().map(|i| i.as_str().to_string()).collect())
        .unwrap_or_default()
}

#[allow(clippy::too_many_arguments)]
fn menu_button(
    id: &'static str,
    glyph: &'static str,
    label: &'static str,
    enabled: bool,
    expanded: bool,
    compact: bool,
    tight: bool,
    p: &Palette,
    cx: &mut Context<WbApp>,
    which: Open,
) -> AnyElement {
    let hover = p.hover;
    let h = if tight { 24.0 } else { 28.0 };
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .role(Role::Button)
        .aria_label(if enabled {
            label.to_string()
        } else {
            format!("{label} (busy)")
        })
        .aria_expanded(expanded)
        .h(px(h))
        .when(compact, |d| d.w(px(h)).justify_center())
        .when(!compact, |d| d.px(px(6.0)))
        .rounded(px(8.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .when(compact, |d| d.tooltip(text_tooltip(label, *p)))
        .when(enabled, |d| {
            d.cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.toggle_menu(which.clone(), cx);
                }))
        })
        .child(kit::icon(
            glyph,
            if compact { 16.0 } else { 14.0 },
            if enabled { p.muted } else { p.faint },
        ))
        .when(!compact, |d| {
            d.child(
                div()
                    .whitespace_nowrap()
                    .text_size(px(12.5))
                    .text_color(if enabled { p.muted } else { p.faint })
                    .child(label),
            )
        })
        .into_any_element()
}

/// The Books and Export buttons for the sidebar's footer.
pub fn buttons(
    app: &WbApp,
    p: &Palette,
    compact: bool,
    tight: bool,
    cx: &mut Context<WbApp>,
) -> Vec<AnyElement> {
    let mut out = Vec::new();
    let open = app.menu_open();
    let tab = app.tab();
    if owner_dialogs::menu_target(app).is_some() {
        let busy = tab.is_some_and(|t| t.owner.busy());
        out.push(menu_button(
            "books-menu",
            icon::BOOKS,
            "Books",
            !busy,
            *open == Open::Books,
            compact,
            tight,
            p,
            cx,
            Open::Books,
        ));
    }
    if tab.is_some_and(|t| t.books.is_some()) {
        let busy = tab.is_some_and(|t| t.owner.exporting());
        out.push(menu_button(
            "export-menu",
            icon::ARCHIVE,
            "Export",
            !busy,
            *open == Open::Export,
            compact,
            tight,
            p,
            cx,
            Open::Export,
        ));
    }
    out
}

fn entry(
    key: impl Into<SharedString>,
    words: String,
    secondary: Option<String>,
    hover_words: &'static str,
    p: &Palette,
    on: impl Fn(&mut WbApp, &mut Context<WbApp>) + 'static,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let hover = p.hover;
    let key: SharedString = key.into();
    let k2 = key.clone();
    div()
        .id(gpui::ElementId::Name(key))
        .debug_selector(move || k2.to_string())
        .role(Role::MenuItem)
        .aria_label(SharedString::from(words.clone()))
        .aria_description(hover_words)
        .px(px(10.0))
        .py(px(6.0))
        .rounded(px(6.0))
        .text_size(px(13.0))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            on(this, cx)
        }))
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .font(super::theme::ui_font(gpui::FontWeight::NORMAL))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .whitespace_nowrap()
                        .overflow_x_hidden()
                        .text_ellipsis()
                        .child(words_with_icon(words)),
                )
                .when_some(secondary, |d, id| {
                    d.child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(11.0))
                            .text_color(p.muted)
                            .child(id),
                    )
                }),
        )
        .into_any_element()
}

/// Words that start with a Phosphor glyph: the glyph in the icon font.
fn words_with_icon(words: String) -> AnyElement {
    let mut chars = words.chars();
    match (chars.next(), words.char_indices().nth(1)) {
        (Some(c), Some((i, ' '))) if !c.is_ascii() => div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .child(div().font(super::theme::icon_font()).child(c.to_string()))
            .child(words[i + 1..].to_string())
            .into_any_element(),
        _ => div().child(words).into_any_element(),
    }
}

/// The open popover, over the window.
pub fn overlay(
    app: &mut WbApp,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<WbApp>,
) -> Option<AnyElement> {
    let open = app.menu_open().clone();
    let vp = window.viewport_size();
    let (vw, _) = (f32::from(vp.width), f32::from(vp.height));
    let side = if vw < COMPACT_BELOW {
        RAIL_W
    } else {
        SIDEBAR_W
    };
    let w = 260.0_f32.min(vw - 16.0).max(160.0);
    let (label, rows, at_top): (&str, Vec<AnyElement>, bool) = match open {
        Open::None => return None,
        Open::Books => {
            let rows = owner_dialogs::items(app)
                .into_iter()
                .map(|(item, words, hover)| {
                    entry(
                        item.key(),
                        words,
                        None,
                        hover,
                        p,
                        move |this, cx| owner_dialogs::choose(this, item, cx),
                        cx,
                    )
                })
                .collect();
            ("Books", rows, false)
        }
        Open::Export => {
            let year = app
                .tab()
                .and_then(|t| t.books.as_ref())
                .map(|b| b.today.year())?;
            let mut rows = vec![entry(
                "export-cpa",
                format!("{} Export for CPA", icon::PACKAGE),
                None,
                "The CPA package as of today, full TINs included, into your Downloads folder",
                p,
                |this, cx| this.export(crate::menu::Job::Package, cx),
                cx,
            )];
            for (i, y) in [year - 1, year].into_iter().enumerate() {
                rows.push(entry(
                    if i == 0 { "export-1099-last" } else { "export-1099-this" },
                    format!("{} 1099 worksheet, {y}", icon::FILE_TEXT),
                    None,
                    "The year's 1099 worksheet as a CSV, full TINs included, into your Downloads folder",
                    p,
                    move |this, cx| this.export(crate::menu::Job::Worksheet(y), cx),
                    cx,
                ));
            }
            ("Export", rows, false)
        }
        Open::Companies(ids) => {
            let rows = if ids.is_empty() {
                vec![
                    div()
                        .px(px(10.0))
                        .py(px(6.0))
                        .text_size(px(13.0))
                        .text_color(p.muted)
                        .child("Every company is already open.")
                        .into_any_element(),
                ]
            } else {
                std::iter::once(
                    div()
                        .px(px(10.0))
                        .text_size(px(12.0))
                        .text_color(p.muted)
                        .child("Open a company")
                        .into_any_element(),
                )
                .chain(ids.into_iter().enumerate().map(|(i, id)| {
                    let remembered = app
                        .remembered_name(&id)
                        .filter(|n| *n != id)
                        .map(str::to_string);
                    let primary = remembered.clone().unwrap_or_else(|| id.clone());
                    let secondary = remembered.map(|_| id.clone());
                    let id2 = id;
                    entry(
                        format!("open-company-{i}"),
                        primary,
                        secondary,
                        "Open this company in a tab",
                        p,
                        move |this, cx| this.open_company(&id2, cx),
                        cx,
                    )
                }))
                .collect()
            };
            ("Open a company", rows, true)
        }
    };
    Some(
        div()
            .id("menu-scrim")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.close_menus_notify(cx)),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.close_menus_notify(cx)
                }),
            )
            .child(
                div()
                    .id("menu-popover")
                    .debug_selector(|| "menu-popover".to_string())
                    .role(Role::Menu)
                    .aria_label(label)
                    .absolute()
                    .when(at_top, |d| d.top(px(40.0)).right(px(8.0)))
                    .when(!at_top, |d| {
                        d.bottom(px(56.0))
                            .left(px((side - 8.0).min(vw - w - 8.0).max(8.0)))
                    })
                    .w(px(w))
                    .max_h(px(420.0))
                    .overflow_y_scroll()
                    .p(px(6.0))
                    .rounded(px(10.0))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.surface)
                    .shadow_md()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .children(rows),
            )
            .into_any_element(),
    )
}

/// The tab bar's "+": open another company of the data root.
pub fn plus(app: &WbApp, p: &Palette, cx: &mut Context<WbApp>) -> AnyElement {
    let open = matches!(app.menu_open(), Open::Companies(_));
    let hover = p.hover;
    div()
        .id("open-company")
        .debug_selector(|| "open-company".to_string())
        .role(Role::Button)
        .aria_label("Open another company")
        .aria_expanded(open)
        .w(px(28.0))
        .h(px(28.0))
        .mb(px(1.0))
        .flex_shrink_0()
        .rounded(px(6.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .tooltip(text_tooltip("Open a company", *p))
        .on_click(cx.listener(|this, _, _, cx| {
            cx.stop_propagation();
            let ids = this.companies_not_open();
            this.toggle_menu(Open::Companies(ids), cx);
        }))
        .child(kit::icon(icon::PLUS, 16.0, p.text))
        .into_any_element()
}
