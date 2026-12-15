//! The first run (plan P11b): neutral helpers shared by the first-run screen
//! (`ui/welcome.rs`) and its tests. It sets up the books' private folder,
//! asks for the owner passphrase, makes the first books and connects an
//! agent, each through the [`Owner`].
//!
//! ```text
//! GOAL: a person who installed the app and opened it, with no terminal
//!       and no admin password, has books, an agent that can keep them and
//!       the view of them, in minutes.
//! SOURCE: plan/served.md P11a As built (Done-when 1: the AppImage "onboards
//!         and posts an entry with no terminal"), P11b; D-19 (the viewer's
//!         "New books…" and "Connect" menu items; one app); D-27 (the books
//!         home, the dock, never required); D-29 (no passphrase handling
//!         beyond the owner's own: the owner passphrase is typed here and
//!         handed to the owner, as the upgrade dialog does).
//! INVARIANTS:
//!   1. The page only asks the [`Owner`]; nothing here writes a file of the
//!      books or of the data root.
//!   2. Each step is shown from what exists now ([`FirstRun`]): a step done
//!      (by the command line, say) is not asked again, and the page opens at
//!      the first step missing.
//!   3. The owner passphrase may be left for later (the books work without
//!      it); an agent may be left for later, or never: any agent reaches the
//!      books through the MCP.
//! ```

use crate::owner::{Agent, AgentStart, FirstRun, Owner};

/// The least an owner passphrase may be (the store's rule, said here).
pub const MIN_PASSPHRASE: usize = ledger_store::passphrase::MIN_CHARS;

/// The step a first run asks for (INVARIANT 2): the first one missing.
/// 1 the private folder, 2 the passphrase (unless left for later), 3 the
/// first books, 4 an assistant (unless left for later), 5 open them.
pub fn current_step(st: &FirstRun, pass_later: bool, agent_ok: bool, agent_later: bool) -> usize {
    if !st.root {
        1
    } else if !st.passphrase_set && !pass_later {
        2
    } else if st.books.is_empty() {
        3
    } else if !agent_ok && !agent_later {
        4
    } else {
        5
    }
}

/// Connect `agent` to the books `book`; not installed, the refusal says how
/// to get it (the vendor's installer, D-27).
pub fn connect_agent(o: &dyn Owner, agent: Agent, book: &str) -> Result<Vec<String>, String> {
    match o.connect(agent, book) {
        Ok(lines) => Ok(lines),
        Err(why) => match o.agent_start(agent, book) {
            Ok(AgentStart::Missing(i)) => Err(format!(
                "{why}. Install it with `{}` in a terminal ({}), then connect it here.",
                i.command, i.page
            )),
            _ => Err(why),
        },
    }
}

/// Make the first books `id` in `currency`, and hold them open while the
/// viewer runs.
pub fn make_books(o: &dyn Owner, id: &str, currency: &str) -> Result<Vec<String>, String> {
    let made = o.new_books(id, currency)?;
    o.hold(id);
    Ok(vec![made])
}
