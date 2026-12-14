//! Pure fixture staging and route enumeration for historical `old-books`
//! compatibility tests (shared by `tests/old_books.rs` and `tests/gpui_compat.rs`).

#![allow(dead_code)]

use chrono::NaiveDate;
use ledger_gui::books::Books;
use ledger_gui::nav::{ReportKind, Route};
use ledger_gui::{Source, data};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

pub const TODAY: (i32, u32, u32) = (2026, 10, 17);

/// How many shards the old books are rendered in, side by side.
pub const SHARDS: usize = 8;

static DIRS: AtomicUsize = AtomicUsize::new(0);

pub fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

/// A scratch directory, removed when dropped.
pub struct TempDir(pub PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn temp(tag: &str) -> TempDir {
    let n = DIRS.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("ledger-gui-old-{}-{n}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("books-data")).unwrap();
    TempDir(dir)
}

/// Every file of a fixture's books (journal and blobs, never the expected
/// figures beside them) copied into `to`.
pub fn copy_books(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let name = e.file_name();
        if name == "expected.json" {
            continue;
        }
        if e.file_type().unwrap().is_dir() {
            copy_books(&e.path(), &to.join(&name));
        } else {
            std::fs::copy(e.path(), to.join(&name)).unwrap();
        }
    }
}

/// The settings the old books are viewed with: two members (the shares
/// fixtures' parties), the cash account, a fiscal year from July.
pub const SETTINGS: &str = "[company]\nname = \"Old Books Co\"\nfiscal_year_start = \"07-01\"\ntax_form = \"1065\"\n\
     [[company.members]]\nname = \"Member A\"\nshare = \"50%\"\ncapital_account = \"3000\"\n\
     [[company.members]]\nname = \"Member B\"\nshare = \"50%\"\ncapital_account = \"3001\"\n\
     [books]\nreceipt_threshold = \"25.00\"\ncash_accounts = [\"1000\"]\n";

/// [`SETTINGS`] journaled into the books in `dir`, as the server adopts a
/// settings file, unless they already keep their own (P1's books): the
/// viewer reads settings only from the journal (plan 3.6). As adoption
/// does, the books move to this version's journal format first (an
/// adopted copy is new books of this version).
pub fn write_settings(dir: &Path) {
    let mut store = ledger_store::Store::open(&dir.join("books-data")).unwrap();
    if store.ledger().settings().is_journaled() {
        return;
    }
    store.upgrade_format().unwrap();
    let import =
        ledger_config::codec::import(SETTINGS, None, store.ledger().settings(), "USD").unwrap();
    store
        .adopt_settings(
            &import.changes,
            &ledger_core::settings::Source {
                decided_by: "the test".into(),
                decided_on: d(2026, 10, 17),
                citation: None,
                note: None,
            },
        )
        .unwrap();
}

/// Sorted paths to every historical fixture directory in `ledger-store/tests/fixtures/old-books`.
pub fn fixture_dirs() -> Vec<PathBuf> {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../ledger-store/tests/fixtures/old-books");
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    assert!(dirs.len() >= 14, "{} old books", dirs.len());
    dirs
}

/// The fixtures whose index is `shard` mod `of`, one scratch books
/// directory each.
pub fn old_books(shard: usize, of: usize) -> Vec<(String, TempDir)> {
    let dirs = fixture_dirs();
    let mut out: Vec<(String, TempDir)> = dirs
        .iter()
        .enumerate()
        .filter(|(i, _)| i % of == shard)
        .map(|(_, dir)| {
            let name = dir.file_name().unwrap().to_string_lossy().to_string();
            let t = temp(&name);
            copy_books(dir, &t.0.join("books-data"));
            write_settings(&t.0);
            (name, t)
        })
        .collect();
    if shard == of - 1 {
        out.push(("older_rules".into(), older_rules()));
    }
    out
}

/// What a wanderbooks before 2026-10-13 could have written: a child
/// account of another type, partially overlapping periods, a draft line
/// on an account that doesn't exist, a foreign line not rounded to the
/// cent (ledger-store's books_written_under_older_rules_still_open).
pub fn older_rules() -> TempDir {
    let t = temp("older-rules");
    let data = t.0.join("books-data");
    let mut store = ledger_store::Store::create(&data, ledger_core::Currency::USD).unwrap();
    let cash = store
        .add_account("1000", "Cash", ledger_core::AccountType::Asset, None, true)
        .unwrap();
    drop(store);
    let mut w = ledger_store::JournalWriter::open(&data.join(ledger_store::JOURNAL_FILE)).unwrap();
    for (line_type, payload) in [
        (
            "account.added",
            json!({"id": 2, "code": "1010", "name": "Rent", "account_type": "Expense",
                   "parent": cash, "placeholder": false, "currency": "USD"}),
        ),
        (
            "period.created",
            json!({"id": 1, "name": "2026-01", "start": "2026-01-01", "end": "2026-01-31"}),
        ),
        (
            "period.created",
            json!({"id": 2, "name": "straddle", "start": "2026-01-15", "end": "2026-02-15"}),
        ),
        (
            "entry.created",
            json!({"id": 1, "date": "2026-03-01", "description": "draft"}),
        ),
        (
            "entry.line_added",
            json!({"id": 1, "account": 999, "side": "debit", "amount": "10.00", "currency": "USD"}),
        ),
        (
            "entry.line_added",
            json!({"id": 1, "account": cash, "side": "credit", "amount": "108.34567",
                   "currency": "USD", "foreign_currency": "EUR", "foreign_amount": "100.00",
                   "fx_rate": "1.0834567"}),
        ),
    ] {
        w.append(line_type, payload).unwrap();
    }
    drop(w);
    write_settings(&t.0);
    t
}

/// Every route the books have something for, and one past each.
pub fn routes(b: &Books) -> Vec<Route> {
    let mut out = vec![
        Route::Overview,
        Route::Transactions,
        Route::Cash,
        Route::Profit,
        Route::Accounts,
        Route::Assets,
        Route::Parties,
        Route::Projects,
        Route::Documents,
        Route::Company,
        Route::Journal,
    ];
    out.extend(ReportKind::ALL.map(Route::Reports));
    out.extend(b.ledger.list_classes().iter().map(|c| Route::Project(c.id)));
    out.extend((1..=b.ledger.next_entry_id()).map(Route::Entry));
    out.extend(b.ledger.chart().all().map(|a| Route::Account(a.id)));
    out.extend(b.ledger.registered_assets().map(|a| Route::Asset(a.id)));
    out.extend(b.ledger.parties().map(|p| Route::Party(p.id)));
    out.extend(b.attachments.iter().map(|a| Route::Document(a.id)));
    out.extend(
        b.reconciliations
            .iter()
            .map(|r| Route::Reconciliation(r.id)),
    );
    out.extend((1..=b.seq()).map(Route::JournalEvent));
    out
}

/// One fixture's books, staged as [`old_books`] stages them.
pub fn stage(name: &str) -> TempDir {
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../ledger-store/tests/fixtures/old-books")
        .join(name);
    let t = temp(&format!("said-{name}"));
    copy_books(&from, &t.0.join("books-data"));
    write_settings(&t.0);
    t
}

pub fn load(dir: &TempDir) -> Books {
    data::load_once(&Source {
        data_dir: dir.0.join("books-data"),
        today: Some(d(TODAY.0, TODAY.1, TODAY.2)),
    })
    .unwrap()
}
