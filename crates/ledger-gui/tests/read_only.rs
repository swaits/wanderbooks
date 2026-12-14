//! The viewer is read-only: it never writes into the books.
//!
//! ```text
//! GOAL: Tobin, Mo, and the CPA can open the books in the viewer
//!       without any chance of changing them.
//! SOURCE: DECISION (AGENTS.md: "read-only and live ... It never writes;
//!         changes go through you").
//! INVARIANTS:
//!   1. With every file and folder of the books made read-only on disk,
//!      the viewer still loads, follows live, and renders every page
//!      (receipts included), and reports the books whole.
//!   2. Afterwards every file holds the same bytes, size, and
//!      modification time, and no file has appeared or gone; on writable
//!      books too (no SQLite -wal or -shm created beside the database).
//! ```
//!
//! Pure loader/filesystem checks run by default; GPUI viewer rendering over
//! read-only and writable books runs under `gpui-tests` (`tests/gpui_read_only.rs`
//! also covers AR/AP/reconciliation/connect routes and live receipt tampering).

use ledger_gui::Source;
use ledger_gui::data::{self, Loader, Update};
use std::collections::BTreeMap;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

type Tree = BTreeMap<PathBuf, (Vec<u8>, u64, SystemTime)>;

fn tree(root: &Path) -> Tree {
    fn walk(root: &Path, d: &Path, out: &mut Tree) {
        for e in std::fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            let m = std::fs::symlink_metadata(&p).unwrap();
            if m.is_dir() {
                walk(root, &p, out);
            } else {
                out.insert(
                    p.strip_prefix(root).unwrap().to_path_buf(),
                    (std::fs::read(&p).unwrap(), m.len(), m.modified().unwrap()),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

/// Every file 0444 and folder 0555 (`read_only`), or back to 0644/0755.
/// On Windows a file gets its read-only attribute (which stops a write
/// to it) and a folder is left as it is: a folder can't be made
/// read-only there.
fn set_read_only(root: &Path, read_only: bool) {
    fn walk(p: &Path, ro: bool) {
        let m = std::fs::symlink_metadata(p).unwrap();
        if m.is_dir() {
            #[cfg(unix)]
            if !ro {
                std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            for e in std::fs::read_dir(p).unwrap() {
                walk(&e.unwrap().path(), ro);
            }
            #[cfg(unix)]
            if ro {
                std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o555)).unwrap();
            }
        } else {
            #[cfg(unix)]
            {
                let mode = if ro { 0o444 } else { 0o644 };
                std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode)).unwrap();
            }
            #[cfg(windows)]
            {
                let mut permissions = m.permissions();
                permissions.set_readonly(ro);
                std::fs::set_permissions(p, permissions).unwrap();
            }
        }
    }
    walk(root, read_only);
}

/// Makes the books writable again and removes them when dropped, so a
/// run that passes or fails never leaves a folder behind, let alone one no
/// one can delete.
struct Writable(PathBuf);
impl Drop for Writable {
    fn drop(&mut self) {
        if self.0.exists() {
            set_read_only(&self.0, false);
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[test]
fn read_only_and_writable_books_never_change_on_load_or_live_follow() {
    let fixture = tempfile::tempdir().unwrap();
    let dir = fixture.path().join("demo");
    let _restore = Writable(dir.clone());
    let today = chrono::NaiveDate::from_ymd_opt(2026, 10, 12).unwrap();
    ledger_gui::demo::build(&dir, today).unwrap();
    let source = Source {
        data_dir: dir.join("books-data"),
        today: Some(today),
    };
    set_read_only(&dir, true);
    let before = tree(&dir);

    let books = data::load_once(&source).expect("loads from read-only books");
    assert!(
        matches!(books.integrity.disk, ledger_store::DiskCheck::Matches),
        "read-only books reported as {:?}",
        books.integrity.disk
    );
    assert!(books.integrity.file_failures.is_empty());
    drop(books);

    let loader = Loader::spawn(source.clone(), std::sync::Arc::new(|| {}));
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    let mut live = false;
    while std::time::Instant::now() < deadline {
        match loader.wait(Duration::from_millis(200)) {
            Some(Update::Books(_)) => {
                live = true;
                break;
            }
            Some(Update::Error(e)) => panic!("live loader on read-only books: {e}"),
            _ => {}
        }
    }
    assert!(live, "the live loader never delivered the books");
    drop(loader);

    let after = tree(&dir);
    set_read_only(&dir, false);
    let changed: Vec<_> = before
        .keys()
        .chain(after.keys())
        .filter(|k| before.get(*k) != after.get(*k))
        .collect();
    assert!(changed.is_empty(), "the loader changed {changed:?}");

    // On writable books too: loading and checking creates nothing (no
    // SQLite -wal or -shm beside the database).
    let before = tree(&dir);
    let books = data::load_once(&source).unwrap();
    assert!(matches!(
        books.integrity.disk,
        ledger_store::DiskCheck::Matches
    ));
    drop(books);
    let after = tree(&dir);
    assert_eq!(
        before.keys().collect::<Vec<_>>(),
        after.keys().collect::<Vec<_>>(),
        "the viewer created or removed files in writable books"
    );
    assert!(before == after, "the viewer changed writable books");
}
