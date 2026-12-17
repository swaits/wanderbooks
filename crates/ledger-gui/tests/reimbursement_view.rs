//! Reimbursements in the viewer (WB-ledger-15): an entry's page says what a
//! member paid, what was repaid and what is still owed, and which payments
//! covered it, straight from the report built with the picture. A legacy
//! link stays unknown, an overpayment is said plainly, a payer is never
//! guessed, and the journal names each allocation's expense, account and
//! exact amount. Synthetic books only; the viewer adds no write path.

use chrono::NaiveDate;
use ledger_core::{
    AccountType, AllocationReplaceOptions, Currency, EntryId, Money, ReimbursementAllocation, Role,
    Side,
};
use ledger_gui::books::Books;
use ledger_gui::fmt;
use ledger_gui::pages::entry::{ReimbursementNote, reimbursement_notes};
use ledger_gui::pages::journal::describe;
use ledger_gui::{Source, data};
use ledger_store::Store;
use rust_decimal::Decimal;
use std::path::Path;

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

/// The entries of the books below, by what they are.
struct Ids {
    /// $100.00 hosting Alice paid; $60.00 repaid, $40.00 open.
    hosting: EntryId,
    pay_hosting: EntryId,
    /// $30.00 domain linked by a legacy ID-only settle: amount unknown.
    domain: EntryId,
    pay_domain: EntryId,
    /// $50.00 fonts repaid twice over after a reversal was reversed.
    fonts: EntryId,
    pay_fonts_reversed: EntryId,
    /// $25.00 fees whose only payment was reversed: open again.
    fees: EntryId,
    pay_fees: EntryId,
    /// $20.00 on an account no member is named creditor of.
    pat: EntryId,
    /// An ordinary entry: no reimbursement.
    capital: EntryId,
}

fn post(s: &mut Store, date: NaiveDate, what: &str, lines: &[(u64, Side, i64)]) -> EntryId {
    let e = s.create_entry(date, what).unwrap();
    for &(account, side, c) in lines {
        s.add_line(e, account, side, usd(c)).unwrap();
    }
    s.post_entry(e).unwrap();
    e
}

fn alloc(expense_id: EntryId, account_id: u64, c: i64) -> ReimbursementAllocation {
    ReimbursementAllocation {
        expense_id,
        account_id,
        amount: cents(c),
    }
}

fn build(s: &mut Store) -> Ids {
    let mut add = |code: &str, name: &str, ty| s.add_account(code, name, ty, None, false).unwrap();
    let cash = add("1000", "Cash", AccountType::Asset);
    let capital_acct = add("3000", "Owner Capital", AccountType::Equity);
    let due_alice = add("2100", "Due to Alice", AccountType::Liability);
    let due_pat = add("2900", "Due to Pat", AccountType::Liability);
    let supplies = add("6100", "Supplies", AccountType::Expense);
    // Alice is a member, named the creditor of her account: the payer is
    // known from the books, never from the account's name.
    let alice = s.add_party("Alice", &[Role::Member]).unwrap();
    s.set_party_creditor(alice, due_alice, true).unwrap();
    let (cr, dr) = (Side::Credit, Side::Debit);
    let capital = post(
        s,
        d(2026, 1, 2),
        "Opening capital",
        &[(cash, dr, 100_000), (capital_acct, cr, 100_000)],
    );
    let hosting = post(
        s,
        d(2026, 1, 10),
        "Hosting",
        &[(supplies, dr, 10_000), (due_alice, cr, 10_000)],
    );
    let domain = post(
        s,
        d(2026, 1, 12),
        "Domain",
        &[(supplies, dr, 3_000), (due_alice, cr, 3_000)],
    );
    let fonts = post(
        s,
        d(2026, 1, 14),
        "Fonts",
        &[(supplies, dr, 5_000), (due_alice, cr, 5_000)],
    );
    let fees = post(
        s,
        d(2026, 2, 1),
        "Fees",
        &[(supplies, dr, 2_500), (due_alice, cr, 2_500)],
    );
    let pat = post(
        s,
        d(2026, 1, 18),
        "Pat's cables",
        &[(supplies, dr, 2_000), (due_pat, cr, 2_000)],
    );
    let pay = |s: &mut Store, date, what: &str, c| {
        post(s, date, what, &[(due_alice, dr, c), (cash, cr, c)])
    };
    let on = d(2026, 3, 1);
    let set = |s: &mut Store, payment, allocs: Vec<ReimbursementAllocation>| {
        s.set_entry_reimbursement_allocations(
            payment,
            &allocs,
            on,
            &AllocationReplaceOptions::default(),
        )
        .unwrap();
    };
    let pay_hosting = pay(s, d(2026, 1, 15), "Repay hosting", 6_000);
    set(s, pay_hosting, vec![alloc(hosting, due_alice, 6_000)]);
    let pay_domain = pay(s, d(2026, 1, 20), "Repay domain", 3_000);
    s.set_entry_settles(pay_domain, &[domain]).unwrap();
    // Fonts: paid, the payment reversed, paid again, the reversal reversed:
    // the first payment stands again beside the second.
    let first = pay(s, d(2026, 1, 22), "Repay fonts", 5_000);
    set(s, first, vec![alloc(fonts, due_alice, 5_000)]);
    let undo = s.reverse_entry(first, d(2026, 1, 23), "Bounced").unwrap();
    let second = pay(s, d(2026, 1, 24), "Repay fonts again", 5_000);
    set(s, second, vec![alloc(fonts, due_alice, 5_000)]);
    s.reverse_entry(undo, d(2026, 1, 25), "Bounce undone")
        .unwrap();
    // Fees: paid in full, then the payment reversed.
    let pay_fees = pay(s, d(2026, 2, 3), "Repay fees", 2_500);
    set(s, pay_fees, vec![alloc(fees, due_alice, 2_500)]);
    s.reverse_entry(pay_fees, d(2026, 2, 4), "Wrong account")
        .unwrap();
    Ids {
        hosting,
        pay_hosting,
        domain,
        pay_domain,
        fonts,
        pay_fonts_reversed: first,
        fees,
        pay_fees,
        pat,
        capital,
    }
}

fn load(dir: &Path) -> Books {
    data::load_once(&Source {
        data_dir: dir.join("books-data"),
        today: Some(today()),
    })
    .unwrap()
}

fn books() -> (tempfile::TempDir, Books, Ids) {
    let dir = tempfile::Builder::new()
        .prefix("wb-reimb-view-")
        .tempdir()
        .unwrap();
    let mut s = Store::create(&dir.path().join("books-data"), Currency::USD).unwrap();
    let ids = build(&mut s);
    drop(s);
    let b = load(dir.path());
    (dir, b, ids)
}

fn texts(notes: &[ReimbursementNote]) -> Vec<&str> {
    notes.iter().map(|n| n.text.as_str()).collect()
}

/// $100.00 paid, $60.00 repaid, $40.00 open, by hand: and the payment
/// that covered it, from both sides.
#[test]
fn a_partly_repaid_expense_says_paid_repaid_and_still_owed() {
    let (_dir, b, i) = books();
    let jan15 = fmt::date(d(2026, 1, 15));
    let notes = reimbursement_notes(&b, i.hosting);
    assert_eq!(
        texts(&notes),
        [
            "Alice paid $100.00 · 2100 Due to Alice".to_string(),
            "$60.00 reimbursed · $40.00 still owed".to_string(),
            format!(
                "Payment #{} Repay hosting · {jan15} · $60.00",
                i.pay_hosting
            ),
        ]
    );
    assert!(notes.iter().all(|n| !n.warn), "a known payer, nothing odd");
    assert_eq!(notes[2].to, Some(i.pay_hosting));
    // From the payment: whom it repaid and which expense, exactly.
    let pay = reimbursement_notes(&b, i.pay_hosting);
    assert_eq!(
        texts(&pay),
        [
            "Payment to Alice · $60.00 · 2100 Due to Alice".to_string(),
            format!("$60.00 of #{} Hosting", i.hosting),
        ]
    );
    assert_eq!(pay[1].to, Some(i.hosting));
}

/// A legacy ID-only link never becomes a full payment: its paid and open
/// amounts stay unknown, in words, with no figure invented.
#[test]
fn a_legacy_link_stays_unknown() {
    let (_dir, b, i) = books();
    let notes = reimbursement_notes(&b, i.domain);
    let t = texts(&notes);
    assert_eq!(t[0], "Alice paid $30.00 · 2100 Due to Alice");
    assert!(t[1].contains("never recorded") && t[1].contains("unknown"));
    assert!(t[2].ends_with("amount not recorded"), "{t:?}");
    assert!(
        !t.iter().any(|x| x.contains("still owed $")
            || x.contains("reimbursed ·")
            || x.contains("Fully")),
        "{t:?}"
    );
    let pay = reimbursement_notes(&b, i.pay_domain);
    assert_eq!(
        texts(&pay)[1],
        format!(
            "Linked to #{} Domain; how much it covered was never recorded",
            i.domain
        )
    );
}

/// A reinstated payment beside a second one pays more than was spent: said
/// plainly as a possible overpayment, in the warning colour, not clamped.
#[test]
fn a_possible_overpayment_is_said_plainly() {
    let (_dir, b, i) = books();
    let notes = reimbursement_notes(&b, i.fonts);
    assert_eq!(notes[0].text, "Alice paid $50.00 · 2100 Due to Alice");
    assert_eq!(
        notes[1].text,
        "Possible overpayment: $100.00 reimbursed, $50.00 more than the expense"
    );
    assert!(notes[0].warn && notes[1].warn);
    assert_eq!(
        notes.iter().filter(|n| n.to.is_some()).count(),
        2,
        "both payments are named"
    );
}

/// A reversed payment reopens the expense; the reversed payment itself no
/// longer stands, so says nothing of repaying.
#[test]
fn a_reversed_payment_reopens_the_expense() {
    let (_dir, b, i) = books();
    let notes = reimbursement_notes(&b, i.fees);
    assert_eq!(
        texts(&notes),
        [
            "Alice paid $25.00 · 2100 Due to Alice",
            "Not reimbursed yet · $25.00 still owed"
        ]
    );
    assert!(reimbursement_notes(&b, i.pay_fees).is_empty());
    // The first fonts payment was reversed and reinstated: it stands again.
    assert!(!reimbursement_notes(&b, i.pay_fonts_reversed).is_empty());
}

/// Nobody is named the creditor of the account: the payer is not guessed
/// from "Due to Pat", and the entry says it needs review.
#[test]
fn an_unknown_payer_is_never_guessed() {
    let (_dir, b, i) = books();
    let notes = reimbursement_notes(&b, i.pat);
    assert_eq!(
        notes[0].text,
        "Payer not recorded · $20.00 · 2900 Due to Pat"
    );
    assert!(notes[0].warn);
    assert!(
        notes
            .iter()
            .any(|n| n.warn && n.text.starts_with("Needs review"))
    );
    assert!(!notes.iter().any(|n| n.text.contains("Pat paid")));
}

/// An ordinary entry gets no reimbursement section, and the report is built
/// once with the picture, as of its day.
#[test]
fn other_entries_are_unchanged_and_the_report_is_built_once() {
    let (_dir, b, i) = books();
    assert!(reimbursement_notes(&b, i.capital).is_empty());
    let report = b.reimbursements.report.as_ref().unwrap();
    assert_eq!(report.as_of, today());
    assert_eq!(report.expenses.len(), 5);
    // Reading twice gives the same words: nothing is recomputed per read.
    assert_eq!(
        reimbursement_notes(&b, i.hosting),
        reimbursement_notes(&b, i.hosting)
    );
}

/// The journal names the expense, the account and the exact amount of an
/// allocation; a legacy link reads as it always did.
#[test]
fn the_journal_names_each_allocation() {
    let (_dir, b, i) = books();
    let event = |payment: EntryId| {
        let line = b
            .journal
            .iter()
            .find(|l| {
                l.line_type == "entry.settles"
                    && l.payload.get("entry_id").and_then(|v| v.as_u64()) == Some(payment)
            })
            .unwrap();
        describe(&b, line).unwrap().text
    };
    assert_eq!(
        event(i.pay_hosting),
        format!(
            "Entry #{} reimburses $60.00 of #{} Hosting ($100.00) on 2100 Due to Alice · checked as of 2026-03-01",
            i.pay_hosting, i.hosting
        )
    );
    assert_eq!(
        event(i.pay_domain),
        format!("Entry #{} settles #{}", i.pay_domain, i.domain)
    );
}

#[cfg(feature = "gpui-tests")]
#[path = "support/gpui.rs"]
mod gpui_support;

/// The entry page at phone and desktop widths, light and dark: the
/// reimbursement section is on the page, inside the window, and its height
/// doesn't change with the colours.
#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn the_entry_page_lays_out_at_phone_and_desktop_widths(cx: &mut gpui::TestAppContext) {
    use gpui::{px, size};
    use ledger_gui::nav::Route;
    use ledger_gui::ui::theme::Mode;
    let (_dir, b, i) = books();
    let books = std::sync::Arc::new(b);
    let (view, cx) = gpui_support::open_route(
        cx,
        books,
        Route::Entry(i.hosting),
        size(px(360.0), px(900.0)),
    );
    for width in [360.0f32, 1440.0] {
        gpui_support::resize(cx, width, 900.0);
        let mut heights = Vec::new();
        for mode in [Mode::Light, Mode::Dark] {
            view.update(cx, |app, cx| app.set_mode(mode, cx));
            cx.run_until_parked();
            let tree = gpui_support::a11y_tree(cx);
            assert!(tree.has_label_containing("Alice paid $100.00"), "{width}");
            assert!(
                tree.has_label_containing("$60.00 reimbursed · $40.00 still owed"),
                "{width}"
            );
            let account = gpui_support::require_bounds(cx, "entry-line-0-account");
            let line = gpui_support::require_bounds(cx, "entry-line-0");
            // Both amount columns reserve at least 64px and an 8px gap.
            assert!(
                account.right() <= line.right() - px(2.0 * (64.0 + 8.0)),
                "{width} account {account:?} line {line:?}"
            );
            let r = gpui_support::require_bounds(cx, "entry-reimbursement");
            assert!(r.right() <= px(width), "{width}: {r:?}");
            assert!(r.left() >= px(0.0), "{width}: {r:?}");
            heights.push(r.size.height);
        }
        assert_eq!(
            heights[0], heights[1],
            "height changes with colours at {width}"
        );
    }
}

/// One offscreen control and one "after" at phone width, when
/// `WB_REIMB_SHOT_DIR` names a folder: an ordinary entry, and the partly
/// repaid expense. Never opens a window on screen.
#[cfg(all(feature = "gpui-tests", target_os = "linux"))]
#[test]
fn offscreen_phone_screenshots_when_asked() {
    use gpui::{AppContext as _, HeadlessAppContext, px, size};
    use ledger_gui::nav::Route;
    use ledger_gui::ui::{WbApp, theme};
    use std::sync::Arc;
    let Ok(out) = std::env::var("WB_REIMB_SHOT_DIR") else {
        return;
    };
    let review = std::env::var_os("WB_REIMB_UNMATCHED").is_some();
    let (_dir, b, i) = if review {
        with_unmatched_payment()
    } else {
        books()
    };
    let books = Arc::new(b);
    let platform = gpui_platform::current_platform(true);
    let mut cx = HeadlessAppContext::with_platform(platform.text_system(), Arc::new(()), || {
        gpui_platform::current_headless_renderer()
    });
    cx.update(|app| {
        ledger_gui::ui::bind_keys(app);
        theme::install_fonts(app).unwrap();
    });
    let entries = if review {
        vec![("unmatched", i.hosting)]
    } else {
        vec![("control", i.capital), ("after", i.hosting)]
    };
    for (name, entry) in entries {
        let books = books.clone();
        let window = cx
            .open_window(size(px(360.0), px(760.0)), |_w, cx| {
                cx.new(|cx| {
                    let mut app = WbApp::with_books(vec![books], cx);
                    app.go(Route::Entry(entry), cx);
                    app
                })
            })
            .unwrap();
        cx.update_window(window.into(), |_v, w, _c| w.refresh())
            .unwrap();
        cx.run_until_parked();
        let img = cx.capture_screenshot(window.into()).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        img.save(std::path::Path::new(&out).join(format!("reimbursement-{name}-360.png")))
            .unwrap();
    }
}

fn with_unmatched_payment() -> (tempfile::TempDir, Books, Ids) {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Store::create(&dir.path().join("books-data"), Currency::USD).unwrap();
    let ids = build(&mut s);
    let due = s.ledger().chart().find_by_code("2100").unwrap().id;
    let cash = s.ledger().chart().find_by_code("1000").unwrap().id;
    post(
        &mut s,
        today(),
        "Unmatched payment",
        &[(due, Side::Debit, 4_000), (cash, Side::Credit, 4_000)],
    );
    drop(s);
    let b = load(dir.path());
    (dir, b, ids)
}

#[test]
fn an_unmatched_payment_changes_the_warning_without_inventing_an_allocation() {
    let (_dir, b, ids) = with_unmatched_payment();
    let notes = reimbursement_notes(&b, ids.hosting);
    assert!(notes.iter().any(|n| n.warn
        && n.text.contains("$40.00 unmatched")
        && n.text.contains("before paying")));
    assert!(notes.iter().all(|n| !n.text.contains("still owed")));
    assert!(
        reimbursement_notes(&b, ids.fees)
            .iter()
            .any(|n| n.warn && n.text.contains("unmatched"))
    );
    assert!(
        reimbursement_notes(&b, ids.pat)
            .iter()
            .all(|n| !n.text.contains("unmatched"))
    );
}
