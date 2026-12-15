//! Test support: books built through the store and fixtures for unit tests.

use crate::books::Books;
use crate::{Source, data};
use chrono::NaiveDate;
use ledger_core::{AccountId, AccountType, Currency, Money, Side};
use ledger_store::Store;
use rust_decimal::Decimal;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

pub(crate) fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

/// Dollars and cents as cents.
pub(crate) fn cents(c: i64) -> Decimal {
    Decimal::new(c, 2)
}

/// The day the test books are viewed on.
pub(crate) fn today() -> NaiveDate {
    d(2026, 10, 15)
}

/// A scratch directory, removed when dropped.
pub(crate) struct TempDir(pub PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

static DIRS: AtomicUsize = AtomicUsize::new(0);

/// A store to build test books in, and the accounts most tests use.
pub(crate) struct Build {
    pub dir: TempDir,
    pub s: Store,
    pub cash: AccountId,
    pub capital: AccountId,
    pub rent: AccountId,
}

impl Build {
    pub(crate) fn new(tag: &str) -> Build {
        let n = DIRS.fetch_add(1, Ordering::Relaxed);
        let dir = TempDir(
            std::env::temp_dir().join(format!("ledger-gui-unit-{tag}-{}-{n}", std::process::id())),
        );
        let _ = std::fs::remove_dir_all(&dir.0);
        let mut s = Store::create(&dir.0.join("books-data"), Currency::USD).unwrap();
        let mut add =
            |code: &str, name: &str, ty| s.add_account(code, name, ty, None, false).unwrap();
        let cash = add("1000", "Cash", AccountType::Asset);
        let capital = add("3000", "Owner Capital", AccountType::Equity);
        let rent = add("6000", "Rent", AccountType::Expense);
        Build {
            dir,
            s,
            cash,
            capital,
            rent,
        }
    }

    /// Post Dr `dr` / Cr `cr` `c` cents on `date`, with a receipt.
    pub(crate) fn post(&mut self, date: NaiveDate, dr: AccountId, cr: AccountId, c: i64) -> u64 {
        self.post_as("test", date, dr, cr, c)
    }

    /// A draft, Dr `dr` / Cr `cr` `c` cents on `date`, described `what`.
    pub(crate) fn draft(
        &mut self,
        what: &str,
        date: NaiveDate,
        dr: AccountId,
        cr: AccountId,
        c: i64,
    ) -> u64 {
        let usd = Money::new(cents(c), Currency::USD);
        let e = self.s.create_entry(date, what).unwrap();
        self.s.add_line(e, dr, Side::Debit, usd).unwrap();
        self.s.add_line(e, cr, Side::Credit, usd).unwrap();
        e
    }

    /// [`Self::post`], described `what`.
    pub(crate) fn post_as(
        &mut self,
        what: &str,
        date: NaiveDate,
        dr: AccountId,
        cr: AccountId,
        c: i64,
    ) -> u64 {
        let usd = Money::new(cents(c), Currency::USD);
        let e = self.s.create_entry(date, what).unwrap();
        self.s.add_line(e, dr, Side::Debit, usd).unwrap();
        self.s.add_line(e, cr, Side::Credit, usd).unwrap();
        self.s
            .attach_receipt(Some(e), "r.pdf", "application/pdf", b"%PDF r", None)
            .unwrap();
        self.s.post_entry(e).unwrap();
        e
    }

    /// The books as the viewer loads them, on [`today`].
    pub(crate) fn books(self) -> (TempDir, Books) {
        let data_dir = self.dir.0.join("books-data");
        drop(self.s);
        let books = data::load_once(&Source {
            data_dir,
            today: Some(today()),
        })
        .unwrap();
        (self.dir, books)
    }
}

/// The books of ledger-store's old-books fixture `name` (written by main
/// 188c90ea), as the viewer loads them.
pub(crate) fn old_books(name: &str) -> (TempDir, Books) {
    let from = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../ledger-store/tests/fixtures/old-books")
        .join(name);
    let n = DIRS.fetch_add(1, Ordering::Relaxed);
    let dir = TempDir(std::env::temp_dir().join(format!(
        "ledger-gui-unit-old-{name}-{}-{n}",
        std::process::id()
    )));
    let _ = std::fs::remove_dir_all(&dir.0);
    let data_dir = dir.0.join("books-data");
    std::fs::create_dir_all(data_dir.join("blobs")).unwrap();
    std::fs::copy(from.join("journal.jsonl"), data_dir.join("journal.jsonl")).unwrap();
    let books = data::load_once(&Source {
        data_dir,
        today: Some(today()),
    })
    .unwrap();
    (dir, books)
}
