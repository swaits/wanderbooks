//! Headless tests of the GPUI Transactions, Entry and Journal pages over
//! the real demo books, built in a temp folder (never the live books).
//! Each interaction is clicked or typed as a person would; each number is
//! checked against the accounting of the public `Books`.

use super::app::WbApp;
use crate::books::Books;
use crate::data::{Source, load_once};
use crate::nav::Route;
use crate::pages::transactions::{self as model, Cash, Filter};
use crate::test_support::{Build, d};
use gpui::{
    Entity, Modifiers, MouseButton, NavigationDirection, TestAppContext, VisualTestContext, px,
    size,
};
use ledger_core::EntryStatus;
use ledger_store::Subject;
use rust_decimal::Decimal;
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
    (dir, Arc::new(load_once(&src).expect("the demo books load")))
}

fn sel(s: &str) -> &'static str {
    Box::leak(s.to_string().into_boxed_str())
}

fn drawn(cx: &mut VisualTestContext, s: &str) -> bool {
    cx.run_until_parked();
    cx.debug_bounds(sel(s)).is_some()
}

/// Scroll the page (with the wheel, as a person would) until `s` is in
/// the window, and give its bounds.
fn into_view(cx: &mut VisualTestContext, s: &str) -> gpui::Bounds<gpui::Pixels> {
    cx.run_until_parked();
    let win = cx.debug_bounds("app-root").expect("the window").size;
    let h = win.height;
    for _ in 0..400 {
        let b = cx
            .debug_bounds(sel(s))
            .unwrap_or_else(|| panic!("nothing drawn as `{s}`"));
        let y = b.center().y;
        if y > px(80.0) && y < h - px(10.0) {
            return b;
        }
        let at = gpui::point(win.width * 0.6, h / 2.0);
        let dy = if y >= h - px(10.0) {
            -px(300.0)
        } else {
            px(300.0)
        };
        cx.simulate_event(gpui::ScrollEvent {
            position: at,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), dy)),
            ..Default::default()
        });
        cx.run_until_parked();
    }
    panic!("`{s}` never scrolled into view");
}

fn click(cx: &mut VisualTestContext, s: &str) {
    let b = into_view(cx, s);
    cx.simulate_click(b.center(), Modifiers::none());
    cx.run_until_parked();
}

fn right_click(cx: &mut VisualTestContext, s: &str) {
    let at = into_view(cx, s).center();
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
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

fn open(
    cx: &mut TestAppContext,
    books: Arc<Books>,
    w: f32,
    h: f32,
) -> (Entity<WbApp>, &mut VisualTestContext) {
    cx.update(super::bind_keys);
    let (view, cx) = cx.add_window_view(move |_, cx| WbApp::with_books(vec![books], cx));
    cx.simulate_resize(size(px(w), px(h)));
    cx.run_until_parked();
    (view, cx)
}

/// The rows the list should show for a filter, query and account.
fn expected(b: &Books, filter: Filter, query: &str, account: Option<u64>) -> Vec<u64> {
    let st = model::State {
        query: query.into(),
        filter,
        account,
    };
    model::rows(b, &st)
        .into_iter()
        .take(super::transactions::PAGE)
        .map(|e| e.id)
        .collect()
}

/// Exactly the entries `want` are drawn as rows (every entry checked).
#[track_caller]
fn rows_are(cx: &mut VisualTestContext, b: &Books, want: &[u64]) {
    for e in &b.entries {
        assert_eq!(
            drawn(cx, &format!("txn-row-{}", e.id)),
            want.contains(&e.id),
            "entry #{} {}",
            e.id,
            e.description
        );
    }
}

#[gpui::test]
fn transactions_numbers_filters_search_copy_and_drilldowns(cx: &mut TestAppContext) {
    let (_dir, b) = demo_books();
    // The numbers: every entry's debits equal its credits (exactly) and
    // its amount; a row's amount is its cash effect, signed.
    for e in &b.entries {
        let entry = b.ledger.get_entry(e.id).unwrap();
        let (dr, cr) = crate::pages::entry::line_totals(entry);
        assert_eq!(dr, cr, "#{} balances", e.id);
        assert_eq!(dr, e.amount, "#{} amount is its debits", e.id);
        let (text, look) = model::amount_text(e);
        match e.cash_effect {
            Some(c) if c > Decimal::ZERO => {
                assert_eq!(
                    (text, look),
                    (format!("+{}", crate::fmt::money(c)), Cash::In)
                )
            }
            Some(c) if c < Decimal::ZERO => {
                assert_eq!((text, look), (crate::fmt::money(c), Cash::Out))
            }
            _ => assert_eq!(look, Cash::None),
        }
    }
    assert!(b.entries.len() > 10, "the demo has entries");

    // Tall, so a long entry's every link is on screen to click.
    let (view, cx) = open(cx, b.clone(), 1440.0, 3600.0);
    click(cx, "nav-transactions");
    assert_eq!(route(&view, cx), Route::Transactions);
    assert!(drawn(cx, "transactions") && !drawn(cx, "unported"));
    let all = expected(&b, Filter::All, "", None);
    rows_are(cx, &b, &all);
    if b.entries.len() > super::transactions::PAGE {
        click(cx, "transactions-more");
        assert!(drawn(
            cx,
            &format!("txn-row-{}", b.entries.last().unwrap().id)
        ));
    }

    // The filters: each shows exactly its entries.
    for (i, (f, _)) in model::FILTERS.into_iter().enumerate() {
        click(cx, &format!("txn-filter-{i}"));
        let want = expected(&b, f, "", None);
        if want.is_empty() {
            assert!(drawn(cx, "transactions-none"), "{f:?}");
        }
        rows_are(cx, &b, &want);
    }
    click(cx, "txn-filter-0");

    // Search, typed: every word must match.
    let word = b.entries[0]
        .description
        .split_whitespace()
        .next()
        .unwrap()
        .to_lowercase();
    click(cx, "transactions-search");
    cx.simulate_input(&word);
    cx.run_until_parked();
    let want = expected(&b, Filter::All, &word, None);
    assert!(!want.is_empty() && want.len() < b.entries.len(), "{word}");
    rows_are(cx, &b, &want);
    cx.simulate_input(" zzqx-nothing");
    assert!(drawn(cx, "transactions-none"));
    for _ in 0..(" zzqx-nothing".len() + word.len()) {
        cx.simulate_keystrokes("backspace");
    }
    cx.run_until_parked();
    rows_are(cx, &b, &all);

    // Copy: a row's menu copies its number and its amount as plain digits.
    let e = b
        .entries
        .iter()
        .take(10)
        .find(|e| e.cash_effect.is_some_and(|c| !c.is_zero()))
        .unwrap();
    right_click(cx, &format!("txn-row-{}", e.id));
    assert!(drawn(cx, &format!("txn-menu-{}", e.id)));
    let items = model::copy_items(e);
    assert_eq!(items[1].0, "Copy cash effect");
    for (i, (_, text)) in items.iter().enumerate() {
        click(cx, &format!("copy-txn-{}-{i}", e.id));
        assert_eq!(
            &cx.read_from_clipboard().and_then(|c| c.text()).unwrap(),
            text
        );
    }
    assert_eq!(items[2].1, format!("#{}", e.id));

    // A row opens its entry beside the list, its lines and totals.
    click(cx, &format!("txn-row-{}", e.id));
    assert_eq!(route(&view, cx), Route::Entry(e.id));
    for s in [
        "transactions-split",
        "transactions",
        "entry",
        "entry-lines",
        "entry-totals",
        "entry-history",
    ] {
        assert!(drawn(cx, s), "{s}");
    }
    let entry = b.ledger.get_entry(e.id).unwrap();
    for i in 0..entry.lines().len() {
        assert!(drawn(cx, &format!("entry-line-{i}")));
    }
    click(cx, &format!("copy-entry-{}-amount", e.id));
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).unwrap(),
        crate::fmt::plain(&crate::fmt::dollars_or(e.amount)).unwrap()
    );
    // Its account link, then mouse Back to the entry.
    click(cx, "entry-line-0-account");
    assert_eq!(route(&view, cx), Route::Account(entry.lines()[0].account));
    mouse_back(cx);
    assert_eq!(route(&view, cx), Route::Entry(e.id));
    // Its history opens the journal line, and Back returns.
    let seq = b.journal[e.events[0]].seq;
    click(cx, &format!("entry-event-{seq}"));
    assert_eq!(route(&view, cx), Route::JournalEvent(seq));
    assert!(drawn(cx, "journal-event"));
    mouse_back(cx);
    assert_eq!(route(&view, cx), Route::Entry(e.id));
    // A party, an attachment, a reversal: each link goes where it says.
    {
        let pe = b
            .entries
            .iter()
            .find(|e| !e.parties.is_empty())
            .expect("an entry with a party");
        go(&view, cx, Route::Entry(pe.id));
        let pid = pe.parties[0].id;
        click(cx, &format!("entry-party-{pid}"));
        assert_eq!(route(&view, cx), Route::Party(pid));
        mouse_back(cx);
    }
    {
        let (ae, a) = b
            .entries
            .iter()
            .find_map(|e| {
                crate::pages::entry::attachments_of(&b, e.id)
                    .first()
                    .map(|a| (e.id, a.id))
            })
            .expect("an entry with a receipt");
        go(&view, cx, Route::Entry(ae));
        click(cx, &format!("entry-file-{a}-open"));
        assert_eq!(route(&view, cx), Route::Document(a));
        mouse_back(cx);
        assert_eq!(route(&view, cx), Route::Entry(ae));
    }
    // The demo has no reversal; when books do, its link opens it.
    if let Some(re) = b.entries.iter().find(|e| e.reversal_of.is_some()) {
        go(&view, cx, Route::Entry(re.id));
        click(cx, "entry-reverses");
        assert_eq!(route(&view, cx), Route::Entry(re.reversal_of.unwrap()));
        assert!(drawn(cx, "entry-reversed-by"));
    }
    // Close goes back to the list.
    click(cx, "entry-close");
    assert_eq!(route(&view, cx), Route::Transactions);
    assert!(!drawn(cx, "entry"));
    // A draft says it's in no report.
    if let Some(dr) = b.entries.iter().find(|e| e.status == EntryStatus::Draft) {
        go(&view, cx, Route::Entry(dr.id));
        assert!(drawn(cx, "entry"));
    }
    go(&view, cx, Route::Entry(9_999_999));
    assert!(drawn(cx, "no-entry"));
}

#[gpui::test]
fn find_in_transactions_filters_by_the_registers_account(cx: &mut TestAppContext) {
    let (_dir, b) = demo_books();
    let a = b.entries[0].accounts[0];
    let (view, cx) = open(cx, b.clone(), 1440.0, 920.0);
    go(&view, cx, Route::Account(a));
    click(cx, "find-in-transactions");
    assert_eq!(route(&view, cx), Route::Transactions);
    assert!(drawn(cx, "txn-account-filter"));
    let want = expected(&b, Filter::All, "", Some(a));
    assert!(!want.is_empty() && want.len() < b.entries.len().min(super::transactions::PAGE));
    rows_are(cx, &b, &want);
    mouse_back(cx);
    assert_eq!(route(&view, cx), Route::Account(a));
    go(&view, cx, Route::Transactions);
    click(cx, "txn-account-filter");
    assert!(!drawn(cx, "txn-account-filter"));
    rows_are(cx, &b, &expected(&b, Filter::All, "", None));
}

#[gpui::test]
fn the_journal_lists_filters_and_opens_every_event(cx: &mut TestAppContext) {
    let (_dir, b) = demo_books();
    let (view, cx) = open(cx, b.clone(), 1440.0, 920.0);
    click(cx, "nav-journal");
    assert_eq!(route(&view, cx), Route::Journal);
    assert!(drawn(cx, "journal") && !drawn(cx, "unported"));
    let shown = |b: &Books, q: &str, hide: bool| -> Vec<u64> {
        crate::pages::journal::rows(b, q, hide)
            .into_iter()
            .take(super::journal::PAGE)
            .map(|(l, _)| l.seq)
            .collect()
    };
    let check = |cx: &mut VisualTestContext, want: &[u64]| {
        for (l, _) in &b.history {
            assert_eq!(
                drawn(cx, &format!("journal-row-{}", l.seq)),
                want.contains(&l.seq),
                "event {}",
                l.seq
            );
        }
    };
    let all = shown(&b, "", false);
    assert_eq!(all[0], b.history.len() as u64, "newest first");
    check(cx, &all);
    click(cx, "journal-hide-steps");
    let fewer = shown(&b, "", true);
    assert!(crate::pages::journal::rows(&b, "", true).len() < b.history.len());
    check(cx, &fewer);
    click(cx, "journal-hide-steps");
    if b.history.len() > super::journal::PAGE {
        click(cx, "journal-more");
        let deepest = b.history.len().saturating_sub(2 * super::journal::PAGE) + 1;
        assert!(drawn(cx, &format!("journal-row-{deepest}")));
        assert!(!drawn(cx, &format!("journal-row-{}", deepest - 1)) || deepest == 1);
    }
    click(cx, "journal-search");
    cx.simulate_input("posted");
    cx.run_until_parked();
    let posted = shown(&b, "posted", false);
    assert!(!posted.is_empty() && posted.len() < b.history.len());
    check(cx, &posted);
    // An event opens beside the list, with its hash and payload; its
    // link opens the entry; mouse Back returns.
    let seq = posted[0];
    click(cx, &format!("journal-row-{seq}"));
    assert_eq!(route(&view, cx), Route::JournalEvent(seq));
    for s in ["journal-split", "journal-event", "journal-payload"] {
        assert!(drawn(cx, s), "{s}");
    }
    let line = &b.history[seq as usize - 1].0;
    click(cx, &format!("copy-event-{seq}-hash"));
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).unwrap(),
        crate::pages::journal::own_hash(line)
    );
    // The chain: the next event's "previous" is this one's hash.
    if let Some((next, _)) = b.history.get(seq as usize) {
        assert_eq!(next.prev, crate::pages::journal::own_hash(line));
    }
    click(cx, "journal-open-0");
    assert!(matches!(route(&view, cx), Route::Entry(_)));
    mouse_back(cx);
    assert_eq!(route(&view, cx), Route::JournalEvent(seq));
    click(cx, "journal-event-close");
    assert_eq!(route(&view, cx), Route::Journal);
    go(&view, cx, Route::JournalEvent(0));
    assert!(drawn(cx, "no-event"));
}

/// At the smallest window, an open entry or event takes the page alone
/// and Close returns to its list.
#[gpui::test]
fn the_pages_fit_the_smallest_window(cx: &mut TestAppContext) {
    let (_dir, b) = demo_books();
    let (view, cx) = open(cx, b.clone(), 360.0, 400.0);
    go(&view, cx, Route::Transactions);
    assert!(drawn(cx, "transactions") && drawn(cx, "transactions-search"));
    let id = b.entries[0].id;
    click(cx, &format!("txn-row-{id}"));
    assert_eq!(route(&view, cx), Route::Entry(id));
    assert!(drawn(cx, "entry") && !drawn(cx, "transactions-split"));
    let w = cx.debug_bounds("entry").unwrap().size.width;
    assert!(w <= px(360.0), "{w:?}");
    click(cx, "entry-close");
    assert_eq!(route(&view, cx), Route::Transactions);
    go(&view, cx, Route::Journal);
    let seq = b.history.len() as u64;
    click(cx, &format!("journal-row-{seq}"));
    assert!(drawn(cx, "journal-event") && !drawn(cx, "journal-split"));
    mouse_back(cx);
    assert_eq!(route(&view, cx), Route::Journal);
}

/// Pump until the tab's renders are done (they run on real threads).
fn settle(view: &Entity<WbApp>, cx: &mut VisualTestContext) {
    for _ in 0..600 {
        view.update(cx, |v, cx| v.pump(cx));
        cx.run_until_parked();
        if !view.read_with(cx, |v, _| v.tab().unwrap().pages.receipts.busy()) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("renders never finished");
}

fn blob(root: &std::path::Path, sha: &str) -> Option<std::path::PathBuf> {
    for e in std::fs::read_dir(root).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Some(f) = blob(&p, sha) {
                return Some(f);
            }
        } else if p
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with(sha))
        {
            return Some(p);
        }
    }
    None
}

struct Receipted {
    _dir: crate::test_support::TempDir,
    books: Arc<Books>,
    entry: u64,
    reversal: u64,
    cash: u64,
    /// Linked to the cash account too.
    picture: u64,
    notes: u64,
    pdf: u64,
    broken: u64,
    withdrawn: u64,
    picture_sha: String,
}

/// One reversed entry with a picture, Markdown, a PDF, a damaged file and
/// a withdrawn one filed on it.
fn receipted() -> Receipted {
    let mut b = Build::new("gpui-entry-receipts");
    let (cash, capital) = (b.cash, b.capital);
    let entry = b.draft("Seed", d(2026, 1, 2), cash, capital, 100_000);
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        900,
        600,
        image::Rgba([200, 30, 30, 255]),
    ))
    .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
    .unwrap();
    let pdf_bytes = crate::demo::receipt_pdf("Test receipt", &["Amount paid".into()]);
    let mut file = |name: &str, mime: &str, bytes: &[u8]| {
        let (id, sha, _) =
            b.s.attach_receipt(Some(entry), name, mime, bytes, None)
                .unwrap();
        (id, sha)
    };
    let (picture, picture_sha) = file("a.png", "image/png", &png);
    let (notes, _) = file("n.md", "text/markdown", b"# Note\n\nPaid **in full**.\n");
    let (pdf, _) = file("r.pdf", "application/pdf", &pdf_bytes);
    let (broken, broken_sha) = file("x.pdf", "application/pdf", b"%PDF tampered");
    let (withdrawn, _) = file("w.txt", "text/plain", b"the wrong slip");
    b.s.link_attachment(picture, Subject::Account(cash))
        .unwrap();
    b.s.post_entry(entry).unwrap();
    let reversal = b.s.reverse_entry(entry, d(2026, 1, 3), "Undo").unwrap();
    let (dir, mut books) = b.books();
    // The store no longer withdraws a filed receipt; books from before it
    // held that rule can, and the entry still shows the file, marked.
    let w = books
        .attachments
        .iter_mut()
        .find(|a| a.id == withdrawn)
        .unwrap();
    w.withdrawn_at = Some("2026-01-04T00:00:00Z".into());
    w.withdrawn_reason = Some("Wrong slip".into());
    let at = blob(&books.blob_root(), &broken_sha).expect("the blob on disk");
    std::fs::write(at, b"not what was filed").unwrap();
    Receipted {
        _dir: dir,
        books: Arc::new(books),
        entry,
        reversal,
        cash,
        picture,
        notes,
        pdf,
        broken,
        withdrawn,
        picture_sha,
    }
}

/// Every kind of receipt is drawn on its entry, at phone and desktop
/// widths; its links and copies work; mouse Back returns; a file damaged
/// after it was shown is refused after a reload.
#[gpui::test]
fn an_entry_previews_its_receipts(cx: &mut TestAppContext) {
    let f = receipted();
    let (view, cx) = open(cx, f.books.clone(), 1440.0, 920.0);
    go(&view, cx, Route::Entry(f.entry));
    settle(&view, cx);
    for (w, h) in [(360.0, 400.0), (1440.0, 920.0)] {
        cx.simulate_resize(size(px(w), px(h)));
        for s in [
            format!("entry-file-{}-pages", f.picture),
            format!("entry-file-{}-text", f.notes),
            format!("entry-file-{}-pages", f.pdf),
            format!("entry-file-{}-error", f.broken),
            format!("entry-file-{}-text", f.withdrawn),
        ] {
            assert!(drawn(cx, &s), "{s} at {w}");
            let b = cx.debug_bounds(sel(&s)).unwrap();
            assert!(
                b.origin.x >= px(0.0) && b.origin.x + b.size.width <= px(w) + px(0.5),
                "{s} fits {w}: {b:?}"
            );
        }
        assert!(!drawn(cx, &format!("entry-file-{}-pages", f.broken)));
    }
    // The number and the amount copy.
    click(cx, &format!("copy-entry-{}-number", f.entry));
    let got = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
    assert_eq!(got, format!("#{}", f.entry));
    click(cx, &format!("copy-entry-{}-amount", f.entry));
    let got = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
    assert_eq!(got.replace(',', ""), "1000.00");
    // What else the picture is linked to opens; mouse Back returns.
    click(cx, &format!("entry-file-{}-link-0", f.picture));
    assert_eq!(route(&view, cx), Route::Account(f.cash));
    mouse_back(cx);
    assert_eq!(route(&view, cx), Route::Entry(f.entry));
    // Reversal links, both directions.
    click(cx, "entry-reversed-by");
    assert_eq!(route(&view, cx), Route::Entry(f.reversal));
    click(cx, "entry-reverses");
    assert_eq!(route(&view, cx), Route::Entry(f.entry));
    mouse_back(cx);
    assert_eq!(route(&view, cx), Route::Entry(f.reversal));
    mouse_back(cx);
    assert_eq!(route(&view, cx), Route::Entry(f.entry));
    // Damaged after it was shown: a reload refuses it.
    settle(&view, cx);
    let at = blob(&f.books.blob_root(), &f.picture_sha).unwrap();
    std::fs::write(at, b"damaged after preview").unwrap();
    view.update(cx, |app, _| app.tab_mut().unwrap().reload(Arc::new(|| {})));
    for _ in 0..500 {
        view.update(cx, |v, cx| v.pump(cx));
        cx.run_until_parked();
        if view.read_with(cx, |v, _| v.tab().unwrap().updates > 0) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    settle(&view, cx);
    assert!(drawn(cx, &format!("entry-file-{}-error", f.picture)));
    assert!(!drawn(cx, &format!("entry-file-{}-pages", f.picture)));
}

/// The account, reconciliation and asset pages show the shared documents
/// card: each file opens, its other subjects open, mouse Back returns.
#[gpui::test]
fn subject_pages_share_the_documents_card(cx: &mut TestAppContext) {
    let (dir, b) = demo_books();
    let asset = b.asset_register(today()).unwrap().rows[0].asset_id;
    let account = b.entries[0].accounts[0];
    let rec = b
        .reconciliation(1)
        .map(|r| r.id)
        .expect("the demo reconciles");
    drop(b);
    let mut s = ledger_store::Store::open(&dir.path().join("books-data")).unwrap();
    let (doc, _, _) = s
        .file_document("accounting", "all.txt", "text/plain", b"evidence", None)
        .unwrap();
    for subject in [
        Subject::Account(account),
        Subject::Reconciliation(rec),
        Subject::Asset(asset),
    ] {
        s.link_attachment(doc, subject).unwrap();
    }
    drop(s);
    let src = Source {
        data_dir: dir.path().join("books-data"),
        today: Some(today()),
    };
    let b = Arc::new(load_once(&src).unwrap());
    let (view, cx) = open(cx, b.clone(), 1440.0, 920.0);
    for (page, subjects, here, card) in [
        (
            Route::Account(account),
            vec![Subject::Account(account)],
            Subject::Account(account),
            "account-documents",
        ),
        (
            Route::Reconciliation(rec),
            vec![Subject::Reconciliation(rec)],
            Subject::Reconciliation(rec),
            "reconciliation-documents",
        ),
        (
            Route::Asset(asset),
            std::iter::once(Subject::Asset(asset))
                .chain(
                    b.asset_trail(asset)
                        .entries()
                        .iter()
                        .map(|e| Subject::Entry(*e)),
                )
                .collect(),
            Subject::Asset(asset),
            "asset-documents",
        ),
    ] {
        go(&view, cx, page.clone());
        let docs = b.documents_for(&subjects);
        let i = docs.iter().position(|a| a.id == doc).expect(card);
        click(cx, &format!("{card}-{i}"));
        assert_eq!(route(&view, cx), Route::Document(doc), "{card}");
        mouse_back(cx);
        assert_eq!(route(&view, cx), page, "{card}");
        // Its first other subject, as a chip.
        let other = b.links_of(doc).iter().copied().find(|s| *s != here);
        let to = other.and_then(|s| b.subject_route(s)).expect(card);
        click(cx, &format!("{card}-{i}-also-0"));
        assert_eq!(route(&view, cx), to, "{card}");
        mouse_back(cx);
        assert_eq!(route(&view, cx), page, "{card}");
    }
}

/// What a refresh brought is highlighted in the lists, for 8 seconds.
#[gpui::test]
fn new_entries_and_events_are_highlighted_for_a_while(cx: &mut TestAppContext) {
    let (_dir, mut b) = demo_books();
    let books = Arc::get_mut(&mut b).unwrap();
    let id = books.entries[0].id;
    let seq = books.history.len() as u64;
    books.fresh.insert(id);
    books.fresh_from_seq = seq - 1;
    books.loaded_at = chrono::Utc::now() - chrono::TimeDelta::seconds(3);
    let (view, cx) = open(cx, b.clone(), 1440.0, 920.0);
    go(&view, cx, Route::Transactions);
    assert!(drawn(cx, &format!("txn-fresh-{id}")));
    assert!(!drawn(cx, &format!("txn-fresh-{}", b.entries[1].id)));
    go(&view, cx, Route::Journal);
    assert!(drawn(cx, &format!("journal-fresh-{seq}")));
    assert!(!drawn(cx, &format!("journal-fresh-{}", seq - 1)));
    // It ends on its own: the window redraws when the time is up.
    std::thread::sleep(std::time::Duration::from_millis(5100));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(9));
    assert!(!drawn(cx, &format!("journal-fresh-{seq}")));
}
