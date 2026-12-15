//! Neutral application startup and preference-key definitions shared by the
//! viewer and its tests.
//!
//! ```text
//! GOAL: one window, a tab for each company that is open, each tab a
//!       window on that company alone; what the app keeps of its own
//!       (the color scheme, the dock's preferences) is kept once.
//! SOURCE: plan/p15-app-and-relay.md 3.2; D-78 (one top-level tab per
//!         open company); 3.1 (a tab is a company open in the books
//!         server the app runs); WB-app-2, WB-app-4, WB-app-6.
//! INVARIANTS:
//!   1. What is kept for next time is kept for a company of a data root,
//!      by the root and the id: the open companies (`open_companies.<R>`,
//!      the ids of their books, comma separated) and the one in front
//!      (`active_company.<R>`), `R` being a hash of the root's canonical
//!      path (`company::path_hash`); for each company its page, its
//!      report's period, columns and comparison, its name as last known
//!      and the identity of its books (`company.<R>.<id>.…`; books in a
//!      folder outside any root: `company.dir.<hash of the folder>.…`).
//!   2. The Connect page opens by itself once only after the server has
//!      confirmed no existing assistant or token (`first_connect_due`,
//!      WB-app-6).
//! ```

use crate::company::{kept_scope_of, path_hash};
use crate::connections::{Link, Status};
use crate::data::Source;
use std::path::PathBuf;

pub use crate::company::COMPACT_BELOW;

/// Where the viewer keeps the companies that were open (the ids of their
/// books, comma separated), and the one in front: under these names, then
/// the data root (`open_key`, `active_key`).
pub const OPEN_KEY: &str = "open_companies";
pub const ACTIVE_KEY: &str = "active_company";

/// The key the open companies of the data root at `root` are kept under.
pub fn open_key(root: &std::path::Path) -> String {
    format!("{OPEN_KEY}.{}", path_hash(root))
}

/// The key the company in front, of the data root at `root`, is kept under.
pub fn active_key(root: &std::path::Path) -> String {
    format!("{ACTIVE_KEY}.{}", path_hash(root))
}

/// The key `thing` ("page", "range", "columns", "compare", "identity",
/// "name") of the company whose books are in `data_dir` is kept under.
pub fn company_key(data_dir: &std::path::Path, thing: &str) -> String {
    stored(&kept_scope_of(data_dir), thing)
}

fn stored(scope: &str, thing: &str) -> String {
    format!("company.{scope}.{thing}")
}

/// How the app starts.
pub enum Start {
    /// This company alone: the one named on the command line, or the demo.
    Only(Source),
    /// The companies kept from last time, of the data root `root`; if none
    /// of them is there any more, `fallback` (the root's first).
    Restore { root: PathBuf, fallback: Source },
}

/// The kept preference that says the Connect page has opened by itself.
pub(crate) const FIRST_CONNECT_KEY: &str = "first_connect_done";

/// Whether the Connect page is to open by itself (WB-app-6), by the
/// server's answer `roster` and the front company's `front` state: None
/// while that is not known (nothing is decided on a guess); Some(false)
/// when an assistant exists already; Some(true) to open it now.
pub(crate) fn first_connect_due(
    roster: Option<&crate::owner::Roster>,
    front: Option<&Status>,
) -> Option<bool> {
    let roster = roster?;
    if !roster.tokens.is_empty()
        || !roster.assistants.is_empty()
        || !roster.web_approvals.is_empty()
        || !roster.web_pending.is_empty()
    {
        return Some(false);
    }
    front
        .is_some_and(|s| s.serves && !s.down && s.link != Link::Unknown)
        .then_some(true)
}
