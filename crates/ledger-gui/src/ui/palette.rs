//! Ctrl+K in the GPUI viewer: jump to anything. The search and its
//! ranking are the egui viewer's (crate::palette::search); this is its
//! modal: a text field, the results, Up/Down/Enter/Escape, a click.
//!
//! ```text
//! GOAL: the egui palette, drawn natively.
//! SOURCE: WB-app (docs/spec/claims/); CONVENTION (palette.rs).
//! INVARIANTS:
//!   1. Opening focuses the search field; closing (Escape, a click
//!      outside, a pick) gives focus back to what had it before.
//!   2. Enter or a click goes to the picked result's route and closes.
//!   3. The modal is never wider or taller than the window.
//! ```

use super::app::WbApp;
use super::input::{TextField, TextFieldColors, TextFieldEvent};
use super::theme::Palette;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, AppContext, Context, Entity, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, KeyBinding, ParentElement, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};

gpui::actions!(wb_palette, [Up, Down, Close]);

const KEY_CONTEXT: &str = "WbPalette";

/// The palette's keys. Bound after the text field's, so Up and Down move
/// the selection rather than the caret while the palette is open.
pub fn bind_keys(cx: &mut App) {
    let inner = Some("WbPalette > TextField");
    let outer = Some(KEY_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("up", Up, inner),
        KeyBinding::new("down", Down, inner),
        KeyBinding::new("escape", Close, inner),
        KeyBinding::new("up", Up, outer),
        KeyBinding::new("down", Down, outer),
        KeyBinding::new("escape", Close, outer),
    ]);
}

/// An open palette.
pub struct PaletteUi {
    field: Entity<TextField>,
    selected: usize,
    restore: Option<FocusHandle>,
    scroll: ScrollHandle,
    _sub: Subscription,
}

impl PaletteUi {
    /// The query typed.
    pub fn query(&self, cx: &App) -> String {
        self.field.read(cx).text().to_string()
    }

    /// The highlighted result.
    pub fn selected(&self) -> usize {
        self.selected
    }

    /// The search field.
    pub fn field(&self) -> &Entity<TextField> {
        &self.field
    }
}

fn colors(p: &Palette) -> TextFieldColors {
    TextFieldColors {
        text: p.text,
        placeholder: p.faint,
        background: p.surface,
        border: p.surface,
        border_focused: p.surface,
        selection: p.accent_soft,
        caret: p.accent,
    }
}

/// Open the palette, empty, its field focused (INVARIANT 1).
pub fn open(app: &mut WbApp, window: &mut Window, cx: &mut Context<WbApp>) {
    if !matches!(app.dialog(), super::lifecycle::Dialog::Off)
        || app
            .tab()
            .is_some_and(|t| !matches!(t.owner.dialog, super::owner_dialogs::OwnerDialog::None))
        || app.web_prompt_visible()
    {
        return;
    }
    if app.tab().and_then(|t| t.books.as_ref()).is_none() {
        return;
    }
    app.close_menus();
    if let Some(open) = &app.nav_ui().palette {
        window.focus(&open.field.focus_handle(cx), cx);
        return;
    }
    let p = app.nav_ui().palette(app.mode());
    let field = cx.new(|cx| {
        TextField::new("Search", colors(&p), cx)
            .placeholder("Search entries, accounts, assets, vendors, documents, reports…")
    });
    let sub = cx.subscribe_in(&field, window, |this, _, ev, window, cx| match ev {
        TextFieldEvent::Changed => {
            if let Some(o) = this.nav_ui_mut().palette.as_mut() {
                o.selected = 0;
                o.scroll.scroll_to_item(0);
            }
            cx.notify();
        }
        TextFieldEvent::Submitted => pick(this, None, window, cx),
    });
    let restore = window.focused(cx);
    window.focus(&field.focus_handle(cx), cx);
    app.nav_ui_mut().schemes.close();
    app.nav_ui_mut().palette = Some(PaletteUi {
        field,
        selected: 0,
        restore,
        scroll: ScrollHandle::new(),
        _sub: sub,
    });
    cx.notify();
}

/// Close the palette and give focus back (INVARIANT 1).
pub fn close(app: &mut WbApp, window: &mut Window, cx: &mut Context<WbApp>) {
    if let Some(o) = app.nav_ui_mut().palette.take() {
        let to = o.restore.unwrap_or_else(|| app.focus_handle_ref().clone());
        window.focus(&to, cx);
        cx.notify();
    }
}

fn items(app: &WbApp, cx: &App) -> Vec<crate::palette::Item> {
    let (Some(o), Some(b)) = (
        app.nav_ui().palette.as_ref(),
        app.tab().and_then(|t| t.books.clone()),
    ) else {
        return Vec::new();
    };
    crate::palette::search(&b, &o.query(cx))
}

fn step(app: &mut WbApp, by: isize, cx: &mut Context<WbApp>) {
    let n = items(app, cx).len();
    if let Some(o) = app.nav_ui_mut().palette.as_mut() {
        let to = (o.selected as isize + by).clamp(0, n.saturating_sub(1) as isize);
        o.selected = to as usize;
        o.scroll.scroll_to_item(o.selected);
        cx.notify();
    }
}

/// Go to result `i` (the selected one when None) and close (INVARIANT 2).
fn pick(app: &mut WbApp, i: Option<usize>, window: &mut Window, cx: &mut Context<WbApp>) {
    let Some(sel) = app.nav_ui().palette.as_ref().map(|o| o.selected) else {
        return;
    };
    let route = items(app, cx)
        .into_iter()
        .nth(i.unwrap_or(sel))
        .map(|it| it.route);
    if let Some(r) = route {
        super::navigation::go_from_overlay(app, r, window, cx);
    }
}

/// The modal, if open.
pub fn render(
    app: &WbApp,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<WbApp>,
) -> Option<AnyElement> {
    let o = app.nav_ui().palette.as_ref()?;
    let vp = window.viewport_size();
    let (vw, vh) = (f32::from(vp.width), f32::from(vp.height));
    let w = 620.0_f32.min(vw - 24.0).max(200.0);
    let list_h = 420.0_f32.min(vh - 140.0).max(80.0);
    let items = items(app, cx);
    let selected = o.selected;
    let hover = p.hover;
    let rows = items.iter().enumerate().map(|(i, it)| {
        let on = i == selected;
        let title: SharedString = it.title.clone().into();
        div()
            .id(("palette-item", i))
            .debug_selector(move || format!("palette-item-{i}"))
            .role(Role::ListItem)
            .aria_label(title.clone())
            .aria_description(it.detail.clone())
            .aria_selected(on)
            .w_full()
            .h(px(40.0))
            .flex_shrink_0()
            .px(px(12.0))
            .rounded(px(8.0))
            .when(on, |d| d.bg(hover))
            .hover(move |s| s.bg(hover))
            .cursor_pointer()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(12.0))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                pick(this, Some(i), window, cx)
            }))
            .child(super::kit::icon(it.icon, 16.0, p.muted))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .whitespace_nowrap()
                            .overflow_x_hidden()
                            .text_ellipsis()
                            .text_size(px(14.0))
                            .text_color(p.text)
                            .child(title),
                    )
                    .child(
                        div()
                            .whitespace_nowrap()
                            .overflow_x_hidden()
                            .text_ellipsis()
                            .text_size(px(11.5))
                            .text_color(p.faint)
                            .child(it.detail.clone()),
                    ),
            )
    });
    let empty = items.is_empty().then(|| {
        div()
            .id("palette-empty")
            .role(Role::Status)
            .aria_label("Nothing matches.")
            .px(px(12.0))
            .py(px(8.0))
            .text_size(px(13.0))
            .text_color(p.muted)
            .child("Nothing matches.")
    });
    let panel = div()
        .id("palette")
        .debug_selector(|| "palette".to_string())
        .key_context(KEY_CONTEXT)
        .role(Role::Dialog)
        .aria_label("Search everything")
        .on_action(cx.listener(|this, _: &Up, _, cx| step(this, -1, cx)))
        .on_action(cx.listener(|this, _: &Down, _, cx| step(this, 1, cx)))
        .on_action(cx.listener(|this, _: &Close, window, cx| close(this, window, cx)))
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .w(px(w))
        .mt(px(56.0_f32.min(vh * 0.1)))
        .p(px(10.0))
        .rounded(px(14.0))
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
        .shadow_lg()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .id("palette-input")
                .debug_selector(|| "palette-input".to_string())
                .text_size(px(16.0))
                .font_weight(FontWeight::NORMAL)
                .child(o.field.clone()),
        )
        .child(super::kit::rule(p))
        .child(
            div()
                .id("palette-results")
                .debug_selector(|| "palette-results".to_string())
                .role(Role::List)
                .aria_label("Results")
                .track_scroll(&o.scroll)
                .max_h(px(list_h))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .children(empty)
                .children(rows),
        );
    Some(
        div()
            .id("palette-scrim")
            .debug_selector(|| "palette-scrim".to_string())
            .absolute()
            .inset_0()
            .bg(gpui::black().opacity(0.25))
            .flex()
            .flex_col()
            .items_center()
            .on_click(cx.listener(|this, _, window, cx| close(this, window, cx)))
            .child(panel)
            .into_any_element(),
    )
}
