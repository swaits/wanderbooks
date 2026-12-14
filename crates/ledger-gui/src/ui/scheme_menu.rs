//! The color scheme picker of the GPUI viewer: the egui scheme_menu.rs's
//! button and menu over the same schemes (crate::schemes): a filter
//! (all, light, dark), then each family, opened to its variants.
//!
//! ```text
//! GOAL: the egui scheme menu, drawn natively, over the same schemes and
//!       the same derived palettes (schemes::Scheme::palette).
//! SOURCE: WB-app (docs/spec/claims/); CONVENTION (scheme_menu.rs).
//! INVARIANTS:
//!   1. The palette painted is the scheme's own, color for color.
//!   2. Choosing a scheme sets the window's light/dark mode to its own.
//!   3. The light/dark switch wears the viewer's own scheme of that mode.
//! ```

use super::app::WbApp;
use super::navigation::text_tooltip;
use super::theme::{Mode, Palette};
pub use crate::schemes::Filter as SchemeFilter;
use crate::schemes::{self, Filter, Scheme};
/// The schemes the menu lists (for tests and the shell).
pub use crate::schemes::{OWN, families, own};
use egui_phosphor::regular as icon;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, Hsla, InteractiveElement, IntoElement, MouseButton, NavigationDirection,
    ParentElement, Rgba, Role, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use std::time::Duration;

/// How long the pointer rests on a scheme row (or off every scheme row)
/// before that scheme (or the one in force) is worn live.
const PREVIEW_AFTER: Duration = Duration::from_millis(50);

/// The scheme in force, the one worn (possibly previewed on hover), and
/// the menu's state.
pub struct SchemeUi {
    scheme: &'static Scheme,
    shown: &'static Scheme,
    hovered: Option<&'static Scheme>,
    preview_task: Option<gpui::Task<()>>,
    filter: Filter,
    open: bool,
    family: Option<&'static str>,
}

impl Default for SchemeUi {
    fn default() -> Self {
        let own = schemes::own(false);
        SchemeUi {
            scheme: own,
            shown: own,
            hovered: None,
            preview_task: None,
            filter: Filter::All,
            open: false,
            family: None,
        }
    }
}

fn hsla(c: egui::Color32) -> Hsla {
    Rgba {
        r: f32::from(c.r()) / 255.0,
        g: f32::from(c.g()) / 255.0,
        b: f32::from(c.b()) / 255.0,
        a: f32::from(c.a()) / 255.0,
    }
    .into()
}

/// A scheme's palette, for the GPUI viewer (INVARIANT 1).
pub fn palette_of(s: &Scheme) -> Palette {
    let e = s.palette();
    Palette {
        bg: hsla(e.bg),
        surface: hsla(e.surface),
        sidebar: hsla(e.sidebar),
        hover: hsla(e.hover),
        selected: hsla(e.selected),
        border: hsla(e.border),
        text: hsla(e.text),
        muted: hsla(e.muted),
        faint: hsla(e.faint),
        accent: hsla(e.accent),
        accent_soft: hsla(e.accent_soft),
        positive: hsla(e.positive),
        negative: hsla(e.negative),
        warning: hsla(e.warning),
        warning_soft: hsla(e.warning_soft),
        negative_soft: hsla(e.negative_soft),
        positive_soft: hsla(e.positive_soft),
        new_highlight: hsla(e.new_highlight),
        series: e.series.map(hsla),
    }
}

impl SchemeUi {
    /// The scheme in force.
    pub fn in_force(&self) -> &'static Scheme {
        self.scheme
    }

    /// The scheme in force, as kept ("Family/Variant").
    pub fn scheme_key(&self) -> String {
        self.scheme.key()
    }

    /// The scheme currently worn ("Family/Variant"), including any live hover
    /// preview while the menu is open.
    pub fn shown_scheme_key(&self) -> String {
        self.shown.key()
    }

    /// Whether the menu is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The palette for `mode`: a hovered preview's own palette while
    /// previewing, else the scheme's when it is of that mode, else the
    /// viewer's own (the hand-made palettes, exactly).
    pub fn palette(&self, mode: Mode) -> Palette {
        if !std::ptr::eq(self.shown, self.scheme) {
            return if self.shown.core.is_some() {
                palette_of(self.shown)
            } else if self.shown.dark {
                Mode::Dark.palette()
            } else {
                Mode::Light.palette()
            };
        }
        let dark = mode == Mode::Dark;
        if self.scheme.dark == dark && self.scheme.core.is_some() {
            palette_of(self.scheme)
        } else {
            mode.palette()
        }
    }

    /// Wear the viewer's own scheme of `mode` (INVARIANT 3).
    pub fn wear_own(&mut self, mode: Mode) {
        self.scheme = schemes::own(mode == Mode::Dark);
        self.shown = self.scheme;
        self.hovered = None;
        self.preview_task = None;
    }

    /// Wear what was kept from last time (crate::scheme_menu `restored`):
    /// the window's mode is the scheme's.
    pub fn restore(&mut self, get: impl Fn(&str) -> Option<String>, system_dark: bool) -> Mode {
        (self.scheme, self.filter) = crate::scheme_menu::restored(get, system_dark);
        self.shown = self.scheme;
        self.hovered = None;
        self.preview_task = None;
        if self.scheme.dark {
            Mode::Dark
        } else {
            Mode::Light
        }
    }

    /// Keep the scheme and filter, under the egui viewer's keys.
    pub fn keep(&self, set: &mut dyn FnMut(&str, String)) {
        crate::scheme_menu::keep(self.scheme, self.filter, set);
    }

    pub fn close(&mut self) {
        self.open = false;
        self.family = None;
        self.hovered = None;
        self.preview_task = None;
        self.shown = self.scheme;
    }
}

/// Schedule a hover preview of `target` (or restore to the in-force scheme
/// when `target` is `None`) after [`PREVIEW_AFTER`].
fn preview_hover(app: &mut WbApp, target: Option<&'static Scheme>, cx: &mut Context<WbApp>) {
    let m = &mut app.nav_ui_mut().schemes;
    if !m.open {
        return;
    }
    m.hovered = target;
    let want = target.unwrap_or(m.scheme);
    if std::ptr::eq(want, m.shown) {
        m.preview_task = None;
        return;
    }
    let timer = cx.background_executor().clone();
    m.preview_task = Some(cx.spawn(async move |this, cx| {
        timer.timer(PREVIEW_AFTER).await;
        let _ = this.update(cx, |app, cx| {
            let m = &mut app.nav_ui_mut().schemes;
            if m.open && std::ptr::eq(m.hovered.unwrap_or(m.scheme), want) {
                m.shown = want;
                cx.notify();
            }
        });
    }));
}

/// Choose `s` (INVARIANT 2).
pub fn choose(app: &mut WbApp, s: &'static Scheme, cx: &mut Context<WbApp>) {
    let m = &mut app.nav_ui_mut().schemes;
    m.scheme = s;
    m.close();
    app.set_mode(if s.dark { Mode::Dark } else { Mode::Light }, cx);
}

/// The sidebar's scheme button: palette icon and name, or the icon alone.
pub fn button(app: &WbApp, p: &Palette, compact: bool, cx: &mut Context<WbApp>) -> AnyElement {
    let s = app.nav_ui().schemes.scheme;
    let open = app.nav_ui().schemes.open;
    let hover = p.hover;
    let tip = format!("Color scheme: {}", s.label());
    div()
        .id("scheme-picker")
        .debug_selector(|| "scheme-picker".to_string())
        .role(Role::Button)
        .aria_label(tip.clone())
        .aria_expanded(open)
        .h(px(28.0))
        .when(compact, |d| d.w(px(28.0)).justify_center())
        .when(!compact, |d| d.flex_1().min_w(px(0.0)).px(px(6.0)))
        .rounded(px(8.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .cursor_pointer()
        .hover(move |st| st.bg(hover))
        .tooltip(text_tooltip(tip, *p))
        .on_click(cx.listener(|this, _, _, cx| {
            this.close_menus();
            let m = &mut this.nav_ui_mut().schemes;
            if m.open {
                m.close();
            } else {
                m.open = true;
                m.family = None;
            }
            cx.notify();
        }))
        .child(super::kit::icon(
            icon::PALETTE,
            if compact { 16.0 } else { 14.0 },
            p.muted,
        ))
        .when(!compact, |d| {
            d.child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .whitespace_nowrap()
                    .overflow_x_hidden()
                    .text_ellipsis()
                    .text_size(px(12.5))
                    .text_color(p.muted)
                    .child(s.label()),
            )
        })
        .into_any_element()
}

/// The menu, if open: drawn over the window beside the sidebar.
pub fn menu(
    app: &WbApp,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<WbApp>,
) -> Option<AnyElement> {
    let m = &app.nav_ui().schemes;
    if !m.open {
        return None;
    }
    let vp = window.viewport_size();
    let (vw, vh) = (f32::from(vp.width), f32::from(vp.height));
    let side = if vw < super::theme::COMPACT_BELOW {
        super::theme::RAIL_W
    } else {
        super::theme::SIDEBAR_W
    };
    let w = 240.0_f32.min(vw - side - 12.0).max(160.0);
    let hover = p.hover;
    let filters = [Filter::All, Filter::Light, Filter::Dark].map(|f| {
        let on = m.filter == f;
        let key = format!("scheme-filter-{}", f.name().to_lowercase());
        let k2 = key.clone();
        div()
            .id(SharedString::from(key))
            .debug_selector(move || k2.clone())
            .role(Role::Tab)
            .aria_label(f.name())
            .aria_selected(on)
            .px(px(8.0))
            .py(px(3.0))
            .rounded(px(6.0))
            .when(on, |d| d.bg(p.accent_soft).text_color(p.accent))
            .when(!on, |d| d.text_color(p.muted).hover(move |s| s.bg(hover)))
            .text_size(px(12.0))
            .whitespace_nowrap()
            .cursor_pointer()
            .on_hover(cx.listener(|this, &on, _, cx| {
                if on {
                    preview_hover(this, None, cx);
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                let m = &mut this.nav_ui_mut().schemes;
                m.filter = f;
                m.family = None;
                cx.notify();
            }))
            .child(f.name())
    });
    let current = m.scheme;
    let opened = m.family;
    let mut rows: Vec<AnyElement> = Vec::new();
    for (fi, (family, variants)) in schemes::families(m.filter).into_iter().enumerate() {
        let has_current = variants.iter().any(|v| std::ptr::eq(*v, current));
        let single = variants.len() == 1;
        let expanded = opened == Some(family);
        let first = variants[0];
        rows.push(
            div()
                .id(("scheme-family", fi))
                .debug_selector(move || format!("scheme-family-{fi}"))
                .role(if single { Role::MenuItem } else { Role::Button })
                .aria_label(if single {
                    first.label()
                } else {
                    family.to_string()
                })
                .when(!single, |d| d.aria_expanded(expanded))
                .when(single, |d| d.aria_selected(has_current))
                .h(px(30.0))
                .flex_shrink_0()
                .px(px(8.0))
                .rounded(px(6.0))
                .when(has_current, |d| d.bg(p.selected))
                .hover(move |s| s.bg(hover))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .cursor_pointer()
                .on_hover(cx.listener(move |this, &on, _, cx| {
                    if single {
                        if on {
                            preview_hover(this, Some(first), cx);
                        } else if this
                            .nav_ui()
                            .schemes()
                            .hovered
                            .is_some_and(|h| std::ptr::eq(h, first))
                        {
                            preview_hover(this, None, cx);
                        }
                    } else if on {
                        preview_hover(this, None, cx);
                    }
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if single {
                        choose(this, first, cx);
                    } else {
                        let m = &mut this.nav_ui_mut().schemes;
                        m.family = if m.family == Some(family) {
                            None
                        } else {
                            Some(family)
                        };
                        cx.notify();
                    }
                }))
                .child(swatch(first, p))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .whitespace_nowrap()
                        .overflow_x_hidden()
                        .text_ellipsis()
                        .text_size(px(12.5))
                        .text_color(p.text)
                        .child(family),
                )
                .when(has_current, |d| {
                    d.child(super::kit::icon(icon::CHECK, 11.0, p.accent))
                })
                .when(!single, |d| {
                    d.child(super::kit::icon(
                        if expanded {
                            icon::CARET_DOWN
                        } else {
                            icon::CARET_RIGHT
                        },
                        11.0,
                        p.faint,
                    ))
                })
                .into_any_element(),
        );
        if expanded {
            for (vi, v) in variants.into_iter().enumerate() {
                let on = std::ptr::eq(v, current);
                rows.push(
                    div()
                        .id(SharedString::from(format!("scheme-{fi}-{vi}")))
                        .debug_selector(move || format!("scheme-{fi}-{vi}"))
                        .role(Role::MenuItem)
                        .aria_label(v.label())
                        .aria_selected(on)
                        .h(px(28.0))
                        .flex_shrink_0()
                        .pl(px(28.0))
                        .pr(px(8.0))
                        .rounded(px(6.0))
                        .when(on, |d| d.bg(p.selected))
                        .hover(move |s| s.bg(hover))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .cursor_pointer()
                        .on_hover(cx.listener(move |this, &on, _, cx| {
                            if on {
                                preview_hover(this, Some(v), cx);
                            } else if this
                                .nav_ui()
                                .schemes()
                                .hovered
                                .is_some_and(|h| std::ptr::eq(h, v))
                            {
                                preview_hover(this, None, cx);
                            }
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            choose(this, v, cx)
                        }))
                        .child(swatch(v, p))
                        .child(
                            div()
                                .whitespace_nowrap()
                                .text_size(px(12.5))
                                .text_color(p.text)
                                .child(v.name),
                        )
                        .into_any_element(),
                );
            }
        }
    }
    let panel = div()
        .id("scheme-menu")
        .debug_selector(|| "scheme-menu".to_string())
        .role(Role::Menu)
        .aria_label("Color schemes")
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .on_hover(cx.listener(|this, on: &bool, _, cx| {
            if !*on {
                preview_hover(this, None, cx);
            }
        }))
        .absolute()
        .left(px(side + 6.0))
        .bottom(px(8.0))
        .w(px(w))
        .max_h(px((vh - 16.0).max(120.0)))
        .p(px(6.0))
        .rounded(px(10.0))
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
        .shadow_lg()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .flex()
                .flex_row()
                .flex_shrink_0()
                .gap(px(4.0))
                .children(filters),
        )
        .child(
            div()
                .id("scheme-list")
                .flex_1()
                .min_h(px(0.0))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(1.0))
                .children(rows),
        );
    Some(
        div()
            .id("scheme-scrim")
            .debug_selector(|| "scheme-scrim".to_string())
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.nav_ui_mut().schemes.close();
                    cx.notify();
                }),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.nav_ui_mut().schemes.close();
                cx.notify();
            }))
            .child(panel)
            .into_any_element(),
    )
}

/// A few of a scheme's colors.
fn swatch(s: &Scheme, p: &Palette) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .flex_shrink_0()
        .rounded(px(3.0))
        .border_1()
        .border_color(p.border)
        .overflow_hidden()
        .children(s.swatch().map(|c| div().w(px(5.0)).h(px(12.0)).bg(hsla(c))))
}
