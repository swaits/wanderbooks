//! Projects in the viewer (BS-statement-5): the list and a project's page
//! show ledger-core's figures; rows, links and bars open what they name;
//! the journal, books.show and the party page know projects.

use chrono::NaiveDate;
#[cfg(feature = "gpui-tests")]
use gpui::{Entity, TestAppContext, VisualTestContext, px};
use ledger_core::conventions::NewDecision;
use ledger_core::{AccountType, ClassId, Currency, Money, ProjectFacts, ProjectKind, Side};
use ledger_gui::books::Books;
use ledger_gui::nav::{Route, Section};
use ledger_gui::pages::journal::describe;
#[cfg(feature = "gpui-tests")]
use ledger_gui::pages::projects::CONTRIBUTION_NOTE;
use ledger_gui::pages::projects::{Snap, Standing, chart_span, listed};
#[cfg(feature = "gpui-tests")]
use ledger_gui::ui::WbApp;
#[cfg(feature = "gpui-tests")]
use ledger_gui::ui::projects::standing_colors;
use ledger_gui::{Source, data};
#[cfg(feature = "gpui-tests")]
use ledger_store::ops::ViewerTarget;
use ledger_store::{Store, Subject};
use rust_decimal::Decimal;
use std::path::PathBuf;

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

fn cents(c: i64) -> Decimal {
    Decimal::new(c, 2)
}

fn usd(c: i64) -> Money {
    Money::new(cents(c), Currency::USD)
}

fn today() -> NaiveDate {
    d(2026, 10, 15)
}

/// Books with three projects: "Zeta site" (client work for Riley Chen:
/// $5,000.00 earned, $1,800.00 of contractors), "alpha app" (on spec:
/// $300.00 of costs, and test devices bought for it, an asset), and
/// "Beta" (a bare class); rent is no project's. A pitch is linked to
/// alpha, and a decision names it.
struct Fixture {
    _dir: TempDir,
    books: Books,
    zeta: ClassId,
    alpha: ClassId,
    beta: ClassId,
    riley: u64,
    #[cfg_attr(not(feature = "gpui-tests"), allow(dead_code))]
    alpha_cost: u64,
    #[cfg_attr(not(feature = "gpui-tests"), allow(dead_code))]
    pitch: u64,
}

fn fixture(tag: &str) -> Fixture {
    let dir = TempDir(
        std::env::temp_dir().join(format!("ledger-gui-projects-{tag}-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&dir.0);
    let data_dir = dir.0.join("books-data");
    let mut s = Store::create(&data_dir, Currency::USD).unwrap();
    let mut add = |code: &str, name: &str, ty| s.add_account(code, name, ty, None, false).unwrap();
    let cash = add("1000", "Cash", AccountType::Asset);
    let devices = add("1500", "Equipment", AccountType::Asset);
    let revenue = add("4000", "Design Services", AccountType::Revenue);
    let contractors = add("6000", "Contractors", AccountType::Expense);
    let rent = add("6200", "Rent", AccountType::Expense);
    let riley = s.add_party("Riley Chen", &[]).unwrap();
    let zeta = s
        .add_project(
            "Zeta site",
            &ProjectFacts {
                kind: Some(ProjectKind::Client),
                party: Some(riley),
                description: Some("A site for Riley".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let alpha = s
        .add_project(
            "alpha app",
            &ProjectFacts {
                kind: Some(ProjectKind::OnSpec),
                links: vec!["https://alpha.example".into()],
                ..Default::default()
            },
        )
        .unwrap();
    let beta = s.add_class("Beta").unwrap();
    let post = |s: &mut Store, date, what: &str, dr, cr, c, tag: Option<(ClassId, bool)>| {
        let e = s.create_entry(date, what).unwrap();
        s.add_line(e, dr, Side::Debit, usd(c)).unwrap();
        s.add_line(e, cr, Side::Credit, usd(c)).unwrap();
        if let Some((class, debit)) = tag {
            s.set_line_class(e, if debit { 0 } else { 1 }, Some(class))
                .unwrap();
        }
        s.post_entry(e).unwrap();
        e
    };
    post(
        &mut s,
        d(2026, 3, 2),
        "Zeta milestone",
        cash,
        revenue,
        500_000,
        Some((zeta, false)),
    );
    post(
        &mut s,
        d(2026, 3, 9),
        "Zeta contractor",
        contractors,
        cash,
        180_000,
        Some((zeta, true)),
    );
    let alpha_cost = post(
        &mut s,
        d(2026, 4, 1),
        "Alpha prototype",
        contractors,
        cash,
        30_000,
        Some((alpha, true)),
    );
    post(
        &mut s,
        d(2026, 4, 2),
        "Alpha test devices",
        devices,
        cash,
        90_000,
        Some((alpha, true)),
    );
    post(&mut s, d(2026, 4, 30), "Rent", rent, cash, 150_000, None);
    let (pitch, _, _) = s
        .file_document(
            "other",
            "alpha pitch.pdf",
            "application/pdf",
            b"%PDF-1.4 pitch",
            None,
        )
        .unwrap();
    s.link_attachment(pitch, Subject::Project(u64::from(alpha)))
        .unwrap();
    s.record_decision(&NewDecision {
        subject: "Alpha on spec".into(),
        decision_md: "Build it on spec.".into(),
        decided_by: vec!["Tobin Harlow".into()],
        decided_on: d(2026, 4, 1),
        evidence_attachment: None,
        supersedes: None,
        citation: None,
        projects: vec![alpha],
    })
    .unwrap();
    drop(s);
    let books = load(&dir);
    Fixture {
        _dir: dir,
        books,
        zeta,
        alpha,
        beta,
        riley,
        alpha_cost,
        pitch,
    }
}

fn load(dir: &TempDir) -> Books {
    data::load_once(&Source {
        data_dir: dir.0.join("books-data"),
        today: Some(today()),
    })
    .unwrap()
}

#[cfg(feature = "gpui-tests")]
#[path = "support/gpui.rs"]
mod gpui_support;

#[cfg(feature = "gpui-tests")]
#[path = "support/gpui_pages.rs"]
mod gpui_pages;

#[cfg(feature = "gpui-tests")]
fn open<'a>(
    cx: &'a mut TestAppContext,
    f: &Fixture,
    route: Route,
) -> (Entity<WbApp>, &'a mut VisualTestContext) {
    gpui_pages::open(cx, load(&f._dir), route, 1440.0, 2000.0)
}

/// How many nodes say exactly `text`.
#[cfg(feature = "gpui-tests")]
fn times(cx: &mut VisualTestContext, text: &str) -> usize {
    gpui_pages::said(cx).iter().filter(|s| *s == text).count()
}

#[test]
fn projects_page_lists_every_project_alphabetically() {
    let f = fixture("list");
    let rows = listed(&f.books);
    let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["alpha app", "Beta", "Zeta site"]);
    assert_eq!(rows[1].facts, ProjectFacts::default());
    assert_eq!(Section::Projects.home(), Route::Projects);
    assert_eq!(Route::Project(f.beta).section(), Section::Projects);
    assert_eq!(rows[1].facts.kind, None, "Beta: kind not recorded");
    // The sentence the page draws under its title.
    assert_eq!(
        ledger_gui::pages::projects::summary(&rows),
        "3 projects, all active. Net to date across them: $2,900.00."
    );
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn the_projects_page_draws_every_project(cx: &mut TestAppContext) {
    let f = fixture("list-drawn");
    let (_view, cx) = open(cx, &f, Route::Projects);
    gpui_support::require_bounds(cx, "projects-summary");
    assert!(
        gpui_support::a11y_tree(cx)
            .has_label("3 projects, all active. Net to date across them: $2,900.00.")
    );
    for (i, name) in ["alpha app", "Beta", "Zeta site"].iter().enumerate() {
        gpui_support::require_bounds(cx, &format!("project-list-row-{i}"));
        gpui_pages::assert_shows(cx, name);
    }
}

#[test]
fn project_figures_are_ledger_cores() {
    let f = fixture("figures");
    let t = ledger_core::project_to_date(&f.books.ledger, f.zeta, today()).unwrap();
    assert_eq!((t.revenue, t.expenses), (cents(500_000), cents(180_000)));
    let row = listed(&f.books)
        .into_iter()
        .find(|r| r.id == f.zeta)
        .unwrap();
    assert_eq!(row.to_date, Some(t.clone()));
    // By account to date: the same statement lines.
    let fig = ledger_core::project_figures(
        &f.books.ledger,
        f.zeta,
        ledger_core::calendar::FIRST_DAY,
        today(),
    )
    .unwrap();
    assert_eq!(fig.to_date.revenue_by_account, fig.period.revenue);
    assert_eq!(fig.to_date.expenses_by_account, fig.period.expenses);
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn the_project_page_draws_ledger_cores_figures(cx: &mut TestAppContext) {
    let f = fixture("figures-drawn");
    let fig = ledger_core::project_figures(
        &f.books.ledger,
        f.zeta,
        ledger_core::calendar::FIRST_DAY,
        today(),
    )
    .unwrap();
    let (_view, cx) = open(cx, &f, Route::Project(f.zeta));
    gpui_pages::assert_shows(cx, "Revenue: $5,000.00");
    gpui_pages::assert_shows(cx, "Direct costs: $1,800.00");
    gpui_pages::assert_shows(cx, "Contribution: $3,200.00");
    gpui_pages::assert_shows(cx, "Contribution margin: 64.0%");
    for l in &fig.period.revenue {
        gpui_pages::assert_shows(cx, &format!("{} {}", l.code, l.name));
    }
    // An expense account is a row and a bar on Costs by category.
    for (i, l) in fig.period.expenses.iter().enumerate() {
        let label = format!("{} {}", l.code, l.name);
        let drawn = gpui_pages::said(cx)
            .iter()
            .filter(|s| s.contains(&label))
            .count();
        assert!(drawn >= 2, "{label}: {drawn}");
        gpui_support::require_bounds(cx, &format!("project-cost-{i}"));
    }
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn unrecovered_cost_shows_only_on_spec(cx: &mut TestAppContext) {
    let f = fixture("unrecovered");
    let (view, cx) = open(cx, &f, Route::Project(f.alpha));
    // The devices (an asset) count nothing: direct costs and the
    // unrecovered cost are both the prototype's $300.00.
    gpui_pages::assert_shows(cx, "Unrecovered cost: $300.00");
    gpui_pages::assert_shows(cx, "if repaid: not a receivable");
    gpui_pages::assert_shows(cx, "Direct costs: $300.00");
    gpui_pages::go(&view, cx, Route::Project(f.zeta));
    assert_eq!(times(cx, "Unrecovered cost"), 0);
    assert!(gpui_support::bounds(cx, "project-unrecovered").is_none());
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn a_project_row_opens_the_project(cx: &mut TestAppContext) {
    let f = fixture("row");
    let (view, cx) = open(cx, &f, Route::Projects);
    gpui_support::click(cx, "project-list-row-0");
    assert_eq!(gpui_support::route(&view, cx), Route::Project(f.alpha));
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn an_entry_row_opens_the_entry(cx: &mut TestAppContext) {
    let f = fixture("entry-row");
    let (view, cx) = open(cx, &f, Route::Project(f.alpha));
    gpui_pages::click_containing(cx, "Alpha prototype");
    assert_eq!(gpui_support::route(&view, cx), Route::Entry(f.alpha_cost));
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn a_document_opens_the_document(cx: &mut TestAppContext) {
    let f = fixture("doc");
    let (view, cx) = open(cx, &f, Route::Project(f.alpha));
    gpui_pages::click_containing(cx, "alpha pitch.pdf");
    assert_eq!(gpui_support::route(&view, cx), Route::Document(f.pitch));
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn the_party_link_opens_the_party(cx: &mut TestAppContext) {
    let f = fixture("party-link");
    let (view, cx) = open(cx, &f, Route::Project(f.zeta));
    gpui_support::click(cx, "project-party");
    assert_eq!(gpui_support::route(&view, cx), Route::Party(f.riley));
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn profit_by_project_bar_opens_the_project(cx: &mut TestAppContext) {
    let f = fixture("profit");
    let (view, cx) = open(cx, &f, Route::Profit);
    gpui_pages::assert_shows(cx, "Net income by project, this year");
    gpui_pages::click_containing(cx, "Zeta site");
    assert_eq!(gpui_support::route(&view, cx), Route::Project(f.zeta));
}

#[test]
#[cfg_attr(not(feature = "gpui-tests"), allow(unused_variables))]
fn party_page_lists_its_projects() {
    let f = fixture("party");
    assert_eq!(f.books.ledger.projects_of_party(f.riley), vec![f.zeta]);
    #[cfg(feature = "gpui-tests")]
    {
        let cx = &mut TestAppContext::single();
        let (view, cx) = open(cx, &f, Route::Party(f.riley));
        gpui_support::click(cx, "party-project-list-row-0");
        assert_eq!(gpui_support::route(&view, cx), Route::Project(f.zeta));
    }
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn entry_line_project_opens_the_project(cx: &mut TestAppContext) {
    let f = fixture("entry-line");
    let (view, cx) = open(cx, &f, Route::Entry(f.alpha_cost));
    gpui_pages::click_containing(cx, "alpha app");
    assert_eq!(gpui_support::route(&view, cx), Route::Project(f.alpha));
}

#[test]
fn journal_describes_project_set() {
    let f = fixture("journal");
    let b = &f.books;
    let texts: Vec<(String, Option<Route>)> = b
        .journal
        .iter()
        .filter_map(|l| describe(b, l).map(|e| (e.text, e.route)))
        .collect();
    let has = |t: &str, r: Route| texts.iter().any(|(x, y)| x == t && *y == Some(r.clone()));
    assert!(
        has("Added project Zeta site", Route::Project(f.zeta)),
        "{texts:?}"
    );
    assert!(
        has(
            "Project Zeta site: active, client work",
            Route::Project(f.zeta)
        ),
        "{texts:?}"
    );
    assert!(
        has(
            "Project alpha app: active, on spec",
            Route::Project(f.alpha)
        ),
        "{texts:?}"
    );
    assert!(
        has("Added project Beta", Route::Project(f.beta)),
        "{texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|(t, _)| t == "Linked alpha pitch.pdf to Project alpha app"),
        "{texts:?}"
    );
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn show_project_target_opens_its_page(cx: &mut TestAppContext) {
    let f = fixture("show");
    let (view, cx) = open(cx, &f, Route::Overview);
    let show = |cx: &mut VisualTestContext, target: ViewerTarget| {
        view.update(cx, |app, cx| {
            app.tab_mut().unwrap().show(target);
            cx.notify();
        });
        gpui_support::route(&view, cx)
    };
    let alpha = Route::Project(f.alpha);
    let target = ViewerTarget::Project { class_id: f.alpha };
    assert_eq!(show(cx, target), alpha);
    let unknown = ViewerTarget::Project { class_id: 999 };
    assert_eq!(show(cx, unknown), alpha);
    let page = ViewerTarget::Page {
        page: "projects".into(),
    };
    assert_eq!(show(cx, page), Route::Projects);
    // Every project's page, and one that doesn't exist, render.
    for c in [f.zeta, f.alpha, f.beta, 999] {
        gpui_pages::go(&view, cx, Route::Project(c));
        gpui_support::require_bounds(cx, "project");
    }
}

/// A project named `name` with `link`, a $100.00 sale and a decision, in
/// books of its own.
#[cfg(feature = "gpui-tests")]
fn edge(tag: &str, name: &str, link: &str) -> (TempDir, ClassId) {
    let dir = TempDir(std::env::temp_dir().join(format!(
        "ledger-gui-projects-edge-{tag}-{}",
        std::process::id()
    )));
    let _ = std::fs::remove_dir_all(&dir.0);
    let mut s = Store::create(&dir.0.join("books-data"), Currency::USD).unwrap();
    let cash = s
        .add_account("1000", "Cash", AccountType::Asset, None, false)
        .unwrap();
    let revenue = s
        .add_account("4000", "Design Services", AccountType::Revenue, None, false)
        .unwrap();
    let id = s
        .add_project(
            name,
            &ProjectFacts {
                kind: Some(ProjectKind::Client),
                links: vec![link.to_string()],
                ..Default::default()
            },
        )
        .unwrap();
    let e = s.create_entry(d(2026, 3, 2), "Sale").unwrap();
    s.add_line(e, cash, Side::Debit, usd(10_000)).unwrap();
    s.add_line(e, revenue, Side::Credit, usd(10_000)).unwrap();
    s.set_line_class(e, 1, Some(id)).unwrap();
    s.post_entry(e).unwrap();
    s.record_decision(&NewDecision {
        subject: "Take the job".into(),
        decision_md: "Do it.".into(),
        decided_by: vec!["Tobin Harlow".into()],
        decided_on: d(2026, 3, 1),
        evidence_attachment: None,
        supersedes: None,
        citation: None,
        projects: vec![id],
    })
    .unwrap();
    drop(s);
    (dir, id)
}

/// A 200-character link with no space to wrap at stays inside the Facts
/// card, and inside the window.
#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn a_long_link_stays_in_its_card(cx: &mut TestAppContext) {
    let link = format!("https://git.example/{}", "a".repeat(180));
    let (dir, id) = edge("link", "Harbor", &link);
    let (_view, cx) = gpui_pages::open(cx, load(&dir), Route::Project(id), 1440.0, 2600.0);
    for w in [1440.0, 900.0] {
        gpui_support::resize(cx, w, 2600.0);
        let facts = gpui_support::require_bounds(cx, "project-facts");
        let shown = gpui_support::require_bounds(cx, "project-copy-link-0");
        let decisions = gpui_support::require_bounds(cx, "project-decisions");
        assert!(facts.right() <= px(w), "{w}: Facts at {facts:?}");
        assert!(shown.right() <= facts.right(), "{w}: {shown:?} {facts:?}");
        if decisions.left() > shown.left() {
            assert!(
                shown.right() <= decisions.left(),
                "{w}: {shown:?} {decisions:?}"
            );
        }
        let net = gpui_support::require_bounds(cx, "project-contribution");
        assert!(net.right() <= px(w), "{w}: Contribution at {net:?}");
    }
}

/// A 200-character name, with spaces or without, keeps the page inside
/// the window: the title and every tile show.
#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn a_long_name_keeps_the_page_in_the_window(cx: &mut TestAppContext) {
    for (name, tag) in [
        ("Harbor ".repeat(28).trim().to_string(), "name-spaces"),
        ("H".repeat(200), "name-nospace"),
    ] {
        let (dir, id) = edge(tag, &name, "https://harbor.example");
        let mut own = cx.clone();
        let (_view, cx) =
            gpui_pages::open(&mut own, load(&dir), Route::Project(id), 1440.0, 2000.0);
        for part in [
            "project-revenue",
            "project-contribution",
            "project-margin",
            "project-decisions",
            "project-copy-name",
            "project-facts",
        ] {
            let r = gpui_support::require_bounds(cx, part);
            assert!(r.right() <= px(1440.0), "{tag}: {part} at {r:?}");
        }
        gpui_pages::assert_shows(cx, &name);
    }
}

/// The by-month bars are the project's own: a click opens no report (the
/// reports are the whole company's), and the margin keeps one place.
#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn a_month_bar_opens_nothing_and_margin_keeps_one_place(cx: &mut TestAppContext) {
    let (dir, id) = edge("month", "Harbor", "https://harbor.example");
    let (view, cx) = gpui_pages::open(cx, load(&dir), Route::Project(id), 1440.0, 2000.0);
    // All income, no spending: 100.0%, as 64.0% elsewhere.
    gpui_pages::assert_shows(cx, "100.0%");
    gpui_support::click(cx, "project-month-0");
    assert_eq!(gpui_support::route(&view, cx), Route::Project(id));
}

/// An entry with no receipt says nothing about receipts.
#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn an_entry_without_receipts_says_nothing_of_them(cx: &mut TestAppContext) {
    let f = fixture("no-receipts");
    let (_view, cx) = open(cx, &f, Route::Project(f.zeta));
    gpui_pages::assert_shows(cx, "Contractors");
    gpui_pages::assert_hides(cx, "0 receipts");
}

/// The party page has the same long-name edge: a 200-character name keeps
/// to its Facts card and the window.
#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn a_long_party_name_keeps_to_its_card(cx: &mut TestAppContext) {
    let dir = TempDir(std::env::temp_dir().join(format!(
        "ledger-gui-projects-party-long-{}",
        std::process::id()
    )));
    let _ = std::fs::remove_dir_all(&dir.0);
    let mut s = Store::create(&dir.0.join("books-data"), Currency::USD).unwrap();
    let name = "P".repeat(200);
    let party = s.add_party(&name, &[]).unwrap();
    drop(s);
    let (_view, cx) = gpui_pages::open(cx, load(&dir), Route::Party(party), 1440.0, 1400.0);
    gpui_pages::assert_shows(cx, &name);
    let facts = gpui_support::require_bounds(cx, "party-facts");
    let linked = gpui_support::require_bounds(cx, "party-records");
    for r in [facts, linked] {
        assert!(r.right() <= px(1440.0), "{r:?}");
    }
    assert!(
        facts.right() <= linked.left()
            || facts.bottom() <= linked.top()
            || linked.bottom() <= facts.top(),
        "{facts:?} under Linked records {linked:?}"
    );
}

// ------------------------------------------------- the snapshot (WB-statement-7)

/// Books holding one project of `kind`, started `started_on`, with
/// `posts`: (date, debit code, credit code, cents), the line that isn't
/// cash tagged to it. Codes: 1000 Cash, 4000 Design Services, 6000
/// Contractors, 6100 Software. Rent (6200) is no project's.
struct Mini {
    dir: TempDir,
    id: ClassId,
}

fn mini(
    tag: &str,
    kind: ProjectKind,
    started_on: Option<NaiveDate>,
    posts: &[(NaiveDate, &str, &str, i64)],
) -> Mini {
    let dir = TempDir(std::env::temp_dir().join(format!(
        "ledger-gui-projects-snap-{tag}-{}",
        std::process::id()
    )));
    let _ = std::fs::remove_dir_all(&dir.0);
    let mut s = Store::create(&dir.0.join("books-data"), Currency::USD).unwrap();
    for (code, name, ty) in [
        ("1000", "Cash", AccountType::Asset),
        ("4000", "Design Services", AccountType::Revenue),
        ("6000", "Contractors", AccountType::Expense),
        ("6100", "Software", AccountType::Expense),
        ("6200", "Rent", AccountType::Expense),
    ] {
        s.add_account(code, name, ty, None, false).unwrap();
    }
    let id = s
        .add_project(
            "Kestrel",
            &ProjectFacts {
                kind: Some(kind),
                started_on,
                ..Default::default()
            },
        )
        .unwrap();
    let code = |s: &Store, c: &str| s.ledger().chart().find_by_code(c).unwrap().id;
    for &(date, dr, cr, c) in posts {
        let e = s.create_entry(date, "Line").unwrap();
        let (dr_id, cr_id) = (code(&s, dr), code(&s, cr));
        s.add_line(e, dr_id, Side::Debit, usd(c)).unwrap();
        s.add_line(e, cr_id, Side::Credit, usd(c)).unwrap();
        s.set_line_class(e, if dr == "1000" { 1 } else { 0 }, Some(id))
            .unwrap();
        s.post_entry(e).unwrap();
    }
    // Overhead, no project's: never in the snapshot.
    let e = s.create_entry(d(2026, 4, 30), "Rent").unwrap();
    let (rent, cash) = (code(&s, "6200"), code(&s, "1000"));
    s.add_line(e, rent, Side::Debit, usd(150_000)).unwrap();
    s.add_line(e, cash, Side::Credit, usd(150_000)).unwrap();
    s.post_entry(e).unwrap();
    drop(s);
    Mini { dir, id }
}

#[cfg(feature = "gpui-tests")]
fn open_mini<'a>(
    cx: &'a mut TestAppContext,
    m: &Mini,
) -> (Entity<WbApp>, &'a mut VisualTestContext) {
    gpui_pages::open(cx, load(&m.dir), Route::Project(m.id), 1440.0, 2000.0)
}

/// The value the snapshot tile labelled `label` says ("label: value").
/// Exactly one such tile.
#[cfg(feature = "gpui-tests")]
#[track_caller]
fn tile(cx: &mut VisualTestContext, label: &str) -> String {
    let lead = format!("{label}: ");
    let found: Vec<String> = gpui_pages::said(cx)
        .iter()
        .filter_map(|s| s.strip_prefix(&lead).map(str::to_string))
        .filter(|v| v.contains('$') || v.ends_with('%'))
        .collect();
    assert_eq!(found.len(), 1, "one tile {label}: {found:?}");
    found[0].clone()
}

/// The tiles' figures are ledger-core's, the same books.project returns,
/// and the standing pill says where it stands (to date, whichever view:
/// `standing`).
#[cfg(feature = "gpui-tests")]
#[track_caller]
fn assert_snapshot(cx: &mut VisualTestContext, s: &Snap, standing: Standing) {
    use ledger_gui::fmt::dollars;
    assert_eq!(tile(cx, "Revenue"), dollars(s.revenue), "revenue");
    assert_eq!(
        tile(cx, "Direct costs"),
        dollars(s.expenses),
        "direct costs"
    );
    assert_eq!(
        tile(cx, "Contribution"),
        dollars(s.contribution),
        "contribution"
    );
    match s.margin_pct {
        Some(m) => assert_eq!(tile(cx, "Contribution margin"), format!("{m}%")),
        None => assert!(gpui_support::bounds(cx, "project-margin").is_none()),
    }
    assert!(
        gpui_support::a11y_tree(cx).has_label(standing.words()),
        "standing pill {:?} not in {:?}",
        standing.words(),
        gpui_pages::said(cx)
    );
}

#[test]
#[cfg_attr(not(feature = "gpui-tests"), allow(unused_variables))]
fn a_profitable_projects_snapshot_is_ledger_cores() {
    let f = fixture("snap-profit");
    let t = ledger_core::project_to_date(&f.books.ledger, f.zeta, today()).unwrap();
    let s = Snap::to_date(&t);
    assert_eq!(
        s,
        Snap {
            revenue: cents(500_000),
            expenses: cents(180_000),
            contribution: cents(320_000),
            margin_pct: Some(Decimal::new(640, 1)),
            standing: Standing::Black,
        }
    );
    assert_eq!(s.contribution, t.net());
    #[cfg(feature = "gpui-tests")]
    {
        let cx = &mut TestAppContext::single();
        let (_view, cx) = open(cx, &f, Route::Project(f.zeta));
        assert_snapshot(cx, &s, s.standing);
        gpui_pages::assert_shows(cx, "before overhead");
        gpui_pages::assert_shows(cx, "Snapshot");
        // The Contribution tile says what it leaves out, on hover.
        gpui_pages::assert_shows(cx, CONTRIBUTION_NOTE);
        // Costs by category: its one expense account, a bar that opens it,
        // and the costs card's total ($1,800.00).
        gpui_pages::assert_shows(cx, "Costs by category, to date");
        gpui_support::require_bounds(cx, "project-cost-0");
        assert!(gpui_support::bounds(cx, "project-cost-1").is_none());
        gpui_pages::assert_shows(cx, "6000 Contractors");
        assert_eq!(
            gpui_support::a11y_tree(cx)
                .by_element_id("project-costs-total")
                .and_then(|n| n.label.as_deref()),
            Some("$1,800.00")
        );
    }
}

#[test]
#[cfg_attr(not(feature = "gpui-tests"), allow(unused_variables))]
fn a_loss_making_project_is_in_the_red() {
    let m = mini(
        "loss",
        ProjectKind::Client,
        None,
        &[
            (d(2026, 3, 2), "1000", "4000", 20_000),
            (d(2026, 3, 9), "6000", "1000", 10_000),
            (d(2026, 4, 9), "6100", "1000", 50_000),
        ],
    );
    let b = load(&m.dir);
    let t = ledger_core::project_to_date(&b.ledger, m.id, today()).unwrap();
    let s = Snap::to_date(&t);
    assert_eq!(s.contribution, cents(-40_000));
    assert_eq!(s.standing, Standing::Red);
    assert_eq!(s.margin_pct, Some(Decimal::new(-2000, 1)));
    #[cfg(feature = "gpui-tests")]
    {
        let cx = &mut TestAppContext::single();
        let (_view, cx) = open_mini(cx, &m);
        assert_snapshot(cx, &s, Standing::Red);
        // Rent, overhead, is no part of it.
        gpui_pages::assert_hides(cx, "$1,500.00");
        // Both cost accounts, largest first: Software's $500 is above
        // Contractors' $100 though its code is after.
        let said = gpui_pages::said(cx);
        let has = |t: &str| said.iter().any(|s| s.starts_with(t));
        assert!(
            has("6100 Software: ") && has("6000 Contractors: "),
            "{said:#?}"
        );
        let first = gpui_support::require_bounds(cx, "project-cost-0");
        let second = gpui_support::require_bounds(cx, "project-cost-1");
        assert!(first.top() < second.top());
        let tree = gpui_support::a11y_tree(cx);
        let top = tree.by_element_id("project-cost-0").expect("the top bar");
        assert!(
            top.label.as_deref().unwrap().starts_with("6100 Software"),
            "{top:?}"
        );
    }
}

#[test]
#[cfg_attr(not(feature = "gpui-tests"), allow(unused_variables))]
fn an_on_spec_projects_snapshot_has_its_unrecovered_cost() {
    let f = fixture("snap-spec");
    let t = ledger_core::project_to_date(&f.books.ledger, f.alpha, today()).unwrap();
    let s = Snap::to_date(&t);
    assert_eq!(s.standing, Standing::Red);
    assert_eq!(t.unrecovered_cost, Some(cents(30_000)));
    #[cfg(feature = "gpui-tests")]
    {
        let cx = &mut TestAppContext::single();
        let (_view, cx) = open(cx, &f, Route::Project(f.alpha));
        assert_snapshot(cx, &s, Standing::Red);
        gpui_pages::assert_shows(cx, "if repaid: not a receivable");
        gpui_support::require_bounds(cx, "project-unrecovered");
    }
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn no_revenue_means_no_margin(cx: &mut TestAppContext) {
    let m = mini(
        "no-revenue",
        ProjectKind::Internal,
        None,
        &[(d(2026, 5, 1), "6100", "1000", 9_900)],
    );
    let (_view, cx) = open_mini(cx, &m);
    assert!(gpui_support::bounds(cx, "project-margin").is_none());
    gpui_pages::assert_shows(cx, "In the red");
    gpui_pages::assert_shows(cx, "−$99.00");
}

#[test]
#[cfg_attr(not(feature = "gpui-tests"), allow(unused_variables))]
fn a_project_with_no_entries_has_nothing_tagged_yet() {
    let m = mini("empty", ProjectKind::Client, None, &[]);
    let b = load(&m.dir);
    let t = ledger_core::project_to_date(&b.ledger, m.id, today()).unwrap();
    assert_eq!(Snap::to_date(&t).standing, Standing::Nothing);
    assert_eq!(chart_span(today(), None, None), None);
    #[cfg(feature = "gpui-tests")]
    {
        let cx = &mut TestAppContext::single();
        let (_view, cx) = open_mini(cx, &m);
        let tree = gpui_support::a11y_tree(cx);
        assert!(tree.has_label("Nothing tagged yet"));
        assert!(tree.has_label("nothing tagged yet"));
        assert!(tree.has_label("No tagged lines yet"));
        assert!(tree.has_label("No costs tagged"));
        assert!(tree.has_label("No income or spending tagged"));
        assert_eq!(tile(cx, "Revenue"), "$0.00");
        for absent in ["project-margin", "project-months", "project-cost-0"] {
            assert!(gpui_support::bounds(cx, absent).is_none(), "{absent}");
        }
        gpui_support::require_bounds(cx, "project-months-card");
        assert!(gpui_support::bounds(cx, "project-margin").is_none());
    }
}

#[test]
#[cfg_attr(not(feature = "gpui-tests"), allow(unused_variables))]
fn a_reimbursement_above_its_cost_leaves_costs_below_zero() {
    let m = mini(
        "reimbursed",
        ProjectKind::Client,
        None,
        &[
            (d(2026, 2, 9), "6000", "1000", 20_000),
            // The client repays the contractor and more, credited to it.
            (d(2026, 3, 1), "1000", "6000", 30_000),
        ],
    );
    let b = load(&m.dir);
    let t = ledger_core::project_to_date(&b.ledger, m.id, today()).unwrap();
    assert_eq!(t.expenses, cents(-10_000));
    assert_eq!(t.expenses_by_account[0].amount, cents(-10_000));
    let s = Snap::to_date(&t);
    assert_eq!(
        (s.contribution, s.standing),
        (cents(10_000), Standing::Black)
    );
    assert_eq!(s.margin_pct, None, "no revenue");
    #[cfg(feature = "gpui-tests")]
    {
        let cx = &mut TestAppContext::single();
        let (_view, cx) = open_mini(cx, &m);
        // Direct costs, and the costs card's total.
        assert_eq!(tile(cx, "Direct costs"), "−$100.00");
        assert_eq!(
            gpui_support::a11y_tree(cx)
                .by_element_id("project-costs-total")
                .and_then(|n| n.label.as_deref()),
            Some("−$100.00")
        );
        gpui_pages::assert_shows(
            cx,
            "Below zero: an account credited more than it cost (a reimbursement).",
        );
        gpui_support::require_bounds(cx, "project-cost-0");
        gpui_pages::assert_shows(cx, "6000 Contractors");
    }
}

#[test]
#[cfg_attr(not(feature = "gpui-tests"), allow(unused_variables))]
fn a_project_started_this_month_charts_one_month() {
    let m = mini(
        "this-month",
        ProjectKind::Client,
        Some(d(2026, 10, 1)),
        &[(d(2026, 10, 5), "1000", "4000", 50_000)],
    );
    let b = load(&m.dir);
    assert_eq!(
        chart_span(today(), Some(d(2026, 10, 1)), Some(d(2026, 10, 5))),
        Some((d(2026, 10, 1), today()))
    );
    let f = ledger_core::project_figures(&b.ledger, m.id, d(2026, 10, 1), today()).unwrap();
    assert_eq!(f.months.len(), 1);
    assert_eq!(f.months_net_to_date, vec![cents(50_000)]);
    #[cfg(feature = "gpui-tests")]
    {
        let cx = &mut TestAppContext::single();
        let (_view, cx) = open_mini(cx, &m);
        gpui_pages::assert_shows(cx, "since Oct 2026");
        gpui_pages::assert_shows(cx, "In the black");
        gpui_pages::assert_shows(cx, "100.0%");
    }
}

#[test]
fn the_chart_runs_from_the_start_or_first_entry_and_caps() {
    // The earlier of the two, from its month's first day.
    assert_eq!(
        chart_span(today(), Some(d(2026, 6, 20)), Some(d(2026, 3, 9))),
        Some((d(2026, 3, 1), today()))
    );
    assert_eq!(
        chart_span(today(), Some(d(2026, 2, 2)), Some(d(2026, 3, 9))),
        Some((d(2026, 2, 1), today()))
    );
    assert_eq!(
        chart_span(today(), Some(d(2026, 2, 2)), None),
        Some((d(2026, 2, 1), today()))
    );
    // A start after today charts only this month.
    assert_eq!(
        chart_span(today(), Some(d(2027, 1, 1)), None),
        Some((d(2026, 10, 1), today()))
    );
    // Ten years back: the last 24 months.
    assert_eq!(
        chart_span(today(), Some(d(2016, 1, 1)), None),
        Some((d(2024, 11, 1), today()))
    );
}

/// The fiscal year switch shows books.project's default period (BS-period-3's
/// omitted dates: the fiscal year to date), and switching writes nothing.
#[test]
#[cfg_attr(not(feature = "gpui-tests"), allow(unused_variables))]
fn the_fiscal_year_switch_shows_the_default_period() {
    let m = mini(
        "fiscal",
        ProjectKind::Client,
        None,
        &[
            (d(2025, 11, 3), "1000", "4000", 100_000),
            (d(2025, 12, 1), "6100", "1000", 25_000),
            (d(2026, 2, 9), "6000", "1000", 40_000),
        ],
    );
    let b = load(&m.dir);
    let (start, end) = b.periods().statement(None, None).unwrap();
    assert!(
        start > d(2025, 12, 1),
        "the sale and the software are before this fiscal year"
    );
    let fy = Snap::period(&ledger_core::project_figures(&b.ledger, m.id, start, end).unwrap());
    let all = Snap::to_date(&ledger_core::project_to_date(&b.ledger, m.id, today()).unwrap());
    assert_eq!(
        (all.expenses, all.contribution, all.standing),
        (cents(65_000), cents(35_000), Standing::Black)
    );
    assert_eq!(
        (fy.revenue, fy.expenses, fy.contribution, fy.standing),
        (Decimal::ZERO, cents(40_000), cents(-40_000), Standing::Red)
    );
    let journal = std::fs::read(m.dir.0.join("books-data").join("journal.jsonl")).unwrap();
    #[cfg(feature = "gpui-tests")]
    {
        let cx = &mut TestAppContext::single();
        let (view, cx) = open_mini(cx, &m);
        let fiscal = |cx: &mut VisualTestContext| {
            view.read_with(cx, |app, _| app.tab().unwrap().pages.projects.fiscal)
        };
        assert_snapshot(cx, &all, Standing::Black);
        gpui_support::click(cx, "project-fiscal");
        assert!(fiscal(cx));
        // The tiles are the fiscal year's; where it stands is still to date,
        // as the to-date cards beside it and the list say.
        assert_snapshot(cx, &fy, Standing::Black);
        gpui_pages::assert_hides(cx, "In the red");
        let span_sub = format!("since {}", ledger_gui::fmt::date(start));
        assert_eq!(times(cx, &span_sub), 2, "Revenue's and Direct costs' span");
        let since = format!("from {} through", ledger_gui::fmt::date(start));
        gpui_pages::assert_shows(cx, &since);
        gpui_support::click(cx, "project-to-date");
        assert!(!fiscal(cx));
        assert_snapshot(cx, &all, Standing::Black);
        assert_eq!(
            std::fs::read(m.dir.0.join("books-data").join("journal.jsonl")).unwrap(),
            journal,
            "the viewer wrote nothing"
        );
    }
}

/// The list colors each net by its sign and says where it stands.
#[test]
#[cfg_attr(not(feature = "gpui-tests"), allow(unused_variables))]
fn the_list_cues_in_the_black_and_in_the_red() {
    let f = fixture("list-cue");
    let rows = listed(&f.books);
    let standing = |id| {
        rows.iter()
            .find(|r| r.id == id)
            .and_then(|r| r.to_date.as_ref())
            .map(|t| Snap::to_date(t).standing)
    };
    assert_eq!(standing(f.zeta), Some(Standing::Black));
    assert_eq!(standing(f.alpha), Some(Standing::Red));
    assert_eq!(standing(f.beta), Some(Standing::Nothing));
    #[cfg(feature = "gpui-tests")]
    {
        let cx = &mut TestAppContext::single();
        let (view, cx) = open(cx, &f, Route::Projects);
        let said = gpui_pages::said(cx);
        let row = |name: &str, net: &str, cue: &str| {
            assert!(
                said.iter()
                    .any(|s| s.contains(name) && s.contains(net) && s.contains(cue)),
                "{name} {net} {cue} in {said:#?}"
            );
        };
        row("Zeta site", "3,200.00", "in the black");
        row("alpha app", "(300.00)", "in the red");
        // The colors the rows paint each net and cue in: never the names'.
        let p = view.read_with(cx, |app, _| app.palette());
        let black = standing_colors(Standing::Black, &p).0;
        let red = standing_colors(Standing::Red, &p).0;
        assert!(black != p.text && red != p.text && black != red);
        // Alphabetical still.
        let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["alpha app", "Beta", "Zeta site"]);
    }
}

/// A cost tagged and then repaid exactly (or reversed) leaves no account
/// with a balance, but it was tagged: break-even, never "nothing tagged".
#[test]
#[cfg_attr(not(feature = "gpui-tests"), allow(unused_variables))]
fn a_cost_repaid_exactly_breaks_even() {
    let m = mini(
        "even",
        ProjectKind::Client,
        None,
        &[
            (d(2026, 3, 9), "6000", "1000", 40_000),
            (d(2026, 4, 1), "1000", "6000", 40_000),
        ],
    );
    let b = load(&m.dir);
    let t = ledger_core::project_to_date(&b.ledger, m.id, today()).unwrap();
    assert!(t.expenses_by_account.is_empty(), "the account nets to zero");
    assert_eq!((t.revenue_lines, t.expenses_lines), (0, 2));
    let s = Snap::to_date(&t);
    assert_eq!(
        (s.contribution, s.standing),
        (Decimal::ZERO, Standing::Even)
    );
    #[cfg(feature = "gpui-tests")]
    {
        let cx = &mut TestAppContext::single();
        let (view, cx) = open_mini(cx, &m);
        assert_snapshot(cx, &s, Standing::Even);
        gpui_pages::assert_shows(cx, "before overhead");
        gpui_pages::assert_shows(cx, "Tagged costs net to zero");
        gpui_pages::assert_shows(cx, "Tagged lines net to zero");
        gpui_pages::assert_hides(cx, "Nothing tagged yet");
        gpui_pages::assert_hides(cx, "No costs tagged");
        // The list: 0.00 and its cue, not a dash.
        gpui_pages::go(&view, cx, Route::Projects);
        let said = gpui_pages::said(cx);
        assert!(
            said.iter()
                .any(|s| s.contains("break-even") && s.contains("0.00")),
            "{said:#?}"
        );
    }
}

/// Lines only in earlier years: this fiscal year has nothing, said so,
/// while the pill keeps the standing to date.
#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn a_fiscal_year_with_nothing_says_so(cx: &mut TestAppContext) {
    let m = mini(
        "fiscal-empty",
        ProjectKind::Client,
        None,
        &[(d(2025, 6, 3), "1000", "4000", 70_000)],
    );
    let (_view, cx) = open_mini(cx, &m);
    gpui_support::click(cx, "project-fiscal");
    gpui_pages::assert_shows(cx, "nothing this fiscal year");
    gpui_pages::assert_shows(cx, "In the black");
    gpui_pages::assert_hides(cx, "Nothing tagged yet");
}

/// The by-month chart's running net is ledger-core's months_net_to_date:
/// hovering each month shows its "Net to date", in the chart's own strip.
#[test]
#[cfg_attr(not(feature = "gpui-tests"), allow(unused_variables))]
fn the_running_net_is_each_months_net_to_date() {
    let m = mini(
        "running",
        ProjectKind::Client,
        None,
        &[
            (d(2026, 3, 2), "1000", "4000", 120_000),
            (d(2026, 3, 9), "6000", "1000", 10_000),
            (d(2026, 5, 9), "6100", "1000", 30_000),
            (d(2026, 8, 1), "1000", "4000", 45_000),
        ],
    );
    let b = load(&m.dir);
    let (s, e) = chart_span(today(), None, Some(d(2026, 3, 2))).unwrap();
    let f = ledger_core::project_figures(&b.ledger, m.id, s, e).unwrap();
    assert_eq!(f.months.len(), 8);
    // In month order, a month repeating the one before it (nothing new
    // that month) told once: what sweeping the pointer across shows.
    let mut want: Vec<String> = f
        .months_net_to_date
        .iter()
        .map(|v| format!("Net to date: {}", ledger_gui::fmt::dollars(*v)))
        .collect();
    want.dedup();
    assert_eq!(want.len(), 3, "{want:?}");
    #[cfg(feature = "gpui-tests")]
    {
        let cx = &mut TestAppContext::single();
        let (_view, cx) = open_mini(cx, &m);
        let mut seen = Vec::new();
        for i in 0..f.months.len() {
            gpui_support::click(cx, &format!("project-month-{i}"));
            let tree = gpui_support::a11y_tree(cx);
            let figures = tree
                .by_element_id("project-month-figures")
                .and_then(|n| n.label.clone())
                .expect("the chosen month's figures");
            let at = figures.find("net to date ").expect("a net to date");
            seen.push((i, figures[at..].to_string()));
        }
        for (i, text) in seen {
            let want = format!(
                "net to date {}",
                ledger_gui::fmt::dollars(f.months_net_to_date[i])
            );
            assert!(text.starts_with(&want), "month {i}: {text} != {want}");
        }
    }
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(64))]

    /// The snapshot's contribution is project_to_date's net, whatever the
    /// lines (refunds, reimbursements), and its standing is the net's sign.
    #[test]
    fn prop_snapshot_contribution_is_the_net_to_date(
        lines in proptest::collection::vec((0usize..3, 1i64..500_000, proptest::bool::ANY, proptest::bool::ANY, proptest::bool::ANY), 0..12),
    ) {
        let mut l = ledger_core::Ledger::new(Currency::USD);
        let cash = l.add_account("1000", "Cash", AccountType::Asset, None, false).unwrap();
        let accts = [
            l.add_account("4000", "Sales", AccountType::Revenue, None, false).unwrap(),
            l.add_account("6000", "Costs", AccountType::Expense, None, false).unwrap(),
            l.add_account("6100", "Tools", AccountType::Expense, None, false).unwrap(),
        ];
        let k = l.add_class("K").unwrap();
        let mut tagged = 0usize;
        for (a, c, debit, tag, reverse) in lines {
            let e = l.create_entry(d(2026, 3, 1), "e");
            let (dr, cr) = if debit { (accts[a], cash) } else { (cash, accts[a]) };
            l.add_line(e, dr, Side::Debit, usd(c)).unwrap();
            l.add_line(e, cr, Side::Credit, usd(c)).unwrap();
            if tag {
                l.set_line_class(e, if debit { 0 } else { 1 }, Some(k)).unwrap();
                tagged += 1;
            }
            l.post_entry(e).unwrap();
            // A reversal: its tagged line too, netting the account to
            // zero (it was tagged all the same).
            if reverse {
                l.reverse_entry(e, d(2026, 3, 2), "undo").unwrap();
                if tag {
                    tagged += 1;
                }
            }
        }
        let t = ledger_core::project_to_date(&l, k, today()).unwrap();
        proptest::prop_assert_eq!(t.revenue_lines + t.expenses_lines, tagged);
        let s = Snap::to_date(&t);
        proptest::prop_assert_eq!(s.contribution, t.net());
        proptest::prop_assert_eq!(s.revenue - s.expenses, s.contribution);
        proptest::prop_assert_eq!(s.margin_pct, t.margin_pct());
        let want = if t.net() > Decimal::ZERO {
            Standing::Black
        } else if t.net() < Decimal::ZERO {
            Standing::Red
        } else if tagged == 0 {
            Standing::Nothing
        } else {
            Standing::Even
        };
        proptest::prop_assert_eq!(s.standing, want);
    }
}

/// BS-statement-5 statement 6: an invoice's or bill's page (its entry's) lists
/// the document's lines, each project a link that opens it; an untagged
/// line has none. The entry's own lines show the tagged revenue or cost
/// line too.
#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn an_invoice_and_a_bill_show_each_lines_project(cx: &mut TestAppContext) {
    use ledger_core::arap::DocumentLine;
    let dir = TempDir(std::env::temp_dir().join(format!(
        "ledger-gui-projects-documents-{}",
        std::process::id()
    )));
    let _ = std::fs::remove_dir_all(&dir.0);
    let mut s = Store::create(&dir.0.join("books-data"), Currency::USD).unwrap();
    s.add_account("1000", "Cash", AccountType::Asset, None, false)
        .unwrap();
    let zeta = s
        .add_project(
            "Zeta site",
            &ProjectFacts {
                kind: Some(ProjectKind::Client),
                ..Default::default()
            },
        )
        .unwrap();
    let harbor = s.add_class("Harbor app").unwrap();
    let c = s.add_customer("Cedar Client").unwrap();
    let v = s.add_vendor("Dana Illustration").unwrap();
    let line = |what: &str, c: i64, class| DocumentLine {
        description: what.into(),
        amount: cents(c),
        class_id: class,
        account: None,
        quantity: None,
        unit_price: None,
    };
    let inv = s
        .create_invoice(
            c,
            d(2026, 3, 2),
            d(2026, 4, 1),
            vec![
                line("Design", 300_000, Some(zeta)),
                line("Rush fee", 10_000, None),
            ],
        )
        .unwrap();
    let bill = s
        .create_bill(
            v,
            d(2026, 3, 9),
            d(2026, 4, 8),
            vec![
                line("Illustration", 120_000, Some(harbor)),
                line("Postage", 5_000, None),
            ],
        )
        .unwrap();
    let inv_entry = s.ledger().get_invoice(inv).unwrap().entry_id;
    let bill_entry = s.ledger().get_bill(bill).unwrap().entry_id;
    drop(s);
    let mut own = cx.clone();
    let (view, cx) = gpui_pages::open(&mut own, load(&dir), Route::Overview, 1440.0, 2000.0);
    for (entry, title, kept, untagged, project, id) in [
        (
            inv_entry,
            "invoice 1, due apr 1, 2026",
            "Design",
            "Rush fee",
            "Zeta site",
            zeta,
        ),
        (
            bill_entry,
            "bill 1, due apr 8, 2026",
            "Illustration",
            "Postage",
            "Harbor app",
            harbor,
        ),
    ] {
        gpui_pages::go(&view, cx, Route::Entry(entry));
        let said = gpui_pages::said(cx);
        assert!(
            said.iter().any(|s| s.to_lowercase().contains(title)),
            "{title} in {said:#?}"
        );
        let tree = gpui_support::a11y_tree(cx);
        assert!(tree.has_label(kept), "{kept} in {:?}", tree.all_labels());
        assert!(
            tree.has_label(untagged),
            "{untagged} in {:?}",
            tree.all_labels()
        );
        // The entry's tagged line and the document's line: two links, one
        // project; the untagged lines, none.
        let links: Vec<String> = ["entry-line-0", "entry-line-1", "entry-doc-0", "entry-doc-1"]
            .iter()
            .map(|l| format!("{l}-project"))
            .filter(|l| gpui_support::bounds(cx, l).is_some())
            .collect();
        assert_eq!(links.len(), 2, "{title}: {links:?}");
        assert!(
            links.contains(&"entry-doc-0-project".to_string()),
            "{links:?}"
        );
        gpui_pages::assert_shows(cx, &format!("tagged project {project}"));
        // The document's line opens the project.
        gpui_support::click(cx, "entry-doc-0-project");
        assert_eq!(
            gpui_support::route(&view, cx),
            Route::Project(id),
            "{title}"
        );
    }
}

/// The demo's "Client work" project carries every client invoice (
/// BS-statement-5 statement 6): its revenue to date is the invoices' total, its direct
/// costs the contractors tagged to it.
#[test]
fn the_demos_client_work_counts_every_client_invoice() {
    let dir = TempDir(
        std::env::temp_dir().join(format!("ledger-gui-projects-demo-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&dir.0);
    let today = d(2026, 10, 12);
    ledger_gui::demo::build(&dir.0, today).unwrap();
    let b = data::load_once(&Source {
        data_dir: dir.0.join("books-data"),
        today: Some(today),
    })
    .unwrap();
    let l = &b.ledger;
    let client = l.find_class_by_name("Client work").unwrap().id;
    let invoices = l.invoices();
    assert!(!invoices.is_empty());
    assert!(
        invoices
            .iter()
            .all(|i| i.lines.iter().all(|x| x.class_id == Some(client))),
        "every client invoice is tagged"
    );
    let invoiced: Decimal = invoices.iter().map(|i| i.total().unwrap()).sum();
    let t = ledger_core::project_to_date(l, client, today).unwrap();
    assert_eq!(t.revenue, invoiced);
    let tagged_costs: Decimal = l
        .posted_entries()
        .flat_map(|e| e.lines().iter())
        .filter(|x| x.class_id == Some(client))
        .filter(|x| {
            l.chart()
                .get(x.account)
                .is_some_and(|a| a.account_type == AccountType::Expense)
        })
        .map(|x| match x.side {
            Side::Debit => x.amount.amount,
            Side::Credit => -x.amount.amount,
        })
        .sum();
    assert_eq!(t.expenses, tagged_costs);
    assert!(t.expenses > Decimal::ZERO && t.net() > Decimal::ZERO);
}
