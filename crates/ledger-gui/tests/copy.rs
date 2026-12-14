//! Click to copy: values leave the viewer exactly.
//!
//! ```text
//! GOAL: what people retype into forms (the EIN, an amount, an entry
//!       number) can be copied instead, and copies exactly.
//! SOURCE: DECISION (owner, 2026-10-14: click-to-copy on the company
//!         page, amounts, and identifiers).
//! INVARIANTS:
//!   1. An amount copies as its plain decimal: fmt::plain of money,
//!      accounting, or dollars text is the exact value, with "-" for a
//!      negative and no "$", commas, or parentheses.
//!   2. Clicking a company value or an entry's amount puts exactly that
//!      value on the clipboard.
//! ```

use ledger_gui::fmt;
use proptest::prelude::*;
use rust_decimal::Decimal;

proptest! {
    /// INVARIANT 1: every display style copies back to the same value.
    #[test]
    fn an_amount_copies_as_its_exact_value(
        mantissa in -10i128.pow(16)..10i128.pow(16),
        scale in 0u32..8,
    ) {
        let d = Decimal::from_i128_with_scale(mantissa, scale);
        for shown in [fmt::money(d), fmt::accounting(d), fmt::dollars(d)] {
            let plain = fmt::plain(&shown).expect("an amount");
            prop_assert!(!plain.contains(['$', ',', '(', ')', '\u{2212}']), "{}", plain);
            prop_assert_eq!(plain.parse::<Decimal>().unwrap(), d, "{} copied as {}", shown, plain);
        }
    }
}

#[cfg(feature = "gpui-tests")]
#[path = "support/gpui.rs"]
mod gpui_support;

#[cfg(feature = "gpui-tests")]
#[path = "support/gpui_pages.rs"]
mod gpui_pages;

/// INVARIANT 2, on the demo books.
#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn clicking_a_value_copies_it(cx: &mut gpui::TestAppContext) {
    use ledger_gui::nav::Route;
    let (_dir, books) = gpui_support::demo_books();
    let ein = books
        .settings
        .company
        .profile
        .iter()
        .find(|(k, _)| k == "ein")
        .map(|(_, v)| v.clone())
        .expect("the demo has an EIN");
    let e = books
        .entries
        .iter()
        .find(|e| e.amount.is_some_and(|a| !a.is_zero()))
        .unwrap();
    let (id, amount) = (e.id, e.amount.unwrap());
    let (view, cx) = gpui_support::open_route(
        cx,
        books.clone(),
        Route::Company,
        gpui::size(gpui::px(1280.0), gpui::px(2400.0)),
    );
    let copied =
        |cx: &mut gpui::VisualTestContext| cx.read_from_clipboard().and_then(|i| i.text()).unwrap();

    // The company's EIN, as the demo journals it.
    gpui_support::click(cx, "company-copy-profile-ein");
    assert_eq!(copied(cx), ein);

    // An entry's amount, as a plain decimal.
    gpui_pages::go(&view, cx, Route::Entry(id));
    gpui_support::click(cx, &format!("copy-entry-{id}-amount"));
    assert_eq!(copied(cx), fmt::plain(&fmt::dollars(amount)).unwrap());
    assert_eq!(copied(cx).parse::<Decimal>().unwrap(), amount);

    // The entry number.
    gpui_support::click(cx, &format!("copy-entry-{id}-number"));
    assert_eq!(copied(cx), format!("#{id}"));
}
