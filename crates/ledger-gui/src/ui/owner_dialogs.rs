//! The Books menu's actions in the GPUI viewer (crate::owner's, drawn
//! natively): back up now, Backups…, Save a backup…, Restore…, New books…,
//! Connect an assistant…, the format upgrade, Check for updates and
//! Update; the standing notices above the page; the dialogs.
//!
//! ```text
//! GOAL: the egui Books menu's every action and safety, in GPUI.
//! SOURCE: crate::owner (plan P2 "Viewer menu", D-19, D-32, plan 3.9,
//!         D-39); WB-app (the viewer's product rules).
//! INVARIANTS:
//!   1. Every action goes through the Owner; nothing here writes a file of
//!      the books (owner INVARIANT 1).
//!   2. Each runs off the UI thread as one of its tab's jobs; a job that
//!      changes the books holds the tab and the window (jobs::Hold::Keep),
//!      a read-only one is not begun once its tab has closed (owner
//!      INVARIANT 6).
//!   3. A restore is done only as it was checked: a check whose source, id
//!      or "replace" was edited since is dropped, and any edit drops the
//!      plan (owner INVARIANT 3).
//!   4. Passphrases are typed into masked fields (ui/input.rs), taken out
//!      only to be handed to the Owner, and wiped when dropped.
//!   5. The format upgrade is asked once each time a tab's books are seen
//!      waiting for it; "Not now" changes nothing; a refusal stays in the
//!      dialog (owner INVARIANT 5).
//! ```

use super::app::WbApp;
use super::input::{TextField, TextFieldColors, TextFieldEvent};
use super::kit::{self, Tone};
use super::theme::Palette;
use crate::jobs::{Hold, Spawner, Wake};
use crate::owner::{
    BackupState, NewerVersion, OLDER_BACKUP, Owner, PASSPHRASE_WARNING, RestorePlan, Secret,
    UpdateWaiting,
};
use egui_phosphor::regular as icon;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Role, SharedString, StatefulInteractiveElement, Styled,
    Subscription, div, px,
};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

/// Wakes the window when dropped: a worker's last act, even on panic.
struct CallWake(Wake);

impl Drop for CallWake {
    fn drop(&mut self) {
        (self.0)();
    }
}

/// What an owner action came to.
pub type Outcome = Result<Vec<String>, String>;

/// How long a reading of the waiting update (or a newer version) is kept.
pub const UPDATE_LOOK: Duration = Duration::from_secs(5);

/// What a job does to the books (owner INVARIANT 6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// It only reads: stopped with its tab.
    Reads,
    /// It changes something and is never abandoned.
    Changes(&'static str),
}

impl Effect {
    fn hold(self) -> Hold {
        match self {
            Effect::Reads => Hold::Free,
            Effect::Changes(what) => Hold::Keep(format!("{what}: wait for it to finish")),
        }
    }
}

/// The colors of a dialog's fields.
pub fn field_colors(p: &Palette) -> TextFieldColors {
    TextFieldColors {
        text: p.text,
        placeholder: p.faint,
        background: p.surface,
        border: p.border,
        border_focused: p.accent,
        selection: p.accent_soft,
        caret: p.accent,
    }
}

/// A field, plain or masked.
fn field(
    label: &str,
    hint: &str,
    masked: bool,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> Entity<TextField> {
    let (label, hint, colors) = (label.to_string(), hint.to_string(), field_colors(p));
    cx.new(move |cx| {
        let f = TextField::new(label, colors, cx).placeholder(hint);
        if masked { f.masked() } else { f }
    })
}

/// "New books…".
pub struct NewBooksForm {
    pub id: Entity<TextField>,
    pub currency: Entity<TextField>,
}

/// "Backups…".
pub struct BackupForm {
    pub state: Option<Result<BackupState, String>>,
    loading: Option<Receiver<Result<BackupState, String>>>,
    pub folder: Entity<TextField>,
    pub protect: bool,
    pub pass: Entity<TextField>,
    pub again: Entity<TextField>,
}

/// "Restore…".
pub struct RestoreForm {
    pub source: Entity<TextField>,
    pub passphrase: Entity<TextField>,
    pub id: Entity<TextField>,
    pub replace: bool,
    planning: Option<Checking>,
    pub plan: Option<RestorePlan>,
    pub problem: Option<String>,
    _subs: Vec<Subscription>,
}

/// A restore's check under way, and what it was asked.
type Checking = (
    Receiver<Result<RestorePlan, String>>,
    (String, String, bool),
);

/// A job to start: its name, its effect, the work.
type Run = (&'static str, Effect, Box<dyn FnOnce() -> Outcome + Send>);

/// The format upgrade's go-ahead.
pub struct UpgradeForm {
    pub upgrade: ledger_store::FormatUpgrade,
    pub passphrase: Entity<TextField>,
    working: Option<Receiver<Outcome>>,
    pub problem: Option<String>,
    _sub: Subscription,
}

impl UpgradeForm {
    /// Whether the upgrade is under way.
    pub fn working(&self) -> bool {
        self.working.is_some()
    }
}

/// A dialog of the Books menu, over the window.
#[derive(Default)]
pub enum OwnerDialog {
    #[default]
    None,
    NewBooks(NewBooksForm),
    Backups(Box<BackupForm>),
    Restore(Box<RestoreForm>),
    Upgrade(Box<UpgradeForm>),
}

impl OwnerDialog {
    /// Its name (tests, selectors).
    pub fn name(&self) -> &'static str {
        match self {
            OwnerDialog::None => "none",
            OwnerDialog::NewBooks(_) => "new-books",
            OwnerDialog::Backups(_) => "backups",
            OwnerDialog::Restore(_) => "restore",
            OwnerDialog::Upgrade(_) => "upgrade",
        }
    }
}

/// One tab's Books menu state: its dialog, the job under way, the last
/// outcome, the upgrade asked, the update read.
#[derive(Default)]
pub struct OwnerUi {
    pub dialog: OwnerDialog,
    job: Option<(String, Receiver<Outcome>)>,
    /// The last job's name and outcome.
    pub done: Option<(String, Outcome)>,
    asked_upgrade: Option<String>,
    update: Option<(Instant, Option<UpdateWaiting>)>,
    newer: Option<(Instant, Option<NewerVersion>)>,
    /// The export under way and the last export's outcome (crate::menu).
    export: Option<(String, Receiver<crate::menu::Done>)>,
    pub exported: Option<(String, crate::menu::Done)>,
}

impl OwnerUi {
    /// Whether a job is under way.
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Whether an export is under way.
    pub fn exporting(&self) -> bool {
        self.export.is_some()
    }

    /// Run `work` as one of the tab's jobs (INVARIANT 2).
    pub fn start(
        &mut self,
        jobs: &Spawner,
        wake: Wake,
        what: &str,
        effect: Effect,
        work: Box<dyn FnOnce() -> Outcome + Send>,
    ) {
        let (tx, rx) = channel();
        let started = jobs.spawn(what, effect.hold(), move |stop| {
            if matches!(effect, Effect::Reads) && stop.requested() {
                return;
            }
            let _wake = CallWake(wake);
            let tx = tx;
            let _ = tx.send(work());
        });
        if !started {
            self.done = Some((what.into(), Err("the system gave no thread for it".into())));
            return;
        }
        self.job = Some((what.into(), rx));
        self.done = None;
    }

    /// Start an export (crate::menu::Job) as one of the tab's jobs, told
    /// to stop with the tab (menu INVARIANT 4).
    pub fn start_export(
        &mut self,
        jobs: &Spawner,
        wake: Wake,
        what: String,
        work: Box<dyn FnOnce(&crate::jobs::Stop) -> crate::menu::Done + Send>,
    ) {
        let (tx, rx) = channel();
        let started = jobs.spawn("export", Hold::Free, move |stop| {
            let _wake = CallWake(wake);
            let tx = tx;
            let _ = tx.send(work(stop));
        });
        if !started {
            self.exported = Some((what, Err("the system gave no thread for it".into())));
            return;
        }
        self.export = Some((what, rx));
        self.exported = None;
    }

    /// Take what the tab's jobs have sent. Whether anything came.
    pub fn poll(&mut self) -> bool {
        let mut any = false;
        if let Some((what, rx)) = &self.job {
            match rx.try_recv() {
                Ok(done) => {
                    self.done = Some((what.clone(), done));
                    self.job = None;
                    self.update = None;
                    self.newer = None;
                    any = true;
                }
                Err(TryRecvError::Disconnected) => {
                    self.done = Some((
                        what.clone(),
                        Err("it ended without an answer: look again, and try again".into()),
                    ));
                    self.job = None;
                    any = true;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some((what, rx)) = &self.export {
            match rx.try_recv() {
                Ok(done) => {
                    self.exported = Some((what.clone(), done));
                    self.export = None;
                    any = true;
                }
                Err(TryRecvError::Disconnected) => {
                    self.exported = Some((what.clone(), Err("it ended without an answer".into())));
                    self.export = None;
                    any = true;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        match &mut self.dialog {
            OwnerDialog::Backups(form) => {
                if let Some(rx) = &form.loading {
                    match rx.try_recv() {
                        Ok(state) => {
                            form.loading = None;
                            form.state = Some(state);
                            any = true;
                        }
                        Err(TryRecvError::Disconnected) => {
                            form.loading = None;
                            form.state = Some(Err(
                                "it ended without an answer: look again, and try again".into(),
                            ));
                            any = true;
                        }
                        Err(TryRecvError::Empty) => {}
                    }
                }
            }
            OwnerDialog::Restore(form) => {
                if let Some((rx, _)) = &form.planning {
                    match rx.try_recv() {
                        Ok(planned) => {
                            let (_, asked) = form.planning.take().expect("checked above");
                            form.apply_plan(planned, asked, None);
                            any = true;
                        }
                        Err(TryRecvError::Disconnected) => {
                            form.planning = None;
                            form.problem = Some(
                                "it ended without an answer: look again, and try again".into(),
                            );
                            any = true;
                        }
                        Err(TryRecvError::Empty) => {}
                    }
                }
            }
            OwnerDialog::Upgrade(form) => {
                let done = form.working.as_ref().and_then(|rx| match rx.try_recv() {
                    Ok(done) => Some(done),
                    Err(TryRecvError::Empty) => None,
                    Err(TryRecvError::Disconnected) => Some(Err(
                        "it ended without an answer, so it may or may not have been done: if these books still wait, try again"
                            .into(),
                    )),
                });
                if let Some(done) = done {
                    form.working = None;
                    any = true;
                    match done {
                        Ok(lines) => {
                            self.done = Some(("Format upgrade".into(), Ok(lines)));
                            self.dialog = OwnerDialog::None;
                        }
                        Err(why) => form.problem = Some(why),
                    }
                }
            }
            _ => {}
        }
        any
    }

    /// The update waiting, read now and then (UPDATE_LOOK), not every frame.
    pub fn update_waiting(&mut self, owner: &Arc<dyn Owner>) -> Option<UpdateWaiting> {
        if self
            .update
            .as_ref()
            .is_none_or(|(at, _)| at.elapsed() > UPDATE_LOOK)
        {
            self.update = Some((Instant::now(), owner.update_waiting()));
        }
        self.update.as_ref().and_then(|(_, u)| u.clone())
    }

    /// A newer version to get, read now and then.
    pub fn newer_version(&mut self, owner: &Arc<dyn Owner>) -> Option<NewerVersion> {
        if self
            .newer
            .as_ref()
            .is_none_or(|(at, _)| at.elapsed() > UPDATE_LOOK)
        {
            self.newer = Some((Instant::now(), owner.newer_version()));
        }
        self.newer.as_ref().and_then(|(_, n)| n.clone())
    }
}

impl RestoreForm {
    /// A check came back for what was `asked`: kept only when it is still
    /// what the fields say (INVARIANT 3). `now`: what they say, when the
    /// caller read it; else what was asked (the fields can't be read here).
    fn apply_plan(
        &mut self,
        planned: Result<RestorePlan, String>,
        asked: (String, String, bool),
        now: Option<(String, String, bool)>,
    ) {
        let still = now.is_none_or(|n| n == asked);
        match planned {
            Ok(plan) if still => {
                self.plan = Some(plan);
                self.problem = None;
            }
            Err(why) if still => self.problem = Some(why),
            _ => {}
        }
    }

    fn asked(&self, cx: &gpui::App) -> (String, String, bool) {
        (
            self.source.read(cx).text().to_string(),
            self.id.read(cx).text().to_string(),
            self.replace,
        )
    }
}

/// The Owner and the front tab's books' id, when the Books menu is there:
/// an owner given and books of a data root (owner INVARIANT 4).
pub fn menu_target(app: &WbApp) -> Option<(Arc<dyn Owner>, String)> {
    let owner = app.owner()?;
    let book = crate::owner::book_id_of_dir(&app.tab()?.source.data_dir)?;
    Some((owner, book))
}

/// Before a frame: a dialog of an upgrade done elsewhere goes; books that
/// wait for a format upgrade are asked once each (INVARIANT 5).
pub fn tick(app: &mut WbApp, cx: &mut Context<WbApp>) {
    let Some((_, book)) = menu_target(app) else {
        return;
    };
    let p = app.palette();
    let Some(t) = app.tab_mut() else { return };
    let upgrade = t.books.as_ref().and_then(|b| b.format_upgrade.clone());
    let ui = &mut t.owner;
    if upgrade.is_none()
        && let OwnerDialog::Upgrade(form) = &ui.dialog
        && form.working.is_none()
    {
        ui.dialog = OwnerDialog::None;
    }
    if let Some(upgrade) = upgrade
        && ui.asked_upgrade.as_deref() != Some(book.as_str())
        && matches!(ui.dialog, OwnerDialog::None)
        && ui.job.is_none()
    {
        ui.asked_upgrade = Some(book);
        ui.dialog = OwnerDialog::Upgrade(Box::new(upgrade_form(upgrade, &p, cx)));
    }
}

fn upgrade_form(
    upgrade: ledger_store::FormatUpgrade,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> UpgradeForm {
    let passphrase = field("Your owner passphrase", "", true, p, cx);
    let _sub = cx.subscribe(
        &passphrase,
        |this: &mut WbApp, _, e: &TextFieldEvent, cx| {
            if matches!(e, TextFieldEvent::Submitted) {
                press(this, Press::Upgrade, cx);
            }
        },
    );
    UpgradeForm {
        upgrade,
        passphrase,
        working: None,
        problem: None,
        _sub,
    }
}

/// A Books menu item, by its key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    BackUpNow,
    Backups,
    SaveBackup,
    Restore,
    NewBooks,
    Connect,
    Upgrade,
    CheckUpdates,
    Update,
}

impl Item {
    pub fn key(self) -> &'static str {
        match self {
            Item::BackUpNow => "owner-back-up-now",
            Item::Backups => "owner-backups",
            Item::SaveBackup => "owner-save-backup",
            Item::Restore => "owner-restore",
            Item::NewBooks => "owner-new-books",
            Item::Connect => "owner-connect",
            Item::Upgrade => "owner-upgrade",
            Item::CheckUpdates => "owner-check-updates",
            Item::Update => "owner-update",
        }
    }
}

/// The items of the Books menu as it stands: (item, words, hover).
pub fn items(app: &mut WbApp) -> Vec<(Item, String, &'static str)> {
    let Some((owner, _)) = menu_target(app) else {
        return Vec::new();
    };
    let Some(t) = app.tab_mut() else {
        return Vec::new();
    };
    let mut out = vec![
        (
            Item::BackUpNow,
            format!("{} Back up now", icon::CLOUD_ARROW_UP),
            "Back these books up now, to the backup folder",
        ),
        (
            Item::Backups,
            format!("{} Backups…", icon::CLOUD_ARROW_UP),
            "Choose where these books back up to, protect the backups with a passphrase, and see how they stand",
        ),
        (
            Item::SaveBackup,
            format!("{} Save a backup…", icon::CLOUD_ARROW_UP),
            "Save these books as one backup file to keep or carry",
        ),
        (
            Item::Restore,
            format!("{} Restore…", icon::CLOCK_COUNTER_CLOCKWISE),
            "Bring back books from a backup, proven whole first",
        ),
        (
            Item::NewBooks,
            format!("{} New books…", icon::BOOK_OPEN),
            "Start new, empty books beside these",
        ),
        (
            Item::Connect,
            format!("{} Connect an assistant…", icon::PLUGS_CONNECTED),
            "Open the page that connects Claude Code, Codex or another assistant to these books",
        ),
    ];
    if t.books.as_ref().is_some_and(|b| b.format_upgrade.is_some()) {
        out.push((
            Item::Upgrade,
            format!("{} Upgrade the books' format…", icon::ARROW_FAT_UP),
            "These books wait for a format upgrade: give the go-ahead, with your owner passphrase",
        ));
    }
    out.push((
        Item::CheckUpdates,
        format!("{} Check for updates", icon::ARROWS_CLOCKWISE),
        "Look for a newer version of Wanderbooks now",
    ));
    if let Some(u) = t.owner.update_waiting(&owner) {
        out.push((
            Item::Update,
            format!("{} Update to {}", icon::ARROW_FAT_UP, u.version),
            "Start using the version that is downloaded and checked: the books stay open",
        ));
    }
    out
}

/// Do what the Books menu item `item` says, for the front tab.
pub fn choose(app: &mut WbApp, item: Item, cx: &mut Context<WbApp>) {
    app.close_menus();
    let Some((owner, book)) = menu_target(app) else {
        return;
    };
    let (p, wake) = (app.palette(), app.waker());
    let Some(t) = app.tab_mut() else { return };
    if t.owner.busy() || matches!(&t.owner.dialog, OwnerDialog::Upgrade(f) if f.working()) {
        return;
    }
    let jobs = t.jobs().spawner();
    let start = |ui: &mut OwnerUi, what: &str, effect, work| {
        ui.start(&jobs, wake.clone(), what, effect, work)
    };
    match item {
        Item::BackUpNow => {
            let (o, b) = (owner.clone(), book.clone());
            start(
                &mut t.owner,
                "Back up now",
                Effect::Reads,
                Box::new(move || o.back_up_now(&b)),
            );
        }
        Item::CheckUpdates => {
            let o = owner.clone();
            start(
                &mut t.owner,
                "Check for updates",
                Effect::Changes("Checking for updates"),
                Box::new(move || o.check_for_updates()),
            );
        }
        Item::Update => {
            let o = owner.clone();
            start(
                &mut t.owner,
                "Update",
                Effect::Changes("Updating Wanderbooks"),
                Box::new(move || o.apply_update()),
            );
        }
        Item::Backups => {
            let form = BackupForm {
                state: None,
                loading: None,
                folder: field("Backup folder", "choose a folder", false, &p, cx),
                protect: false,
                pass: field(
                    "Passphrase",
                    "passphrase (at least 12 characters)",
                    true,
                    &p,
                    cx,
                ),
                again: field(
                    "The same passphrase again",
                    "the same passphrase again",
                    true,
                    &p,
                    cx,
                ),
            };
            let t = app.tab_mut().expect("a tab");
            t.owner.dialog = OwnerDialog::Backups(Box::new(form));
            read_backup_state(app, cx);
        }
        Item::NewBooks => {
            let id = field("Their id", "my-company", false, &p, cx);
            let currency = field("Their base currency", "USD", false, &p, cx);
            currency.update(cx, |f, cx| f.set_text("USD", cx));
            app.tab_mut().expect("a tab").owner.dialog =
                OwnerDialog::NewBooks(NewBooksForm { id, currency });
        }
        Item::Restore => {
            let source = field(
                "The backup",
                "/media/backup, or /home/you/acme.wbbackup",
                false,
                &p,
                cx,
            );
            let passphrase = field("Passphrase, if the backup has one", "", true, &p, cx);
            let id = field("As the books", "its own books' id", false, &p, cx);
            let subs = [&source, &passphrase, &id]
                .into_iter()
                .map(|f| {
                    cx.subscribe(f, |this: &mut WbApp, _, e: &TextFieldEvent, cx| {
                        if matches!(e, TextFieldEvent::Changed) {
                            let clear = {
                                let Some(t) = this.tab() else { return };
                                let OwnerDialog::Restore(form) = &t.owner.dialog else {
                                    return;
                                };
                                // `take_secret` empties `passphrase` as `CheckRestore` starts;
                                // only a real edit drops an in-flight check or a plan.
                                match &form.planning {
                                    Some((_, asked)) => {
                                        *asked != form.asked(cx)
                                            || !form.passphrase.read(cx).is_empty()
                                    }
                                    None => true,
                                }
                            };
                            if clear
                                && let Some(t) = this.tab_mut()
                                && let OwnerDialog::Restore(form) = &mut t.owner.dialog
                            {
                                form.plan = None;
                                form.planning = None;
                                form.problem = None;
                                cx.notify();
                            }
                        }
                    })
                })
                .collect();
            app.tab_mut().expect("a tab").owner.dialog =
                OwnerDialog::Restore(Box::new(RestoreForm {
                    source,
                    passphrase,
                    id,
                    replace: false,
                    planning: None,
                    plan: None,
                    problem: None,
                    _subs: subs,
                }));
        }
        Item::Upgrade => {
            if let Some(u) = t.books.as_ref().and_then(|b| b.format_upgrade.clone()) {
                let form = upgrade_form(u, &p, cx);
                app.tab_mut().expect("a tab").owner.dialog = OwnerDialog::Upgrade(Box::new(form));
            }
        }
        Item::Connect => {
            // The Connect page is not drawn by the GPUI viewer yet: the
            // dock (bottom of the window) runs and connects an assistant.
            if let Some(d) = t.dock.clone() {
                d.update(cx, |d, cx| d.set_open(true, cx));
            }
            t.owner.done = Some((
                "Connect an assistant".into(),
                Ok(vec!["The assistant panel along the bottom of the window runs Claude Code or Codex in these books.".into()]),
            ));
        }
        Item::SaveBackup => {
            let name = format!(
                "{}-{}.{}",
                book,
                chrono::Local::now().format("%Y-%m-%d"),
                ledger_store::backup::FILE_EXTENSION
            );
            let dir = crate::export::downloads_dir();
            let chosen = cx.prompt_for_new_path(&dir, Some(&name));
            cx.spawn(async move |this, cx| {
                if let Ok(Ok(Some(path))) = chosen.await {
                    let _ = this.update(cx, |app, cx| save_backup_to(app, path, cx));
                }
            })
            .detach();
        }
    }
    cx.notify();
}

/// Save a backup of the front tab's books as the file `path` (the file
/// chosen in the system's dialog; tests call it directly).
pub fn save_backup_to(app: &mut WbApp, path: std::path::PathBuf, cx: &mut Context<WbApp>) {
    let Some((owner, book)) = menu_target(app) else {
        return;
    };
    let wake = app.waker();
    let Some(t) = app.tab_mut() else { return };
    if t.owner.busy() || matches!(&t.owner.dialog, OwnerDialog::Upgrade(f) if f.working()) {
        return;
    }
    let jobs = t.jobs().spawner();
    let file = path.display().to_string();
    t.owner.start(
        &jobs,
        wake,
        "Save a backup",
        Effect::Reads,
        Box::new(move || owner.save_backup(&book, &file)),
    );
    cx.notify();
}

/// Read how the backups stand, off the UI thread (a read: stopped with the
/// tab).
fn read_backup_state(app: &mut WbApp, cx: &mut Context<WbApp>) {
    let Some((owner, book)) = menu_target(app) else {
        return;
    };
    let wake = app.waker();
    let Some(t) = app.tab_mut() else { return };
    let jobs = t.jobs().spawner();
    let OwnerDialog::Backups(form) = &mut t.owner.dialog else {
        return;
    };
    let (tx, rx) = channel();
    let started = jobs.spawn("backup state", Hold::Free, move |stop| {
        if stop.requested() {
            return;
        }
        let _wake = CallWake(wake);
        let tx = tx;
        let _ = tx.send(owner.backup_state(&book));
    });
    if started {
        form.loading = Some(rx);
    } else {
        form.state = Some(Err("the system gave no thread for it".into()));
    }
    cx.notify();
}

/// A dialog's button (tests click these by selector).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Cancel,
    MakeBooks,
    CheckRestore,
    DoRestore,
    ToggleReplace,
    ToggleProtect,
    SaveBackups,
    PassphraseOff,
    NewBackupSet,
    Upgrade,
    NotNow,
    ChooseFolder,
    ChooseFile,
}

/// Answer the front tab's dialog's button `press`.
pub fn press(app: &mut WbApp, press: Press, cx: &mut Context<WbApp>) {
    let Some((owner, book)) = menu_target(app) else {
        return;
    };
    let wake = app.waker();
    let Some(t) = app.tab_mut() else { return };
    let jobs = t.jobs().spawner();
    let ui = &mut t.owner;
    let mut run: Option<Run> = None;
    let mut close = false;
    match (&mut ui.dialog, press) {
        (OwnerDialog::Upgrade(form), Press::Cancel | Press::NotNow) if form.working.is_some() => {}
        (_, Press::Cancel | Press::NotNow) => close = true,
        (OwnerDialog::NewBooks(form), Press::MakeBooks) => {
            let id = form.id.read(cx).text().trim().to_string();
            let cur = form.currency.read(cx).text().trim().to_string();
            if !id.is_empty() && !cur.is_empty() {
                let o = owner.clone();
                run = Some((
                    "New books",
                    Effect::Changes("Making new books"),
                    Box::new(move || o.new_books(&id, &cur).map(|l| vec![l])),
                ));
                close = true;
            }
        }
        (OwnerDialog::Restore(form), Press::ToggleReplace) if form.planning.is_none() => {
            form.replace = !form.replace;
            form.plan = None;
        }
        (OwnerDialog::Restore(form), Press::CheckRestore)
            if form.planning.is_none() && form.plan.is_none() =>
        {
            let source = form.source.read(cx).text().trim().to_string();
            if !source.is_empty() {
                let asked = form.asked(cx);
                // The passphrase is handed to the check and kept for the
                // restore, in the plan; the field is emptied.
                let pass = form.passphrase.update(cx, |f, cx| f.take_secret(cx));
                let pass = Some(pass).filter(|p| !p.0.is_empty());
                let id = Some(asked.1.trim().to_string()).filter(|i| !i.is_empty());
                let (o, r) = (owner.clone(), asked.2);
                let (tx, rx) = channel();
                let w = wake.clone();
                let started = jobs.spawn("restore check", Hold::Free, move |stop| {
                    if stop.requested() {
                        return;
                    }
                    let _wake = CallWake(w);
                    let tx = tx;
                    let _ = tx.send(o.plan_restore(&source, id, r, pass));
                });
                if started {
                    form.planning = Some((rx, asked));
                    form.problem = None;
                } else {
                    form.problem = Some("the system gave no thread for it".into());
                }
            }
        }
        (OwnerDialog::Restore(form), Press::DoRestore) => {
            if let Some(plan) = form.plan.clone() {
                let o = owner.clone();
                run = Some((
                    "Restore",
                    Effect::Changes("Restoring these books"),
                    Box::new(move || o.restore(&plan)),
                ));
                close = true;
            }
        }
        (OwnerDialog::Backups(form), Press::ToggleProtect) => form.protect = !form.protect,
        (OwnerDialog::Backups(form), Press::NewBackupSet) => {
            if matches!(&form.state, Some(Ok(s)) if s.ahead) {
                let (o, b) = (owner.clone(), book.clone());
                run = Some((
                    "Backups",
                    Effect::Changes("Starting a new backup set"),
                    Box::new(move || o.start_new_backup_set(&b)),
                ));
                close = true;
            }
        }
        (OwnerDialog::Backups(form), Press::PassphraseOff) => {
            if matches!(&form.state, Some(Ok(s)) if s.sealed) {
                let (o, b) = (owner.clone(), book.clone());
                run = Some((
                    "Backups",
                    Effect::Changes("Setting up the backups"),
                    Box::new(move || o.set_up_backups(&b, None, None, true)),
                ));
                close = true;
            }
        }
        (OwnerDialog::Backups(form), Press::SaveBackups) => {
            if backups_ready(form, cx) {
                let folder = form.folder.read(cx).text().trim().to_string();
                let known = matches!(&form.state, Some(Ok(s)) if s.folder.as_deref() == Some(folder.as_str()));
                let pass: Option<Secret> = if form.protect {
                    let s = form.pass.update(cx, |f, cx| f.take_secret(cx));
                    Some(s).filter(|s| !s.0.is_empty())
                } else {
                    None
                };
                // The second typing is wiped; nothing keeps it.
                drop(form.again.update(cx, |f, cx| f.take_secret(cx)));
                form.protect = false;
                let folder = Some(folder).filter(|f| !f.is_empty() && !known);
                let (o, b) = (owner.clone(), book.clone());
                run = Some((
                    "Backups",
                    Effect::Changes("Setting up the backups"),
                    Box::new(move || o.set_up_backups(&b, folder, pass, false)),
                ));
                close = true;
            }
        }
        (OwnerDialog::Upgrade(form), Press::Upgrade) if form.working.is_none() => {
            if !form.passphrase.read(cx).is_empty() {
                // Handed over, and gone from the field (wiped once used).
                let pass = form.passphrase.update(cx, |f, cx| f.take_secret(cx));
                let (o, b, w) = (owner.clone(), book.clone(), wake.clone());
                let (tx, rx) = channel();
                let started = jobs.spawn(
                    "format upgrade",
                    Hold::Keep("Upgrading these books' format: wait for it to finish".into()),
                    move |_| {
                        let _wake = CallWake(w);
                        let tx = tx;
                        let pass = pass;
                        let _ = tx.send(o.upgrade_format(&b, &pass.0));
                    },
                );
                if started {
                    form.working = Some(rx);
                    form.problem = None;
                } else {
                    form.problem = Some("the system gave no thread for it".into());
                }
            }
        }
        (OwnerDialog::Backups(form), Press::ChooseFolder) => {
            let target = form.folder.clone();
            choose_path(target, false, cx);
        }
        (OwnerDialog::Restore(form), Press::ChooseFolder) if form.planning.is_none() => {
            let target = form.source.clone();
            choose_path(target, false, cx);
        }
        (OwnerDialog::Restore(form), Press::ChooseFile) if form.planning.is_none() => {
            let target = form.source.clone();
            choose_path(target, true, cx);
        }
        _ => {}
    }
    if close {
        ui.dialog = OwnerDialog::None;
    }
    if let Some((what, effect, work)) = run {
        ui.start(&jobs, wake, what, effect, work);
    }
    cx.notify();
}

/// The system's folder (or file) dialog; what is chosen goes into `target`.
fn choose_path(target: Entity<TextField>, file: bool, cx: &mut Context<WbApp>) {
    let chosen = cx.prompt_for_paths(gpui::PathPromptOptions {
        files: file,
        directories: !file,
        multiple: false,
        prompt: None,
    });
    cx.spawn(async move |_, cx| {
        if let Ok(Ok(Some(paths))) = chosen.await
            && let Some(p) = paths.into_iter().next()
        {
            target.update(cx, |f, cx| f.set_text(&p.display().to_string(), cx));
        }
    })
    .detach();
}

/// Whether "Save these choices" may go: a new folder, or a passphrase of
/// at least 12 characters typed twice the same.
pub fn backups_ready(form: &BackupForm, cx: &gpui::App) -> bool {
    let folder = form.folder.read(cx).text().trim().to_string();
    let known = matches!(&form.state, Some(Ok(s)) if s.folder.as_deref() == Some(folder.as_str()));
    let (pass, again) = (form.pass.read(cx), form.again.read(cx));
    let pass_ready = !form.protect || (pass.char_count() >= 12 && pass.same_text(again));
    let wants = (!folder.is_empty() && !known) || form.protect;
    wants && pass_ready
}

/// Fill the backup folder field from how the backups stand, once read.
pub fn settle_backups(app: &mut WbApp, cx: &mut Context<WbApp>) {
    let Some(t) = app.tab_mut() else { return };
    if let OwnerDialog::Backups(form) = &mut t.owner.dialog
        && let Some(Ok(s)) = &form.state
        && let Some(f) = &s.folder
        && form.folder.read(cx).is_empty()
    {
        let (field, f) = (form.folder.clone(), f.clone());
        field.update(cx, |fl, cx| fl.set_text(&f, cx));
    }
}

// ---- drawing ----------------------------------------------------------------

fn notice_card(
    id: &'static str,
    head: String,
    body: &'static str,
    p: &Palette,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .role(Role::Status)
        .aria_label(head.clone())
        .w_full()
        .rounded(px(12.0))
        .bg(p.warning_soft)
        .px(px(20.0))
        .py(px(10.0))
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.warning)
                .child(head),
        )
        .child(div().text_size(px(13.0)).text_color(p.text).child(body))
}

/// The standing notices above the page (update waiting, a newer version,
/// a format upgrade) and the last outcome of the Books and Export menus.
pub fn notices(app: &mut WbApp, p: &Palette, cx: &mut Context<WbApp>) -> Vec<AnyElement> {
    let mut out = Vec::new();
    let target = menu_target(app);
    let Some(t) = app.tab_mut() else {
        return out;
    };
    if let Some((owner, _)) = &target {
        if let Some(u) = t.owner.update_waiting(owner) {
            let free = !t.owner.busy();
            out.push(
                notice_card(
                    "notice-update",
                    format!("{} Version {} of Wanderbooks is ready.", icon::ARROW_FAT_UP, u.version),
                    "It is downloaded and checked. The books stay open while it starts, and no work in progress is cut off.",
                    p,
                )
                .when(free, |d| {
                    d.child(kit::button("notice-update-now", "Update now", Tone::Accent, p, cx.listener(|this, _, _, cx| choose(this, Item::Update, cx))))
                })
                .into_any_element(),
            );
        } else if let Some(n) = t.owner.newer_version(owner) {
            let page = n.page.clone();
            out.push(
                notice_card(
                    "notice-newer",
                    format!("{} Version {} of Wanderbooks is available.", icon::ARROW_FAT_UP, n.version),
                    "Download it and install it over this one. Your books, keys and connections stay as they are.",
                    p,
                )
                .child(kit::button("notice-download", "Open the download page", Tone::Accent, p, move |_, _, cx| cx.open_url(&page)))
                .into_any_element(),
            );
        }
        if t.books.as_ref().is_some_and(|b| b.format_upgrade.is_some()) {
            let open = matches!(t.owner.dialog, OwnerDialog::None) && !t.owner.busy();
            out.push(
                notice_card(
                    "notice-upgrade",
                    format!("{} These books wait for a format upgrade.", icon::WARNING),
                    "An older version of Wanderbooks wrote them. They work on their old format until you agree; what needs the new one is refused.",
                    p,
                )
                .when(open, |d| {
                    d.child(kit::button("notice-upgrade-open", "Upgrade…", Tone::Accent, p, cx.listener(|this, _, _, cx| choose(this, Item::Upgrade, cx))))
                })
                .into_any_element(),
            );
        }
    }
    let said = if let Some((what, _)) = &t.owner.job {
        Some((format!("{what}: working…"), false))
    } else {
        t.owner.done.as_ref().map(|(what, done)| match done {
            Ok(lines) => (format!("{what}: {}", lines.join(" ")), false),
            Err(why) => (format!("{what}: {why}"), true),
        })
    };
    let exported = if let Some((what, _)) = &t.owner.export {
        Some((format!("{what}: making the file…"), false))
    } else {
        t.owner.exported.as_ref().map(|(what, done)| match done {
            Ok((path, None)) => (format!("{what}: saved {}", path.display()), false),
            Ok((path, Some(note))) => (format!("{what}: saved {}. {note}", path.display()), true),
            Err(why) => (format!("{what} couldn't be made: {why}"), true),
        })
    };
    for (i, (text, warn)) in said.into_iter().chain(exported).enumerate() {
        out.push(
            div()
                .id(("owner-said", i))
                .debug_selector(move || format!("owner-said-{i}"))
                .role(Role::Status)
                .aria_label(text.clone())
                .text_size(px(12.5))
                .text_color(if warn { p.warning } else { p.muted })
                .child(text)
                .into_any_element(),
        );
    }
    out
}

fn line(text: impl Into<SharedString>, p: &Palette) -> gpui::Div {
    div()
        .text_size(px(13.5))
        .text_color(p.muted)
        .child(text.into())
}

fn warn_line(text: impl Into<SharedString>, p: &Palette) -> gpui::Div {
    div()
        .text_size(px(13.5))
        .text_color(p.warning)
        .child(text.into())
}

fn labeled(label: &'static str, f: &Entity<TextField>, p: &Palette) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(div().text_size(px(12.5)).text_color(p.muted).child(label))
        .child(div().w_full().child(f.clone()))
}

fn check(
    id: &'static str,
    label: &'static str,
    on: bool,
    p: &Palette,
    cx: &mut Context<WbApp>,
    then: Press,
) -> AnyElement {
    let hover = p.hover;
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .role(Role::CheckBox)
        .aria_label(label)
        .aria_toggled(if on {
            gpui::Toggled::True
        } else {
            gpui::Toggled::False
        })
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .px(px(4.0))
        .py(px(2.0))
        .rounded(px(6.0))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(cx.listener(move |this, _, _, cx| press(this, then, cx)))
        .child(kit::icon(
            if on { icon::CHECK_SQUARE } else { icon::SQUARE },
            16.0,
            if on { p.accent } else { p.muted },
        ))
        .child(div().text_size(px(13.0)).child(label))
        .into_any_element()
}

fn btn(
    id: &'static str,
    label: &'static str,
    tone: Tone,
    p: &Palette,
    cx: &mut Context<WbApp>,
    then: Press,
) -> AnyElement {
    kit::button(
        id,
        label,
        tone,
        p,
        cx.listener(move |this, _, _, cx| press(this, then, cx)),
    )
    .into_any_element()
}

fn off(id: &'static str, label: &'static str, why: &'static str, p: &Palette) -> AnyElement {
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .role(Role::Button)
        .aria_label(format!("{label} (not available)"))
        .aria_description(why)
        .px(px(10.0))
        .py(px(5.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(p.border)
        .text_size(px(12.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.faint)
        .child(label)
        .into_any_element()
}

/// The front tab's dialog, over the window.
pub fn dialog(app: &WbApp, p: &Palette, cx: &mut Context<WbApp>) -> Option<AnyElement> {
    let t = app.tab()?;
    let ui = &t.owner;
    let (heading, body): (&str, Vec<AnyElement>) = match &ui.dialog {
        OwnerDialog::None => return None,
        OwnerDialog::NewBooks(form) => {
            let ready = !form.id.read(cx).text().trim().is_empty()
                && !form.currency.read(cx).text().trim().is_empty();
            (
                "New books",
                vec![
                    labeled(
                        "Their id: lowercase letters, digits and hyphens.",
                        &form.id,
                        p,
                    )
                    .into_any_element(),
                    labeled("Their base currency (fixed for good):", &form.currency, p)
                        .into_any_element(),
                    row(vec![
                        if ready {
                            btn(
                                "new-books-make",
                                "Make them",
                                Tone::Accent,
                                p,
                                cx,
                                Press::MakeBooks,
                            )
                        } else {
                            off(
                                "new-books-make",
                                "Make them",
                                "Type their id and currency",
                                p,
                            )
                        },
                        btn("owner-cancel", "Cancel", Tone::Plain, p, cx, Press::Cancel),
                    ]),
                ],
            )
        }
        OwnerDialog::Backups(form) => {
            let sealed = matches!(&form.state, Some(Ok(s)) if s.sealed);
            let mut body: Vec<AnyElement> = Vec::new();
            match &form.state {
                None => body.push(line("Reading how the backups stand…", p).into_any_element()),
                Some(Err(why)) => body.push(warn_line(why.clone(), p).into_any_element()),
                Some(Ok(s)) => {
                    body.extend(
                        s.lines
                            .iter()
                            .map(|l| line(l.clone(), p).into_any_element()),
                    );
                    if s.ahead {
                        body.push(row(vec![btn(
                            "backups-new-set",
                            "Start a new backup set here",
                            Tone::Plain,
                            p,
                            cx,
                            Press::NewBackupSet,
                        )]));
                    }
                }
            }
            body.push(kit::rule(p).into_any_element());
            body.push(line("Back up to this folder: another disk, or one your cloud drive (Dropbox, iCloud, OneDrive, Google Drive) keeps in sync.", p).into_any_element());
            body.push(div().w_full().child(form.folder.clone()).into_any_element());
            body.push(row(vec![btn(
                "backups-choose-folder",
                "Choose a folder…",
                Tone::Plain,
                p,
                cx,
                Press::ChooseFolder,
            )]));
            if sealed {
                body.push(
                    line("These backups are protected by a passphrase.", p).into_any_element(),
                );
            }
            body.push(check(
                "backups-protect",
                if sealed {
                    "Change the passphrase"
                } else {
                    "Protect the backups with a passphrase (optional)"
                },
                form.protect,
                p,
                cx,
                Press::ToggleProtect,
            ));
            if form.protect {
                body.push(line(PASSPHRASE_WARNING, p).into_any_element());
                body.push(div().w_full().child(form.pass.clone()).into_any_element());
                body.push(div().w_full().child(form.again.clone()).into_any_element());
            }
            let mut buttons = vec![if backups_ready(form, cx) {
                btn(
                    "backups-save",
                    "Save these choices",
                    Tone::Accent,
                    p,
                    cx,
                    Press::SaveBackups,
                )
            } else {
                off(
                    "backups-save",
                    "Save these choices",
                    "Choose a folder, or set a passphrase of at least 12 characters, typed twice the same",
                    p,
                )
            }];
            if sealed {
                buttons.push(btn(
                    "backups-passphrase-off",
                    "Take the passphrase off",
                    Tone::Plain,
                    p,
                    cx,
                    Press::PassphraseOff,
                ));
            }
            buttons.push(btn(
                "owner-cancel",
                "Close",
                Tone::Plain,
                p,
                cx,
                Press::Cancel,
            ));
            body.push(row(buttons));
            ("Backups", body)
        }
        OwnerDialog::Restore(form) => {
            let planning = form.planning.is_some();
            let mut body: Vec<AnyElement> = vec![
                line("The backup: your backup folder, the folder of one set of books in it, or a backup file (.wbbackup).", p).into_any_element(),
                div().w_full().child(form.source.clone()).into_any_element(),
                row(vec![
                    btn("restore-choose-folder", "Choose a folder…", Tone::Plain, p, cx, Press::ChooseFolder),
                    btn("restore-choose-file", "Choose a file…", Tone::Plain, p, cx, Press::ChooseFile),
                ]),
                labeled("Passphrase, if the backup has one", &form.passphrase, p).into_any_element(),
                labeled("As the books", &form.id, p).into_any_element(),
                check("restore-replace", "replacing them (kept in the legacy folder)", form.replace, p, cx, Press::ToggleReplace),
            ];
            if let Some(why) = &form.problem {
                body.push(warn_line(why.clone(), p).into_any_element());
            }
            if let Some(plan) = &form.plan {
                body.push(kit::rule(p).into_any_element());
                for l in &plan.lines {
                    body.push(if l.starts_with(OLDER_BACKUP) {
                        warn_line(l.clone(), p)
                            .font_weight(FontWeight::BOLD)
                            .into_any_element()
                    } else {
                        line(l.clone(), p).into_any_element()
                    });
                }
            }
            let first = match &form.plan {
                Some(_) => btn(
                    "restore-do",
                    "Restore it",
                    Tone::Accent,
                    p,
                    cx,
                    Press::DoRestore,
                ),
                None if planning => off(
                    "restore-check",
                    "Checking the backup…",
                    "The backup is being checked",
                    p,
                ),
                None if form.source.read(cx).text().trim().is_empty() => {
                    off("restore-check", "Check it", "Choose the backup first", p)
                }
                None => btn(
                    "restore-check",
                    "Check it",
                    Tone::Accent,
                    p,
                    cx,
                    Press::CheckRestore,
                ),
            };
            body.push(row(vec![
                first,
                btn("owner-cancel", "Cancel", Tone::Plain, p, cx, Press::Cancel),
            ]));
            ("Restore books", body)
        }
        OwnerDialog::Upgrade(form) => {
            let working = form.working.is_some();
            let mut body: Vec<AnyElement> = vec![
                line(format!(
                    "An older version of Wanderbooks wrote these books, in journal format {}. The upgrade adds {}.",
                    form.upgrade.from.format,
                    form.upgrade.adds().join(", ")
                ), p).into_any_element(),
                line("Until you agree they work as they are: everything that needs nothing new works, and what needs the new format is refused.", p).into_any_element(),
                line("Upgrading first makes a backup of the books, their vault and keys included, and proves it whole; then it moves them to the new format, in one step. After that an older version of wanderbooks can't open them.", p).into_any_element(),
                labeled("Your owner passphrase:", &form.passphrase, p).into_any_element(),
            ];
            if let Some(why) = &form.problem {
                body.push(warn_line(why.clone(), p).into_any_element());
            }
            body.push(if working {
                row(vec![
                    line("Backing up, then upgrading…", p).into_any_element(),
                ])
            } else {
                row(vec![
                    if form.passphrase.read(cx).is_empty() {
                        off("upgrade-go", "Upgrade", "Type your owner passphrase", p)
                    } else {
                        btn("upgrade-go", "Upgrade", Tone::Accent, p, cx, Press::Upgrade)
                    },
                    btn(
                        "upgrade-not-now",
                        "Not now",
                        Tone::Plain,
                        p,
                        cx,
                        Press::NotNow,
                    ),
                ])
            });
            ("Upgrade these books' format?", body)
        }
    };
    Some(modal("owner-dialog", heading, body, p, cx))
}

fn row(children: Vec<AnyElement>) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .children(children)
        .into_any_element()
}

/// A modal over the window: a scrim that takes the clicks, a card. The
/// mouse's Back button is Cancel here (never the page's Back under it).
pub fn modal(
    id: &'static str,
    heading: &str,
    body: Vec<AnyElement>,
    p: &Palette,
    _cx: &mut Context<WbApp>,
) -> AnyElement {
    let heading: SharedString = heading.to_string().into();
    div()
        .id("owner-scrim")
        .debug_selector(|| "owner-scrim".to_string())
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .bg(gpui::black().opacity(0.35))
        .flex()
        .items_center()
        .justify_center()
        .p(px(16.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            kit::card(p)
                .id(id)
                .debug_selector(move || id.to_string())
                .role(Role::Dialog)
                .aria_label(heading.clone())
                .max_w(px(540.0))
                .max_h_full()
                .overflow_y_scroll()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(heading),
                )
                .children(body),
        )
        .into_any_element()
}
