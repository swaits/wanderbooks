//! Headless tests of the GPUI asset, invoice and bill pages over the
//! real demo books (plus a bill and an issued invoice), built in a temp
//! folder: never the live books. Each interaction is clicked as a person
//! would; each figure is checked against the ledger's own; PDFs go to a
//! folder of the test's own.

use super::app::WbApp;
use crate::books::Books;
use crate::data::{Source, load_once};
use crate::nav::{ReportKind, Route};
use crate::pages::accounts::RegisterRange;
use crate::pages::assets::MonthStatus;
use crate::pages::invoices::{Filter, items, route_of, totals, visible};
use crate::pages::reports::Range;
use gpui::{
    Entity, Modifiers, MouseButton, NavigationDirection, TestAppContext, VisualTestContext, px,
    size,
};
use ledger_core::kernel::Amount;
use ledger_core::{DocRef, DocumentLine};
use rust_decimal::Decimal;
use std::sync::Arc;

fn today() -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(2026, 3, 18).unwrap()
}

fn d(y: i32, m: u32, day: u32) -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

fn line(description: &str, cents: i64) -> DocumentLine {
    DocumentLine {
        description: description.into(),
        amount: Decimal::new(cents, 2),
        class_id: None,
        account: None,
        quantity: None,
        unit_price: None,
    }
}

/// The demo books, with a vendor's bill (2/10 net 30) and an invoice
/// issued with its PDF filed: the invoice's id.
fn books() -> (tempfile::TempDir, Arc<Books>, u64) {
    let dir = tempfile::tempdir().unwrap();
    crate::demo::build(dir.path(), today()).expect("the demo books build");
    let data = dir.path().join("books-data");
    let issued = {
        let mut s = ledger_store::Store::open(&data).unwrap();
        let vendor = s.add_vendor("Clay Co").unwrap();
        let bill = s
            .create_bill(
                vendor,
                d(2026, 3, 10),
                d(2026, 4, 9),
                vec![line("Glaze", 30_000)],
            )
            .unwrap();
        let _ = bill;
        let client = s.add_customer("Harbor Coffee").unwrap();
        let fields = ledger_core::arap::InvoiceFields {
            number: None,
            terms: Some(ledger_core::Terms::parse("Net 30").unwrap()),
            bill_to: None,
            seller: None,
            customer_ref: Some("PO-4471".into()),
            memo: None,
        };
        let lines = vec![line("Consulting", 50_000)];
        let preview = s
            .preview_invoice(
                client,
                d(2026, 3, 1),
                d(2026, 3, 31),
                lines.clone(),
                fields.clone(),
            )
            .unwrap();
        let fields = ledger_core::arap::InvoiceFields {
            number: preview.number.clone(),
            ..fields
        };
        let page = ledger_package::issued_invoice_document(
            s.ledger(),
            &ledger_core::settings::Company::default(),
            &preview.invoice,
        )
        .unwrap();
        let pdf = ledger_import::invoice_pdf(&page).unwrap();
        s.create_invoice_issued(client, d(2026, 3, 1), d(2026, 3, 31), lines, fields, pdf)
            .unwrap()
            .0
    };
    let src = Source {
        data_dir: data,
        today: Some(today()),
    };
    let books = load_once(&src).expect("the books load");
    (dir, Arc::new(books), issued)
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

fn right_click(cx: &mut VisualTestContext, s: &str) {
    cx.run_until_parked();
    let at = cx.debug_bounds(sel(s)).expect("drawn").center();
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
}

/// The mouse's Back button, over the top bar.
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

fn clipboard(cx: &mut VisualTestContext) -> String {
    cx.read_from_clipboard().and_then(|c| c.text()).unwrap()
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

/// Every row `filter` keeps is drawn, and no more.
fn rows_drawn(cx: &mut VisualTestContext, n: usize) {
    for i in 0..n {
        assert!(drawn(cx, &format!("doc-{i}")), "row {i} of {n}");
    }
    assert!(!drawn(cx, &format!("doc-{n}")), "only {n} rows");
}

#[gpui::test]
fn invoices_and_bills_filter_drill_down_copy_and_save(cx: &mut TestAppContext) {
    let (dir, b, issued) = books();
    // The numbers: the owed tile is the open documents' outstanding
    // amounts, added by hand.
    let all = items(&b, false);
    let mut owed = Decimal::ZERO;
    let mut open_n = 0;
    for it in &all {
        if let Ok(Some(s)) = &it.state
            && !s.outstanding.is_zero()
            && s.status != ledger_core::DocStatus::Void
        {
            owed = Amount::checked_add(owed, s.outstanding).unwrap();
            open_n += 1;
        }
    }
    let t = totals(&all);
    assert_eq!((t.owed, t.open_n), (owed, open_n));
    assert!(
        open_n > 0 && t.owed > Decimal::ZERO,
        "the demo has open invoices"
    );

    let (view, cx) = open(cx, b.clone(), 1440.0, 4000.0);
    click(cx, "nav-invoices");
    assert_eq!(route(&view, cx), Route::Receivables);
    assert!(drawn(cx, "invoices") && !drawn(cx, "unported"));
    for s in ["invoices-owed", "invoices-overdue", "invoices-ledger"] {
        assert!(drawn(cx, s), "{s}");
    }
    // Each filter shows what it keeps.
    for (f, label) in Filter::ALL {
        click(cx, &format!("filter-{}", label.to_lowercase()));
        assert_eq!(
            view.read_with(cx, |v, _| v.tab().unwrap().pages.invoices.filter),
            f
        );
        let n = visible(&all, f).len();
        if n == 0 {
            assert!(drawn(cx, "invoices-empty"), "{label} is empty");
        } else {
            rows_drawn(cx, n);
        }
    }
    // The overdue tile filters to the overdue; the owed tile to the open.
    click(cx, "invoices-overdue");
    assert_eq!(
        view.read_with(cx, |v, _| v.tab().unwrap().pages.invoices.filter),
        Filter::Overdue
    );
    click(cx, "invoices-owed");
    let open_rows = visible(&all, Filter::Open);
    // A row opens its document; mouse Back returns to the list.
    click(cx, "doc-0");
    assert_eq!(route(&view, cx), route_of(open_rows[0].doc));
    assert!(drawn(cx, "invoice") && drawn(cx, "invoice-timeline"));
    // The timeline opens its entry, and Back returns.
    let tl = b.ledger.doc_lines(open_rows[0].doc);
    click(cx, "timeline-0");
    assert_eq!(route(&view, cx), Route::Entry(tl[0].entry));
    mouse_back(cx);
    assert_eq!(route(&view, cx), route_of(open_rows[0].doc));
    mouse_back(cx);
    assert_eq!(route(&view, cx), Route::Receivables);

    // Money out: the bill.
    click(cx, "invoices-side-out");
    assert_eq!(route(&view, cx), Route::Payables);
    let bills = items(&b, true);
    assert_eq!(bills.len(), 1);
    assert_eq!(totals(&bills).owed, Decimal::new(30_000, 2));
    click(cx, "doc-0");
    let DocRef::Bill(bill) = bills[0].doc else {
        panic!("a bill")
    };
    assert_eq!(route(&view, cx), Route::Bill(bill));
    assert!(drawn(cx, "invoice") && !drawn(cx, "invoice-pdf-save"));
    click(cx, "invoice-back");
    assert_eq!(route(&view, cx), Route::Payables);
    click(cx, "invoices-side-in");
    assert_eq!(route(&view, cx), Route::Receivables);

    // The issued invoice: its details, copy, and both PDFs, saved in a
    // folder of this test's own.
    go(&view, cx, Route::Invoice(issued));
    assert!(drawn(cx, "invoice-details"));
    let name = crate::pages::invoices::head(&b.ledger, DocRef::Invoice(issued))
        .unwrap()
        .0;
    click(cx, "copy-doc-name");
    assert_eq!(clipboard(cx), name);
    click(cx, "doc-owed");
    assert_eq!(clipboard(cx), "$500.00");
    let dest = dir.path().join("saved");
    std::fs::create_dir_all(&dest).unwrap();
    view.update(cx, |v, _| {
        v.tab_mut().unwrap().pages.invoices.dest = Some(dest.clone())
    });
    click(cx, "invoice-pdf-save");
    assert!(drawn(cx, "invoice-pdf-status"));
    let said = view.read_with(cx, |v, _| v.tab().unwrap().pages.invoices.said.clone());
    let fresh = std::path::PathBuf::from(said.unwrap().expect("saved"));
    assert!(fresh.starts_with(&dest));
    assert!(std::fs::read(&fresh).unwrap().starts_with(b"%PDF"));
    click(cx, "invoice-issued-save");
    let said = view.read_with(cx, |v, _| v.tab().unwrap().pages.invoices.said.clone());
    let copy = std::path::PathBuf::from(said.unwrap().expect("saved"));
    let filed = crate::pages::invoices::issued_copy(&b, issued).unwrap();
    assert_eq!(
        std::fs::read(&copy).unwrap(),
        b.attachment_bytes(filed).unwrap(),
        "the very bytes the customer got"
    );
    // The entry link.
    let entry = b.ledger.get_invoice(issued).unwrap().entry_id;
    click(cx, "invoice-entry");
    assert_eq!(route(&view, cx), Route::Entry(entry));
    mouse_back(cx);
    assert_eq!(route(&view, cx), Route::Invoice(issued));
    // A missing document says so.
    go(&view, cx, Route::Bill(9999));
    assert!(drawn(cx, "invoice-missing"));
}

#[gpui::test]
fn the_asset_register_and_one_asset_drill_down_and_copy(cx: &mut TestAppContext) {
    let (_dir, b, _) = books();
    let r = b.asset_register(today()).unwrap();
    assert_eq!(r.rows.len(), 1, "the demo's one asset");
    let x = &r.rows[0];
    // Book value is cost less the depreciation posted.
    assert_eq!(
        r.total_book_value,
        Amount::checked_sub(r.total_cost, r.total_accumulated_posted).unwrap()
    );
    let (view, cx) = open(cx, b.clone(), 1440.0, 6000.0);
    click(cx, "nav-assets");
    assert_eq!(route(&view, cx), Route::Assets);
    assert!(drawn(cx, "assets") && !drawn(cx, "unported"));
    for s in [
        "assets-cost",
        "assets-posted",
        "assets-book-value",
        "assets-tax-basis",
        "assets-recon",
        "assets-notice-0",
    ] {
        assert!(drawn(cx, s), "{s}");
    }
    // A tile copies its exact figure.
    click(cx, "assets-book-value");
    assert_eq!(clipboard(cx), r.total_book_value.to_string());
    // A row's copy menu, on a right-click.
    right_click(cx, "asset-row-0");
    assert!(drawn(cx, "asset-row-menu-0"));
    click(cx, "copy-asset-row-0-0");
    assert_eq!(clipboard(cx), "JS-0001");
    click(cx, "copy-asset-row-0-2");
    assert_eq!(clipboard(cx), x.book_value.to_string());
    // The register's accounts open on their default dates.
    let a = b.ledger.get_asset(x.asset_id).unwrap();
    view.update(cx, |v, _| {
        v.tab_mut().unwrap().pages.account_range = RegisterRange::Dates(d(2026, 1, 1), today())
    });
    click(cx, &format!("recon-account-{}", a.cost_account));
    assert_eq!(route(&view, cx), Route::Account(a.cost_account));
    assert_eq!(
        view.read_with(cx, |v, _| v.tab().unwrap().pages.account_range),
        RegisterRange::Default
    );
    mouse_back(cx);
    assert_eq!(route(&view, cx), Route::Assets);
    // As a report: the same register on Reports, through the date.
    click(cx, "assets-as-report");
    assert_eq!(
        route(&view, cx),
        Route::Reports(ReportKind::FixedAssetRegister)
    );
    let Range::Custom(_, to) = view.read_with(cx, |v, _| v.tab().unwrap().pages.report_range)
    else {
        panic!("a custom range")
    };
    assert_eq!(to, today());
    mouse_back(cx);
    // Another date: the register as of then; Today goes back.
    click(cx, "assets-date");
    assert!(view.read_with(cx, |v, _| v.tab().unwrap().pages.assets.field.is_some()));
    view.update(cx, |v, _| {
        v.tab_mut().unwrap().pages.assets.as_of = Some(d(2025, 12, 31))
    });
    click(cx, "assets-date-done");
    assert!(drawn(cx, "assets-today"));
    click(cx, "assets-today");
    assert_eq!(
        view.read_with(cx, |v, _| v.tab().unwrap().pages.assets.as_of),
        None
    );
    // The row opens the asset.
    click(cx, "asset-row-0");
    assert_eq!(route(&view, cx), Route::Asset(x.asset_id));
    for s in [
        "asset-identity",
        "asset-cost-card",
        "asset-tax",
        "asset-schedule",
        "asset-entries",
        "asset-documents",
        "asset-history-card",
    ] {
        assert!(drawn(cx, s), "{s}");
    }
    click(cx, "copy-asset-tag");
    assert_eq!(clipboard(cx), "JS-0001");
    // A posted month opens its depreciation entry; Back returns.
    let lines = crate::pages::assets::schedule(&b, x.asset_id).unwrap();
    let (k, e) = lines
        .iter()
        .enumerate()
        .find_map(|(k, (_, s))| match s {
            MonthStatus::Posted(e) => Some((k, *e)),
            _ => None,
        })
        .expect("the demo posts depreciation");
    click(cx, &format!("month-{k}"));
    assert_eq!(route(&view, cx), Route::Entry(e));
    mouse_back(cx);
    assert_eq!(route(&view, cx), Route::Asset(x.asset_id));
    right_click(cx, &format!("month-{k}"));
    click(cx, &format!("copy-month-{k}-0"));
    assert_eq!(clipboard(cx), lines[k].0.amount.to_string());
    // An entry, an account, and back to the register.
    click(cx, "asset-entry-0");
    assert!(matches!(route(&view, cx), Route::Entry(_)));
    mouse_back(cx);
    click(cx, "asset-account-2");
    assert_eq!(route(&view, cx), Route::Account(a.expense_account));
    mouse_back(cx);
    click(cx, "asset-history-0");
    assert!(matches!(route(&view, cx), Route::JournalEvent(_)));
    mouse_back(cx);
    click(cx, "asset-back");
    assert_eq!(route(&view, cx), Route::Assets);
    go(&view, cx, Route::Asset(9999));
    assert!(drawn(cx, "asset-missing"));
}

#[gpui::test]
fn every_page_draws_from_phone_to_desktop(cx: &mut TestAppContext) {
    let (_dir, b, issued) = books();
    let asset = b.asset_register(today()).unwrap().rows[0].asset_id;
    let (view, cx) = open(cx, b.clone(), 360.0, 400.0);
    for (w, h) in [(360.0, 400.0), (1440.0, 920.0)] {
        cx.simulate_resize(size(px(w), px(h)));
        for (r, s) in [
            (Route::Assets, "assets"),
            (Route::Asset(asset), "asset"),
            (Route::Receivables, "invoices"),
            (Route::Payables, "invoices"),
            (Route::Invoice(issued), "invoice"),
        ] {
            go(&view, cx, r.clone());
            assert!(drawn(cx, s) && !drawn(cx, "unported"), "{r:?} at {w}");
        }
    }
}
