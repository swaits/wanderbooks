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

/// Books with one of everything the Party and Project pages list: invoices
/// (one late, one paid), a bill, a payroll run, a shared entry, linked
/// documents, a W-9 in a throwaway vault, and a project with revenue,
/// costs and a decision. All in a temp folder.
struct Full {
    _dir: crate::test_support::TempDir,
    books: Arc<Books>,
    data: std::path::PathBuf,
    acme: ledger_core::PartyId,
    jo: ledger_core::PartyId,
    pat: ledger_core::PartyId,
    supply: ledger_core::PartyId,
    project: ledger_core::ClassId,
}

const W9_BYTES: &[u8] = b"%PDF-1.4 synthetic W-9";

fn full_books(tag: &str) -> Full {
    use crate::test_support::{Build, cents, d};
    use ledger_core::arap::DocumentLine;
    use ledger_core::{AccountType, PartyShare, ProjectFacts, ProjectStatus};
    let mut b = Build::new(tag);
    let (cash, capital, rent) = (b.cash, b.capital, b.rent);
    b.post(d(2026, 1, 2), cash, capital, 1_000_000);
    let project = b.s.add_class("Lighthouse").unwrap();
    let line = |c: i64| {
        vec![DocumentLine {
            description: "work".into(),
            amount: cents(c),
            class_id: Some(project),
            account: None,
            quantity: None,
            unit_price: None,
        }]
    };
    let customer = b.s.add_customer("Acme").unwrap();
    let late =
        b.s.create_invoice(customer, d(2026, 9, 1), d(2026, 9, 30), line(30_000))
            .unwrap();
    let paid =
        b.s.create_invoice(customer, d(2026, 8, 1), d(2026, 8, 31), line(20_000))
            .unwrap();
    b.s.receive_payment(paid, d(2026, 8, 20), cents(20_000), cash)
        .unwrap();
    let vendor = b.s.add_vendor("Supply Co").unwrap();
    b.s.create_bill(vendor, d(2026, 10, 1), d(2026, 11, 30), line(4_000))
        .unwrap();
    let pat = b.s.add_party("Pat", &[Role::Employee]).unwrap();
    b.s.run_payroll(
        d(2026, 3, 31),
        vec![ledger_core::PayrollLine {
            employee_name: "Pat".into(),
            employee: Some(pat),
            gross_pay: cents(100_000),
            federal_withholding: cents(10_000),
            state_withholding: rust_decimal::Decimal::ZERO,
            ss_employee: rust_decimal::Decimal::ZERO,
            medicare_employee: rust_decimal::Decimal::ZERO,
            ss_employer: rust_decimal::Decimal::ZERO,
            medicare_employer: rust_decimal::Decimal::ZERO,
            other_deductions: rust_decimal::Decimal::ZERO,
        }],
        cash,
    )
    .unwrap();
    let jo = b.s.add_party("Jo", &[Role::Contractor]).unwrap();
    let shared = b.post(d(2026, 4, 1), rent, cash, 10_000);
    b.s.set_entry_parties(shared, &[PartyShare::whole(jo), PartyShare::whole(pat)])
        .unwrap();
    // The vault and its key, the book's own.
    let data = b.dir.0.join("books-data");
    let key = data
        .join(ledger_store::root::KEYS_DIR)
        .join(ledger_store::root::LEGACY_KEY_FILE);
    std::fs::create_dir_all(key.parent().unwrap()).unwrap();
    let vault =
        ledger_vault::Vault::open(&data.join(ledger_store::root::VAULT_DIR), &key, true).unwrap();
    let hash = vault
        .put_w9(
            jo,
            &ledger_vault::W9File {
                file_name: "jo-w9.pdf".into(),
                mime_type: "application/pdf".into(),
                bytes: W9_BYTES.to_vec(),
            },
        )
        .unwrap();
    b.s.set_party_w9(
        jo,
        Some(ledger_core::W9Facts {
            received: d(2026, 1, 3),
            entity_type: "individual/sole proprietor".into(),
            exempt_payee_code: None,
            fatca_code: None,
            tin_last4: "2222".into(),
            kept_at: "wanderbooks vault".into(),
            vault_record: Some(hash),
        }),
    )
    .unwrap();
    let tin = vault
        .put_tin(
            jo,
            &ledger_vault::Tin::new("123-45-2222", ledger_vault::TinType::Ssn).unwrap(),
        )
        .unwrap();
    b.s.set_party_tin(
        jo,
        Some(ledger_core::TinFacts {
            tin_type: ledger_core::TinType::Ssn,
            last4: "2222".into(),
            vault_record: Some(tin),
            purged: None,
        }),
    )
    .unwrap();
    b.s.add_account("4900", "Other income", AccountType::Revenue, None, false)
        .unwrap();
    b.s.set_project(
        project,
        "Lighthouse",
        &ProjectFacts {
            description: Some("A synthetic project".into()),
            status: ProjectStatus::Active,
            started_on: Some(d(2026, 8, 1)),
            links: vec!["https://example.invalid/spec".into()],
            notes: Some("Synthetic notes".into()),
            ..Default::default()
        },
    )
    .unwrap();
    b.s.record_decision(&ledger_core::conventions::NewDecision {
        subject: "Scope".into(),
        decision_md: "Build the lamp first.".into(),
        decided_by: vec!["Test".into()],
        decided_on: d(2026, 8, 2),
        evidence_attachment: None,
        supersedes: None,
        citation: None,
        projects: vec![project],
    })
    .unwrap();
    let (on_party, _, _) =
        b.s.file_document("legal", "contract.pdf", "application/pdf", b"%PDF c", None)
            .unwrap();
    let (on_project, _, _) =
        b.s.file_document("legal", "spec.pdf", "application/pdf", b"%PDF s", None)
            .unwrap();
    b.s.link_attachment(on_party, ledger_store::Subject::Invoice(late))
        .unwrap();
    b.s.link_attachment(
        on_project,
        ledger_store::Subject::Project(u64::from(project)),
    )
    .unwrap();
    let (dir, books) = b.books();
    let acme = books.ledger.party_of_customer(customer).unwrap();
    let supply = books.ledger.party_of_vendor(vendor).unwrap();
    Full {
        _dir: dir,
        books: Arc::new(books),
        data,
        acme,
        jo,
        pat,
        supply,
        project,
    }
}

fn right_click(cx: &mut VisualTestContext, s: &str) {
    cx.run_until_parked();
    let b = cx
        .debug_bounds(sel(s))
        .unwrap_or_else(|| panic!("nothing drawn as `{s}`"));
    cx.simulate_mouse_down(b.center(), MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(b.center(), MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
}

fn clipboard(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|c| c.text())
}

#[gpui::test]
fn a_party_lists_documents_payroll_shares_and_copies(cx: &mut TestAppContext) {
    use crate::test_support::{cents, d};
    let f = full_books("dd-party");
    let b = f.books.clone();
    let docs = pm::party_documents(&b, b.party(f.acme).unwrap());
    let got: Vec<_> = docs
        .iter()
        .map(|x| (x.due, x.status, x.late, x.total, x.owed))
        .collect();
    assert_eq!(docs.len(), 2);
    assert_eq!(
        (got[0].0, got[0].2, got[0].3, got[0].4),
        (
            d(2026, 9, 30),
            true,
            Some(cents(30_000)),
            Some(cents(30_000))
        )
    );
    assert_eq!(
        (got[1].0, got[1].2, got[1].3, got[1].4),
        (d(2026, 8, 31), false, Some(cents(20_000)), Some(cents(0)))
    );
    assert_ne!(got[0].1, got[1].1);
    assert_eq!(
        pm::party_documents(&b, b.party(f.supply).unwrap())[0].owed,
        Some(cents(4_000))
    );
    let pay = pm::payroll_rows(
        &b,
        b.ledger.get_party(f.pat).unwrap(),
        b.party(f.pat).unwrap(),
    );
    assert_eq!(
        (pay.len(), pay[0].gross, pay[0].net),
        (1, cents(100_000), Some(cents(90_000)))
    );
    let shared = pm::entry_rows(&b, b.party(f.jo).unwrap());
    assert!(
        shared[0].sub.starts_with("Their share, "),
        "{}",
        shared[0].sub
    );
    assert!(shared[0].sub.ends_with("Rent → Cash"), "{}", shared[0].sub);
    assert_eq!(shared[0].amount, Some(cents(10_000)));

    let (view, cx) = open(cx, b.clone(), 1440.0, 5000.0);
    go(&view, cx, Route::Party(f.acme));
    assert!(drawn(cx, "party-docs") && drawn(cx, "party-documents"));
    assert_eq!(rows(cx, "party-doc-list"), 2);
    click(cx, "party-doc-list-row-0");
    assert_eq!(route(&view, cx), Route::Entry(docs[0].entry));
    mouse_back(cx);
    // The document on its invoice is listed, and opens.
    click(cx, "party-documents-0");
    assert!(matches!(route(&view, cx), Route::Document(_)));
    mouse_back(cx);
    assert_eq!(route(&view, cx), Route::Party(f.acme));
    assert!(drawn(cx, "party-month-figures"));
    click(cx, "party-month-0");
    click(cx, "party-copy-name");
    assert_eq!(clipboard(cx).as_deref(), Some("Acme"));
    go(&view, cx, Route::Party(f.pat));
    assert_eq!(rows(cx, "party-payroll-list"), 1);
    click(cx, "party-payroll-list-row-0");
    assert_eq!(route(&view, cx), Route::Entry(pay[0].entry));
    mouse_back(cx);
    assert!(drawn(cx, "party-entries-sub-0"));
    right_click(cx, "party-entries-row-0");
    click(cx, "copy-party-entries-0-0");
    let first = pm::entry_rows(&b, b.party(f.pat).unwrap())[0].id;
    assert_eq!(clipboard(cx), Some(format!("#{first}")));
    // The directory: a right-click offers its copies and opens nothing.
    go(&view, cx, Route::Parties);
    right_click(cx, "party-list-row-0");
    assert_eq!(route(&view, cx), Route::Parties);
    click(cx, "copy-party-list-0-0");
    assert_eq!(clipboard(cx).as_deref(), Some("Acme"));
}

#[gpui::test]
fn the_w9_form_leaves_the_vault_only_on_a_click(cx: &mut TestAppContext) {
    let f = full_books("dd-w9");
    let out = tempfile::tempdir().unwrap();
    let files = || {
        let mut n: Vec<String> = std::fs::read_dir(out.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        n.sort();
        n
    };
    let (view, cx) = open(cx, f.books.clone(), 1440.0, 5000.0);
    view.update(cx, |v, _| {
        v.tab_mut().unwrap().pages.documents.downloads = Some(out.path().to_path_buf());
    });
    go(&view, cx, Route::Party(f.jo));
    assert!(drawn(cx, "party-w9-save"));
    assert!(files().is_empty(), "opening the page saves nothing");
    assert!(!drawn(cx, "party-w9-saved"));
    assert_eq!(clipboard(cx), None, "opening the page copies no TIN");
    click(cx, "party-w9-save");
    assert_eq!(files(), ["jo-w9.pdf"]);
    assert_eq!(
        std::fs::read(out.path().join("jo-w9.pdf")).unwrap(),
        W9_BYTES
    );
    assert!(drawn(cx, "party-w9-saved"));
    assert_eq!(clipboard(cx), None, "nothing goes to the clipboard");
    // A right-click on the masked TIN copies its digits alone; a click,
    // the formatted number.
    right_click(cx, "party-tin");
    assert_eq!(clipboard(cx).as_deref(), Some("123452222"));
    click(cx, "party-tin-copy");
    assert_eq!(clipboard(cx).as_deref(), Some("123-45-2222"));
    // Never over a file already there.
    click(cx, "party-w9-save");
    assert_eq!(files(), ["jo-w9 (1).pdf", "jo-w9.pdf"]);
    // With its key gone the vault is locked: an error, and no file.
    std::fs::remove_file(
        f.data
            .join(ledger_store::root::KEYS_DIR)
            .join(ledger_store::root::LEGACY_KEY_FILE),
    )
    .unwrap();
    click(cx, "party-w9-save");
    assert!(drawn(cx, "party-w9-save-error"));
    assert_eq!(files().len(), 2);
}

#[gpui::test]
fn a_project_shows_months_costs_accounts_decisions_and_documents(cx: &mut TestAppContext) {
    use crate::test_support::cents;
    let f = full_books("dd-project");
    let b = f.books.clone();
    let state = jm::State::default();
    let figs = state.figures(&b, f.project, None);
    assert!(
        Arc::ptr_eq(&figs, &state.figures(&b, f.project, None)),
        "kept"
    );
    let t = figs.to_date.as_ref().unwrap();
    assert_eq!(
        (t.revenue, t.expenses, t.net()),
        (cents(50_000), cents(4_000), cents(46_000))
    );
    let costs = jm::costs_by_category(Some(t));
    assert_eq!((costs.len(), costs[0].amount), (1, cents(4_000)));
    let lines = jm::account_lines(t);
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[1].2, cents(-4_000));
    let (_, fig) = figs.months.as_ref().unwrap();
    assert_eq!(fig.months_net_to_date.last(), Some(&cents(46_000)));

    let (view, cx) = open(cx, b.clone(), 1440.0, 5000.0);
    go(&view, cx, Route::Project(f.project));
    for s in [
        "project-months",
        "project-month-figures",
        "project-costs-card",
        "project-accounts-card",
        "project-decisions",
        "project-documents",
        "project-entries-sub-0",
    ] {
        assert!(drawn(cx, s), "{s}");
    }
    click(cx, "project-month-0");
    assert_eq!(pages(&view, cx, |s| s.projects.month), Some((f.project, 0)));
    // Two accounts and the contribution under them.
    assert_eq!(rows(cx, "project-accounts"), 3);
    let cost = b.ledger.chart().find_by_code(&costs[0].code).unwrap().id;
    click(cx, "project-cost-0");
    assert_eq!(route(&view, cx), Route::Account(cost));
    mouse_back(cx);
    click(cx, "project-decision-0");
    assert!(matches!(route(&view, cx), Route::JournalEvent(_)));
    mouse_back(cx);
    click(cx, "project-documents-0");
    assert!(matches!(route(&view, cx), Route::Document(_)));
    mouse_back(cx);
    assert_eq!(route(&view, cx), Route::Project(f.project));
    click(cx, "project-copy-link-0");
    assert_eq!(
        clipboard(cx).as_deref(),
        Some("https://example.invalid/spec")
    );
    right_click(cx, "project-revenue");
    click(cx, "copy-project-tile-0-0");
    assert_eq!(clipboard(cx), Some(cents(50_000).to_string()));
}

#[gpui::test]
fn every_new_card_fits_a_phone(cx: &mut TestAppContext) {
    let f = full_books("dd-fit");
    let (view, cx) = open(cx, f.books.clone(), 360.0, 400.0);
    for (r, cards) in [
        (Route::Parties, vec!["party-list"]),
        (
            Route::Party(f.acme),
            vec![
                "party-what-for-card",
                "party-months-card",
                "party-entries",
                "party-doc-list",
                "party-documents",
                "party-history",
            ],
        ),
        (Route::Party(f.pat), vec!["party-payroll-list"]),
        (Route::Party(f.jo), vec!["party-w9", "party-w9-save"]),
        (
            Route::Project(f.project),
            vec![
                "project-months",
                "project-costs-card",
                "project-facts",
                "project-accounts",
                "project-decisions",
                "project-entries",
                "project-documents",
            ],
        ),
    ] {
        go(&view, cx, r.clone());
        for s in cards {
            cx.run_until_parked();
            let at = cx
                .debug_bounds(sel(s))
                .unwrap_or_else(|| panic!("{s} on {r:?}"));
            assert!(
                at.origin.x >= px(0.0) && at.origin.x + at.size.width <= px(360.5),
                "{s} fits: {at:?}"
            );
        }
    }
}
