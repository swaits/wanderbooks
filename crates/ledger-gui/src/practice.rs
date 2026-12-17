//! The practice company: a clearly marked, separate, disposable book a
//! first-time person tries the whole loop in (an assistant sets up
//! synthetic data, records an example expense, files a sample receipt, and
//! the person reviews and approves before anything posts), with no
//! terminal. Neutral helpers shared by the first-run page
//! (`ui/welcome.rs`), the guide card (`ui/practice.rs`) and the tests.
//!
//! ```text
//! GOAL: a person who has never used the app sees the loop work on books
//!       that cannot be mistaken for, or touch, their real ones.
//! SOURCE: WB-app-2 (a tab is a company); WB-assist-2 (an assistant is
//!         connected to one company); docs/practice.md (the contract of the
//!         steps and of the sample receipt: existing tools only).
//! INVARIANTS:
//!   1. A book is a practice book only because this app made it as one and
//!      recorded its id (a `practice` mark kept beside the company's other
//!      preferences): never because of its name or its contents.
//!   2. The practice id is never one of the ids that exist ([`fresh_id`]),
//!      and the server refuses to make a book twice, so a real book is
//!      never reused, written over or deleted by this flow.
//!   3. The viewer writes nothing to the books: every step is a request,
//!      prepared in the company's assistant dock for the person to read,
//!      edit and send (or copied when no assistant runs). The assistant
//!      does the work through the books' tools, never the viewer.
//!   4. Every request names the company by its unabridged label, says that
//!      it is practice, to check the book ID before acting, and
//!      that nothing posts before the person has seen the draft and said so.
//!   5. A step's mark is derived from the books ([`next`]), never kept.
//! ```

use crate::books::Books;
use chrono::{Datelike, NaiveDate};
use ledger_core::{AccountType, Currency, EntryStatus, Money, Side};
use rust_decimal::Decimal;

/// The practice books' base currency.
pub const CURRENCY: &str = "USD";

/// The preference key of the practice mark of the company in `data_dir`.
pub fn mark_key(data_dir: &std::path::Path) -> String {
    crate::app::company_key(data_dir, "practice")
}

/// A new id for a practice book: `practice-YYYYMMDD`, then `-2`, `-3`… if
/// that is taken. It is never one of `existing` (INVARIANT 2).
pub fn fresh_id(existing: &[String], today: NaiveDate) -> String {
    let base = format!(
        "practice-{:04}{:02}{:02}",
        today.year(),
        today.month(),
        today.day()
    );
    let mut id = base.clone();
    let mut n = 2;
    while existing.iter().any(|e| e == &id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

/// What the person is told about the reach of the assistant and how to
/// switch (the tabs hold the companies).
pub fn scope_line(label: &str) -> String {
    format!(
        "Use only sample data in {label}. Check this name before sending. Other tabs have separate connections."
    )
}

/// One step of the practice loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    /// The assistant sets up a made-up company.
    SetUp,
    /// It drafts an example expense.
    Expense,
    /// It files a sample receipt on it.
    Receipt,
    /// The person reviews; it posts only what they approve.
    Review,
}

impl Step {
    /// All steps, in order.
    pub const ALL: [Step; 4] = [Step::SetUp, Step::Expense, Step::Receipt, Step::Review];

    /// The step's short name.
    pub fn title(self) -> &'static str {
        match self {
            Step::SetUp => "Set up the sample studio",
            Step::Expense => "Record an example expense",
            Step::Receipt => "Attach a sample receipt",
            Step::Review => "Review and approve",
        }
    }

    /// Why, in a line for the person.
    pub fn why(self) -> &'static str {
        match self {
            Step::SetUp => "Create sample accounts for checking and software.",
            Step::Expense => "A small software subscription, kept as a draft only.",
            Step::Receipt => "Your assistant adds a sample receipt to the draft.",
            Step::Review => "Check the draft and receipt before you approve posting.",
        }
    }

    /// The button's stable identifier.
    pub fn id(self) -> &'static str {
        match self {
            Step::SetUp => "practice-set-up",
            Step::Expense => "practice-expense",
            Step::Receipt => "practice-receipt",
            Step::Review => "practice-review",
        }
    }

    /// The active label of its button.
    pub fn action(self) -> &'static str {
        match self {
            Step::SetUp => "Set up data",
            Step::Expense => "Record expense",
            Step::Receipt => "Attach receipt",
            Step::Review => "Ask to post",
        }
    }

    /// The request the assistant is asked, for the company `label` (the
    /// caller prefixes the company: `kit::prompt_button`). Existing tools
    /// only (docs/practice.md); the receipt is a file the assistant makes
    /// and uploads with `books.begin_upload` and files with
    /// `books.attach_receipt` (INVARIANTS 3, 4).
    pub fn prompt(self) -> String {
        const SCOPE: &str = "This is a practice company. Check books.start first. If the book ID differs, stop. Work only here, never in any other Wanderbooks company. Use sample data.";
        let body = match self {
            Step::SetUp => {
                "Use books.chart to check first. With books.add_account add any missing accounts 1000 Checking (asset) and 6000 Software (expense). If a code is already used for something else, stop. Use books.set_setting for company.name (Sample Studio) and books.cash_accounts ([\"1000\"]). Explain that checking starts at zero. Post nothing."
            }
            Step::Expense => {
                "Check for an existing example first. If found, show its number and stop. Use books.draft_entry for a Practice software subscription today. Use books.add_line twice for 29.00 USD each, debit account 6000 Software and credit account 1000 Checking. Keep it as a draft only. Show the entry number. Do not post."
            }
            Step::Receipt => {
                "Find the 29.00 USD software draft first. Stop if there is no unique match. If a receipt is already attached, show it and stop. Make a plain text receipt headed SAMPLE with its date, description and amount. Call books.begin_upload with purpose receipt and run the returned upload command for this book. Use books.attach_receipt on the draft. Show its text with books.get_receipt using view text. Do not post."
            }
            Step::Review => {
                "Find the 29.00 USD software draft and its sample receipt. Stop if either is missing or ambiguous. Show the text with books.get_receipt (view text), the accounts and amounts from books.preview_entry and any blocking requirements or suggestions. Wait until I tell you in this conversation that I approve that exact draft. Only then use books.post_entry with the reviewed preview and expected_total 29.00. Explain the $29 drop in profit and cash from zero. Check books.start again and explain any remaining items."
            }
        };
        format!("{SCOPE} {body}")
    }
}

/// Match the example once. A receipt on another entry, an incomplete
/// setup, a reversal or two possible examples cannot complete the guide.
pub fn next(b: &Books) -> Option<Step> {
    let find = |code, kind| {
        b.ledger
            .chart()
            .find_by_code(code)
            .filter(|a| a.account_type == kind && !a.placeholder)
            .map(|a| a.id)
    };
    let (Some(cash), Some(software)) = (
        find("1000", AccountType::Asset),
        find("6000", AccountType::Expense),
    ) else {
        return Some(Step::SetUp);
    };
    let amount = Money::new(Decimal::from(29), Currency::USD);
    let mut matches = b.entries.iter().filter(|e| {
        e.reversal_of.is_none()
            && (e.status == EntryStatus::Draft || b.ledger.stands_on(e.id, b.today))
            && b.ledger.get_entry(e.id).is_some_and(|entry| {
                let lines = entry.lines();
                let has = |account, side| {
                    lines
                        .iter()
                        .any(|l| l.account == account && l.side == side && l.amount == amount)
                };
                lines.len() == 2 && has(software, Side::Debit) && has(cash, Side::Credit)
            })
    });
    match (matches.next(), matches.next()) {
        (Some(e), None) if e.receipts.is_empty() => Some(Step::Receipt),
        (Some(e), None) if e.status == EntryStatus::Draft => Some(Step::Review),
        (Some(_), None) => None,
        _ => Some(Step::Expense),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 16).unwrap()
    }

    #[test]
    fn the_id_is_dated_and_never_an_existing_one() {
        assert_eq!(fresh_id(&[], day()), "practice-20261216");
        let taken = vec!["practice-20261216".to_string(), "acme".to_string()];
        assert_eq!(fresh_id(&taken, day()), "practice-20261216-2");
        let more = vec![
            "practice-20261216".to_string(),
            "practice-20261216-2".to_string(),
        ];
        assert_eq!(fresh_id(&more, day()), "practice-20261216-3");
    }

    #[test]
    fn the_id_is_a_valid_book_id() {
        let id = fresh_id(&["practice-20261216".into()], day());
        assert!(ledger_store::root::BookId::parse(&id).is_ok());
    }

    #[test]
    fn every_request_says_practice_scope_and_wait() {
        for s in Step::ALL {
            let p = s.prompt();
            assert!(p.contains("practice company"), "{s:?}");
            assert!(p.contains("never in any other"), "{s:?}");
        }
        assert!(Step::Review.prompt().contains("I approve that exact draft"));
        assert!(Step::Expense.prompt().contains("draft only"));
        assert!(!Step::Receipt.prompt().contains("books.approve"));
    }

    #[test]
    fn the_scope_names_the_company_and_the_tabs() {
        let s = scope_line("Practice (practice-20261216)");
        assert!(s.contains("Practice (practice-20261216)"));
        assert!(s.contains("Other tabs"));
    }
}

#[cfg(test)]
mod progress_tests {
    use super::*;
    use ledger_store::Store;

    #[test]
    fn progress_belongs_to_the_subscription_and_its_own_receipt() {
        let temp = tempfile::tempdir().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 3, 18).unwrap();
        let mut store = Store::create(temp.path(), Currency::USD).unwrap();
        let next_step = || {
            next(
                &crate::data::load_once(&crate::data::Source {
                    data_dir: temp.path().to_path_buf(),
                    today: Some(today),
                })
                .unwrap(),
            )
        };
        let cash = store
            .add_account("1000", "Checking", AccountType::Asset, None, false)
            .unwrap();
        assert_eq!(next_step(), Some(Step::SetUp));
        let software = store
            .add_account("6000", "Software", AccountType::Expense, None, false)
            .unwrap();
        assert_eq!(next_step(), Some(Step::Expense));
        let expense = |s: &mut Store, dollars| {
            let e = s
                .create_entry(today, "Practice software subscription")
                .unwrap();
            let value = Money::new(Decimal::from(dollars), Currency::USD);
            s.add_line(e, software, Side::Debit, value).unwrap();
            s.add_line(e, cash, Side::Credit, value).unwrap();
            e
        };
        let other = expense(&mut store, 1i64);
        store
            .attach_receipt(
                Some(other),
                "other.txt",
                "text/plain",
                b"SAMPLE other",
                None,
            )
            .unwrap();
        store.post_entry(other).unwrap();
        assert_eq!(next_step(), Some(Step::Expense));
        let id = expense(&mut store, 29);
        assert_eq!(next_step(), Some(Step::Receipt));
        store
            .attach_receipt(
                Some(id),
                "practice.txt",
                "text/plain",
                b"SAMPLE 29.00",
                None,
            )
            .unwrap();
        assert_eq!(next_step(), Some(Step::Review));
        store.post_entry(id).unwrap();
        assert_eq!(next_step(), None);
        store
            .reverse_entry(id, today, "Practice correction")
            .unwrap();
        assert_eq!(next_step(), Some(Step::Expense));
    }
}
