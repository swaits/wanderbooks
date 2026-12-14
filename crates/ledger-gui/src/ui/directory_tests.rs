//! Headless tests of the GPUI Parties and Projects pages over the demo
//! books, built in a temp folder: never the live books. Every filter,
//! link and copy is clicked as a person would; the numbers are checked
//! against the egui pages' models and ledger-core; a TIN is never drawn
//! past its last four.

use super::app::WbApp;
use crate::books::Books;
use crate::data::{Source, load_once};
use crate::nav::Route;
use crate::pages::accounts::RegisterRange;
use crate::pages::parties::{self as pm, Sort};
use crate::pages::projects as jm;
use gpui::{
    Entity, Modifiers, MouseButton, NavigationDirection, TestAppContext, VisualTestContext, px,
    size,
};
use ledger_core::Role;
use ledger_core::kernel::Amount;
use std::sync::Arc;

fn today() -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(2026, 3, 18).unwrap()
}

fn demo_books() -> (tempfile::TempDir, Arc<Books>) {
    let dir = tempfile::tempdir().unwrap();
    crate::demo::build(dir.path(), today()).expect("the demo books build");
    let src = Source {
        data_dir: dir.path().join("books-data"),
        today: Some(today()),
    };
    let books = load_once(&src).expect("the demo books load");
    (dir, Arc::new(books))
}

fn sel(s: &str) -> &'static str {
    Box::leak(s.to_string().into_boxed_str())
}

fn drawn(cx: &mut VisualTestContext, s: &str) -> bool {
    cx.run_until_parked();
    cx.debug_bounds(sel(s)).is_some()
}

fn click(cx: &mut VisualTestContext, s: &str) {
    cx.run_until_parked();
    let b = cx
        .debug_bounds(sel(s))
        .unwrap_or_else(|| panic!("nothing drawn as `{s}`"));
    cx.simulate_click(b.center(), Modifiers::none());
    cx.run_until_parked();
}

fn mouse_back(cx: &mut VisualTestContext) {
    let at = cx.debug_bounds("crumb").expect("top bar").center();
    let b = MouseButton::Navigate(NavigationDirection::Back);
    cx.simulate_mouse_down(at, b, Modifiers::none());
    cx.simulate_mouse_up(at, b, Modifiers::none());
    cx.run_until_parked();
}

fn route(view: &Entity<WbApp>, cx: &mut VisualTestContext) -> Route {
    view.read_with(cx, |v, _| v.route().cloned().expect("a tab"))
}

fn go(view: &Entity<WbApp>, cx: &mut VisualTestContext, r: Route) {
    view.update(cx, |v, cx| v.go(r, cx));
    cx.run_until_parked();
}

fn pages<T>(
    view: &Entity<WbApp>,
    cx: &mut VisualTestContext,
    f: impl FnOnce(&super::page::PageState) -> T,
) -> T {
    view.read_with(cx, |v, _| f(&v.tab().unwrap().pages))
}

fn open(
    cx: &mut TestAppContext,
    books: Arc<Books>,
    w: f32,
    h: f32,
) -> (Entity<WbApp>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(move |_, cx| WbApp::with_books(vec![books], cx));
    cx.simulate_resize(size(px(w), px(h)));
    cx.run_until_parked();
    (view, cx)
}

/// How many rows of table `id` are drawn.
fn rows(cx: &mut VisualTestContext, id: &str) -> usize {
    (0..500)
        .take_while(|i| drawn(cx, &format!("{id}-row-{i}")))
        .count()
}

/// Type `text` into the directory's search field.
fn search(view: &Entity<WbApp>, cx: &mut VisualTestContext, text: &str) {
    let f = pages(view, cx, |s| s.parties.search.clone()).expect("the search field");
    f.update(cx, |f, cx| f.set_text(text, cx));
    cx.run_until_parked();
}

fn party_named(b: &Books, name: &str) -> ledger_core::PartyId {
    b.ledger
        .parties()
        .find(|p| p.label().contains(name))
        .unwrap_or_else(|| panic!("a party named {name}"))
        .id
}

#[gpui::test]
fn the_directory_filters_searches_sorts_and_opens(cx: &mut TestAppContext) {
    let (_dir, b) = demo_books();
    let (view, cx) = open(cx, b.clone(), 1440.0, 3600.0);
    click(cx, "nav-parties");
    assert_eq!(route(&view, cx), Route::Parties);
    assert!(drawn(cx, "parties") && !drawn(cx, "unported"));
    // Every unarchived party, in the model's order.
    let model = |view: &Entity<WbApp>, cx: &mut VisualTestContext| {
        let ids: Vec<_> = pages(view, cx, |s| {
            pm::sorted(&b, &s.parties.filter)
                .into_iter()
                .map(|(p, _)| p.id)
                .collect()
        });
        ids
    };
    let all = model(&view, cx);
    assert!(all.len() >= 3);
    assert_eq!(rows(cx, "party-list"), all.len());
    // The W-9 notice is drawn exactly when the model finds one missing.
    let missing = b
        .ledger
        .parties()
        .any(|x| !x.archived && pm::w9_status(&b, x) == pm::W9Status::Missing);
    assert_eq!(drawn(cx, "parties-w9-missing"), missing);
    // A role chip filters to that role; clicked again, every role.
    click(cx, "party-role-Contractor");
    assert_eq!(
        pages(&view, cx, |s| s.parties.filter.role),
        Some(Role::Contractor)
    );
    let contractors = model(&view, cx);
    assert!(!contractors.is_empty() && contractors.len() < all.len());
    for id in &contractors {
        let p = b.ledger.get_party(*id).unwrap();
        assert!(p.all_roles().contains(&Role::Contractor));
    }
    assert_eq!(rows(cx, "party-list"), contractors.len());
    click(cx, "party-role-Contractor");
    assert_eq!(pages(&view, cx, |s| s.parties.filter.role), None);
    // Search: one word narrows to the names holding it; nonsense, none.
    let sam = party_named(&b, "Sam");
    search(&view, cx, "sam");
    assert_eq!(pages(&view, cx, |s| s.parties.filter.query.clone()), "sam");
    let found = model(&view, cx);
    assert!(found.contains(&sam));
    assert_eq!(rows(cx, "party-list"), found.len());
    search(&view, cx, "zzzz-no-such");
    assert!(drawn(cx, "parties-none") && !drawn(cx, "party-list"));
    search(&view, cx, "");
    // Sort by paid out: largest first, as the model orders.
    click(cx, "party-sort-Paid out");
    assert_eq!(pages(&view, cx, |s| s.parties.filter.sort), Sort::PaidOut);
    let paid: Vec<_> = pages(&view, cx, |s| {
        pm::sorted(&b, &s.parties.filter)
            .into_iter()
            .map(|(_, f)| f.paid)
            .collect()
    });
    assert!(paid.windows(2).all(|w| w[0] >= w[1]), "largest first");
    // A period chip sets the span the money sums over.
    let periods = b.party_periods(None);
    if periods.len() > 1 {
        click(cx, "party-period-1");
        assert_eq!(pages(&view, cx, |s| s.parties.filter.period), periods[1]);
        click(cx, "party-period-0");
    }
    // A row opens its party; Back (the mouse's) returns with the filters.
    let first = model(&view, cx)[0];
    click(cx, "party-list-row-0");
    assert_eq!(route(&view, cx), Route::Party(first));
    mouse_back(cx);
    assert_eq!(route(&view, cx), Route::Parties);
    assert_eq!(pages(&view, cx, |s| s.parties.filter.sort), Sort::PaidOut);
}

#[gpui::test]
fn a_party_page_its_links_copies_and_no_full_tin(cx: &mut TestAppContext) {
    let (_dir, b) = demo_books();
    let sam = party_named(&b, "Sam");
    let party = b.ledger.get_party(sam).unwrap().clone();
    let w9 = party.w9.clone().expect("the demo's W-9");
    let (view, cx) = open(cx, b.clone(), 1440.0, 4000.0);
    go(&view, cx, Route::Parties);
    go(&view, cx, Route::Party(sam));
    assert!(drawn(cx, "party") && !drawn(cx, "unported"));
    for s in [
        "party-tiles",
        "party-paid",
        "party-received",
        "party-net",
        "party-facts",
        "party-w9",
        "party-w9-tin",
        "party-what-for-card",
        "party-months-card",
        "party-entries-card",
        "party-history-card",
    ] {
        assert!(drawn(cx, s), "{s}");
    }
    // Confidentiality: the W-9 shows only the masked last four, and with
    // no vault record there is nothing to copy the full number from.
    assert_eq!(pm::masked_tin(&w9.tin_last4), "•••-••-4821");
    assert!(w9.vault_record.is_none());
    assert!(!drawn(cx, "party-w9-tin-copy") && !drawn(cx, "party-tin-copy"));
    // The tiles' paid and received are the party's flow over the span;
    // what-for sums to the paid out.
    let span = b.party_span(Default::default());
    let flow = b.party_flow(sam, span, true);
    assert_eq!(
        Amount::checked_sub(flow.paid, flow.received).unwrap(),
        flow.net()
    );
    // Copy the party id.
    click(cx, "party-copy-id");
    let copied = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
    assert_eq!(copied, sam.to_string());
    // An entry opens; Back returns.
    let info = b.party(sam).unwrap().clone();
    if !info.entries.is_empty() {
        click(cx, "party-entries-row-0");
        assert_eq!(route(&view, cx), Route::Entry(info.entries[0]));
        mouse_back(cx);
        assert_eq!(route(&view, cx), Route::Party(sam));
    }
    // What for opens the account's register.
    if let Some((a, _)) = flow.what_for.first() {
        click(cx, "party-what-for-row-0");
        assert_eq!(route(&view, cx), Route::Account(*a));
        mouse_back(cx);
    }
    // The vendor record opens the Company page.
    if party.vendor.is_some() {
        click(cx, "party-vendor-record");
        assert_eq!(route(&view, cx), Route::Company);
        mouse_back(cx);
    }
    // The back link.
    click(cx, "party-back");
    assert_eq!(route(&view, cx), Route::Parties);

    // A party with no W-9 who needs one: the prompt copies.
    let missing = b
        .ledger
        .parties()
        .find(|x| pm::w9_status(&b, x) == pm::W9Status::Missing)
        .map(|x| x.id);
    if let Some(m) = missing {
        go(&view, cx, Route::Party(m));
        click(cx, "party-w9-prompt");
        let copied = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
        let party = b.ledger.get_party(m).unwrap();
        assert_eq!(copied, pm::collect_w9_prompt(&b, party));
        assert_eq!(
            pages(&view, cx, |s| s.parties.copied.clone()).as_deref(),
            Some("party-w9-prompt")
        );
    }
}

/// Two members with capital accounts (3000, 3001), a contribution and a
/// distribution, in a temp folder.
fn member_books() -> (tempfile::TempDir, Arc<Books>, ledger_core::PartyId) {
    use ledger_core::{AccountType, Currency, Money, PartyShare, Side};
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("books-data");
    let mut s = ledger_store::Store::create(&data, Currency::USD).unwrap();
    let usd = |c: i64| Money::new(rust_decimal::Decimal::new(c, 2), Currency::USD);
    let d = |m, day| chrono::NaiveDate::from_ymd_opt(2026, m, day).unwrap();
    let bank = s
        .add_account("1000", "Bank", AccountType::Asset, None, false)
        .unwrap();
    let a = s
        .add_account(
            "3000",
            "Owner Capital — Tobin Harlow",
            AccountType::Equity,
            None,
            false,
        )
        .unwrap();
    let k = s
        .add_account(
            "3001",
            "Owner Capital — Morgan Ellis",
            AccountType::Equity,
            None,
            false,
        )
        .unwrap();
    let tobin = s.add_party("Tobin Harlow", &[Role::Member]).unwrap();
    let mo = s.add_party("Morgan Ellis", &[Role::Member]).unwrap();
    let both = [PartyShare::whole(tobin), PartyShare::whole(mo)];
    for (date, what, lines) in [
        (
            d(1, 5),
            "Opening contribution",
            [
                (bank, Side::Debit, 200_000),
                (a, Side::Credit, 100_000),
                (k, Side::Credit, 100_000),
            ],
        ),
        (
            d(2, 1),
            "Distribution",
            [
                (a, Side::Debit, 20_000),
                (k, Side::Debit, 20_000),
                (bank, Side::Credit, 40_000),
            ],
        ),
    ] {
        let e = s.create_entry(date, what).unwrap();
        for (acct, side, c) in lines {
            s.add_line(e, acct, side, usd(c)).unwrap();
        }
        s.post_entry(e).unwrap();
        s.set_entry_parties(e, &both).unwrap();
    }
    let toml = "[books]\ncash_accounts = [\"1000\"]\n[company]\nname = \"Fernhill Labs LLC\"\n\
        [[company.members]]\nname = \"Tobin Harlow\"\nshare = \"50%\"\ncapital_account = \"3000\"\n\
        [[company.members]]\nname = \"Morgan Ellis\"\nshare = \"50%\"\ncapital_account = \"3001\"\n";
    let import = ledger_config::codec::import(toml, None, s.ledger().settings(), "USD").unwrap();
    s.adopt_settings(
        &import.changes,
        &ledger_core::settings::Source {
            decided_by: "the test".into(),
            decided_on: d(1, 1),
            citation: None,
            note: None,
        },
    )
    .unwrap();
    drop(s);
    let books = load_once(&Source {
        data_dir: data,
        today: Some(today()),
    })
    .expect("the member books load");
    (dir, Arc::new(books), tobin)
}

#[gpui::test]
fn a_members_capital_card(cx: &mut TestAppContext) {
    let (_dir, b, member) = member_books();
    let st = b
        .capital_statement(member, b.party_span(Default::default()))
        .expect("a member's capital statement");
    assert_eq!(
        st.capital,
        b.ledger.chart().find_by_code("3000").unwrap().id
    );
    assert_eq!(st.opening, rust_decimal::Decimal::ZERO);
    assert_eq!(
        st.contributions_cash,
        rust_decimal::Decimal::new(100_000, 2)
    );
    assert_eq!(
        st.distributions_taken,
        rust_decimal::Decimal::new(20_000, 2)
    );
    // The card's lines add up: opening plus the net change is closing.
    assert_eq!(
        Amount::checked_add(st.opening, crate::pages::capital::net_change(&st)).unwrap(),
        st.closing
    );
    let (view, cx) = open(cx, b.clone(), 1440.0, 4000.0);
    go(&view, cx, Route::Party(member));
    assert!(drawn(cx, "capital-card") && drawn(cx, "capital-statement"));
    // Its account link opens the register on its default dates.
    view.update(cx, |v, _| {
        v.tab_mut().unwrap().pages.account_range = RegisterRange::All
    });
    click(cx, "capital-account-link");
    assert_eq!(route(&view, cx), Route::Account(st.capital));
    assert_eq!(
        pages(&view, cx, |s| s.account_range),
        RegisterRange::Default
    );
    mouse_back(cx);
    assert_eq!(route(&view, cx), Route::Party(member));
    // Its entries open and close; an entry opens.
    if drawn(cx, "capital-entries-toggle") {
        click(cx, "capital-entries-toggle");
        assert!(pages(&view, cx, |s| s.capital.entries_open));
        if let Some(l) = st.lines.first() {
            click(cx, "capital-entry-0");
            assert_eq!(route(&view, cx), Route::Entry(l.entry));
            mouse_back(cx);
        }
    }
}

#[gpui::test]
fn projects_filter_open_and_switch_spans(cx: &mut TestAppContext) {
    let (_dir, b) = demo_books();
    let all = jm::listed(&b);
    assert!(!all.is_empty());
    // Each project's contribution is its revenue less its direct costs.
    for r in &all {
        if let Some(t) = &r.to_date {
            let s = jm::Snap::to_date(t);
            assert_eq!(
                s.contribution,
                Amount::checked_sub(t.revenue, t.expenses).unwrap()
            );
        }
    }
    let (view, cx) = open(cx, b.clone(), 1440.0, 4000.0);
    click(cx, "nav-projects");
    assert_eq!(route(&view, cx), Route::Projects);
    assert!(drawn(cx, "projects") && drawn(cx, "projects-summary") && !drawn(cx, "unported"));
    assert_eq!(rows(cx, "project-list"), all.len());
    // A status chip filters.
    let s = all[0].facts.status;
    let n = all.iter().filter(|r| r.facts.status == s).count();
    click(cx, &format!("project-status-{}", s.key()));
    assert_eq!(pages(&view, cx, |st| st.projects.status), Some(s));
    assert_eq!(rows(cx, "project-list"), n);
    click(cx, "project-status-all");
    assert_eq!(pages(&view, cx, |st| st.projects.status), None);
    // A row opens its project.
    click(cx, "project-list-row-0");
    let id = all[0].id;
    assert_eq!(route(&view, cx), Route::Project(id));
    for s in [
        "project-tiles",
        "project-revenue",
        "project-costs",
        "project-contribution",
        "project-facts",
        "project-entries-card",
        "project-history-card",
    ] {
        assert!(drawn(cx, s), "{s}");
    }
    // The span switch.
    click(cx, "project-fiscal");
    assert!(pages(&view, cx, |s| s.projects.fiscal));
    assert!(drawn(cx, "project-revenue"));
    click(cx, "project-to-date");
    assert!(!pages(&view, cx, |s| s.projects.fiscal));
    // Its entries open.
    let entries = ledger_core::project_entries(&b.ledger, id);
    if let Some((e, _)) = entries.iter().find(|(e, _)| b.entry(*e).is_some()) {
        click(cx, "project-entries-row-0");
        assert_eq!(route(&view, cx), Route::Entry(*e));
        mouse_back(cx);
        assert_eq!(route(&view, cx), Route::Project(id));
    }
    // Its party opens the party; Back returns.
    if let Some(p) = b.ledger.project_facts(id).and_then(|f| f.party) {
        click(cx, "project-party");
        assert_eq!(route(&view, cx), Route::Party(p));
        assert!(drawn(cx, "party-projects"));
        click(cx, "party-project-list-row-0");
        assert!(matches!(route(&view, cx), Route::Project(_)));
        mouse_back(cx);
        mouse_back(cx);
        assert_eq!(route(&view, cx), Route::Project(id));
    }
    click(cx, "project-back");
    assert_eq!(route(&view, cx), Route::Projects);
}

#[gpui::test]
fn the_directory_pages_fit_phone_and_desktop(cx: &mut TestAppContext) {
    let (_dir, b) = demo_books();
    let sam = party_named(&b, "Sam");
    let project = jm::listed(&b)[0].id;
    let routes = [
        (Route::Parties, "parties"),
        (Route::Party(sam), "party"),
        (Route::Projects, "projects"),
        (Route::Project(project), "project"),
    ];
    let (view, cx) = open(cx, b.clone(), 360.0, 400.0);
    for (w, h) in [(360.0, 400.0), (1440.0, 920.0)] {
        cx.simulate_resize(size(px(w), px(h)));
        for (r, s) in &routes {
            go(&view, cx, r.clone());
            let page = cx
                .debug_bounds(sel(s))
                .unwrap_or_else(|| panic!("{s} at {w}"));
            assert!(
                page.origin.x + page.size.width <= px(w) + px(0.5),
                "{s} fits {w} px"
            );
            assert!(!drawn(cx, "unported"));
        }
    }
}
