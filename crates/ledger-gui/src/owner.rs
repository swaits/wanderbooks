//! The viewer's Books menu (plan P2 "Viewer menu", D-19, D-32): the
//! owner's own actions on the books, handed to the books server (back up
//! now, restore, new books, the format upgrade) or to the
//! owner's agent (connect). The viewer itself still never writes the
//! books.
//!
//! ```text
//! GOAL: the owner backs up, restores, starts new books and connects an
//!       agent from the viewer, without a terminal. (There is no "Close the
//!       books": the app is the host, and a company's tab, or the window,
//!       closes it: WB-app-2, WB-app-4.)
//! SOURCE: plan P2 ("Viewer menu (D-19)": "Back up now", "Restore…",
//!         "New books…" and "Connect an assistant…"; the
//!         page it opens carries the two connect buttons; "Nothing in the viewer writes a book"); D-32
//!         (no confinement: the viewer asks the server itself, as the
//!         command line does); plan 3.9 and D-39 (the format upgrade: the
//!         go-ahead asked at every open until given, with the owner
//!         passphrase, and a standing notice).
//! INVARIANTS:
//!   1. Every action goes through the [`Owner`] the program gives the
//!      viewer (the books server, or the agent's own command): nothing
//!      here writes a file of the books.
//!   2. Each runs off the UI thread; what came of it is shown, in words.
//!   3. A restore is shown before it is done (the backup proven, what it
//!      would do), and done only for that backup, at that head.
//!   4. Without an owner (the viewer on its own, books outside a data
//!      root: the demo) the menu isn't there.
//!   5. Books waiting for a format upgrade show a standing notice above
//!      every page, and the go-ahead is asked once each time the viewer
//!      opens them: the owner passphrase, typed here and handed to the
//!      owner's `upgrade_format` (the server checks it; nothing here
//!      does). "Not now" changes nothing; a refusal (a wrong passphrase)
//!      is said in the dialog, which stays.
//!   6. An action that changes or replaces the books, their format or
//!      what the owner holds (restore, the format upgrade, new books,
//!      connect, close the books, check for updates, update) is never
//!      abandoned: while one runs, its tab's close control is off, with
//!      the words of what is running ("Restoring these books: wait for it
//!      to finish"), and the window's close is held; its result is shown
//!      in that tab when it ends. A read-only one (back up now, the
//!      restore's check of a backup) is stopped with the tab.
//! ```

use crate::books::Books;
use std::sync::{Arc, OnceLock};

/// The owner's agents the viewer can connect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agent {
    /// Claude Code.
    Claude,
    /// Codex.
    Codex,
}

impl Agent {
    /// The key it is kept under (the viewer's preference) and the word
    /// the owner's commands know it by.
    pub fn key(self) -> &'static str {
        match self {
            Agent::Claude => "claude",
            Agent::Codex => "codex",
        }
    }

    /// The agent kept under `key`.
    pub fn from_key(key: &str) -> Option<Agent> {
        [Agent::Claude, Agent::Codex]
            .into_iter()
            .find(|a| a.key() == key)
    }

    /// Its name.
    pub fn label(self) -> &'static str {
        match self {
            Agent::Claude => "Claude Code",
            Agent::Codex => "Codex",
        }
    }
}

/// Where a first run stands: what exists already (the viewer's welcome
/// page starts from the first missing step).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FirstRun {
    /// The books' private folder is there.
    pub root: bool,
    /// The ids of the books in it.
    pub books: Vec<String>,
    /// The owner passphrase is set.
    pub passphrase_set: bool,
}

/// How a person gets an agent's program: the vendor's own installer, never
/// bundled (D-27).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installer {
    /// The agent's name.
    pub label: String,
    /// The vendor's install command, for a terminal.
    pub command: String,
    /// The vendor's page about it.
    pub page: String,
}

/// What it takes to run an agent in a books home (the dock runs it on a
/// terminal of its own; nothing here starts a process).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentStart {
    /// Run `program args` in `dir` with `env` added.
    Ready {
        /// The agent's name.
        label: String,
        /// The program.
        program: std::path::PathBuf,
        /// Its arguments.
        args: Vec<String>,
        /// The books home it starts in.
        dir: std::path::PathBuf,
        /// Environment to add.
        env: Vec<(String, String)>,
    },
    /// The agent isn't installed: the vendor's installer.
    Missing(Installer),
}

/// A passphrase typed into the window: never shown by `Debug`, wiped from
/// memory when dropped.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secret(pub String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(…)")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.0);
    }
}

/// How the books' backups stand, in words, for the Backups window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupState {
    /// What to tell the person, a line each (when it last backed up, whether
    /// it was proven restorable, a disk that isn't connected).
    pub lines: Vec<String>,
    /// The backup folder chosen, if one is.
    pub folder: Option<String>,
    /// Protected by a passphrase.
    pub sealed: bool,
    /// The folder holds a longer history of these books than they have
    /// now (the books were restored from an older backup): a new backup set
    /// can be started beside the old one.
    pub ahead: bool,
}

/// A restore previewed: what it would do, and what it is of (INVARIANT 3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestorePlan {
    /// The backup, as the server is told it: a folder or a file.
    pub source: String,
    /// Its passphrase when it has one: never shown, wiped when dropped.
    pub passphrase: Option<Secret>,
    /// The books' id it comes back as.
    pub id: String,
    /// Whether it replaces the books of that id (kept in legacy/).
    pub replace: bool,
    /// The backup's head, proven.
    pub head: (u64, String),
    /// What it would do, a line each.
    pub lines: Vec<String>,
}

/// An update the host has downloaded and checked, waiting for the owner to
/// accept it (P11a step 4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateWaiting {
    /// Its version.
    pub version: String,
    /// When it was staged (UTC, RFC 3339).
    pub staged_at: String,
}

/// A call an assistant made last, as the server says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastCall {
    /// The tool (or the resource's address).
    pub tool: String,
    /// "ok", "error", or "refused: CODE".
    pub outcome: String,
    /// When it finished (UTC, RFC 3339).
    pub at: String,
}

/// One assistant connected to a company, from the server's sessions
/// request (plan P15 3.1): what it said of itself (asserted, never
/// checked) and what it is doing. Never a token's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assistant {
    /// The company it is connected to (the id of its books).
    pub book: String,
    /// The NAME of the token it opened its session with.
    pub token: String,
    /// The program's name, as it said at the start.
    pub client_name: Option<String>,
    /// Its version.
    pub client_version: Option<String>,
    /// The model it said it is, if it did.
    pub model: Option<String>,
    /// When it connected (UTC, RFC 3339).
    pub connected_at: String,
    /// Calls of it running now.
    pub running: u32,
    /// The last call it made, if it has made one.
    pub last: Option<LastCall>,
}

/// A token, as listed: who may connect to a company (never its text).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenRow {
    /// Its id: what a revoke names, so a row of a key since replaced
    /// cannot end the new one.
    pub id: String,
    /// The company it opens.
    pub book: String,
    /// Its name.
    pub name: String,
    /// What it may do (books:read, books:write, books:post, books:admin).
    pub scopes: Vec<String>,
    /// When it was made (UTC).
    pub created: String,
}

/// A web assistant waiting for the person to allow it (plan P15 D-83): who
/// is asking, as the server saw it. What it calls itself is its own word,
/// cleaned and never trusted; where it is sent back to and the address it
/// asked from are what the server saw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebRequest {
    /// What an answer names.
    pub id: String,
    /// The company it asks to reach.
    pub book: String,
    /// What it calls itself: its own word, cleaned and short, possibly
    /// empty. Never a product's name made from where it is sent back to.
    pub client_name: String,
    /// Whether the address it is sent back to is one of the vendors' known
    /// hosts. Only the warning depends on it; nothing is shown as known or
    /// trusted for it.
    pub known_host: bool,
    /// The short code to match with the one its browser page shows.
    pub code: String,
    /// The address it is sent back to, in full.
    pub redirect: String,
    /// That address's host.
    pub redirect_host: String,
    /// The caller's address, as the relay said it.
    pub from: String,
    /// It asked to post entries too.
    pub wants_post: bool,
    /// Seconds until it is turned away unanswered.
    pub expires_in_secs: u64,
}

/// A web connection the person allowed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebApproval {
    /// Its id.
    pub id: String,
    /// The company.
    pub book: String,
    /// What it is called.
    pub label: String,
    /// The key that carries it: what "Who can reach these books" revokes.
    pub token_id: String,
    /// It may post entries (else read and draft).
    pub may_post: bool,
    /// When it last did anything (unix seconds).
    pub last_used: Option<i64>,
}

/// How far web assistants have got for a company (plan P15 B3): the steps
/// the page tells in words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebStep {
    /// Off.
    Off,
    /// Getting an address.
    GettingAddress,
    /// Making the line to the relay.
    Connecting,
    /// The line is up; the certificate is being got.
    GettingCertificate,
    /// A web assistant can reach the company now.
    Connected,
}

/// What the Connect page shows of one company's web assistants. Read from
/// memory by the owner, every frame, never a wait.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebConnect {
    /// The switch.
    pub on: bool,
    /// How far it has got.
    pub step: WebStep,
    /// The address for the whole installation, while on.
    pub address: Option<String>,
    /// The address an assistant is given for this company.
    pub connector: Option<String>,
    /// A line of progress, in words.
    pub words: String,
    /// What is wrong, in words.
    pub problem: Option<String>,
    /// The problem needs the person (it will not mend itself).
    pub needs_person: bool,
    /// An address is kept for when web assistants are turned on again.
    pub kept: bool,
}

/// Who is connected and who may connect, across the open companies.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Roster {
    /// Every live session.
    pub assistants: Vec<Assistant>,
    /// Every live token.
    pub tokens: Vec<TokenRow>,
    /// Web assistants waiting for the person.
    pub web_pending: Vec<WebRequest>,
    /// Web connections the person allowed.
    pub web_approvals: Vec<WebApproval>,
}

/// The owner's actions, done by the program the viewer runs in (ledger-cli
/// over the books server and the agents' own commands). Each blocks: the
/// menu calls it off the UI thread.
pub trait Owner: Send + Sync {
    /// Whether this program hosts the books' server for the window (plan
    /// P15 3.1: the app starts it, as a child process, and closes it): when
    /// it does not, the window asks nothing of a server (`serve_*`).
    fn serves(&self) -> bool {
        false
    }
    /// Start the books server with the companies `open` (their ids) open,
    /// and return when it is ready, or why it is not. Blocks.
    fn serve_start(&self, _open: &[String]) -> Result<(), String> {
        Ok(())
    }
    /// Whether another program's host holds the books now (an earlier
    /// build's, or `wanderbooks serve`'s): asked when the start was
    /// refused, to offer the person a button that closes it
    /// (`serve_close_host`) beside the line that says what to type.
    fn serve_host_holds(&self) -> bool {
        false
    }
    /// Ask that host to close the books and wait until it has (what
    /// `wanderbooks close` does, for a person with no command line on
    /// their path): `Ok` says what came of it, `Err` why not. Blocks.
    fn serve_close_host(&self) -> Result<String, String> {
        Err("not here".into())
    }
    /// Open the company `book` in the server (a tab opened): `Ok(None)`
    /// when it is open now. Blocks.
    fn serve_open(&self, _book: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    /// Close the company `book` in the server (a tab closed): `Ok(None)`
    /// when it is closed, `Ok(Some(words))` when it is closed but its last
    /// backup wasn't whole, `Err` when it could not be asked or refused.
    /// Blocks (a backup is made first).
    fn serve_close(&self, _book: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    /// Of the companies `wanted` (asked to be open at the start), those
    /// the server does not have open now, each with why in words: asked
    /// once the server is ready. Blocks.
    fn serve_not_open(&self, _wanted: &[String]) -> Vec<(String, String)> {
        Vec::new()
    }
    /// Close the server (the window closed): each open company is closed
    /// first, then the server's input, and the exit is waited for, for a
    /// bounded time. `Ok(Some(words))` says what was not whole, a line
    /// each: a company whose last backup was incomplete, a server that
    /// exited badly, one still finishing by itself after the wait. Blocks.
    fn serve_stop(&self) -> Result<Option<String>, String> {
        Ok(None)
    }
    /// Why the server is gone, if it has exited on its own. Cheap: asked
    /// on every frame.
    fn serve_exited(&self) -> Option<String> {
        None
    }
    /// Who is connected to the open companies, and which tokens are live:
    /// two quick requests to the server, an `Err` (in words) when it is
    /// starting, gone or does not answer in a few seconds. Blocks, for that
    /// long at most: the window asks off its UI thread.
    fn serve_roster(&self) -> Result<Roster, String> {
        Ok(Roster::default())
    }
    /// End the token `name`, whose id is `id`, of the company `book` (what
    /// `wanderbooks token revoke` does, for that one key): `Ok` says what
    /// was done, in words; a key already replaced or revoked is an `Err`
    /// that says so. Blocks.
    fn serve_revoke(&self, _book: &str, _name: &str, _id: &str) -> Result<String, String> {
        Err("not here".into())
    }
    /// The person's answer to a web assistant waiting to be allowed:
    /// `approve` it or refuse it; `post` lets it post entries too, not
    /// only read and draft. `Ok` says what was done, in words. Blocks.
    fn web_decide(&self, _id: &str, _approve: bool, _post: bool) -> Result<String, String> {
        Err("not here".into())
    }
    /// Let a web connection post entries, or take that away. Blocks.
    fn web_set_post(&self, _approval: &str, _post: bool) -> Result<String, String> {
        Err("not here".into())
    }
    /// The company's web assistants as they stand: `None` when this window
    /// has no way to offer them (the switch is not drawn). Reads memory;
    /// never waits.
    fn web_state(&self, _book: &str) -> Option<WebConnect> {
        None
    }
    /// Turn web assistants on for the company: `Ok` says what happens next
    /// in words. Blocks (a request or two of the server).
    fn web_turn_on(&self, _book: &str) -> Result<String, String> {
        Err("not here".into())
    }
    /// Turn them off for the company. Blocks.
    fn web_turn_off(&self, _book: &str) -> Result<String, String> {
        Err("not here".into())
    }
    /// A new address for web assistants: the old one stops working. Blocks.
    fn web_new_address(&self, _book: &str) -> Result<String, String> {
        Err("not here".into())
    }
    /// This program run with `words`, as a line to type in a terminal (the
    /// program's own path, the words, the data root if one was named): what
    /// the Connect page shows for an assistant it has no button for.
    fn command_line(&self, _words: &[&str]) -> Result<String, String> {
        Err("not here".into())
    }
    /// The Claude desktop extension for the company `book` (shown as
    /// `company`): the one-click package written where a person can open it,
    /// the key made first if there was none. Blocks.
    fn claude_desktop_extension(
        &self,
        _book: &str,
        _company: &str,
    ) -> Result<ExtensionMade, String> {
        Err("not here".into())
    }
    /// The key an assistant needs to reach the company `book` exists (made
    /// now if it did not), able to read, draft and post but not to see the
    /// access record: `Ok(true)` when it was made now. It never replaces a
    /// key: one that exists with no copy here is an `Err` that says so.
    /// Blocks.
    fn make_key(&self, _book: &str) -> Result<bool, String> {
        Err("not here".into())
    }
    /// New, empty books `id` in `currency`.
    fn new_books(&self, id: &str, currency: &str) -> Result<String, String>;
    /// Back the books `book` up now.
    fn back_up_now(&self, book: &str) -> Result<Vec<String>, String>;
    /// Start a new backup set beside the old one in the backup folder and
    /// back the books up to it (their history is the beginning of the old
    /// set's): the old set is never touched.
    fn start_new_backup_set(&self, _book: &str) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
    /// How the books `book`'s backups stand. Blocks.
    fn backup_state(&self, _book: &str) -> Result<BackupState, String> {
        Err("not here".into())
    }
    /// Set the books' backups up: the backup folder, and the passphrase
    /// (set, or taken off). What was done, a line each. Blocks.
    fn set_up_backups(
        &self,
        _book: &str,
        _folder: Option<String>,
        _passphrase: Option<Secret>,
        _remove_passphrase: bool,
    ) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
    /// Save a backup of the books as one file at `file`. Blocks.
    fn save_backup(&self, _book: &str, _file: &str) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
    /// Preview restoring the backup at `source` (as `id`, else its own
    /// books' id), replacing the books of that id or not.
    fn plan_restore(
        &self,
        source: &str,
        id: Option<String>,
        replace: bool,
        passphrase: Option<Secret>,
    ) -> Result<RestorePlan, String>;
    /// Restore as `plan` previewed it.
    fn restore(&self, plan: &RestorePlan) -> Result<Vec<String>, String>;
    /// Let `agent` reach the books `book`.
    fn connect(&self, agent: Agent, book: &str) -> Result<Vec<String>, String>;
    /// The owner's go-ahead for the books `book`'s format upgrade, with the
    /// owner passphrase they typed (the server checks it).
    fn upgrade_format(&self, book: &str, passphrase: &str) -> Result<Vec<String>, String>;
    /// Where a first run stands (P11b: onboarding with no terminal).
    fn first_run(&self) -> FirstRun {
        FirstRun::default()
    }
    /// Make the books' private folder (what `wanderbooks setup` does).
    fn set_up(&self) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
    /// Set the owner passphrase for the first time, as typed (twice) in the
    /// viewer.
    fn set_passphrase(&self, _new: &str) -> Result<(), String> {
        Err("not here".into())
    }
    /// Hold the books `book` open while the viewer runs (the viewer's lease).
    fn hold(&self, _book: &str) {}
    /// The update waiting for the owner's accept, if one is (read from the
    /// data root; cheap, called every few seconds).
    fn update_waiting(&self) -> Option<UpdateWaiting> {
        None
    }
    /// "Check for updates": look at the release feed now and stage a newer
    /// version if there is one. What came of it, in plain words.
    fn check_for_updates(&self) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
    /// A newer version exists, and where to get it (WB-pkg-3): what the
    /// program's daily look found. Cheap: called every few seconds.
    fn newer_version(&self) -> Option<NewerVersion> {
        None
    }
    /// Accept the waiting update: the books' host installs it and restarts
    /// onto it when no call is running, the books staying open.
    fn apply_update(&self) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
    /// How to run `agent` in the books home of `book` (made if need be): the
    /// dock starts it on a terminal of its own (D-27).
    fn agent_start(&self, _agent: Agent, _book: &str) -> Result<AgentStart, String> {
        Err("not here".into())
    }
}

/// A newer version of the program that the person may get and install over
/// this one (WB-pkg-3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewerVersion {
    /// Its version.
    pub version: String,
    /// The page to get it from: the program's own, never a feed's.
    pub page: String,
}

/// The Claude desktop extension the Connect page made (WB-pkg-5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtensionMade {
    /// The package file, in full.
    pub file: String,
    /// The folder it is in.
    pub folder: String,
}

/// The owner the program gave the viewer, for every company's view that
/// isn't given one of its own. It is the program's (one per process, as
/// the program is one), not a company's.
static OWNER: OnceLock<Arc<dyn Owner>> = OnceLock::new();

/// Give the viewer its owner (once, at start; INVARIANT 4).
pub fn set_owner(owner: Arc<dyn Owner>) {
    let _ = OWNER.set(owner);
}

/// The viewer's owner, if the program gave it one.
pub fn current() -> Option<Arc<dyn Owner>> {
    OWNER.get().cloned()
}

/// The id of books of the data root (their folder's name), or None for
/// books outside one, the demo's (INVARIANT 4).
pub fn book_id(books: &Books) -> Option<String> {
    book_id_of_dir(&books.data_dir)
}

/// [`book_id`] of the books in `dir`.
pub fn book_id_of_dir(dir: &std::path::Path) -> Option<String> {
    ledger_store::root::inside_a_root(dir)
        .then(|| dir.file_name()?.to_str().map(str::to_string))
        .flatten()
}

/// What the first line of a restore that is not of the newest backup begins
/// with (ledger-host `older_backup_words`): the window shows it prominently.
pub const OLDER_BACKUP: &str = "NOT THE NEWEST BACKUP";

/// The words a person is told when setting a passphrase: what it does, and
/// that it cannot be recovered (D-92).
pub const PASSPHRASE_WARNING: &str = "Every file in the backup folder is sealed: only this passphrase opens it, and the files say nothing about your books but how many and how big. Your computer keeps the key so backups stay automatic. A forgotten passphrase cannot be recovered, by anyone, and backups made without it before this stay as they were. Write it down somewhere safe.";
