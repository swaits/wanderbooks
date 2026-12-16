//! Read-only checks shared by the live viewer and MCP attention list.

use crate::Integrity;
use ledger_store::Snapshot;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What tells a stored file from the one rendered, without reading it:
/// its size and times, and on Unix its identity and change time, which
/// no one can set back. None: not there.
pub type Stamp = Option<(u64, Option<SystemTime>, Option<(u64, i64, i64)>)>;

/// The identity used to decide whether a stored file must be read again.
pub fn stamp(blob: &Path) -> Stamp {
    let m = std::fs::metadata(blob).ok()?;
    #[cfg(unix)]
    let id = {
        use std::os::unix::fs::MetadataExt;
        Some((m.ino(), m.ctime(), m.ctime_nsec()))
    };
    #[cfg(not(unix))]
    let id = None;
    Some((m.len(), m.modified().ok(), id))
}

/// The blob store's file for `sha` (docs/receipt-store.md); an id that is
/// not a SHA-256 names no file.
pub fn blob_path(root: &Path, sha: &str) -> PathBuf {
    match (sha.get(..2), sha.get(2..4)) {
        (Some(a), Some(b)) if sha.len() == 64 && sha.bytes().all(|c| c.is_ascii_hexdigit()) => {
            root.join(a).join(b).join(sha)
        }
        _ => root.to_path_buf(),
    }
}

/// Successful blob checks for one live loader. Missing metadata is never trusted.
#[derive(Default)]
pub struct VerifiedFiles(HashMap<String, Stamp>);

impl VerifiedFiles {
    /// Check the journal projection and every new or changed blob. Use a
    /// separate cache for each open company. Returns the intact file count
    /// and the same integrity information consumed by the attention finder.
    pub fn check(&mut self, snap: &Snapshot) -> (u64, Integrity) {
        let root = snap.data_dir().join("blobs");
        let store = ledger_store::BlobStore::open_read_only(&root);
        let mut ok = 0;
        let mut failures = Vec::new();
        for a in snap.attachments(None).unwrap_or_default() {
            let before = stamp(&blob_path(&root, &a.blob_sha));
            if before.is_some() && self.0.get(&a.blob_sha) == Some(&before) {
                ok += 1;
                continue;
            }
            match store.get(&a.blob_sha) {
                Ok(_) => {
                    self.0.insert(a.blob_sha.clone(), before);
                    ok += 1;
                }
                Err(e) => {
                    self.0.remove(&a.blob_sha);
                    failures.push((a.id, e.to_string()));
                }
            }
        }
        (
            ok,
            Integrity {
                disk: snap.check_disk(),
                file_failures: failures,
            },
        )
    }
}
