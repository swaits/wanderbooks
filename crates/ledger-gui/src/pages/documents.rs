//! Every receipt and document the books hold, rendered: what it is,
//! everything it is linked to, and whether it was withdrawn (and why).

use super::icon;
use crate::books::Books;
use crate::fmt;
use ledger_store::{Attachment, Subject};

#[derive(Default)]
pub struct State {
    pub category: Option<String>,
    /// One subject's files only (plan P6 step 6: grouped by category and
    /// subject).
    pub subject: Option<Subject>,
    pub show_withdrawn: bool,
    pub query: String,
}

/// The icon for a subject's kind.
pub fn subject_icon(s: Subject) -> &'static str {
    match s {
        Subject::Entry(_) => icon::RECEIPT,
        Subject::Account(_) => icon::TREE_STRUCTURE,
        Subject::Asset(_) => icon::PACKAGE,
        Subject::Party(_) => icon::ADDRESS_BOOK,
        Subject::Project(_) => icon::BRIEFCASE,
        Subject::Invoice(_) | Subject::Bill(_) => icon::FILE_TEXT,
        Subject::Period(_) => icon::CALENDAR_BLANK,
        Subject::PayrollRun(_) => icon::USERS,
        Subject::Schedule(_) => icon::CALENDAR_CHECK,
        Subject::Reconciliation(_) => icon::CHECK_SQUARE,
        Subject::Company => icon::BUILDINGS,
    }
}

/// A PDF or an image.
pub fn file_icon(a: &Attachment) -> &'static str {
    if a.mime_type == "application/pdf" {
        icon::FILE_PDF
    } else if a.mime_type.starts_with("image/") {
        icon::FILE_IMAGE
    } else {
        icon::FILE
    }
}

// ---- the model both viewers draw (ui/documents.rs is the GPUI one) ----

/// Every category any document is filed under, sorted.
pub fn categories(b: &Books) -> Vec<String> {
    let mut cats: Vec<String> = b.attachments.iter().map(|a| a.category.clone()).collect();
    cats.sort();
    cats.dedup();
    cats
}

/// Every subject any document is evidence of, and the company's own.
pub fn subjects(b: &Books) -> Vec<Subject> {
    let mut subjects: Vec<Subject> = Vec::new();
    for a in &b.attachments {
        if let Some(e) = a.entry_id {
            subjects.push(Subject::Entry(e));
        }
        subjects.extend(b.links_of(a.id));
    }
    subjects.sort();
    subjects.dedup();
    subjects
}

/// The documents the filters let through, newest first.
pub fn listed<'a>(b: &'a Books, st: &State) -> Vec<&'a Attachment> {
    let q = st.query.to_lowercase();
    b.attachments
        .iter()
        .rev()
        .filter(|a| st.show_withdrawn || a.withdrawn_at.is_none())
        .filter(|a| st.category.as_ref().is_none_or(|c| &a.category == c))
        .filter(|a| match st.subject {
            None => true,
            Some(s) => a.entry_id.map(Subject::Entry) == Some(s) || b.links_of(a.id).contains(&s),
        })
        .filter(|a| {
            q.is_empty()
                || a.file_name.to_lowercase().contains(&q)
                || a.description
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&q)
        })
        .collect()
}

/// `docs` by category, in the category's order.
pub fn grouped(docs: Vec<&Attachment>) -> std::collections::BTreeMap<String, Vec<&Attachment>> {
    let mut groups: std::collections::BTreeMap<String, Vec<&Attachment>> =
        std::collections::BTreeMap::new();
    for a in docs {
        groups.entry(a.category.clone()).or_default().push(a);
    }
    groups
}

/// A tile's title: what it proves, else what it is.
pub fn tile_title(b: &Books, a: &Attachment) -> String {
    a.entry_id
        .and_then(|e| b.entry(e))
        .map(|e| e.description.clone())
        .or_else(|| a.description.clone())
        .unwrap_or_else(|| a.file_name.clone())
}

/// A tile's line under its title.
pub fn tile_sub(b: &Books, a: &Attachment) -> String {
    match (a.entry_id, &a.withdrawn_at) {
        (_, Some(_)) => format!("Withdrawn · {}", a.file_name),
        (Some(e), None) => match b.entry(e) {
            Some(x) => format!(
                "#{e} · {} · {}",
                fmt::date_short(x.date),
                fmt::dollars_or(x.amount)
            ),
            None => format!("#{e}"),
        },
        (None, None) => format!("{} · {}", fmt::label(&a.category), a.file_name),
    }
}

/// A reconciliation chip's label names its date; any chip's is cut at
/// sixty characters.
pub fn chip_label(b: &Books, s: Subject) -> String {
    let label = match s {
        Subject::Reconciliation(r) => b.reconciliation(r).map_or_else(
            || b.subject_label(s),
            |r| {
                format!(
                    "Reconciliation, {} through {}",
                    b.account_name(r.account_id),
                    fmt::date(r.statement_date)
                )
            },
        ),
        _ => b.subject_label(s),
    };
    if label.chars().count() > 60 {
        label.chars().take(59).collect::<String>() + "…"
    } else {
        label
    }
}

/// A file's line under its name in a documents card: its category (a
/// statement's dates and closing balance) and description.
pub fn card_sub(b: &Books, d: &Attachment) -> String {
    let mut sub = vec![];
    match b.statement(d.id) {
        None => sub.push(fmt::label(&d.category)),
        Some(st) => sub.push(format!(
            "Statement {} – {}, closing {}",
            fmt::date_short(st.period_start),
            fmt::date(st.period_end),
            fmt::dollars(st.closing_balance)
        )),
    }
    if let Some(desc) = &d.description {
        sub.push(desc.clone());
    }
    sub.join(" · ")
}

/// A copy of `a` in `dir` (the Downloads folder), never over a file
/// there: its path. The books are only read.
pub fn save_copy_in(
    b: &Books,
    a: &Attachment,
    dir: &std::path::Path,
) -> Result<std::path::PathBuf, String> {
    let bytes = b.attachment_bytes(a)?;
    let (stem, ext) = crate::export::split_name(&a.file_name);
    crate::export::save_in(dir, stem, ext, &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Build, d};

    #[test]
    fn documents_group_by_category_and_subject() {
        let mut b = Build::new("documents-groups");
        let (cash, capital) = (b.cash, b.capital);
        let e = b.post(d(2026, 1, 2), cash, capital, 100_000);
        let (accounting, _, _) =
            b.s.file_document(
                "accounting",
                "ledger.pdf",
                "application/pdf",
                b"%PDF ledger",
                None,
            )
            .unwrap();
        b.s.link_attachment(accounting, ledger_store::Subject::Entry(e))
            .unwrap();
        b.s.file_document(
            "notices",
            "notice.pdf",
            "application/pdf",
            b"%PDF notice",
            None,
        )
        .unwrap();
        let (_dir, books) = b.books();
        let all = State::default();
        let groups: Vec<String> = grouped(listed(&books, &all)).into_keys().collect();
        assert_eq!(groups.len(), 3, "{groups:?}");
        for group in ["accounting", "notices"] {
            assert!(groups.iter().any(|g| g == group), "{groups:?}");
        }
        // One subject's files only.
        assert!(subjects(&books).contains(&ledger_store::Subject::Entry(e)));
        let one = State {
            subject: Some(ledger_store::Subject::Entry(e)),
            ..State::default()
        };
        assert!(listed(&books, &one).iter().any(|a| a.id == accounting));
        assert!(listed(&books, &one).len() < listed(&books, &all).len());
    }

    #[test]
    fn a_document_lists_the_entry_it_is_linked_to() {
        let mut b = Build::new("document-links");
        let (cash, capital) = (b.cash, b.capital);
        let e = b.post(d(2026, 1, 2), cash, capital, 100_000);
        let (att, _, _) =
            b.s.file_document("other", "note.pdf", "application/pdf", b"%PDF note", None)
                .unwrap();
        b.s.link_attachment(att, ledger_store::Subject::Entry(e))
            .unwrap();
        let (_dir, books) = b.books();
        assert!(
            books
                .links_of(att)
                .contains(&ledger_store::Subject::Entry(e))
        );
        let entry = books.entry(e).unwrap();
        assert_eq!(entry.date, d(2026, 1, 2));
        assert_eq!(entry.amount, Some(rust_decimal::Decimal::new(100_000, 2)));
    }
}
