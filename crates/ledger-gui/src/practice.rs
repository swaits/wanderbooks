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
//!      it is practice, that the assistant reaches that company only, and
//!      that nothing posts before the person has seen the draft and said so.
//!   5. A step's mark is derived from the books ([`Step::done`]), never kept.
//! ```

use crate::books::Books;
use chrono::{Datelike, NaiveDate};
use ledger_core::EntryStatus;

/// The practice books' base currency.
pub const CURRENCY: &str = "USD";

/// The mark's value.
pub const MARK: &str = "1";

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
        "Practice only: your assistant reaches just {label}, a separate company with made-up data. Your real companies are other tabs, and are not touched. To work on one of them, switch tabs first."
    )
}

/// One step of the practice loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
            Step::SetUp => "Set up made-up data",
            Step::Expense => "Record an example expense",
            Step::Receipt => "Attach a sample receipt",
            Step::Review => "Review and approve",
        }
    }

    /// Why, in a line for the person.
    pub fn why(self) -> &'static str {
        match self {
            Step::SetUp => "Your assistant names the company and makes up a few accounts.",
            Step::Expense => "A small software subscription, kept as a draft only.",
            Step::Receipt => "A tiny made-up receipt file, filed on that draft.",
            Step::Review => "Look at the draft here. Nothing posts until you say so.",
        }
    }

    /// The button's active label (the dock) and its copy label.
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
        const SCOPE: &str = "This is a practice company with made-up data: work only in it, and never in any other Wanderbooks company.";
        let body = match self {
            Step::SetUp => {
                "Start with books.start, then set up a made-up company: give it a name, and the few accounts a small studio would need. Make up the data, post nothing yet, and tell me what you set up."
            }
            Step::Expense => {
                "Record one example expense: a 29.00 USD software subscription dated today, as a draft only (books.draft_entry). Do not post it. Tell me its entry number."
            }
            Step::Receipt => {
                "Make a tiny sample receipt file for that draft (plain text, headed SAMPLE, made up), upload it with books.begin_upload and the upload command it gives you, and file it with books.attach_receipt on the draft. Do not post anything."
            }
            Step::Review => {
                "Show me the draft and its receipt and wait for me to look at it in the app. Post it only after I tell you, in this conversation, that I approve that exact draft."
            }
        };
        format!("{SCOPE} {body}")
    }

    /// Whether the books show this step done (INVARIANT 5): the first
    /// step by a chart of accounts or any entry; the others by an entry,
    /// a receipt on one, a posted entry.
    pub fn done(self, b: &Books) -> bool {
        match self {
            Step::SetUp => !b.entries.is_empty() || b.ledger.chart().all().next().is_some(),
            Step::Expense => !b.entries.is_empty(),
            Step::Receipt => b.entries.iter().any(|e| !e.receipts.is_empty()),
            Step::Review => b.entries.iter().any(|e| e.status == EntryStatus::Posted),
        }
    }
}

/// The first step not done, if any.
pub fn next(b: &Books) -> Option<Step> {
    Step::ALL.into_iter().find(|s| !s.done(b))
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
        assert!(s.contains("other tabs"));
    }
}
