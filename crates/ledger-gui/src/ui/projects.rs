//! Projects, drawn natively: the list (by status) and one project
//! completely (its snapshot to date or this fiscal year, facts, entries,
//! history). Every figure is ledger-core's through the egui page's model
//! (pages/projects.rs: `listed`, `summary`, `Snap`, `Standing`,
//! `page_figures`, `project_events`); this module lays them out.

use super::app::WbApp;
use super::kit;
use super::page::PageCx;
use super::parties::{
    chip, chip_row, fact, history, not_recorded, page_column, pair, pick_routes, tile,
};
use super::theme::Palette;
use crate::fmt;
use crate::nav::Route;
use crate::pages::projects::{
    self as model, CONTRIBUTION_NOTE, Snap, Standing, kind_words, listed, page_figures,
    project_events,
};
use egui_phosphor::regular as icon;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, Hsla, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px,
};
use ledger_core::{ClassId, ProjectKind, ProjectStatus};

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
        .child(
            div()
                .id("projects-summary")
                .debug_selector(|| "projects-summary".to_string())
                .text_size(px(13.5))
                .text_color(p.muted)
                .child(model::summary(&all)),
        );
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
    let wide = pc.width >= 760.0;
    let mut header: Vec<SharedString> = vec!["Name".into(), "Status".into()];
    if wide {
        header.extend(["Kind".into(), "Party".into()]);
    }
    header.push("Net to date".into());
    let routes = rows.iter().map(|r| Route::Project(r.id)).collect();
    let table_rows = rows
        .iter()
        .map(|r| {
            let snap = r.to_date.as_ref().map(Snap::to_date);
            let net = match &snap {
                Some(s) if s.standing == Standing::Nothing => "—".to_string(),
                Some(s) => fmt::accounting(s.contribution),
                None => fmt::CANT_COMPUTE.to_string(),
            };
            let mut cells: Vec<SharedString> =
                vec![r.name.clone().into(), r.facts.status.words().into()];
            if wide {
                cells.push(kind_words(r.facts.kind).into());
                cells.push(
                    r.facts
                        .party
                        .map(|x| b.party_label(x))
                        .unwrap_or_else(|| "—".into())
                        .into(),
                );
            }
            cells.push(net.into());
            cells
        })
        .collect();
    page.child(chip_row("Status", icon::FUNNEL, chips, &p))
        .child(
            kit::card(&p).child(kit::table(
                kit::Table {
                    id: "project-list",
                    header,
                    rows: table_rows,
                },
                &p,
                Some(pick_routes(routes, cx)),
            )),
        )
        .child(super::parties::note(
            format!(
                "Net to date is each project's contribution before overhead through {}: revenue less the costs tagged to it.",
                fmt::date(b.today)
            ),
            &p,
        ))
        .into_any_element()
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
    let figs = page_figures(b, id, f.started_on, fiscal);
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
    let standing = to_date.map(Snap::to_date).map(|t| {
        let (fg, bg) = standing_colors(t.standing, &p);
        kit::pill(t.standing.words(), fg, bg)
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
    let facts = div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(fact("Name", div().child(class.name.clone()), &p))
        .child(fact("Kind", div().child(kind_words(f.kind)), &p))
        .child(fact("Status", div().child(f.status.words()), &p))
        .child(fact("Party", party, &p))
        .child(fact("Started", date(f.started_on), &p))
        .child(fact("Ended", date(f.ended_on), &p))
        .child(fact("Project id", div().child(id.to_string()), &p));
    // Entries tagged to it.
    let mut routes = Vec::new();
    let mut rows = Vec::new();
    for (e, amount) in &figs.entries {
        let Some(info) = b.entry(*e) else { continue };
        routes.push(Route::Entry(*e));
        rows.push(vec![
            SharedString::from(format!("#{} {}", info.id, info.description)),
            fmt::date(info.date).into(),
            fmt::accounting(*amount).into(),
        ]);
    }
    let entries: AnyElement = if rows.is_empty() {
        div()
            .text_size(px(13.0))
            .text_color(p.muted)
            .child("No entries tagged to it yet.")
            .into_any_element()
    } else {
        kit::table(
            kit::Table {
                id: "project-entries",
                header: vec!["Entry".into(), "Date".into(), "Amount".into()],
                rows,
            },
            &p,
            Some(pick_routes(routes, cx)),
        )
        .into_any_element()
    };
    let events = project_events(b, id);
    let wide = pc.width >= 860.0;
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
        .child(pair(
            wide,
            kit::titled_card("project-facts", &p, "Facts", None, facts).into_any_element(),
            kit::titled_card("project-entries-card", &p, "Entries", None, entries)
                .into_any_element(),
        ))
        .child(history("project-history", b, &events, &p, cx))
        .into_any_element()
}
