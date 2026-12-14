//! Financial statements and the accountant's reports, over any range,
//! split into months, quarters, or years, compared with a prior period.
//! Every amount drills down to the account's transactions for exactly the
//! dates behind it. Statements come from `ledger-core`; this module lays
//! them out.

use crate::app::Shell;
use crate::books::Books;
use crate::fmt;
use crate::nav::{ReportKind, Route};
use crate::theme::{self, pal};
use crate::widgets;
use egui::{CornerRadius, RichText, Sense, Stroke, Ui, vec2};
use egui_phosphor::regular as icon;

pub mod model;
use model::*;
pub use model::{Columns, Compare, Range, Setup, decision_text};

/// The egui page's report state: what the report is set to show, and a
/// PDF being made.
#[derive(Default)]
pub struct State {
    pub range: Range,
    pub columns: Columns,
    pub compare: Compare,
    /// A PDF being typeset in the background.
    pdf_job: Option<std::sync::mpsc::Receiver<Result<std::path::PathBuf, String>>>,
    /// How the last PDF went, and when (to fade the message).
    pdf_done: Option<(Result<std::path::PathBuf, String>, f64)>,
}

impl State {
    pub fn setup(&self) -> Setup {
        Setup {
            range: self.range,
            columns: self.columns,
            compare: self.compare,
        }
    }
}

// ----------------------------------------------------------------------
// The page.

/// Narrower than this, the side list of reports becomes a picker above
/// the report.
const SIDE_LIST_MIN: f32 = 760.0;

pub fn show(ui: &mut Ui, b: &Books, kind: ReportKind, shell: &mut Shell<'_>) {
    let p = pal(ui.ctx());
    let rect = ui.available_rect_before_wrap();
    if rect.width() < SIDE_LIST_MIN {
        super::page(ui, "report", |ui| report(ui, b, kind, shell, true));
        return;
    }
    let nav_w = 210.0;
    let nav_rect = egui::Rect::from_min_size(rect.min, vec2(nav_w, rect.height()));
    ui.painter().line_segment(
        [nav_rect.right_top(), nav_rect.right_bottom()],
        Stroke::new(1.0, p.border),
    );
    let mut nav = ui.new_child(egui::UiBuilder::new().max_rect(nav_rect.shrink2(vec2(12.0, 24.0))));
    nav.label(
        RichText::new("REPORTS")
            .font(theme::semibold(11.5))
            .color(p.faint),
    );
    nav.add_space(4.0);
    for (g, kinds) in GROUPS {
        nav.add_space(10.0);
        nav.label(RichText::new(g).font(theme::regular(12.0)).color(p.muted));
        nav.add_space(2.0);
        for k in kinds {
            let on = *k == kind;
            let (r, resp) = nav.allocate_exact_size(vec2(nav_w - 24.0, 30.0), Sense::click());
            if on {
                nav.painter()
                    .rect_filled(r, CornerRadius::same(7), p.surface);
                nav.painter().rect_stroke(
                    r,
                    CornerRadius::same(7),
                    Stroke::new(1.0, p.border),
                    egui::StrokeKind::Inside,
                );
            } else if resp.hovered() {
                nav.painter().rect_filled(r, CornerRadius::same(7), p.hover);
            }
            nav.painter().text(
                r.left_center() + vec2(10.0, 0.0),
                egui::Align2::LEFT_CENTER,
                k.title(),
                if on {
                    theme::semibold(13.0)
                } else {
                    theme::regular(13.0)
                },
                if on { p.text } else { p.muted },
            );
            if resp.clicked() {
                shell.go(Route::Reports(*k));
            }
        }
    }
    let body = egui::Rect::from_min_max(egui::pos2(nav_rect.right() + 1.0, rect.top()), rect.max);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body));
    child.set_clip_rect(body);
    super::page(&mut child, "report", |ui| report(ui, b, kind, shell, false));
    ui.allocate_rect(rect, Sense::hover());
}

fn report(ui: &mut Ui, b: &Books, kind: ReportKind, shell: &mut Shell<'_>, picker: bool) {
    let p = pal(ui.ctx());
    let Controls {
        splittable,
        comparable,
        ..
    } = controls(kind, &shell.state.reports.setup());
    let st = &mut shell.state.reports;

    // Controls. Each starts a new row when it won't fit on this one, by
    // its known width: a control that overflows would widen the page.
    let mut pick = None;
    let row_w = ui.available_width();
    let mut used = 0.0;
    let mut room = |ui: &mut Ui, w: f32| {
        if used > 0.0 && used + 8.0 + w > row_w {
            ui.end_row();
            used = 0.0;
        } else if used > 0.0 {
            ui.add_space(8.0);
            used += 8.0;
        }
        used += w;
    };
    ui.horizontal_wrapped(|ui| {
        if picker {
            room(ui, 214.0);
            egui::ComboBox::from_id_salt("report_kind")
                .selected_text(RichText::new(format!(
                    "{}  {}",
                    icon::FILE_TEXT,
                    kind.title()
                )))
                .width(190.0)
                .show_ui(ui, |ui| {
                    for (g, kinds) in GROUPS {
                        ui.label(RichText::new(g).font(theme::regular(12.0)).color(p.muted));
                        for k in kinds {
                            if ui.selectable_label(*k == kind, k.title()).clicked() {
                                pick = Some(*k);
                            }
                        }
                    }
                });
        }
        room(ui, 194.0);
        egui::ComboBox::from_id_salt("range")
            .selected_text(RichText::new(format!(
                "{}  {}",
                icon::CALENDAR_BLANK,
                st.range.label()
            )))
            .width(170.0)
            .show_ui(ui, |ui| {
                for r in Range::PRESETS {
                    ui.selectable_value(&mut st.range, r, r.label());
                }
                let (s, e) = st.range.dates(b);
                if ui
                    .selectable_label(matches!(st.range, Range::Custom(..)), "Custom…")
                    .clicked()
                {
                    st.range = Range::Custom(s, e);
                }
            });
        if let Range::Custom(s, e) = st.range {
            room(ui, 250.0);
            let s = widgets::date_picker(ui, "from", s);
            ui.label(RichText::new("to").color(p.muted));
            let e = widgets::date_picker(ui, "to", e);
            // The human's own pickers: a "from" set past the "to" reads
            // as the two in order. Never a books.show target's dates:
            // App::show takes only a resolved range in order (
            // BS-period-3) and ignores any other, so this never changes what the
            // agent was told the viewer shows.
            st.range = Range::Custom(s.min(e), e.max(s));
        }
        if splittable {
            room(ui, 270.0);
            widgets::segmented(
                ui,
                &mut st.columns,
                &[
                    (Columns::Total, "Total"),
                    (Columns::Month, "Months"),
                    (Columns::Quarter, "Quarters"),
                    (Columns::Year, "Years"),
                ],
            );
        }
        if comparable {
            room(ui, 160.0);
            egui::ComboBox::from_id_salt("compare")
                .selected_text(match st.compare {
                    Compare::None => "No comparison",
                    Compare::PriorPeriod => "vs prior period",
                    Compare::PriorYear => "vs prior year",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut st.compare, Compare::None, "No comparison");
                    ui.selectable_value(&mut st.compare, Compare::PriorPeriod, "vs prior period");
                    ui.selectable_value(&mut st.compare, Compare::PriorYear, "vs prior year");
                });
        }
    });
    ui.add_space(18.0);

    let built = build(b, kind, &st.setup());
    ui.label(RichText::new(built.title).font(theme::bold(26.0)));
    ui.label(
        RichText::new(format!(
            "{} · {} · {} basis",
            b.company_name(),
            built.subtitle,
            b.settings.company.basis
        ))
        .font(theme::regular(14.0))
        .color(p.muted),
    );
    ui.add_space(14.0);
    match &built.body {
        Body::Table(t) => render(ui, t, &built.pdf, shell),
        Body::Ledger(g) => gl(ui, b, g, &built, shell),
        Body::Vendor1099 { lead, table, notes } => {
            ui.label(RichText::new(lead).color(p.muted));
            ui.add_space(10.0);
            render(ui, table, &built.pdf, shell);
            // The worksheet's notes, as books.vendor_1099 gives them,
            // whole (a table note is one clipped line).
            ui.add_space(10.0);
            for n in notes {
                ui.add(
                    egui::Label::new(RichText::new(n).font(theme::regular(12.0)).color(p.muted))
                        .wrap(),
                );
                ui.add_space(4.0);
            }
        }
        // Never guess a threshold or the cash accounts (BS-1099-1): say
        // why there's no report, in the engine's words.
        Body::Refused(why) => {
            ui.label(RichText::new(why).color(p.muted));
        }
    }
    if let Some(k) = pick {
        shell.go(Route::Reports(k));
    }
}

/// The "Save PDF" button (busy while one is being made). Also collects a
/// finished job. True when clicked.
fn pdf_button(ui: &mut Ui, st: &mut State) -> bool {
    let p = pal(ui.ctx());
    if let Some(rx) = &st.pdf_job {
        if let Ok(done) = rx.try_recv() {
            st.pdf_job = None;
            st.pdf_done = Some((done, ui.input(|i| i.time)));
        } else {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
    }
    let busy = st.pdf_job.is_some();
    let label = if busy {
        format!("{} Making PDF…", icon::HOURGLASS)
    } else {
        format!("{} Save PDF", icon::FILE_PDF)
    };
    ui.add_enabled(
        !busy,
        egui::Button::new(
            RichText::new(label)
                .font(theme::regular(12.0))
                .color(p.muted),
        )
        .frame(false),
    )
    .on_hover_text(format!(
        "Typesets this report as it's set up here and saves it to {}, then opens it",
        crate::export::downloads_dir().display()
    ))
    .clicked()
}

/// Where the last PDF went (or why it didn't), for a few seconds.
fn pdf_status(ui: &mut Ui, st: &State) {
    let p = pal(ui.ctx());
    let Some((done, at)) = &st.pdf_done else {
        return;
    };
    if ui.input(|i| i.time) - at >= 8.0 {
        return;
    }
    let (text, color) = match done {
        Ok(path) => (
            format!("{} Saved {}", icon::CHECK, path.display()),
            p.positive,
        ),
        Err(e) => (
            format!("{} PDF failed: {e}", icon::WARNING_CIRCLE),
            p.negative,
        ),
    };
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
        ui.add(
            egui::Label::new(RichText::new(text).font(theme::regular(11.5)).color(color))
                .truncate(),
        );
    });
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(500));
}

/// Typeset `t` in the background, save it to Downloads, and open it.
fn start_pdf(ctx: &egui::Context, st: &mut State, t: &Table, pdf: &PdfInfo) {
    let statement = t.statement(&pdf.title, &pdf.period);
    let meta = pdf.meta.clone();
    let name = format!("{} — {} — {}", meta.company, pdf.title, pdf.period);
    let (tx, rx) = std::sync::mpsc::channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let done = ledger_import::statement_pdf(&statement, &meta)
            .map_err(|e| e.to_string())
            .and_then(|bytes| crate::export::save_and_open(&name, "pdf", &bytes));
        let _ = tx.send(done);
        ctx.request_repaint();
    });
    st.pdf_job = Some(rx);
    st.pdf_done = None;
}

fn render(ui: &mut Ui, t: &Table, pdf: &PdfInfo, shell: &mut Shell<'_>) {
    let p = pal(ui.ctx());
    let tsv = t.tsv();
    let mut go: Option<Drill> = None;
    let st = &mut shell.state.reports;
    let mut save_pdf = false;
    widgets::card(ui, |ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            save_pdf = pdf_button(ui, st);
            ui.add_space(8.0);
            if ui
                .add(
                    egui::Button::new(
                        RichText::new(format!("{} Copy for a spreadsheet", icon::COPY))
                            .font(theme::regular(12.0))
                            .color(p.muted),
                    )
                    .frame(false),
                )
                .on_hover_text("Copies the table as tab-separated values")
                .clicked()
            {
                ui.ctx().copy_text(tsv.clone());
            }
        });
        pdf_status(ui, st);
        let n = t.columns.len().max(1) as f32;
        let base: f32 = if t.columns.len() > 6 { 112.0 } else { 136.0 };
        // Narrow, the amount columns give up their slack before the table
        // scrolls sideways.
        let col_w = ((ui.available_width() - 180.0) / n).clamp(100.0, base);
        let cols_w = col_w * n;
        egui::ScrollArea::horizontal()
            .id_salt("report_table")
            .show(ui, |ui| {
                // Labels get what's left, but never so much that the eye loses
                // the line between a label and its amount.
                let label_w = (ui.available_width() - cols_w).clamp(180.0, 480.0);
                let width = label_w + cols_w;
                ui.set_min_width(width);
                let (hr, _) = ui.allocate_exact_size(vec2(width, 30.0), Sense::hover());
                for (i, c) in t.columns.iter().enumerate() {
                    let x = hr.left() + label_w + col_w * (i as f32 + 1.0) - 4.0;
                    ui.painter().text(
                        egui::pos2(x, hr.center().y),
                        egui::Align2::RIGHT_CENTER,
                        c,
                        theme::semibold(12.5),
                        p.muted,
                    );
                }
                ui.painter().line_segment(
                    [hr.left_bottom(), hr.right_bottom()],
                    Stroke::new(1.0, p.border),
                );
                for (ri, r) in t.rows.iter().enumerate() {
                    // A note wraps over the table's width, never cut short:
                    // it says how to read the figures above it.
                    if r.kind == Kind::Note {
                        let mut job = egui::text::LayoutJob::single_section(
                            r.label.clone(),
                            egui::TextFormat::simple(theme::regular(12.0), p.muted),
                        );
                        job.wrap.max_width = (width - 8.0).max(10.0);
                        let galley = ui.painter().layout_job(job);
                        let (rr, _) = ui.allocate_exact_size(
                            vec2(width, galley.size().y + 14.0),
                            Sense::hover(),
                        );
                        ui.painter().galley(
                            egui::pos2(rr.left() + 4.0, rr.top() + 7.0),
                            galley,
                            p.muted,
                        );
                        continue;
                    }
                    let h = match r.kind {
                        Kind::Section => 36.0,
                        Kind::Grand => 38.0,
                        Kind::Note => 32.0,
                        _ => {
                            if r.detail.is_empty() {
                                27.0
                            } else {
                                40.0
                            }
                        }
                    };
                    let (rr, resp) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
                    if matches!(r.kind, Kind::Line | Kind::Detail) && resp.hovered() {
                        ui.painter().rect_filled(rr, CornerRadius::same(4), p.hover);
                    }
                    let (font, color, indent) = match r.kind {
                        Kind::Section => (theme::semibold(13.5), p.text, 0.0),
                        Kind::Line => (theme::regular(13.5), p.text, 18.0),
                        Kind::Detail => (theme::regular(12.5), p.muted, 36.0),
                        Kind::Subtotal => (theme::semibold(13.5), p.text, 0.0),
                        Kind::Grand => (theme::bold(14.5), p.text, 0.0),
                        Kind::Note => (theme::regular(12.0), p.muted, 0.0),
                    };
                    let y = match r.kind {
                        Kind::Section => rr.bottom() - 11.0,
                        _ if !r.detail.is_empty() => rr.center().y - 7.0,
                        _ => rr.center().y,
                    };
                    // Labels stop short of the first amount column (notes,
                    // which have none, run the full width).
                    let label_room = if r.cells.is_empty() {
                        width - indent - 8.0
                    } else {
                        label_w - indent - 12.0
                    };
                    widgets::clipped_text(
                        ui.painter(),
                        egui::pos2(rr.left() + indent + 4.0, y),
                        &r.label,
                        font.clone(),
                        color,
                        label_room,
                    );
                    if !r.detail.is_empty() {
                        widgets::clipped_text(
                            ui.painter(),
                            egui::pos2(rr.left() + indent + 4.0, rr.center().y + 9.0),
                            &r.detail,
                            theme::regular(11.5),
                            p.faint,
                            label_room,
                        );
                    }
                    for (i, c) in r.cells.iter().enumerate() {
                        let Some(v) = c.value else {
                            continue;
                        };
                        let is_pct = t.pct_from.is_some_and(|f| i >= f);
                        let text = if is_pct {
                            format!("{}%", v.normalize())
                        } else {
                            fmt::accounting(v)
                        };
                        let x1 = rr.left() + label_w + col_w * (i as f32 + 1.0) - 4.0;
                        let cell = egui::Rect::from_min_max(
                            egui::pos2(x1 - col_w + 8.0, rr.top()),
                            egui::pos2(x1, rr.bottom()),
                        );
                        let copy = fmt::plain(&text);
                        let cresp = ui.interact(
                            cell,
                            ui.id().with(("cell", ri, i)),
                            if c.drill.is_some() || copy.is_some() {
                                Sense::click()
                            } else {
                                Sense::hover()
                            },
                        );
                        // An amount copies as its plain decimal: a click
                        // where the cell doesn't drill down, the right-click
                        // menu where it does.
                        if let Some(v) = &copy {
                            if c.drill.is_some() {
                                cresp.context_menu(|ui| widgets::copy_item(ui, "Copy amount", v));
                            } else {
                                if cresp.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                if cresp.clicked() {
                                    widgets::copy_now(ui, cresp.id, v);
                                }
                                let note = if widgets::recently_copied(ui, cresp.id) {
                                    "Copied"
                                } else {
                                    "Click to copy"
                                };
                                cresp.clone().on_hover_text(note);
                            }
                        }
                        let hovered = c.drill.is_some() && cresp.hovered();
                        let vcolor = if hovered { p.accent } else { color };
                        let vfont = if matches!(r.kind, Kind::Line) {
                            theme::regular(13.5)
                        } else {
                            font.clone()
                        };
                        let g = ui.painter().layout_no_wrap(text, vfont, vcolor);
                        let pos = egui::pos2(x1 - g.size().x, y - g.size().y / 2.0);
                        if hovered {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            ui.painter().line_segment(
                                [
                                    egui::pos2(pos.x, pos.y + g.size().y),
                                    egui::pos2(x1, pos.y + g.size().y),
                                ],
                                Stroke::new(1.0, p.accent),
                            );
                        }
                        ui.painter().galley(pos, g, vcolor);
                        let rule_x0 = x1 - col_w + 28.0;
                        if matches!(r.kind, Kind::Subtotal) {
                            ui.painter().line_segment(
                                [
                                    egui::pos2(rule_x0, rr.top() + 1.0),
                                    egui::pos2(x1, rr.top() + 1.0),
                                ],
                                Stroke::new(1.0, p.faint),
                            );
                        }
                        if matches!(r.kind, Kind::Grand) {
                            let painter = ui.painter();
                            painter.line_segment(
                                [
                                    egui::pos2(rule_x0, rr.top() + 2.0),
                                    egui::pos2(x1, rr.top() + 2.0),
                                ],
                                Stroke::new(1.0, p.text),
                            );
                            let yb = rr.bottom() - 5.0;
                            painter.line_segment(
                                [egui::pos2(rule_x0, yb), egui::pos2(x1, yb)],
                                Stroke::new(1.0, p.text),
                            );
                            painter.line_segment(
                                [egui::pos2(rule_x0, yb + 2.5), egui::pos2(x1, yb + 2.5)],
                                Stroke::new(1.0, p.text),
                            );
                        }
                        if let Some(d) = c.drill {
                            let cresp = cresp.on_hover_text(format!(
                                "Show the transactions behind this ({} – {})",
                                fmt::date(d.start),
                                fmt::date(d.end)
                            ));
                            if cresp.clicked() {
                                go = Some(d);
                            }
                        }
                    }
                }
            });
    });
    if save_pdf {
        start_pdf(ui.ctx(), st, t, pdf);
    }
    if let Some(d) = go {
        shell.state.accounts.range = crate::pages::accounts::RegisterRange::Dates(d.start, d.end);
        shell.go(Route::Account(d.account));
    }
}

fn gl(
    ui: &mut Ui,
    b: &Books,
    g: &ledger_core::reports::GeneralLedger,
    built: &Built,
    shell: &mut Shell<'_>,
) {
    let p = pal(ui.ctx());
    let (s, e) = (built.start, built.end);
    let st = &mut shell.state.reports;
    let mut save_pdf = false;
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
        save_pdf = pdf_button(ui, st);
    });
    pdf_status(ui, st);
    if save_pdf {
        start_pdf(ui.ctx(), st, &gl_table(g), &built.pdf);
    }
    ui.add_space(6.0);
    let mut go: Option<Route> = None;
    for a in g
        .accounts
        .iter()
        .filter(|a| !a.postings.is_empty() || !a.beginning_balance.is_zero())
    {
        widgets::card(ui, |ui| {
            ui.horizontal(|ui| {
                let r = widgets::link(
                    ui,
                    RichText::new(format!("{} {}", a.code, a.name)).font(theme::semibold(14.0)),
                );
                if r.clicked()
                    && let Some(acct) = b.ledger.chart().find_by_code(&a.code)
                {
                    go = Some(Route::Account(acct.id));
                }
                ui.label(
                    RichText::new(format!("{:?}", a.account_type))
                        .font(theme::regular(12.0))
                        .color(p.muted),
                );
            });
            ui.add_space(6.0);
            // Narrow, the description gives way down to 120 points, then
            // the table scrolls sideways.
            let fixed = [86.0, 52.0, 0.0, 110.0, 110.0, 120.0];
            let fixed_total = fixed.iter().fold(0.0_f32, |a, b| a + *b);
            let w = ui.available_width().max(fixed_total + 120.0);
            let flex = w - fixed_total;
            widgets::min_width(ui, &format!("gl_{}", a.code), w, |ui| {
                let row = |ui: &mut Ui,
                           vals: [String; 6],
                           strong: bool,
                           color: egui::Color32|
                 -> egui::Response {
                    let (r, resp) = ui.allocate_exact_size(vec2(w, 24.0), Sense::click());
                    resp.context_menu(|ui| {
                        for v in &vals {
                            if let Some(id) = v.strip_prefix('#') {
                                widgets::copy_item(ui, "Copy entry number", &format!("#{id}"));
                            } else if let Some(a) = fmt::plain(v) {
                                widgets::copy_item(ui, &format!("Copy {v}"), &a);
                            }
                        }
                    });
                    if resp.hovered() && !strong {
                        ui.painter().rect_filled(r, CornerRadius::same(4), p.hover);
                    }
                    let painter = ui.painter_at(r);
                    let mut x = r.left();
                    for (i, v) in vals.iter().enumerate() {
                        let cw = if i == 2 { flex } else { fixed[i] };
                        let font = if strong {
                            theme::semibold(12.5)
                        } else {
                            theme::regular(12.5)
                        };
                        if i >= 3 {
                            painter.text(
                                egui::pos2(x + cw - 4.0, r.center().y),
                                egui::Align2::RIGHT_CENTER,
                                v,
                                font,
                                color,
                            );
                        } else {
                            widgets::clipped_text(
                                &painter,
                                egui::pos2(x + 4.0, r.center().y),
                                v,
                                font,
                                color,
                                cw - 8.0,
                            );
                        }
                        x += cw;
                    }
                    resp
                };
                row(
                    ui,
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
                );
                row(
                    ui,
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
                );
                for post in &a.postings {
                    let r = row(
                        ui,
                        [
                            fmt::date_short(post.date),
                            post.entry_id.to_string(),
                            format!("{} · {}", post.description, post.split),
                            if post.debit.is_zero() {
                                String::new()
                            } else {
                                fmt::money(post.debit)
                            },
                            if post.credit.is_zero() {
                                String::new()
                            } else {
                                fmt::money(post.credit)
                            },
                            fmt::accounting(post.balance),
                        ],
                        false,
                        p.text,
                    );
                    if r.clicked() {
                        go = Some(Route::Entry(post.entry_id));
                    }
                }
                row(
                    ui,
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
                );
            });
        });
        ui.add_space(12.0);
    }
    if let Some(r) = go {
        if let Route::Account(_) = r {
            shell.state.accounts.range = crate::pages::accounts::RegisterRange::Dates(s, e);
        }
        shell.go(r);
    }
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;
    use ledger_core::AccountType;
    use ledger_core::reports::general_ledger;
    use rust_decimal::Decimal;

    /// A report shows the range and split chosen: last year's P&L by
    /// month has a column for each of last year's months, not this year's.
    #[test]
    fn a_report_shows_the_range_and_split_chosen() {
        use crate::test_support::{Build, d, find, has, render};
        let mut b = Build::new("report-range");
        let (cash, capital, rent) = (b.cash, b.capital, b.rent);
        b.post(d(2025, 1, 2), cash, capital, 1_000_000);
        b.post(d(2025, 3, 2), rent, cash, 10_000);
        let (_dir, books) = b.books();
        let (texts, _) = render(books, Route::Reports(ReportKind::ProfitAndLoss), |s| {
            s.reports.range = Range::Custom(d(2025, 1, 1), d(2025, 12, 31));
            s.reports.columns = Columns::Month;
        });
        find(&texts, "Mar 2025");
        assert!(!has(&texts, "Mar 2026"));
    }

    /// prior: the period before, as long as the range in days, ending the
    /// day before it starts; or the same days a year before; none before
    /// chrono's first day.
    #[test]
    fn the_prior_period_is_as_long_and_just_before() {
        let d = |y, m, day| NaiveDate::from_ymd_opt(y, m, day).unwrap();
        let mut st = Setup::default();
        assert_eq!(prior(&st, d(2026, 4, 1), d(2026, 6, 30)), None);
        st.compare = Compare::PriorPeriod;
        // 91 days: the 91 days through March 31.
        assert_eq!(
            prior(&st, d(2026, 4, 1), d(2026, 6, 30)),
            Some((d(2025, 12, 31), d(2026, 3, 31)))
        );
        assert_eq!(
            prior(&st, d(2026, 3, 1), d(2026, 3, 1)),
            Some((d(2026, 2, 28), d(2026, 2, 28)))
        );
        assert_eq!(prior(&st, NaiveDate::MIN, d(2026, 1, 1)), None);
        st.compare = Compare::PriorYear;
        assert_eq!(
            prior(&st, d(2026, 4, 1), d(2026, 6, 30)),
            Some((d(2025, 4, 1), d(2025, 6, 30)))
        );
        assert_eq!(prior(&st, NaiveDate::MIN, d(2026, 1, 1)), None);
    }

    /// The change column: no percent of a zero or negative base.
    #[test]
    fn a_change_from_a_negative_base_has_no_percent() {
        let table = |now: i64, prior: i64| {
            let mut t = Table::new(vec!["Now".into(), "Prior".into()]);
            t.row(
                Kind::Line,
                "Rent",
                vec![Cell::of(Decimal::from(now)), Cell::of(Decimal::from(prior))],
            );
            t.add_change();
            t
        };
        // From a positive base: (150 - 100) / 100 = 50.0%.
        assert_eq!(
            table(150, 100).rows[0].cells[3].value,
            Some(Decimal::new(500, 1))
        );
        // From a negative or zero base: a change, but no percent.
        assert_eq!(table(-50, -100).rows[0].cells[3].value, None);
        assert_eq!(table(50, 0).rows[0].cells[3].value, None);
        // A share of negative income adds no column at all.
        let mut t = Table::new(vec!["Now".into()]);
        t.row(
            Kind::Subtotal,
            "Total income",
            vec![Cell::of(Decimal::from(-100))],
        );
        t.add_share_of_income();
        assert_eq!(t.columns.len(), 1);
    }

    /// too_many_columns: a split's column count, counted from the months
    /// (each started interval a column), only when past MAX_COLUMNS.
    #[test]
    fn too_many_columns_counts_the_columns_only_past_the_limit() {
        let d = |y, m, day| NaiveDate::from_ymd_opt(y, m, day).unwrap();
        assert_eq!(
            too_many_columns(d(2006, 1, 1), d(2026, 12, 31), Columns::Total),
            None
        );
        // 240 months, January 2007 through December 2026: at the limit.
        assert_eq!(
            too_many_columns(d(2007, 1, 15), d(2026, 12, 1), Columns::Month),
            None
        );
        // 241 months.
        assert_eq!(
            too_many_columns(d(2006, 12, 31), d(2026, 12, 1), Columns::Month),
            Some(241)
        );
        // 3,000 years by quarter, and by year.
        assert_eq!(
            too_many_columns(d(-500, 2, 1), d(2499, 11, 30), Columns::Quarter),
            Some((2999 * 12 + 9) / 3 + 1)
        );
        assert_eq!(
            too_many_columns(d(-500, 2, 1), d(2499, 11, 30), Columns::Year),
            Some((2999 * 12 + 9) / 12 + 1)
        );
        assert_eq!(
            too_many_columns(d(2000, 1, 1), d(2239, 12, 31), Columns::Year),
            None
        );
    }
    use super::*;

    /// A test's dir, removed when the test ends, pass or panic.
    struct TestDir(std::path::PathBuf);

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The fixed asset register report's columns are the register's: each
    /// held asset's cost, depreciation scheduled and posted, book value,
    /// §723 basis, depreciable basis and built-in gain (ledger-core's
    /// Asset::basis_figures), the totals its totals, and its rule (cited)
    /// in the detail.
    #[test]
    fn asset_register_report_carries_tax_basis() {
        let today = NaiveDate::from_ymd_opt(2026, 10, 12).unwrap();
        let dir = std::env::temp_dir().join(format!("ledger-gui-tax-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _cleanup = TestDir(dir.clone());
        crate::demo::build(&dir, today).unwrap();
        let b = crate::data::load_once(&crate::data::Source {
            data_dir: dir.join("books-data"),
            today: Some(today),
        })
        .unwrap();
        let r = ledger_core::fixed_asset_register(&b.ledger, today).unwrap();
        assert!(!r.rows.is_empty(), "the demo has an asset");
        assert_eq!(r.missing_basis, 0, "the demo's asset has a tax basis");
        let t = asset_register(&b, today);
        assert_eq!(
            t.columns,
            [
                "Cost",
                "Posted",
                "Book value",
                "Scheduled",
                "§723 basis",
                "Depr. basis",
                "Built-in gain"
            ]
        );
        for x in &r.rows {
            let a = b.ledger.get_asset(x.asset_id).unwrap();
            let f = a.basis_figures().unwrap().unwrap();
            let row = t
                .rows
                .iter()
                .find(|row| row.kind == Kind::Line && row.label.contains(&x.description))
                .expect("a line per asset");
            let v: Vec<Option<Decimal>> = row.cells.iter().map(|c| c.value).collect();
            assert_eq!(
                v,
                [
                    Some(x.cost),
                    Some(x.accumulated_posted),
                    Some(x.book_value),
                    Some(x.accumulated_scheduled),
                    f.tax_basis_723,
                    Some(f.depreciable_basis),
                    f.built_in_gain_704c,
                ]
            );
            assert_eq!(x.book_value, x.cost - x.accumulated_posted);
            assert!(row.detail.contains("tax basis: Purchase"), "{}", row.detail);
        }
        let total = t.rows.iter().find(|row| row.label == "Total held").unwrap();
        assert_eq!(total.cells[5].value, Some(r.total_depreciable_basis));
        assert_eq!(total.cells[5].value, r.rows[0].depreciable_basis);
        assert_eq!(total.cells[1].value, Some(r.total_accumulated_posted));
        assert_eq!(total.cells[2].value, Some(r.total_book_value));
        assert_eq!(total.cells[3].value, Some(r.total_accumulated_scheduled));
        assert!(
            t.rows
                .iter()
                .all(|row| row.cells.is_empty() || row.cells.len() == 7)
        );
        assert!(
            t.rows
                .iter()
                .any(|row| row.kind == Kind::Note && row.label.contains("fair market value"))
        );
    }

    /// A two-member LLC's first weeks (Member A and Member B, generic
    /// vendors, every amount and date made up): cash contributions,
    /// expenses the members paid personally (borrowed and spent, D-42) and
    /// their reimbursement, property contributed (one contribution
    /// reversed), a card, and a bank loan left out of the financing
    /// setting. Settings journaled: cash 1000, financing 2100, the members
    /// on 3000 and 3001.
    fn two_member_llc_shape(tag: &str) -> (crate::test_support::TempDir, Books) {
        use crate::test_support::{Build, d};
        let mut b = Build::new(tag);
        let mut add =
            |code: &str, name: &str, ty| b.s.add_account(code, name, ty, None, false).unwrap();
        let equipment = add("1500", "Equipment", AccountType::Asset);
        let accum = add("1510", "Accumulated Depreciation", AccountType::Asset);
        let card = add("2050", "Business Card", AccountType::Liability);
        let due = add("2100", "Due to Members", AccountType::Liability);
        let loan = add("2500", "Bank Loan", AccountType::Liability);
        let member_b = add("3001", "Capital — Member B", AccountType::Equity);
        let depr = add("6500", "Depreciation Expense", AccountType::Expense);
        let toml = "[company]\nname = \"Acme LLC\"\n\
            [[company.members]]\nname = \"Member A\"\nshare = \"50%\"\ncapital_account = \"3000\"\n\
            [[company.members]]\nname = \"Member B\"\nshare = \"50%\"\ncapital_account = \"3001\"\n\
            [books]\ncash_accounts = [\"1000\"]\nfinancing_accounts = [\"2100\"]\n";
        let import =
            ledger_config::codec::import(toml, None, b.s.ledger().settings(), "USD").unwrap();
        b.s.adopt_settings(
            &import.changes,
            &ledger_core::settings::Source {
                decided_by: "the test".into(),
                decided_on: d(2026, 1, 1),
                citation: None,
                note: None,
            },
        )
        .unwrap();
        let (cash, capital, rent) = (b.cash, b.capital, b.rent);
        b.post_as("Formation filing fee", d(2026, 3, 2), rent, due, 8_500);
        b.post_as(
            "Contribution — Member A",
            d(2026, 3, 9),
            cash,
            capital,
            120_000,
        );
        b.post_as(
            "Contribution — Member B",
            d(2026, 3, 10),
            cash,
            member_b,
            80_000,
        );
        b.post_as("Subscription", d(2026, 3, 12), rent, due, 21_640);
        b.post_as("Reimburse members", d(2026, 3, 23), due, cash, 30_140);
        b.post_as("API credits", d(2026, 3, 25), rent, card, 1_420);
        let laptop = b.post_as(
            "Laptop contributed",
            d(2026, 3, 27),
            equipment,
            capital,
            148_000,
        );
        b.post_as(
            "Tablet contributed",
            d(2026, 3, 27),
            equipment,
            member_b,
            63_000,
        );
        b.post_as("Bank loan", d(2026, 3, 27), cash, loan, 250_000);
        b.s.register_asset(ledger_core::NewAsset {
            description: "Tablet".into(),
            in_service_date: d(2026, 3, 27),
            cost: Money::new(Decimal::new(63_000, 2), ledger_core::Currency::USD),
            salvage_value: Money::new(Decimal::ZERO, ledger_core::Currency::USD),
            useful_life_months: 36,
            cost_account: equipment,
            accum_depr_account: accum,
            expense_account: depr,
        })
        .unwrap();
        b.s.reverse_entry(laptop, d(2026, 3, 27), "Contributed jointly instead")
            .unwrap();
        b.books()
    }

    use ledger_core::Money;

    /// The viewer's cash flow is the server's statement (D1-f: no guess
    /// from account names), laid out as printed: operating by class,
    /// investing and financing by kind with each transaction under it,
    /// the reconciliation and the noncash activities. The bank loan the
    /// financing setting leaves out is operating in both.
    #[test]
    fn the_cash_flow_page_is_the_servers_statement() {
        let (_dir, b) = two_member_llc_shape("cf-server");
        let cols = vec![(
            NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
            NaiveDate::from_ymd_opt(2026, 3, 27).unwrap(),
            "Total".to_string(),
        )];
        let t = cash_flow_table(&b, &cols, false);
        let settings = ledger_package::Settings {
            company: &b.settings.company,
            cash_accounts: &b.settings.cash_accounts,
            financing_accounts: &b.settings.financing_accounts,
            investing_accounts: &b.settings.investing_accounts,
        };
        let cf = ledger_package::cash_flow_for(
            &b.ledger,
            &settings,
            Some("2026-01-01"),
            Some("2026-03-27"),
            &[],
            &[],
            &[],
            b.today,
        )
        .unwrap();
        let rows: Vec<(String, Option<Decimal>)> = t
            .rows
            .iter()
            .filter(|r| r.kind != Kind::Section)
            .map(|r| (r.label.clone(), r.cells.first().and_then(|c| c.value)))
            .collect();
        let mut want: Vec<(String, Option<Decimal>)> = Vec::new();
        for (c, a) in cf.operating_by_class() {
            want.push((c.label().into(), Some(a)));
        }
        want.push((
            "Net cash from operating activities".into(),
            Some(cf.cash_from_operations),
        ));
        for (sec, sub) in [
            (
                ledger_core::CashFlowSection::Investing,
                "Net cash from investing activities",
            ),
            (
                ledger_core::CashFlowSection::Financing,
                "Net cash from financing activities",
            ),
        ] {
            for k in cf.kinds(sec) {
                want.push((k.kind.clone(), Some(k.amount)));
                for l in cf.lines(sec).iter().filter(|l| l.kind == k.kind) {
                    want.push((l.label.clone(), Some(l.amount)));
                }
            }
            want.push((sub.into(), Some(cf.total(sec))));
        }
        want.push(("Net change in cash".into(), Some(cf.net_change_in_cash)));
        want.push(("Cash at beginning".into(), Some(cf.cash_beginning)));
        want.push(("Cash at end".into(), Some(cf.cash_ending)));
        let r = &cf.operating_reconciliation;
        want.push(("Net income (loss)".into(), Some(r.net_income)));
        for l in &r.lines {
            let label = match l.kind {
                ledger_core::ReconcilingKind::OperatingBalanceChange => {
                    let a = b
                        .ledger
                        .chart()
                        .find_by_code(l.account.as_deref().unwrap())
                        .unwrap();
                    if a.account_type == AccountType::Asset {
                        format!("(Increase) decrease in {} {}", a.code, a.name)
                    } else {
                        format!("Increase (decrease) in {} {}", a.code, a.name)
                    }
                }
                _ => l.label.clone(),
            };
            want.push((label, Some(l.amount)));
        }
        want.push((
            "Net cash from operating activities".into(),
            Some(r.net_cash_from_operating),
        ));
        for n in &cf.noncash_disclosures {
            want.push((n.label.clone(), Some(n.amount)));
        }
        want.push(("Cash accounts: 1000 Cash.".into(), None));
        assert_eq!(rows, want);
        // Each investing and financing kind is a line with its total; its
        // transactions are details under it, never summed into the section.
        let kind_of = |label: &str| t.rows.iter().find(|r| r.label == label).map(|r| r.kind);
        for sec in [
            ledger_core::CashFlowSection::Investing,
            ledger_core::CashFlowSection::Financing,
        ] {
            for k in cf.kinds(sec) {
                assert!(kind_of(&k.kind) == Some(Kind::Line), "{}", k.kind);
            }
            for l in cf.lines(sec) {
                assert!(kind_of(&l.label) == Some(Kind::Detail), "{}", l.label);
            }
        }
        // The figures, by hand: the loan (not a financing setting) is an
        // operating receipt, 2,500.00; what the members paid personally
        // (85.00 and 216.40, 301.40) is borrowed from them through 2100
        // and spent (D-42, BS-statement-3 statement 16); the members'
        // contributions are financing, each named (1,200.00 and 800.00);
        // the reimbursement repays 2100 (301.40); the tablet is disclosed
        // (630.00), the reversed laptop gone.
        assert_eq!(
            cf.operating_by_class(),
            [
                (
                    ledger_core::OperatingClass::OtherReceipts,
                    Decimal::new(250_000, 2)
                ),
                (
                    ledger_core::OperatingClass::ToSuppliersAndEmployees,
                    Decimal::new(-30_140, 2)
                ),
            ]
        );
        let kinds: Vec<(String, Decimal)> = cf
            .kinds(ledger_core::CashFlowSection::Financing)
            .into_iter()
            .map(|k| (k.kind, k.amount))
            .collect();
        assert_eq!(
            kinds,
            [
                (
                    "Contributions from members — Member A".to_string(),
                    Decimal::new(120_000, 2)
                ),
                (
                    "Contributions from members — Member B".to_string(),
                    Decimal::new(80_000, 2)
                ),
                (
                    "Proceeds from borrowing — 2100 Due to Members".to_string(),
                    Decimal::new(30_140, 2)
                ),
                (
                    "Repayments of borrowing — 2100 Due to Members".to_string(),
                    Decimal::new(-30_140, 2)
                ),
            ]
        );
        let disclosed: Vec<Decimal> = cf.noncash_disclosures.iter().map(|n| n.amount).collect();
        assert_eq!(disclosed, [Decimal::new(63_000, 2)]);
        assert!(
            !t.rows
                .iter()
                .any(|r| r.label.contains("Bank Loan") && r.label.contains("borrowing"))
        );
    }

    /// A statement the server refuses is refused here too: blank cells
    /// and the reason, never a number.
    #[test]
    fn a_refused_cash_flow_shows_why_and_no_number() {
        use crate::test_support::{Build, d};
        let mut b = Build::new("cf-refused");
        let (cash, capital) = (b.cash, b.capital);
        b.post(d(2026, 10, 7), cash, capital, 50_000);
        let (_dir, books) = b.books();
        let cols = vec![(d(2026, 1, 1), d(2026, 10, 15), "Total".to_string())];
        let t = cash_flow_table(&books, &cols, false);
        assert!(
            t.rows
                .iter()
                .flat_map(|r| &r.cells)
                .all(|c| c.value.is_none())
        );
        assert!(
            t.rows
                .iter()
                .any(|r| r.kind == Kind::Note && r.label.contains("cash_accounts is required")),
            "{:?}",
            t.rows.iter().map(|r| &r.label).collect::<Vec<_>>()
        );
    }

    /// The page as painted (and, with `SHOT_DIR` set, as a PNG for eyes:
    /// `cashflow-two-member-llc-shape.png`).
    #[test]
    fn the_cash_flow_page_paints_its_schedules() {
        use crate::test_support::{find, harness, painted};
        let (_dir, b) = two_member_llc_shape("cf-paint");
        let mut h = harness(b, Route::Reports(ReportKind::CashFlow));
        h.state_mut().state_mut().reports.range = Range::Custom(
            NaiveDate::from_ymd_opt(2026, 3, 1).unwrap(),
            NaiveDate::from_ymd_opt(2026, 3, 27).unwrap(),
        );
        h.run_steps(4);
        let texts = painted(h.output());
        for text in [
            "Operating activities",
            "Other operating cash receipts",
            "Cash paid to suppliers and employees",
            "Contributions from members — Member A",
            "Proceeds from borrowing — 2100 Due to Members",
            "Repayments of borrowing — 2100 Due to Members",
            "Reconciliation of net income to operating cash",
            "Noncash investing and financing activities",
            "Tablet contributed (#8)",
        ] {
            find(&texts, text);
        }
        if let Ok(dir) = std::env::var("SHOT_DIR") {
            let dir = std::path::PathBuf::from(dir);
            std::fs::create_dir_all(&dir).unwrap();
            let img = h.render().unwrap();
            img.save(dir.join("cashflow-two-member-llc-shape.png"))
                .unwrap();
        }
    }

    /// Every table-backed report typesets as a PDF, in its plain, by-month,
    /// and compared layouts. Set `PDF_DIR` to keep the files for eyes.
    #[test]
    fn reports_typeset_as_pdf() {
        let today = NaiveDate::from_ymd_opt(2026, 10, 12).unwrap();
        let dir = std::env::temp_dir().join(format!("ledger-gui-pdf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _cleanup = TestDir(dir.clone());
        crate::demo::build(&dir, today).unwrap();
        let b = crate::data::load_once(&crate::data::Source {
            data_dir: dir.join("books-data"),
            today: Some(today),
        })
        .unwrap();
        let ytd = |columns, compare| Setup {
            range: Range::YearToDate,
            columns,
            compare,
        };
        let (s, e) = Range::YearToDate.dates(&b);
        let mut tables: Vec<(&str, Table)> = Vec::new();
        let mut t = pnl(
            &b,
            &column_ranges(&ytd(Columns::Total, Compare::None), &b),
            false,
        );
        t.add_share_of_income();
        tables.push(("pnl", t));
        let cols = column_ranges(&ytd(Columns::Month, Compare::None), &b);
        tables.push(("pnl-months", pnl(&b, &cols, true)));
        let mut t = pnl(
            &b,
            &column_ranges(&ytd(Columns::Total, Compare::PriorYear), &b),
            false,
        );
        t.add_change();
        tables.push(("pnl-vs-prior-year", t));
        tables.push(("balance", balance_sheet(&b, &[(e, "Total".into())])));
        let cols = column_ranges(&ytd(Columns::Total, Compare::None), &b);
        tables.push(("cashflow", cash_flow_table(&b, &cols, false)));
        tables.push(("trial", trial_balance(&b, e)));
        tables.push(("equity", owners_equity(&b, s, e)));
        tables.push(("tax", tax(&b, s, e)));
        tables.push(("ar", aging(b.ledger.ar_aging(e), e)));
        tables.push(("assets", asset_register(&b, e)));
        tables.push(("gl", gl_table(&general_ledger(&b.ledger, s, e).unwrap())));
        let keep = std::env::var_os("PDF_DIR").map(std::path::PathBuf::from);
        for (name, t) in tables {
            let info = PdfInfo::new(&b, name, "Jan 1 – Oct 12, 2026");
            let bytes =
                ledger_import::statement_pdf(&t.statement(&info.title, &info.period), &info.meta)
                    .unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(bytes.starts_with(b"%PDF"), "{name}");
            if let Some(d) = &keep {
                std::fs::create_dir_all(d).unwrap();
                std::fs::write(d.join(format!("{name}.pdf")), bytes).unwrap();
            }
        }
    }
}
