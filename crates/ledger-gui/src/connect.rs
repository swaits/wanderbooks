//! Shared assistant wording, web-connect progress, and prompt text (plan P15
//! 3.3). The window only reads the books; to change anything a person asks
//! an assistant. The word is "assistant".
//!
//! ```text
//! GOAL: a person who has never heard of any of this can see that they may
//!       read everything here, that to change anything they ask an
//!       assistant, whether one is connected, and how to connect one; and
//!       they can end an assistant's access.
//! SOURCE: plan/p15-app-and-relay.md 3.3; D-77; WB-assist-1, WB-assist-3,
//!         WB-assist-4, WB-assist-6 (the web half), WB-app-6 (the first run).
//! INVARIANTS:
//!   1. "Ask your assistant" copies one ready sentence naming the company
//!      and what the page is for ("In my Wanderbooks books for Acme,
//!      please create a new invoice.").
//!   2. At most MOST_CARDS pending web-assistant approval cards are drawn
//!      at once, the newest first, and the rest are counted.
//!   3. Only exact instructions this build can stand behind are given
//!      (`claude_steps`, `CHATGPT_NOTE`, `OTHER_NOTE`).
//! ```

/// The sentence "Ask your assistant" copies.
pub fn sentence(company: &str, what: &str) -> String {
    format!("In my Wanderbooks books for {company}, please {what}.")
}

/// The most requests drawn at once: a few addresses must not be able to
/// bury the one the person is waiting for under a screenful.
pub const MOST_CARDS: usize = 3;

/// The exact steps for Claude on the web.
/// Only what the plan can stand behind (plan/served.md 3 and the Connect
/// card there: Settings, Connectors, Add custom connector, paste the
/// address, sign in); the sign-in is this window's (D-83, D-90).
pub fn claude_steps() -> [&'static str; 3] {
    [
        "In Claude on the web, open Settings, then Connectors.",
        "Choose \u{201c}Add custom connector\u{201d} and paste the address above.",
        "Claude opens a sign-in page that shows a code. Come back to this window, check that the code is the same, and choose Allow.",
    ]
}

/// What the page says for ChatGPT: no steps are given, because none were
/// tried (plan 7: "ChatGPT Plus and write tools: OpenAI's two pages
/// disagree").
pub const CHATGPT_NOTE: &str = "We haven't tested this yet, so there are no steps to give. If you add the address above to ChatGPT as a connector, the sign-in comes to this window the same way.";

/// What the page says for any other assistant.
pub const OTHER_NOTE: &str = "Other assistants (Gemini, Grok, muse.ai and the like): we haven't tested these yet. The same address may work; the sign-in comes to this window the same way.";

/// Words for the steps of turning web assistants on: what is done, what is
/// being done, what waits.
pub fn web_progress(step: crate::owner::WebStep) -> [(&'static str, Progress); 3] {
    use crate::owner::WebStep as S;
    let first = match step {
        S::Off | S::GettingAddress | S::Connecting => Progress::Now,
        _ => Progress::Done,
    };
    let second = match step {
        S::GettingCertificate => Progress::Now,
        S::Connected => Progress::Done,
        _ => Progress::Waiting,
    };
    let third = match step {
        S::Connected => Progress::Done,
        _ => Progress::Waiting,
    };
    [
        ("Getting an address", first),
        ("Getting a certificate", second),
        ("Connected", third),
    ]
}

/// Where one of the steps stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// Done.
    Done,
    /// Being done now.
    Now,
    /// Not started.
    Waiting,
}
