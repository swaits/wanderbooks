//! Reports, drawn natively: every report kind over any range, split into
//! months, quarters or years, compared with a prior period; every amount
//! drills down to the account's transactions for exactly its dates. The
//! same model as the egui page (pages/reports/model.rs builds every
//! table from ledger-core); this module only lays it out.
//!
//! The range lives in `PageState::report_range` (the Overview's month bars
//! set it); the split, the comparison, the open menu, the custom-date
//! fields and the export status live in [`State`].

use super::app::WbApp;
use super::input::{TextField, TextFieldColors, TextFieldEvent};
use super::kit::{self, Tone};
use super::page::PageCx;
use super::theme::Palette;
use crate::books::Books;
use crate::fmt;
use crate::nav::{ReportKind, Route};
use crate::pages::reports::model::{
    self, Body, Built, Columns, Compare, Controls, Drill, GROUPS, Kind, PdfInfo, Range, Setup,
    Table,
};
use chrono::NaiveDate;
use egui_phosphor::regular as icon;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, AppContext, ClipboardItem, Context, Entity, FontWeight, Hsla, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Role, SharedString, StatefulInteractiveElement,
    Styled, anchored, deferred, div, px,
};
use std::path::PathBuf;

/// Narrower than this, the side list of reports becomes a picker above
/// the report (egui's SIDE_LIST_MIN).
pub const SIDE_LIST_MIN: f32 = 760.0;
/// The side list's width.
const SIDE_W: f32 = 210.0;

/// A menu of the controls row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    Kind,
    Range,
    Compare,
}

/// A PDF's progress.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Pdf {
    #[default]
    Idle,
    Making,
    /// Saved here, or why not; `n` tells one result from the next (the
    /// message fades after a few seconds unless a newer one replaced it).
    Done {
        result: Result<PathBuf, String>,
        n: u64,
    },
}

/// The custom range's two date fields, and the range they last set.
pub struct CustomFields {
    pub from: Entity<TextField>,
    pub to: Entity<TextField>,
    /// The range the fields show; when the range changed elsewhere (a
    /// month bar), the page shows the dates and a "Change dates" button.
    pub shows: (NaiveDate, NaiveDate),
    /// A field holds text that is not a date.
    pub invalid: bool,
}

/// The reports page's state, per tab.
#[derive(Default)]
pub struct State {
    pub columns: Columns,
    pub compare: Compare,
    pub open: Option<Menu>,
    pub pdf: Pdf,
    pdf_n: u64,
    /// What was last copied: an amount's cell (row, column) or the table.
    pub copied: Option<Copied>,
    pub custom: Option<CustomFields>,
}

/// What was last copied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Copied {
    Cell(usize, usize),
    Table,
}

/// A report kind's id in element ids and test selectors.
pub fn kind_key(k: ReportKind) -> String {
    format!("{k:?}").to_lowercase()
}

/// The setup the page shows: the tab's range with this page's split and
/// comparison.
pub fn setup(pc: &PageCx<'_>) -> Setup {
    Setup {
        range: pc.state.report_range,
        columns: pc.state.reports.columns,
        compare: pc.state.reports.compare,
    }
}

/// The Reports page for `kind`.
pub fn render(pc: &PageCx<'_>, kind: ReportKind, cx: &mut Context<WbApp>) -> AnyElement {
    let p = pc.p;
    let side = pc.width >= SIDE_LIST_MIN;
    let body_w = if side {
        pc.width - SIDE_W - 24.0
    } else {
        pc.width
    };
    let su = setup(pc);
    let built = model::build(pc.books, kind, &su);
    let body = div()
        .id("report")
        .debug_selector(|| "report".to_string())
        .role(Role::Region)
        .aria_label(built.title)
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(controls(pc, kind, &su, !side, cx))
        .child(title(pc, &built))
        .child(report_body(pc, &built, body_w, cx));
    div()
        .id("reports")
        .debug_selector(|| "reports".to_string())
        .w_full()
        .flex()
        .flex_row()
        .items_start()
        .gap(px(24.0))
        .when(side, |d| d.child(side_list(kind, &p, cx)))
        .child(body)
        .into_any_element()
}

/// The list of reports beside the report (wide windows).
fn side_list(kind: ReportKind, p: &Palette, cx: &mut Context<WbApp>) -> impl IntoElement {
    let mut list = div()
        .id("report-list")
        .debug_selector(|| "report-list".to_string())
        .role(Role::Navigation)
        .aria_label("Reports")
        .w(px(SIDE_W))
        .flex_shrink_0()
        .pr(px(12.0))
        .border_r_1()
        .border_color(p.border)
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.faint)
                .child("REPORTS"),
        );
    for (g, kinds) in GROUPS {
        list = list.child(
            div()
                .pt(px(10.0))
                .pb(px(2.0))
                .text_size(px(12.0))
                .text_color(p.muted)
                .child(g),
        );
        for k in kinds.iter().copied() {
            let on = k == kind;
            let id = format!("report-kind-{}", kind_key(k));
            let sel = id.clone();
            let hover = p.hover;
            list = list.child(
                div()
                    .id(SharedString::from(id))
                    .debug_selector(move || sel.clone())
                    .role(Role::Link)
                    .aria_label(k.title())
                    .aria_selected(on)
                    .h(px(30.0))
                    .px(px(10.0))
                    .flex()
                    .items_center()
                    .rounded(px(7.0))
                    .text_size(px(13.0))
                    .cursor_pointer()
                    .when(on, |d| {
                        d.bg(p.surface)
                            .border_1()
                            .border_color(p.border)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                    })
                    .when(!on, |d| d.text_color(p.muted).hover(move |s| s.bg(hover)))
                    .on_click(cx.listener(move |this, _, _, cx| this.go(Route::Reports(k), cx)))
                    .child(k.title()),
            );
        }
    }
    list
}

/// What picking a menu item does.
type Act = Box<dyn Fn(&mut WbApp, &mut Context<WbApp>)>;
/// A menu item: its text, whether it is the current choice, its action.
type MenuItem = (String, bool, Act);

/// Set the open menu (None closes).
fn set_open(this: &mut WbApp, m: Option<Menu>, cx: &mut Context<WbApp>) {
    if let Some(t) = this.tab_mut() {
        t.pages.reports.open = m;
    }
    cx.notify();
}

/// A button that opens a menu of `items` under it; picking one runs its
/// action and closes the menu. A press outside closes it.
fn menu(
    pc: &PageCx<'_>,
    which: Menu,
    id: &str,
    label: String,
    aria: &str,
    items: Vec<MenuItem>,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let p = pc.p;
    let open = pc.state.reports.open == Some(which);
    let hover = p.hover;
    let n = items.len();
    let list = div()
        .id(SharedString::from(format!("{id}-menu")))
        .debug_selector({
            let s = format!("{id}-menu");
            move || s.clone()
        })
        .role(Role::Menu)
        .aria_label(aria.to_string())
        .mt(px(4.0))
        .min_w(px(190.0))
        .p(px(4.0))
        .rounded(px(10.0))
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
        .shadow_md()
        .flex()
        .flex_col()
        .children(items.into_iter().enumerate().map(|(i, (text, on, act))| {
            let sel = format!("{id}-item-{i}");
            let s2 = sel.clone();
            div()
                .id(SharedString::from(sel))
                .debug_selector(move || s2.clone())
                .role(Role::MenuItem)
                .aria_label(text.clone())
                .aria_selected(on)
                .aria_position_in_set(i + 1)
                .aria_size_of_set(n)
                .px(px(10.0))
                .py(px(6.0))
                .rounded(px(6.0))
                .text_size(px(13.0))
                .text_color(p.text)
                .when(on, |d| d.font_weight(FontWeight::SEMIBOLD).bg(p.selected))
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                // On press: a press outside the button closes the menu in
                // the same event, so a click would find it gone.
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        act(this, cx);
                        set_open(this, None, cx);
                    }),
                )
                .child(text)
        }));
    div()
        .id(SharedString::from(format!("{id}-wrap")))
        .flex()
        .flex_col()
        .flex_shrink_0()
        .on_mouse_down_out(cx.listener(move |this, _, _, cx| {
            if this
                .tab()
                .is_some_and(|t| t.pages.reports.open == Some(which))
            {
                set_open(this, None, cx);
            }
        }))
        .child(
            kit::button(
                id.to_string(),
                format!("{label}  ▾"),
                if open { Tone::Accent } else { Tone::Plain },
                &p,
                cx.listener(move |this, _, _, cx| {
                    let now = this.tab().and_then(|t| t.pages.reports.open);
                    set_open(this, (now != Some(which)).then_some(which), cx);
                }),
            )
            .aria_label(format!("{aria}: {label}"))
            .aria_expanded(open),
        )
        .when(open, |d| {
            d.child(
                deferred(anchored().snap_to_window_with_margin(px(8.0)).child(list))
                    .with_priority(1),
            )
        })
        .into_any_element()
}

/// The controls: the report picker (narrow), the range, its custom
/// dates, the split and the comparison, wrapping onto more rows as the
/// width needs.
fn controls(
    pc: &PageCx<'_>,
    kind: ReportKind,
    su: &Setup,
    picker: bool,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let p = pc.p;
    let Controls {
        splittable,
        comparable,
        ..
    } = model::controls(kind, su);
    let mut row = div()
        .id("report-controls")
        .debug_selector(|| "report-controls".to_string())
        .role(Role::Toolbar)
        .aria_label("Report settings")
        .w_full()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(8.0));
    if picker {
        let mut items: Vec<MenuItem> = Vec::new();
        for (_, kinds) in GROUPS {
            for k in kinds.iter().copied() {
                items.push((
                    k.title().to_string(),
                    k == kind,
                    Box::new(move |this, cx| this.go(Route::Reports(k), cx)),
                ));
            }
        }
        row = row.child(menu(
            pc,
            Menu::Kind,
            "report-kind",
            format!("{}  {}", icon::FILE_TEXT, kind.title()),
            "Report",
            items,
            cx,
        ));
    }
    let b = pc.books.clone();
    let mut items: Vec<MenuItem> = Range::PRESETS
        .into_iter()
        .map(|r| {
            (
                r.label().to_string(),
                su.range == r,
                Box::new(move |this: &mut WbApp, _: &mut Context<WbApp>| {
                    if let Some(t) = this.tab_mut() {
                        t.pages.report_range = r;
                    }
                }) as Act,
            )
        })
        .collect();
    let (s, e) = su.range.dates(&b);
    items.push((
        "Custom…".into(),
        matches!(su.range, Range::Custom(..)),
        Box::new(move |this, cx| {
            if let Some(t) = this.tab_mut() {
                t.pages.report_range = Range::Custom(s, e);
            }
            edit_dates(this, s, e, cx);
        }),
    ));
    row = row.child(menu(
        pc,
        Menu::Range,
        "report-range",
        format!("{}  {}", icon::CALENDAR_BLANK, su.range.label()),
        "Dates",
        items,
        cx,
    ));
    if let Range::Custom(s, e) = su.range {
        row = row.child(custom_dates(pc, s, e, cx));
    }
    if splittable {
        let mut seg = div()
            .id("report-columns")
            .debug_selector(|| "report-columns".to_string())
            .role(Role::RadioGroup)
            .aria_label("Columns")
            .flex()
            .flex_row()
            .gap(px(4.0));
        for (c, label) in [
            (Columns::Total, "Total"),
            (Columns::Month, "Months"),
            (Columns::Quarter, "Quarters"),
            (Columns::Year, "Years"),
        ] {
            let on = su.columns == c;
            seg = seg.child(
                kit::button(
                    format!("report-columns-{}", label.to_lowercase()),
                    label,
                    if on { Tone::Accent } else { Tone::Plain },
                    &p,
                    cx.listener(move |this, _, _, cx| {
                        if let Some(t) = this.tab_mut() {
                            t.pages.reports.columns = c;
                        }
                        cx.notify();
                    }),
                )
                .role(Role::RadioButton)
                .aria_toggled(if on {
                    gpui::Toggled::True
                } else {
                    gpui::Toggled::False
                }),
            );
        }
        row = row.child(seg);
    }
    if comparable {
        let label = |c| match c {
            Compare::None => "No comparison",
            Compare::PriorPeriod => "vs prior period",
            Compare::PriorYear => "vs prior year",
        };
        let items = [Compare::None, Compare::PriorPeriod, Compare::PriorYear]
            .into_iter()
            .map(|c| {
                (
                    label(c).to_string(),
                    su.compare == c,
                    Box::new(move |this: &mut WbApp, _: &mut Context<WbApp>| {
                        if let Some(t) = this.tab_mut() {
                            t.pages.reports.compare = c;
                        }
                    }) as Act,
                )
            })
            .collect();
        row = row.child(menu(
            pc,
            Menu::Compare,
            "report-compare",
            label(su.compare).to_string(),
            "Compare with",
            items,
            cx,
        ));
    }
    row.into_any_element()
}

/// The text a date field shows.
fn iso(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

/// Make (or reset) the custom range's fields to show `s`..`e`.
fn edit_dates(this: &mut WbApp, s: NaiveDate, e: NaiveDate, cx: &mut Context<WbApp>) {
    let p = this.mode().palette();
    let colors = TextFieldColors {
        text: p.text,
        placeholder: p.faint,
        background: p.surface,
        border: p.border,
        border_focused: p.accent,
        selection: p.accent_soft,
        caret: p.accent,
    };
    let field = |label: &'static str, d: NaiveDate, cx: &mut Context<WbApp>| {
        let f = cx.new(|cx| {
            let mut f = TextField::new(label, colors, cx).placeholder("YYYY-MM-DD");
            f.set_text(&iso(d), cx);
            f
        });
        cx.subscribe(&f, |this: &mut WbApp, _, ev: &TextFieldEvent, cx| {
            if matches!(ev, TextFieldEvent::Changed | TextFieldEvent::Submitted) {
                dates_typed(this, cx);
            }
        })
        .detach();
        f
    };
    let from = field("From date", s, cx);
    let to = field("To date", e, cx);
    if let Some(t) = this.tab_mut() {
        t.pages.reports.custom = Some(CustomFields {
            from,
            to,
            shows: (s, e),
            invalid: false,
        });
    }
    cx.notify();
}

/// The fields changed: two dates set the range, in order (a "from" past
/// the "to" reads as the two in order, as egui's pickers do).
fn dates_typed(this: &mut WbApp, cx: &mut Context<WbApp>) {
    let Some(t) = this.tab() else { return };
    let Some(c) = &t.pages.reports.custom else {
        return;
    };
    let parse = |f: &Entity<TextField>| {
        NaiveDate::parse_from_str(f.read(cx).text().trim(), "%Y-%m-%d").ok()
    };
    let got = parse(&c.from).zip(parse(&c.to));
    if let Some(t) = this.tab_mut()
        && let Some(c) = &mut t.pages.reports.custom
    {
        c.invalid = got.is_none();
        if let Some((s, e)) = got {
            let (s, e) = (s.min(e), e.max(s));
            c.shows = (s, e);
            t.pages.report_range = Range::Custom(s, e);
        }
    }
    cx.notify();
}

/// The custom range: its two fields, or (when the range came from
/// elsewhere) its dates and a button to change them.
fn custom_dates(
    pc: &PageCx<'_>,
    s: NaiveDate,
    e: NaiveDate,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let p = pc.p;
    match &pc.state.reports.custom {
        Some(c) if c.shows == (s, e) || c.invalid => div()
            .id("report-dates")
            .debug_selector(|| "report-dates".to_string())
            .role(Role::Group)
            .aria_label("Custom dates")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .child(div().w(px(124.0)).child(c.from.clone()))
            .child(div().text_size(px(12.5)).text_color(p.muted).child("to"))
            .child(div().w(px(124.0)).child(c.to.clone()))
            .when(c.invalid, |d| {
                d.child(
                    div()
                        .id("report-dates-invalid")
                        .role(Role::Status)
                        .text_size(px(12.0))
                        .text_color(p.negative)
                        .child("Dates as YYYY-MM-DD"),
                )
            })
            .into_any_element(),
        _ => div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .child(div().text_size(px(12.5)).text_color(p.muted).child(format!(
                "{} – {}",
                fmt::date(s),
                fmt::date(e)
            )))
            .child(kit::button(
                "report-change-dates",
                "Change dates",
                Tone::Bare,
                &p,
                cx.listener(move |this, _, _, cx| edit_dates(this, s, e, cx)),
            ))
            .into_any_element(),
    }
}

/// The report's title and what it covers.
fn title(pc: &PageCx<'_>, built: &Built) -> AnyElement {
    let p = pc.p;
    div()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            kit::heading(built.title, 1, &p)
                .text_size(px(if pc.narrow { 21.0 } else { 26.0 }))
                .font_weight(FontWeight::BOLD),
        )
        .child(
            div()
                .id("report-subtitle")
                .debug_selector(|| "report-subtitle".to_string())
                .text_size(px(14.0))
                .text_color(p.muted)
                .child(format!(
                    "{} · {} · {} basis",
                    pc.books.company_name(),
                    built.subtitle,
                    pc.books.settings.company.basis
                )),
        )
        .into_any_element()
}

fn report_body(pc: &PageCx<'_>, built: &Built, width: f32, cx: &mut Context<WbApp>) -> AnyElement {
    let p = pc.p;
    match &built.body {
        Body::Table(t) => table_card(pc, t, built, width, cx),
        Body::Ledger(g) => general_ledger(pc, g, built, width, cx),
        Body::Vendor1099 { lead, table, notes } => div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .id("report-lead")
                    .debug_selector(|| "report-lead".to_string())
                    .text_size(px(13.0))
                    .text_color(p.muted)
                    .child(lead.clone()),
            )
            .child(table_card(pc, table, built, width, cx))
            .children(notes.iter().map(|n| {
                div()
                    .text_size(px(12.0))
                    .text_color(p.muted)
                    .child(n.clone())
            }))
            .into_any_element(),
        // Never a guessed threshold or cash account (BS-1099-1): why there
        // is no report, in the engine's words.
        Body::Refused(why) => kit::card(&p)
            .id("report-refused")
            .debug_selector(|| "report-refused".to_string())
            .role(Role::Status)
            .aria_label(format!("No report: {why}"))
            .child(kit::empty(
                icon::WARNING_CIRCLE,
                "This report can't be made yet",
                why,
                &p,
            ))
            .into_any_element(),
    }
}

/// The export row: copy the table for a spreadsheet, save it as a PDF,
/// and what the last PDF did.
fn exports(pc: &PageCx<'_>, t: &Table, pdf: &PdfInfo, cx: &mut Context<WbApp>) -> AnyElement {
    let p = pc.p;
    let st = &pc.state.reports;
    let tsv = t.tsv();
    let making = st.pdf == Pdf::Making;
    let (table, info) = (t.clone(), pdf.clone());
    let status = match &st.pdf {
        Pdf::Done {
            result: Ok(path), ..
        } => Some((
            format!("{} Saved {}", icon::CHECK, path.display()),
            p.positive,
        )),
        Pdf::Done { result: Err(e), .. } => Some((
            format!("{} PDF failed: {e}", icon::WARNING_CIRCLE),
            p.negative,
        )),
        _ => None,
    };
    div()
        .flex()
        .flex_col()
        .items_end()
        .gap(px(4.0))
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .justify_end()
                .gap(px(12.0))
                .child(
                    kit::button(
                        "report-copy",
                        if st.copied == Some(Copied::Table) {
                            format!("{} Copied", icon::CHECK)
                        } else {
                            format!("{} Copy for a spreadsheet", icon::COPY)
                        },
                        Tone::Bare,
                        &p,
                        cx.listener(move |this, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(tsv.clone()));
                            if let Some(t) = this.tab_mut() {
                                t.pages.reports.copied = Some(Copied::Table);
                            }
                            cx.notify();
                        }),
                    )
                    .aria_description("Copies the table as tab-separated values"),
                )
                .child(
                    kit::button(
                        "report-pdf",
                        if making {
                            format!("{} Making PDF…", icon::HOURGLASS)
                        } else {
                            format!("{} Save PDF", icon::FILE_PDF)
                        },
                        Tone::Bare,
                        &p,
                        cx.listener(move |this, _, _, cx| {
                            if !making {
                                start_pdf(this, &table, &info, cx);
                            }
                        }),
                    )
                    .aria_description(format!(
                        "Typesets this report as it's set up here and saves it to {}, then opens it",
                        crate::export::downloads_dir().display()
                    )),
                ),
        )
        .children(status.map(|(text, color)| {
            div()
                .id("report-pdf-status")
                .debug_selector(|| "report-pdf-status".to_string())
                .role(Role::Status)
                .aria_label(text.clone())
                .max_w_full()
                .overflow_x_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(px(11.5))
                .text_color(color)
                .child(text)
        }))
        .into_any_element()
}

/// Typeset `t` in the background, save it to Downloads, and open it; the
/// page says where it went (or why not) for eight seconds.
fn start_pdf(this: &mut WbApp, t: &Table, pdf: &PdfInfo, cx: &mut Context<WbApp>) {
    let statement = t.statement(&pdf.title, &pdf.period);
    let meta = pdf.meta.clone();
    let name = format!("{} — {} — {}", meta.company, pdf.title, pdf.period);
    let Some(tab) = this.tab_mut() else { return };
    tab.pages.reports.pdf = Pdf::Making;
    tab.pages.reports.pdf_n += 1;
    let n = tab.pages.reports.pdf_n;
    let job = cx.background_executor().spawn(async move {
        let saved = ledger_import::statement_pdf(&statement, &meta)
            .map_err(|e| e.to_string())
            .and_then(|bytes| crate::export::save(&name, "pdf", &bytes));
        if let Ok(path) = &saved {
            open_saved(path);
        }
        saved
    });
    cx.spawn(async move |this, cx| {
        let result = job.await;
        let _ = this.update(cx, |this, cx| {
            if let Some(t) = this.tab_mut() {
                t.pages.reports.pdf = Pdf::Done { result, n };
            }
            cx.notify();
        });
        cx.background_executor()
            .timer(std::time::Duration::from_secs(8))
            .await;
        let _ = this.update(cx, |this, cx| {
            if let Some(t) = this.tab_mut()
                && matches!(t.pages.reports.pdf, Pdf::Done { n: m, .. } if m == n)
            {
                t.pages.reports.pdf = Pdf::Idle;
                cx.notify();
            }
        });
    })
    .detach();
    cx.notify();
}

/// Open a saved file with the desktop's viewer; tests never open one.
#[cfg(not(test))]
fn open_saved(path: &std::path::Path) {
    crate::export::open(path);
}
#[cfg(test)]
fn open_saved(_: &std::path::Path) {}

/// Open the account's register for exactly the dates behind an amount.
fn drill_to(this: &mut WbApp, d: Drill, cx: &mut Context<WbApp>) {
    if let Some(t) = this.tab_mut() {
        t.pages.account_range = crate::pages::accounts::RegisterRange::Dates(d.start, d.end);
    }
    this.go(Route::Account(d.account), cx);
}

/// The amount columns' and label column's widths for `t` in `width`
/// (egui's: the amounts give up their slack before the table scrolls
/// sideways; the label never so wide the eye loses its amount).
pub fn widths(columns: usize, width: f32) -> (f32, f32) {
    let n = columns.max(1) as f32;
    let base: f32 = if columns > 6 { 112.0 } else { 136.0 };
    let col_w = ((width - 180.0) / n).clamp(100.0, base);
    let label_w = (width - col_w * n).clamp(180.0, 480.0);
    (label_w, col_w)
}

/// A statement table in a card, with its exports.
fn table_card(
    pc: &PageCx<'_>,
    t: &Table,
    built: &Built,
    width: f32,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let p = pc.p;
    let card = kit::card(&p)
        .id("report-card")
        .debug_selector(|| "report-card".to_string())
        .child(exports(pc, t, &built.pdf, cx));
    if t.rows.is_empty() {
        return card
            .child(kit::empty(
                icon::FILE_TEXT,
                "Nothing to report",
                "No entries fall in these dates.",
                &p,
            ))
            .into_any_element();
    }
    // The card's padding and border.
    let inner = (width - 34.0).max(100.0);
    let (label_w, col_w) = widths(t.columns.len(), inner);
    let total = label_w + col_w * t.columns.len() as f32;
    let copied = pc.state.reports.copied;
    let header = div()
        .id("report-header")
        .role(Role::Row)
        .h(px(30.0))
        .flex()
        .flex_row()
        .items_center()
        .border_b_1()
        .border_color(p.border)
        .child(div().w(px(label_w)).flex_shrink_0())
        .children(t.columns.iter().enumerate().map(|(i, c)| {
            div()
                .id(("report-column", i))
                .role(Role::ColumnHeader)
                .w(px(col_w))
                .flex_shrink_0()
                .pr(px(4.0))
                .text_right()
                .whitespace_nowrap()
                .overflow_x_hidden()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.muted)
                .child(c.clone())
        }));
    let rows = t.rows.iter().enumerate().map(|(ri, r)| {
        if r.kind == Kind::Note {
            // A note wraps over the table's width: it says how to read
            // the figures above it.
            return div()
                .id(("report-note", ri))
                .debug_selector(move || format!("report-note-{ri}"))
                .role(Role::Note)
                .w(px(total))
                .px(px(4.0))
                .py(px(7.0))
                .text_size(px(12.0))
                .text_color(p.muted)
                .child(r.label.clone())
                .into_any_element();
        }
        let (size, weight, color, indent) = match r.kind {
            Kind::Section => (13.5, FontWeight::SEMIBOLD, p.text, 0.0),
            Kind::Line => (13.5, FontWeight::NORMAL, p.text, 18.0),
            Kind::Detail => (12.5, FontWeight::NORMAL, p.muted, 36.0),
            Kind::Subtotal => (13.5, FontWeight::SEMIBOLD, p.text, 0.0),
            Kind::Grand => (14.5, FontWeight::BOLD, p.text, 0.0),
            Kind::Note => (12.0, FontWeight::NORMAL, p.muted, 0.0),
        };
        let h = match r.kind {
            Kind::Section => 36.0,
            Kind::Grand => 38.0,
            _ if r.detail.is_empty() => 27.0,
            _ => 40.0,
        };
        let hover = p.hover;
        let label = div()
            .w(px(label_w))
            .flex_shrink_0()
            .pl(px(indent + 4.0))
            .pr(px(12.0))
            .flex()
            .flex_col()
            .justify_center()
            .when(r.kind == Kind::Section, |d| d.justify_end().pb(px(4.0)))
            .child(
                div()
                    .whitespace_nowrap()
                    .overflow_x_hidden()
                    .text_ellipsis()
                    .text_size(px(size))
                    .font_weight(weight)
                    .text_color(color)
                    .child(r.label.clone()),
            )
            .when(!r.detail.is_empty(), |d| {
                d.child(
                    div()
                        .whitespace_nowrap()
                        .overflow_x_hidden()
                        .text_ellipsis()
                        .text_size(px(11.5))
                        .text_color(p.faint)
                        .child(r.detail.clone()),
                )
            });
        let cells = r.cells.iter().enumerate().map(|(ci, c)| {
            let slot = div().w(px(col_w)).flex_shrink_0().h_full().flex().items_center().justify_end();
            let Some(v) = c.value else {
                return slot.into_any_element();
            };
            let is_pct = t.pct_from.is_some_and(|f| ci >= f);
            let text = if is_pct {
                format!("{}%", v.normalize())
            } else {
                fmt::accounting(v)
            };
            let plain = fmt::plain(&text);
            let col = t.columns.get(ci).cloned().unwrap_or_default();
            let was_copied = copied == Some(Copied::Cell(ri, ci));
            let vweight = if r.kind == Kind::Line {
                FontWeight::NORMAL
            } else {
                weight
            };
            let accent = p.accent;
            let mut value = div()
                .id(("report-cell", ri * 1000 + ci))
                .debug_selector(move || format!("report-cell-{ri}-{ci}"))
                .ml(px(if r.kind == Kind::Subtotal || r.kind == Kind::Grand { 20.0 } else { 8.0 }))
                .flex_1()
                .pr(px(4.0))
                .text_right()
                .whitespace_nowrap()
                .text_size(px(13.5))
                .font_weight(vweight)
                .text_color(if was_copied { p.positive } else { color })
                .when(r.kind == Kind::Subtotal, |d| d.border_t_1().border_color(p.faint))
                .when(r.kind == Kind::Grand, |d| d.border_t_1().border_color(p.text))
                .child(text.clone());
            if let Some(d) = c.drill {
                let plain = plain.clone();
                value = value
                    .role(Role::Link)
                    .aria_label(format!("{}, {col}: {text}", r.label.trim()))
                    .aria_description(format!(
                        "Shows the transactions behind this ({} – {}); right-click copies the amount",
                        fmt::date(d.start),
                        fmt::date(d.end)
                    ))
                    .cursor_pointer()
                    .hover(move |s| s.text_color(accent).underline())
                    .on_click(cx.listener(move |this, _, _, cx| drill_to(this, d, cx)))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, _, _, cx| {
                            if let Some(v) = &plain {
                                cx.write_to_clipboard(ClipboardItem::new_string(v.clone()));
                                if let Some(t) = this.tab_mut() {
                                    t.pages.reports.copied = Some(Copied::Cell(ri, ci));
                                }
                                cx.notify();
                            }
                        }),
                    );
            } else if let Some(v) = plain {
                value = value
                    .role(Role::Button)
                    .aria_label(format!("{}, {col}: {text}", r.label.trim()))
                    .aria_description(if was_copied { "Copied" } else { "Click to copy" })
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(v.clone()));
                        if let Some(t) = this.tab_mut() {
                            t.pages.reports.copied = Some(Copied::Cell(ri, ci));
                        }
                        cx.notify();
                    }));
            }
            // A grand total is ruled twice beneath.
            let value = if r.kind == Kind::Grand {
                div()
                    .flex_1()
                    .flex()
                    .justify_end()
                    .child(
                        div()
                            .flex_1()
                            .pb(px(2.0))
                            .border_b_1()
                            .border_color(p.text)
                            .flex()
                            .child(value.border_b_1()),
                    )
                    .into_any_element()
            } else {
                value.into_any_element()
            };
            slot.child(value).into_any_element()
        });
        div()
            .id(("report-row", ri))
            .debug_selector(move || format!("report-row-{ri}"))
            .role(Role::Row)
            .aria_label(r.label.trim().to_string())
            .w(px(total))
            .h(px(h))
            .flex()
            .flex_row()
            .items_center()
            .rounded(px(4.0))
            .when(matches!(r.kind, Kind::Line | Kind::Detail), |d| {
                d.hover(move |s| s.bg(hover))
            })
            .child(label)
            .children(cells)
            .into_any_element()
    });
    card.child(
        div()
            .id("report-table")
            .debug_selector(|| "report-table".to_string())
            .role(Role::Table)
            .aria_label(built.title)
            .w_full()
            .overflow_x_scroll()
            .child(
                div()
                    .w(px(total))
                    .flex()
                    .flex_col()
                    .child(header)
                    .children(rows),
            ),
    )
    .into_any_element()
}

/// The general ledger: an account's card each, its beginning balance,
/// every posting (a click opens its entry), totals and ending balance.
fn general_ledger(
    pc: &PageCx<'_>,
    g: &ledger_core::reports::GeneralLedger,
    built: &Built,
    width: f32,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let p = pc.p;
    let gl = model::gl_table(g);
    let (s, e) = (built.start, built.end);
    // Narrow, the description gives way down to 120 points, then the
    // table scrolls sideways.
    const FIXED: [f32; 6] = [86.0, 52.0, 0.0, 110.0, 110.0, 120.0];
    let fixed: f32 = FIXED.iter().sum();
    let w = (width - 34.0).max(fixed + 120.0);
    let flex = w - fixed;
    let row = |vals: [String; 6], strong: bool, color: Hsla| {
        div()
            .w(px(w))
            .h(px(24.0))
            .flex()
            .flex_row()
            .items_center()
            .rounded(px(4.0))
            .children(vals.into_iter().enumerate().map(move |(i, v)| {
                let cw = if i == 2 { flex } else { FIXED[i] };
                div()
                    .w(px(cw))
                    .flex_shrink_0()
                    .px(px(4.0))
                    .whitespace_nowrap()
                    .overflow_x_hidden()
                    .text_ellipsis()
                    .when(i >= 3, |d| d.text_right())
                    .text_size(px(12.5))
                    .font_weight(if strong {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(color)
                    .child(v)
            }))
    };
    let money = |v: rust_decimal::Decimal| {
        if v.is_zero() {
            String::new()
        } else {
            fmt::money(v)
        }
    };
    let accounts: Vec<_> = g
        .accounts
        .iter()
        .filter(|a| !a.postings.is_empty() || !a.beginning_balance.is_zero())
        .collect();
    let mut out = div()
        .id("report-gl")
        .debug_selector(|| "report-gl".to_string())
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(exports(pc, &gl, &built.pdf, cx));
    if accounts.is_empty() {
        return out
            .child(kit::card(&p).child(kit::empty(
                icon::BOOK_OPEN,
                "No postings in these dates",
                "Choose other dates to see the ledger.",
                &p,
            )))
            .into_any_element();
    }
    let hover = p.hover;
    for (ai, a) in accounts.into_iter().enumerate() {
        let acct = pc.books.ledger.chart().find_by_code(&a.code).map(|x| x.id);
        let name = format!("{} {}", a.code, a.name);
        let head = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(match acct {
                Some(id) => kit::link(
                    format!("gl-account-{ai}"),
                    name.clone(),
                    &p,
                    cx.listener(move |this, _, _, cx| {
                        drill_to(
                            this,
                            Drill {
                                account: id,
                                start: s,
                                end: e,
                            },
                            cx,
                        )
                    }),
                )
                .text_size(px(14.0))
                .font_weight(FontWeight::SEMIBOLD)
                .into_any_element(),
                None => div().child(name.clone()).into_any_element(),
            })
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(p.muted)
                    .child(format!("{:?}", a.account_type)),
            );
        let mut table = div()
            .w(px(w))
            .flex()
            .flex_col()
            .child(row(
                [
                    "Date".into(),
                    "#".into(),
                    "Description".into(),
                    "Debit".into(),
                    "Credit".into(),
                    "Balance".into(),
                ],
                true,
                p.muted,
            ))
            .child(row(
                [
                    String::new(),
                    String::new(),
                    "Beginning balance".into(),
                    String::new(),
                    String::new(),
                    fmt::accounting(a.beginning_balance),
                ],
                false,
                p.muted,
            ));
        for (pi, post) in a.postings.iter().enumerate() {
            let entry = post.entry_id;
            let desc = format!("{} · {}", post.description, post.split);
            table = table.child(
                row(
                    [
                        fmt::date_short(post.date),
                        post.entry_id.to_string(),
                        desc.clone(),
                        money(post.debit),
                        money(post.credit),
                        fmt::accounting(post.balance),
                    ],
                    false,
                    p.text,
                )
                .id(("gl-post", ai * 100_000 + pi))
                .debug_selector(move || format!("gl-post-{ai}-{pi}"))
                .role(Role::Link)
                .aria_label(format!("Entry #{entry}: {desc}"))
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(cx.listener(move |this, _, _, cx| this.go(Route::Entry(entry), cx))),
            );
        }
        table = table.child(row(
            [
                String::new(),
                String::new(),
                "Totals and ending balance".into(),
                fmt::money(a.total_debits),
                fmt::money(a.total_credits),
                fmt::accounting(a.ending_balance),
            ],
            true,
            p.text,
        ));
        out = out.child(
            kit::card(&p)
                .id(("gl-card", ai))
                .debug_selector(move || format!("gl-card-{ai}"))
                .role(Role::Table)
                .aria_label(name)
                .child(head)
                .child(
                    div()
                        .id(("gl-scroll", ai))
                        .w_full()
                        .overflow_x_scroll()
                        .child(table),
                ),
        );
    }
    out.into_any_element()
}

/// The open report for `books`, as the GPUI page would build it (for the
/// tests and the lead's parity checks).
pub fn built_rows(b: &Books, kind: ReportKind, su: &Setup) -> Vec<(String, Vec<String>)> {
    let built = model::build(b, kind, su);
    built
        .table()
        .map(|t| {
            t.rows
                .iter()
                .map(|r| {
                    (
                        r.label.clone(),
                        r.cells
                            .iter()
                            .map(|c| c.value.map(fmt::accounting).unwrap_or_default())
                            .collect(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(all(test, feature = "gpui-tests"))]
mod tests;
