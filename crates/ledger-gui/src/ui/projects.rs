//! Projects, drawn natively: the list (by status) and one project
//! completely (its snapshot to date or this fiscal year, months, costs by
//! category and account, facts, decisions, entries, documents, history).
//! Every figure is ledger-core's through the egui page's model
//! (pages/projects.rs: `listed`, `summary`, `Snap`, `Standing`,
//! `page_figures`, `project_events`); this module lays them out.

use super::app::WbApp;
use super::charts;
use super::kit;
use super::page::PageCx;
use super::parties::{
    Row, chip, chip_row, col, copy_menu, copy_value, fact, history, muted, not_recorded,
    page_column, pair, rows_table, tile,
};
use super::theme::Palette;
use crate::fmt;
use crate::icons as icon;
use crate::nav::Route;
use crate::pages::projects::{
    self as model, CONTRIBUTION_NOTE, PageFigures, Snap, Standing, kind_words, listed,
    project_events,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Bounds, Context, Hsla, InteractiveElement, IntoElement, ParentElement, PathBuilder,
    Role as Aria, StatefulInteractiveElement, Styled, canvas, div, fill, point, px, size,
};
use ledger_core::{ClassId, ProjectKind, ProjectStatus};
use rust_decimal::Decimal;

/// A status's colors: (text, fill).
pub fn status_colors(s: ProjectStatus, p: &Palette) -> (Hsla, Hsla) {
    match s {
        ProjectStatus::Active => (p.positive, p.positive_soft),
        ProjectStatus::Paused => (p.warning, p.warning_soft),
        ProjectStatus::Finished => (p.muted, p.hover),
        ProjectStatus::Abandoned => (p.faint, p.hover),
    }
}

/// A standing's colors: (text, fill).
pub fn standing_colors(s: Standing, p: &Palette) -> (Hsla, Hsla) {
    match s {
        Standing::Black => (p.positive, p.positive_soft),
        Standing::Red => (p.negative, p.negative_soft),
        Standing::Even | Standing::Nothing => (p.muted, p.hover),
    }
}

/// The projects list.
pub fn render_list(pc: &PageCx<'_>, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let st = &pc.state.projects;
    let all = listed(b);
    let page = page_column("projects", "Projects")
        .child(kit::heading("Projects", 1, &p))
        .child({
            let summary = model::summary(&all);
            div()
                .id("projects-summary")
                .debug_selector(|| "projects-summary".to_string())
                .role(Aria::Note)
                .aria_label(summary.clone())
                .text_size(px(13.5))
                .text_color(p.muted)
                .child(summary)
        });
    if all.is_empty() {
        return page
            .child(kit::card(&p).child(kit::empty(
                icon::BRIEFCASE,
                "No projects yet",
                "Projects appear here once your assistant adds them; tag entries to one to see what it earns and costs.",
                &p,
            )))
            .into_any_element();
    }
    let mut chips = vec![
        chip(
            "project-status-all",
            format!("All {}", all.len()),
            st.status.is_none(),
            &p,
            cx.listener(|this, _, _, cx| {
                if let Some(t) = this.tab_mut() {
                    t.pages.projects.status = None;
                }
                cx.notify();
            }),
        )
        .into_any_element(),
    ];
    for s in ProjectStatus::ALL {
        let n = all.iter().filter(|r| r.facts.status == s).count();
        if n == 0 {
            continue;
        }
        let on = st.status == Some(s);
        chips.push(
            chip(
                format!("project-status-{}", s.key()),
                format!("{} {n}", s.words()),
                on,
                &p,
                cx.listener(move |this, _, _, cx| {
                    if let Some(t) = this.tab_mut() {
                        t.pages.projects.status = if on { None } else { Some(s) };
                    }
                    cx.notify();
                }),
            )
            .into_any_element(),
        );
    }
    let rows: Vec<&model::Listed> = all
        .iter()
        .filter(|r| st.status.is_none_or(|s| r.facts.status == s))
        .collect();
    let cols = vec![
        col("Name", 0.0, false, 0.0),
        col("Status", 90.0, false, 440.0),
        col("Kind", 130.0, false, 660.0),
        col("Party", 150.0, false, 900.0),
        col("", 110.0, true, 780.0),
        col("Net to date", 100.0, true, 0.0),
    ];
    let table_rows = rows
        .iter()
        .map(|r| {
            let snap = r.to_date.as_ref().map(Snap::to_date);
            let (net, color) = match &snap {
                Some(s) if s.standing == Standing::Nothing => ("—".to_string(), p.faint),
                Some(s) => (
                    fmt::accounting(s.contribution),
                    standing_colors(s.standing, &p).0,
                ),
                None => (fmt::CANT_COMPUTE.to_string(), p.faint),
            };
            // A cue beside the net: where it stands, in words.
            let cue = match snap.as_ref().map(|s| s.standing) {
                Some(Standing::Nothing) | None => String::new(),
                Some(st) => st.words().to_lowercase(),
            };
            let about = r
                .facts
                .description
                .as_deref()
                .and_then(|d| d.lines().next())
                .map_or_else(|| format!("Project {}", r.id), str::to_string);
            Row {
                cells: vec![
                    (r.name.clone(), None),
                    (
                        r.facts.status.words().into(),
                        Some(status_colors(r.facts.status, &p).0),
                    ),
                    (kind_words(r.facts.kind).into(), Some(p.muted)),
                    (
                        r.facts
                            .party
                            .map(|x| b.party_label(x))
                            .unwrap_or_else(|| "—".into()),
                        Some(p.muted),
                    ),
                    (cue, Some(color)),
                    (net, Some(color)),
                ],
                sub: about,
                route: Some(Route::Project(r.id)),
                copy: vec![
                    ("Copy name", r.name.clone()),
                    ("Copy project id", r.id.to_string()),
                ],
            }
        })
        .collect();
    let count = kit::pill(rows.len().to_string(), p.muted, p.hover).into_any_element();
    let list = rows_table("project-list", cols, table_rows, pc.width - 34.0, pc, cx);
    page.child(chip_row("Status", icon::FUNNEL, chips, &p))
        .child(kit::titled_card(
            "projects-card",
            &p,
            "Projects",
            Some(count),
            list,
        ))
        .child(super::parties::note(
            format!(
                "Net to date: every posted revenue and expense line tagged to the project through {}, closing entries left out; revenue less its direct costs, before overhead (untagged company costs aren't counted).",
                fmt::date(b.today)
            ),
            &p,
        ))
        .into_any_element()
}

/// Revenue and costs by month, with the net to date at each month's end as
/// a line; pointing at or clicking a month says its figures.
fn months_card(
    pc: &PageCx<'_>,
    id: ClassId,
    figs: &PageFigures,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let p = pc.p;
    let Some((span, fig)) = figs.months.as_ref().filter(|(_, f)| !f.months.is_empty()) else {
        let empty = kit::empty(icon::CHART_BAR, "No tagged lines yet", "", &p);
        return kit::titled_card("project-months-card", &p, "By month", None, empty)
            .into_any_element();
    };
    let n = fig.months.len();
    let line: Vec<Decimal> = fig.months_net_to_date.clone();
    let (lo, hi, _) = charts::axis(
        fig.months
            .iter()
            .flat_map(|m| [m.revenue, m.expenses])
            .chain(line.iter().copied()),
    )
    .unwrap_or((Decimal::ZERO, Decimal::ONE, vec![Decimal::ZERO]));
    let chosen = pc
        .state
        .projects
        .month
        .filter(|(of, i)| *of == id && *i < n)
        .map_or(n - 1, |(_, i)| i);
    let said = |i: usize| {
        let m = &fig.months[i];
        format!(
            "{}: revenue {}, direct costs {}, net to date {}",
            m.start.format("%B %Y"),
            fmt::dollars(m.revenue),
            fmt::dollars(m.expenses),
            fmt::dollars_or(line.get(i).copied()),
        )
    };
    let plot = 170.0f32;
    let width = (pc.width - 34.0).max(120.0);
    let every = (34.0 / (width / n as f32)).ceil().max(1.0) as usize;
    let months = fig.months.iter().enumerate().map(|(i, m)| {
        let values = [(m.revenue, p.series[1]), (m.expenses, p.series[2])];
        let bars = canvas(
            |_, _, _| (),
            move |b, (), window, _| {
                let y_of =
                    |v: Decimal| b.origin.y + b.size.height * (1.0 - charts::position(v, lo, hi));
                let zero = y_of(Decimal::ZERO);
                window.paint_quad(fill(
                    Bounds::new(point(b.origin.x, zero), size(b.size.width, px(1.0))),
                    p.border,
                ));
                let w = ((f32::from(b.size.width) * 0.72 - 2.0) / 2.0).clamp(1.0, 18.0);
                let start = b.origin.x + (b.size.width - px(w * 2.0 + 2.0)) * 0.5;
                for (k, (v, color)) in values.into_iter().enumerate() {
                    let y = y_of(v);
                    let top = zero.min(y);
                    let bottom = zero.max(y).max(top + px(1.5));
                    let x = start + px(k as f32 * (w + 2.0));
                    window.paint_quad(fill(
                        Bounds::new(point(x, top), size(px(w), bottom - top)),
                        color,
                    ));
                }
            },
        )
        .w_full()
        .h(px(plot));
        let label = if (n - 1 - i).is_multiple_of(every) {
            m.start.format("%b").to_string()
        } else {
            String::new()
        };
        let pick = cx.listener(move |this, _: &(), _, cx| {
            if let Some(t) = this.tab_mut() {
                t.pages.projects.month = Some((id, i));
            }
            cx.notify();
        });
        let pick = std::rc::Rc::new(pick);
        let hover = pick.clone();
        div()
            .id(("project-month", i))
            .debug_selector(move || format!("project-month-{i}"))
            .role(Aria::Button)
            .aria_label(said(i))
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .rounded(px(6.0))
            .when(i == chosen, |d| d.bg(p.hover))
            .cursor_pointer()
            .on_click(move |_, w, cx| pick(&(), w, cx))
            .on_hover(move |on, w, cx| {
                if *on {
                    hover(&(), w, cx)
                }
            })
            .child(bars)
            .child(
                div()
                    .h(px(20.0))
                    .text_center()
                    .whitespace_nowrap()
                    .text_size(px(11.0))
                    .text_color(p.faint)
                    .child(label),
            )
    });
    let values = line.clone();
    let color = p.series[0];
    let overlay = canvas(
        |_, _, _| (),
        move |b, (), window, _| {
            let at = |i: usize, v: Decimal| {
                point(
                    b.origin.x + b.size.width * ((i as f32 + 0.5) / n as f32),
                    b.origin.y + b.size.height * (1.0 - charts::position(v, lo, hi)),
                )
            };
            let mut path = PathBuilder::stroke(px(2.0));
            for (i, &v) in values.iter().enumerate() {
                if i == 0 {
                    path.move_to(at(i, v));
                } else {
                    path.line_to(at(i, v));
                }
                window.paint_quad(fill(
                    Bounds::new(at(i, v) - point(px(2.5), px(2.5)), size(px(5.0), px(5.0))),
                    color,
                ));
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .w_full()
    .h(px(plot));
    let legend = [
        ("Revenue", p.series[1]),
        ("Direct costs", p.series[2]),
        ("Net to date", p.series[0]),
    ]
    .into_iter()
    .map(|(name, color)| {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(5.0))
            .child(div().w(px(10.0)).h(px(10.0)).rounded(px(3.0)).bg(color))
            .child(muted(name, &p))
    });
    let chart = div()
        .id("project-months")
        .debug_selector(|| "project-months".to_string())
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(div().flex().flex_wrap().gap(px(12.0)).children(legend))
        .child(
            div()
                .relative()
                .w_full()
                .child(div().w_full().flex().flex_row().children(months))
                .child(overlay),
        )
        .child(
            div()
                .id("project-month-figures")
                .debug_selector(|| "project-month-figures".to_string())
                .role(Aria::Status)
                .aria_label(said(chosen))
                .text_size(px(12.5))
                .text_color(p.text)
                .child(said(chosen)),
        )
        .child(super::parties::note(model::MONTHS_NOTE, &p));
    let since_text = format!("since {}", fmt::month(span.0));
    let since = muted(since_text.clone(), &p)
        .id("project-months-since")
        .role(Aria::Note)
        .aria_label(since_text)
        .into_any_element();
    kit::titled_card("project-months-card", &p, "By month", Some(since), chart).into_any_element()
}

/// The register of the account with `code`.
fn account_route(pc: &PageCx<'_>, code: &str) -> Option<Route> {
    let a = pc.books.ledger.chart().find_by_code(code)?;
    Some(Route::Account(a.id))
}

/// Direct costs by expense account to date, largest first, as bars; a row
/// opens the account's register.
fn costs_card(
    pc: &PageCx<'_>,
    to_date: Option<&ledger_core::ProjectToDate>,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let p = pc.p;
    let lines = model::costs_by_category(to_date);
    let total = to_date.filter(|_| !lines.is_empty()).map(|t| {
        let amt = fmt::dollars(t.expenses);
        muted(amt.clone(), &p)
            .id("project-costs-total")
            .debug_selector(|| "project-costs-total".to_string())
            .role(Aria::Note)
            .aria_label(amt)
            .into_any_element()
    });
    let body: AnyElement = if lines.is_empty() {
        // Costs tagged and cancelled out leave no account, but were tagged.
        if to_date.is_some_and(|t| t.expenses_lines > 0) {
            kit::empty(
                icon::CHART_BAR_HORIZONTAL,
                "Tagged costs net to zero",
                "Every cost tagged to it was reversed or repaid in full.",
                &p,
            )
            .into_any_element()
        } else {
            kit::empty(icon::CHART_BAR_HORIZONTAL, "No costs tagged", "", &p).into_any_element()
        }
    } else {
        let max = lines
            .iter()
            .map(|l| l.amount.abs())
            .max()
            .unwrap_or_default();
        let bars = lines.iter().enumerate().map(|(i, l)| {
            let name = format!("{} {}", l.code, l.name);
            let shown = fmt::dollars(l.amount);
            let negative = l.amount < Decimal::ZERO;
            let route = account_route(pc, &l.code);
            let share = charts::position(l.amount.abs(), Decimal::ZERO, max);
            let hover = p.hover;
            div()
                .id(("project-cost", i))
                .debug_selector(move || format!("project-cost-{i}"))
                .role(Aria::Button)
                .aria_label(format!("{name}: {shown}"))
                .w_full()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .p(px(4.0))
                .rounded(px(6.0))
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .when_some(route, |d, r| {
                    d.on_click(cx.listener(move |this, _, _, cx| this.go(r.clone(), cx)))
                })
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_between()
                        .gap(px(8.0))
                        .text_size(px(13.0))
                        .child(div().min_w(px(0.0)).text_color(p.text).child(name))
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(if negative { p.negative } else { p.text })
                                .child(shown),
                        ),
                )
                .child(
                    div()
                        .h(px(8.0))
                        .w(gpui::relative(share))
                        .min_w(px(3.0))
                        .rounded(px(3.0))
                        .bg(if negative { p.positive } else { p.series[2] }),
                )
        });
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .children(bars)
            .when(lines.iter().any(|l| l.amount < Decimal::ZERO), |d| {
                d.child(
                    super::parties::note(model::NEGATIVE_COST_NOTE, &p)
                        .id("project-costs-below-zero")
                        .role(Aria::Note)
                        .aria_label(model::NEGATIVE_COST_NOTE),
                )
            })
            .into_any_element()
    };
    kit::titled_card(
        "project-costs-card",
        &p,
        "Costs by category, to date",
        total,
        body,
    )
    .into_any_element()
}

/// Its revenue then expense accounts to date, with a total.
fn accounts_card(
    pc: &PageCx<'_>,
    to_date: Option<&ledger_core::ProjectToDate>,
    width: f32,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let p = pc.p;
    let lines = to_date.map(model::account_lines).unwrap_or_default();
    let body: AnyElement = match to_date.filter(|_| !lines.is_empty()) {
        None => if to_date.is_some_and(|t| t.any_tagged()) {
            kit::empty(
                icon::TREE_STRUCTURE,
                "Tagged lines net to zero",
                "Each account's tagged lines cancel out (a reversal, or a cost repaid in full): a contribution of 0.00.",
                &p,
            )
        } else {
            kit::empty(icon::TREE_STRUCTURE, "No income or spending tagged", "", &p)
        }
        .into_any_element(),
        Some(t) => {
            let money = |d: Decimal| {
                (
                    fmt::accounting(d),
                    (d < Decimal::ZERO).then_some(p.negative),
                )
            };
            let mut rows: Vec<Row> = lines
                .into_iter()
                .map(|(code, name, shown)| Row {
                    cells: vec![(format!("{code} {name}"), None), money(shown)],
                    route: account_route(pc, &code),
                    ..Row::default()
                })
                .collect();
            rows.push(Row {
                cells: vec![("Contribution".into(), None), money(t.net())],
                ..Row::default()
            });
            let cols = vec![
                col("Account", 0.0, false, 0.0),
                col("Amount", 100.0, true, 0.0),
            ];
            div()
                .id("project-contribution-how")
                .aria_description(CONTRIBUTION_NOTE)
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(rows_table("project-accounts", cols, rows, width, pc, cx))
                .child(super::parties::note(
                    "Spending shows in parentheses; only revenue and expense lines count.",
                    &p,
                ))
                .into_any_element()
        }
    };
    kit::titled_card(
        "project-accounts-card",
        &p,
        "By account, to date",
        None,
        body,
    )
    .into_any_element()
}

/// The decisions naming it, newest first; replaced ones muted.
fn decisions_card(pc: &PageCx<'_>, id: ClassId, cx: &mut Context<WbApp>) -> AnyElement {
    let p = pc.p;
    let decisions: Vec<_> = pc
        .books
        .ledger
        .conventions()
        .decisions()
        .filter(|d| d.new.projects.contains(&id))
        .collect();
    let count = (!decisions.is_empty())
        .then(|| kit::pill(decisions.len().to_string(), p.muted, p.hover).into_any_element());
    let body: AnyElement = if decisions.is_empty() {
        let msg = "No decision names this project.";
        muted(msg, &p)
            .id("project-decisions-empty")
            .role(Aria::Status)
            .aria_label(msg)
            .into_any_element()
    } else {
        let mut list = div().flex().flex_col().gap(px(8.0));
        for (i, d) in decisions.iter().rev().enumerate() {
            let seq = d.seq;
            let text = if d.superseded_by.is_some() {
                p.muted
            } else {
                p.text
            };
            if i > 0 {
                list = list.child(kit::rule(&p));
            }
            list = list
                .child(
                    kit::link(
                        format!("project-decision-{i}"),
                        d.new.subject.clone(),
                        &p,
                        cx.listener(move |this, _, _, cx| this.go(Route::JournalEvent(seq), cx)),
                    )
                    .text_color(text),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(text)
                        .child(d.new.decision_md.clone()),
                )
                .child(super::parties::note(model::decided_by(d), &p));
        }
        list.into_any_element()
    };
    kit::titled_card("project-decisions", &p, "Decisions", count, body).into_any_element()
}

/// Every entry with a line tagged to it, newest first, with its project
/// amount.
fn entries_card(pc: &PageCx<'_>, figs: &PageFigures, cx: &mut Context<WbApp>) -> AnyElement {
    let p = pc.p;
    let rows: Vec<Row> = model::entry_rows(pc.books, &figs.entries)
        .into_iter()
        .map(|e| {
            let text = e.draft.then_some(p.muted);
            Row {
                cells: vec![
                    (e.description, text),
                    (fmt::date(e.date), text),
                    (format!("#{}", e.id), Some(p.muted)),
                    (e.kind, Some(if e.draft { p.warning } else { p.muted })),
                    (
                        fmt::accounting(e.amount),
                        if e.amount < Decimal::ZERO {
                            Some(p.negative)
                        } else {
                            text
                        },
                    ),
                ],
                sub: e.sub,
                route: Some(Route::Entry(e.id)),
                copy: vec![
                    ("Copy entry number", format!("#{}", e.id)),
                    ("Copy project amount", e.amount.to_string()),
                ],
            }
        })
        .collect();
    let body: AnyElement = if rows.is_empty() {
        let msg = "No line in the books is tagged with it yet.";
        muted(msg, &p)
            .id("project-entries-empty")
            .role(Aria::Status)
            .aria_label(msg)
            .into_any_element()
    } else {
        let cols = vec![
            col("Description", 0.0, false, 0.0),
            col("Date", 90.0, false, 520.0),
            col("Entry", 50.0, false, 620.0),
            col("Kind", 130.0, false, 760.0),
            col("Project amount", 110.0, true, 0.0),
        ];
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(rows_table(
                "project-entries",
                cols,
                rows,
                pc.width - 34.0,
                pc,
                cx,
            ))
            .child(super::parties::note(model::ENTRIES_NOTE, &p))
            .into_any_element()
    };
    let count = muted(fmt::count(figs.entries.len(), "entry", "entries"), &p).into_any_element();
    kit::titled_card("project-entries-card", &p, "Entries", Some(count), body).into_any_element()
}

/// One project, completely.
pub fn render_project(pc: &PageCx<'_>, id: ClassId, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let (Some(class), Some(f)) = (b.ledger.get_class(id), b.ledger.project_facts(id)) else {
        return page_column("project", "Project")
            .child(kit::card(&p).child(kit::empty(
                icon::BRIEFCASE,
                "No such project",
                "It isn't in these books.",
                &p,
            )))
            .into_any_element();
    };
    let fiscal = pc.state.projects.fiscal;
    let figs = pc.state.projects.figures(b, id, f.started_on);
    let to_date = figs.to_date.as_ref();
    let (sfg, sbg) = status_colors(f.status, &p);
    let kind_pill = match f.kind {
        Some(ProjectKind::OnSpec) => {
            kit::pill(ProjectKind::OnSpec.words(), p.accent, p.accent_soft)
        }
        k => kit::pill(kind_words(k), p.muted, p.hover),
    };
    let top = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .child(
            kit::link(
                "project-back",
                "← Projects",
                &p,
                cx.listener(|this, _, _, cx| this.go(Route::Projects, cx)),
            )
            .aria_label("Back to Projects"),
        )
        .child(
            div()
                .text_size(px(12.5))
                .text_color(p.muted)
                .child(format!("· Project {id}")),
        );
    // The snapshot: to date or this fiscal year, before overhead.
    let shown = if fiscal {
        figs.year.as_ref().map(Snap::period)
    } else {
        to_date.map(Snap::to_date)
    };
    let year = figs
        .year
        .as_ref()
        .map(|y| (y.period.start, y.period.end))
        .filter(|_| fiscal);
    let span = match year {
        Some((s, e)) => format!(
            "Every posted line tagged to this project from {} through {} (the fiscal year to date), closing entries left out.",
            fmt::date(s),
            fmt::date(e)
        ),
        None => format!(
            "Every posted line tagged to this project through {}, closing entries left out.",
            fmt::date(b.today)
        ),
    };
    let when = match year {
        Some((s, _)) => format!("since {}", fmt::date(s)),
        None => format!("through {}", fmt::date(b.today)),
    };
    let money = |v| fmt::dollars_or(v);
    let contribution_sub = shown.as_ref().map(|s| {
        let text = match s.standing {
            Standing::Black | Standing::Red | Standing::Even => "before overhead",
            Standing::Nothing if fiscal => "nothing this fiscal year",
            Standing::Nothing => "nothing tagged yet",
        };
        let c = if s.standing == Standing::Nothing {
            p.muted
        } else {
            standing_colors(s.standing, &p).0
        };
        (text.to_string(), c)
    });
    let mut tiles = vec![
        tile(
            "project-revenue".into(),
            "Revenue".into(),
            money(shown.as_ref().map(|s| s.revenue)),
            Some((when.clone(), p.muted)),
            format!("{span} Revenue lines."),
            &p,
        ),
        tile(
            "project-costs".into(),
            "Direct costs".into(),
            money(shown.as_ref().map(|s| s.expenses)),
            Some((when.clone(), p.muted)),
            format!("{span} Expense lines: the costs tagged to it."),
            &p,
        ),
        tile(
            "project-contribution".into(),
            "Contribution".into(),
            money(shown.as_ref().map(|s| s.contribution)),
            contribution_sub,
            format!("{span} {CONTRIBUTION_NOTE}"),
            &p,
        ),
    ];
    if let Some(m) = shown.as_ref().and_then(|s| s.margin_pct) {
        tiles.push(tile(
            "project-margin".into(),
            "Contribution margin".into(),
            format!("{m}%"),
            Some(("of revenue".into(), p.muted)),
            format!("{span} Contribution as a share of revenue, to one place."),
            &p,
        ));
    }
    if f.kind == Some(ProjectKind::OnSpec)
        && let Some(u) = to_date.and_then(|t| t.unrecovered_cost)
    {
        tiles.push(tile(
            "project-unrecovered".into(),
            "Unrecovered cost".into(),
            fmt::dollars(u),
            Some(("if repaid: not a receivable".into(), p.muted)),
            "Direct costs less revenue to date, never below zero. A hoped-for payment isn't income or a receivable until it arrives (ASC 450-30-25-1).".into(),
            &p,
        ));
    }
    // What each tile's copy menu copies, in the tiles' order.
    let mut amounts = vec![
        shown.as_ref().map(|s| s.revenue),
        shown.as_ref().map(|s| s.expenses),
        shown.as_ref().map(|s| s.contribution),
    ];
    if shown.as_ref().is_some_and(|s| s.margin_pct.is_some()) {
        amounts.push(None);
    }
    if f.kind == Some(ProjectKind::OnSpec) {
        amounts.push(to_date.and_then(|t| t.unrecovered_cost));
    }
    let tiles: Vec<AnyElement> = tiles
        .into_iter()
        .zip(amounts)
        .enumerate()
        .map(|(i, (t, a))| {
            let items = a.map(|a| ("Copy amount", a.to_string()));
            copy_menu("project-tile", i, t, items.into_iter().collect(), pc, cx)
        })
        .collect();
    // Where it stands is always to date, whichever view.
    let standing = to_date.map(Snap::to_date).map(|t| {
        let (fg, bg) = standing_colors(t.standing, &p);
        let words = t.standing.words();
        let how = format!(
            "Contribution before overhead, to date (through {}): {}.",
            fmt::date(b.today),
            fmt::dollars(t.contribution)
        );
        kit::pill(words, fg, bg)
            .id("project-standing")
            .debug_selector(|| "project-standing".to_string())
            .role(Aria::Status)
            .aria_label(words)
            .aria_description(how)
    });
    let switch = div()
        .flex()
        .flex_row()
        .gap(px(6.0))
        .child(chip(
            "project-to-date",
            "To date",
            !fiscal,
            &p,
            cx.listener(|this, _, _, cx| {
                if let Some(t) = this.tab_mut() {
                    t.pages.projects.fiscal = false;
                }
                cx.notify();
            }),
        ))
        .child(chip(
            "project-fiscal",
            "This fiscal year",
            fiscal,
            &p,
            cx.listener(|this, _, _, cx| {
                if let Some(t) = this.tab_mut() {
                    t.pages.projects.fiscal = true;
                }
                cx.notify();
            }),
        ));
    let snapshot_head = div()
        .w_full()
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
                .gap(px(8.0))
                .items_center()
                .child(kit::heading("Snapshot", 2, &p))
                .children(standing),
        )
        .child(switch);
    // Facts.
    let party: AnyElement = match f.party {
        Some(x) => kit::link(
            "project-party",
            b.party_label(x),
            &p,
            cx.listener(move |this, _, _, cx| this.go(Route::Party(x), cx)),
        )
        .into_any_element(),
        None => not_recorded(&p).into_any_element(),
    };
    let date = |d: Option<chrono::NaiveDate>| -> AnyElement {
        match d {
            Some(d) => div().child(fmt::date(d)).into_any_element(),
            None => not_recorded(&p).into_any_element(),
        }
    };
    let st = &pc.state.parties;
    let mut links = div().flex().flex_col().gap(px(4.0));
    for (i, l) in f.links.iter().enumerate() {
        links = links.child(copy_value(&format!("project-copy-link-{i}"), l, st, &p, cx));
    }
    let name = copy_value("project-copy-name", &class.name, st, &p, cx);
    let number = copy_value("project-copy-id", &id.to_string(), st, &p, cx);
    let mut facts = div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(fact("Name", name, &p))
        .child(fact("Kind", div().child(kind_words(f.kind)), &p))
        .child(fact("Status", div().child(f.status.words()), &p))
        .child(fact("Party", party, &p))
        .child(fact("Started", date(f.started_on), &p));
    if f.ended_on.is_some() || f.status.is_over() {
        facts = facts.child(fact("Ended", date(f.ended_on), &p));
    }
    facts = facts
        .child(fact(
            "Links",
            if f.links.is_empty() {
                not_recorded(&p).into_any_element()
            } else {
                links.into_any_element()
            },
            &p,
        ))
        .child(fact("Project id", number, &p));
    if let Some(n) = &f.notes {
        facts = facts.child(fact("Notes", div().child(n.clone()), &p));
    }
    let events = project_events(b, id);
    let wide = pc.width >= 860.0;
    let col_w = if wide {
        (pc.width - 16.0) / 2.0
    } else {
        pc.width
    };
    let months = months_card(
        &PageCx {
            books: pc.books,
            width: col_w,
            ..*pc
        },
        id,
        &figs,
        cx,
    );
    let right = div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(accounts_card(pc, to_date, col_w - 34.0, cx))
        .child(decisions_card(pc, id, cx));
    let here = [ledger_store::Subject::Project(u64::from(id))];
    page_column("project", "Project")
        .child(top)
        .child(kit::heading(class.name.clone(), 1, &p))
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(6.0))
                .child(kit::pill(f.status.words(), sfg, sbg))
                .child(kind_pill),
        )
        .when_some(f.description.clone(), |d, t| {
            d.child(
                div()
                    .max_w(px(860.0))
                    .text_size(px(15.0))
                    .text_color(p.muted)
                    .child(t),
            )
        })
        .child(snapshot_head)
        .child(kit::grid("project-tiles", pc.width, 170.0, 6, tiles))
        .child(pair(wide, months, costs_card(pc, to_date, cx)))
        .child(pair(
            wide,
            kit::titled_card("project-facts", &p, "Facts", None, facts).into_any_element(),
            right.into_any_element(),
        ))
        .child(entries_card(pc, &figs, cx))
        .child(super::documents::card(
            pc,
            "project-documents",
            "Documents",
            &here,
            &here,
            model::NO_DOCUMENTS,
            cx,
        ))
        .child(history(
            "project-history",
            "project-history-card",
            &events,
            pc,
            cx,
        ))
        .into_any_element()
}
