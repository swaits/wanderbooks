//! The GPUI viewer's lifecycle: what is kept between runs, and what a
//! request to close a tab or the window does. The egui viewer's rules
//! (crate::app INVARIANTS 3, 4, 7, 9, 10), as plain data and pure
//! decisions the shell (ui/app.rs) drives.
//!
//! ```text
//! GOAL: closing a tab or the window never cuts off work that changes the
//!       books, never leaves an agent or the server running, and asks
//!       before it ends an assistant's connection; the next start opens
//!       what was open.
//! SOURCE: WB-app-2, WB-app-4, WB-assist-2, D-78, D-79 (crate::app).
//! INVARIANTS:
//!   1. The preferences file is the egui viewer's (prefs.rs): the same
//!      keys, read and written as the same map; every key the GPUI viewer
//!      does not own is written back as it was read.
//!   2. A window close is decided in order, one dialog at a time: a job
//!      that changes the books holds it (Held, offering only to wait);
//!      else an assistant connected and not yet confirmed warns
//!      (WarnWindow); else a server not closed, or whose close said
//!      something was not whole, is closed first (Closing, then Report
//!      with "Close anyway"); else it closes.
//!   3. A tab close: held → nothing; an assistant connected → WarnTab;
//!      else it closes.
//! ```

use std::collections::BTreeMap;
use std::path::PathBuf;

/// The viewer's kept preferences (INVARIANT 1).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    path: Option<PathBuf>,
    kv: BTreeMap<String, String>,
    /// `kv` as the file was last read or written by this window.
    on_disk: BTreeMap<String, String>,
}

impl Kept {
    /// What `path` holds; nothing (and nothing written) without a path. A
    /// file that can't be read is the defaults, and is never written over:
    /// its keys would be lost.
    pub fn load(path: Option<PathBuf>) -> Kept {
        let Some(p) = path else {
            return Kept::default();
        };
        match std::fs::read_to_string(&p) {
            Ok(text) => match parse_map(&text) {
                Some(kv) => Kept {
                    path: Some(p),
                    on_disk: kv.clone(),
                    kv,
                },
                None => {
                    eprintln!(
                        "wanderbooks: {} could not be read; it is left as it is",
                        p.display()
                    );
                    Kept::default()
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Kept {
                path: Some(p),
                ..Kept::default()
            },
            Err(_) => Kept::default(),
        }
    }

    /// Preferences held in memory only (tests).
    pub fn in_memory(kv: impl IntoIterator<Item = (String, String)>) -> Kept {
        Kept {
            kv: kv.into_iter().collect(),
            ..Kept::default()
        }
    }

    pub fn get(&self, key: &str) -> Option<String> {
        self.kv.get(key).cloned()
    }

    pub fn set(&mut self, key: &str, value: String) {
        self.kv.insert(key.to_string(), value);
    }

    /// Write the file (a new file renamed over the old one), if there is
    /// one and something changed since this window last read or wrote it:
    /// an idle window never writes over what another one kept.
    pub fn save(&mut self) -> std::io::Result<()> {
        let Some(p) = &self.path else { return Ok(()) };
        if self.kv == self.on_disk {
            return Ok(());
        }
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = p.with_extension("ron.new");
        std::fs::write(&tmp, write_map(&self.kv))?;
        std::fs::rename(&tmp, p)?;
        self.on_disk.clone_from(&self.kv);
        Ok(())
    }
}

/// The map eframe writes: `{ "key": "value", ... }`, RON strings.
pub fn parse_map(text: &str) -> Option<BTreeMap<String, String>> {
    let mut it = text.chars().peekable();
    let mut kv = BTreeMap::new();
    let skip = |it: &mut std::iter::Peekable<std::str::Chars>| {
        while it.peek().is_some_and(|c| c.is_whitespace()) {
            it.next();
        }
    };
    skip(&mut it);
    if it.next()? != '{' {
        return None;
    }
    loop {
        skip(&mut it);
        match it.peek()? {
            '}' => {
                it.next();
                break;
            }
            '"' => {}
            _ => return None,
        }
        let k = string(&mut it)?;
        skip(&mut it);
        if it.next()? != ':' {
            return None;
        }
        skip(&mut it);
        let v = string(&mut it)?;
        kv.insert(k, v);
        skip(&mut it);
        match it.next()? {
            ',' => {}
            '}' => break,
            _ => return None,
        }
    }
    skip(&mut it);
    it.next().is_none().then_some(kv)
}

fn string(it: &mut std::iter::Peekable<std::str::Chars>) -> Option<String> {
    if it.next()? != '"' {
        return None;
    }
    let mut s = String::new();
    loop {
        match it.next()? {
            '"' => return Some(s),
            '\\' => match it.next()? {
                '"' => s.push('"'),
                '\\' => s.push('\\'),
                '/' => s.push('/'),
                'n' => s.push('\n'),
                'r' => s.push('\r'),
                't' => s.push('\t'),
                '0' => s.push('\0'),
                'u' => {
                    let mut hex = String::new();
                    if it.peek() == Some(&'{') {
                        it.next();
                        loop {
                            match it.next()? {
                                '}' => break,
                                c => hex.push(c),
                            }
                        }
                    } else {
                        for _ in 0..4 {
                            hex.push(it.next()?);
                        }
                    }
                    s.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                }
                _ => return None,
            },
            c => s.push(c),
        }
    }
}

/// The map as eframe's file has it.
pub fn write_map(kv: &BTreeMap<String, String>) -> String {
    let mut out = String::from("{\n");
    for (k, v) in kv {
        out.push_str(&format!("    {}: {},\n", quote(k), quote(v)));
    }
    out.push('}');
    out
}

fn quote(s: &str) -> String {
    let mut q = String::from('"');
    for c in s.chars() {
        match c {
            '"' => q.push_str("\\\""),
            '\\' => q.push_str("\\\\"),
            '\n' => q.push_str("\\n"),
            '\r' => q.push_str("\\r"),
            '\t' => q.push_str("\\t"),
            c if c.is_control() => q.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => q.push(c),
        }
    }
    q.push('"');
    q
}

/// The dialog up: one at a time (INVARIANT 2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dialog {
    Off,
    /// Jobs that change the books hold the window: (company, what).
    Held(Vec<(String, String)>),
    /// Closing this tab (its book key) would end an assistant's connection:
    /// (key, company, what is connected).
    WarnTab(String, String, String),
    /// Closing the window would end these connections: (company, what).
    WarnWindow(Vec<(String, String)>),
    /// The server is closing the books.
    Closing,
    /// The server's close said this was not whole.
    Report(Vec<String>),
}

/// What the server is doing, for a close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Server {
    pub on: bool,
    pub closed: bool,
    pub closing: bool,
}

/// What a window close comes to (INVARIANT 2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WindowClose {
    /// The window may go now.
    Go,
    /// Put this dialog up, and keep the window.
    Hold(Dialog),
    /// Begin the server's close, say so, and keep the window.
    StopServer,
}

/// Decide a window close (INVARIANT 2). `confirmed`: the person already
/// said to close despite the assistants.
pub fn window_close(
    held: &[(String, String)],
    assistants: &[(String, String)],
    confirmed: bool,
    server: Server,
    report: &[String],
) -> WindowClose {
    if !held.is_empty() {
        return WindowClose::Hold(Dialog::Held(held.to_vec()));
    }
    if !confirmed && !server.closing && !assistants.is_empty() {
        return WindowClose::Hold(Dialog::WarnWindow(assistants.to_vec()));
    }
    if server.on {
        if !server.closed && !server.closing {
            return WindowClose::StopServer;
        }
        if !server.closed {
            return WindowClose::Hold(Dialog::Closing);
        }
        if !report.is_empty() {
            return WindowClose::Hold(Dialog::Report(report.to_vec()));
        }
    }
    WindowClose::Go
}

/// What a tab close comes to (INVARIANT 3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TabClose {
    /// A job that changes the books runs: nothing happens.
    Held,
    Warn(Dialog),
    Go,
}

/// Decide a tab close (INVARIANT 3).
pub fn tab_close(
    held: Option<&str>,
    key: &str,
    company: &str,
    assistant: Option<&str>,
) -> TabClose {
    if held.is_some() {
        return TabClose::Held;
    }
    match assistant {
        Some(word) => TabClose::Warn(Dialog::WarnTab(
            key.to_string(),
            company.to_string(),
            word.to_string(),
        )),
        None => TabClose::Go,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OFF: Server = Server {
        on: false,
        closed: true,
        closing: false,
    };

    fn pair(a: &str, b: &str) -> (String, String) {
        (a.into(), b.into())
    }

    #[test]
    fn eframe_files_are_read_and_written_back_whole() {
        let text = "{\n    \"dock_open\": \"true\",\n    \"egui\": \"(a:\\\"b\\\\c\\\")\",\n    \"name\": \"Acme \\u{e9}\\n\",\n}";
        let kv = parse_map(text).unwrap();
        assert_eq!(kv["egui"], "(a:\"b\\c\")");
        assert_eq!(kv["name"], "Acme é\n");
        assert_eq!(parse_map(&write_map(&kv)).unwrap(), kv);
        assert_eq!(parse_map("{}").unwrap().len(), 0);
        assert!(parse_map("{\"a\": 1}").is_none());
        assert!(parse_map("{\"a\": \"b\"} x").is_none());
    }

    #[test]
    fn saving_keeps_keys_it_does_not_own() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("viewer.ron");
        std::fs::write(&path, "{\"window\": \"(w:1)\", \"dock_open\": \"false\"}").unwrap();
        let mut k = Kept::load(Some(path.clone()));
        k.set("dock_open", "true".into());
        k.save().unwrap();
        let again = Kept::load(Some(path.clone()));
        assert_eq!(again.get("window").as_deref(), Some("(w:1)"));
        assert_eq!(again.get("dock_open").as_deref(), Some("true"));
        // A file it can't read is never written over.
        std::fs::write(&path, "not ron").unwrap();
        let mut broken = Kept::load(Some(path.clone()));
        broken.set("dock_open", "true".into());
        broken.save().unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "not ron");
    }

    #[test]
    fn a_held_job_comes_before_everything() {
        let held = [pair("Acme", "Restoring these books")];
        let r = window_close(&held, &[pair("Acme", "Claude")], false, OFF, &[]);
        assert_eq!(r, WindowClose::Hold(Dialog::Held(held.to_vec())));
        assert_eq!(
            tab_close(Some("Restoring"), "k", "Acme", Some("Claude")),
            TabClose::Held
        );
    }

    #[test]
    fn assistants_warn_once_then_the_server_closes() {
        let a = [pair("Acme", "Claude is connected")];
        let on = Server {
            on: true,
            closed: false,
            closing: false,
        };
        assert_eq!(
            window_close(&[], &a, false, on, &[]),
            WindowClose::Hold(Dialog::WarnWindow(a.to_vec()))
        );
        assert_eq!(
            window_close(&[], &a, true, on, &[]),
            WindowClose::StopServer
        );
        let closing = Server {
            closing: true,
            ..on
        };
        // A close begun is the server's: no warning then.
        assert_eq!(
            window_close(&[], &a, false, closing, &[]),
            WindowClose::Hold(Dialog::Closing)
        );
        let done = Server {
            closed: true,
            closing: true,
            on: true,
        };
        let report = ["Acme: no backup".to_string()];
        assert_eq!(
            window_close(&[], &[], true, done, &report),
            WindowClose::Hold(Dialog::Report(report.to_vec()))
        );
        assert_eq!(window_close(&[], &[], true, done, &[]), WindowClose::Go);
        assert_eq!(window_close(&[], &[], false, OFF, &[]), WindowClose::Go);
    }

    #[test]
    fn a_tab_with_an_assistant_warns_and_one_without_closes() {
        assert_eq!(
            tab_close(None, "k", "Acme", Some("Claude")),
            TabClose::Warn(Dialog::WarnTab("k".into(), "Acme".into(), "Claude".into()))
        );
        assert_eq!(tab_close(None, "k", "Acme", None), TabClose::Go);
    }
}
