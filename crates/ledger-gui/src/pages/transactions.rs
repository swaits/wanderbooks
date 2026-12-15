//! Every entry, searchable and filterable, with the selected one open
//! beside the list: its lines, its receipt rendered, its history.

use crate::books::{Books, EntryInfo};
use crate::fmt;
use ledger_core::{AccountId, EntryStatus};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Filter {
    #[default]
    All,
    Posted,
    Drafts,
    NoReceipt,
    WithReceipt,
}

#[derive(Default)]
pub struct State {
    pub query: String,
    pub filter: Filter,
    pub account: Option<AccountId>,
}

pub fn matches(e: &EntryInfo, st: &State) -> bool {
    let f = match st.filter {
        Filter::All => true,
        Filter::Posted => e.status == EntryStatus::Posted,
        Filter::Drafts => e.status == EntryStatus::Draft,
        Filter::NoReceipt => e.receipts.is_empty(),
        Filter::WithReceipt => !e.receipts.is_empty(),
    };
    let a = st.account.is_none_or(|a| e.accounts.contains(&a));
    let q = st.query.trim().to_lowercase();
    let t = q.is_empty() || q.split_whitespace().all(|w| e.haystack.contains(w));
    f && a && t
}

/// The entries a search and filters leave, newest first (as
/// [`Books::entries`] holds them).
pub fn rows<'a>(b: &'a Books, st: &State) -> Vec<&'a EntryInfo> {
    b.entries.iter().filter(|e| matches(e, st)).collect()
}

/// How a row's amount reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cash {
    /// Cash in: green, with a plus.
    In,
    /// Cash out: with its minus.
    Out,
    /// Moves no cash (its size, muted), or can't be summed exactly.
    None,
}

/// A row's amount: cash in with a plus, cash out with its minus, an
/// entry that moves no cash its size.
pub fn amount_text(e: &EntryInfo) -> (String, Cash) {
    match e.cash_effect {
        Some(c) if c > rust_decimal::Decimal::ZERO => (format!("+{}", fmt::money(c)), Cash::In),
        Some(c) if c < rust_decimal::Decimal::ZERO => (fmt::money(c), Cash::Out),
        Some(_) => (fmt::money_or(e.amount), Cash::None),
        None => (fmt::CANT_COMPUTE.to_string(), Cash::None),
    }
}

/// A row's second line: number, origin, party (it's what's cut last when
/// the row is narrow), accounts.
pub fn sub_text(b: &Books, e: &EntryInfo) -> String {
    let accounts: Vec<String> = e.accounts.iter().map(|a| b.account_name(*a)).collect();
    match &e.party {
        Some(v) => format!("#{} · {} · {v} · {}", e.id, e.origin, accounts.join(" → ")),
        None => format!("#{} · {} · {}", e.id, e.origin, accounts.join(" → ")),
    }
}

/// A row's badges: DRAFT, REVERSED, REVERSAL.
pub fn badges(e: &EntryInfo) -> Vec<&'static str> {
    let mut v = Vec::new();
    if e.status == EntryStatus::Draft {
        v.push("DRAFT");
    }
    if e.reversed_by.is_some() {
        v.push("REVERSED");
    }
    if e.reversal_of.is_some() {
        v.push("REVERSAL");
    }
    v
}

/// A row's copy menu: amount, cash effect (only when it moves cash),
/// entry number, description.
pub fn copy_items(e: &EntryInfo) -> Vec<(&'static str, String)> {
    let mut v = vec![(
        "Copy amount",
        fmt::plain(&fmt::money_or(e.amount)).unwrap_or_default(),
    )];
    if !e.cash_effect.is_some_and(|c| c.is_zero()) {
        v.push((
            "Copy cash effect",
            fmt::plain(&fmt::money_or(e.cash_effect)).unwrap_or_default(),
        ));
    }
    v.push(("Copy entry number", format!("#{}", e.id)));
    v.push(("Copy description", e.description.clone()));
    v
}

/// The filter choices, in order.
pub const FILTERS: [(Filter, &str); 5] = [
    (Filter::All, "All"),
    (Filter::Posted, "Posted"),
    (Filter::Drafts, "Drafts"),
    (Filter::WithReceipt, "With receipt"),
    (Filter::NoReceipt, "No receipt"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Build, d};

    /// A transaction row: cash in with a plus, cash out with its minus, an
    /// entry moving no cash its size; and its menu offers the cash effect
    /// only when there is one.
    #[test]
    fn a_transaction_row_says_how_it_moved_cash() {
        let mut b = Build::new("transactions");
        let (cash, capital, rent) = (b.cash, b.capital, b.rent);
        b.post_as("Deposit in", d(2026, 10, 2), cash, capital, 100_000);
        b.post_as("Rent out", d(2026, 10, 3), rent, cash, 25_000);
        b.post_as("Owner paid rent", d(2026, 10, 4), rent, capital, 4_000);
        let (_dir, books) = b.books();
        let row = |what: &str| {
            books
                .entries
                .iter()
                .find(|e| e.description == what)
                .unwrap()
        };
        let money = |c: i64| fmt::money(rust_decimal::Decimal::new(c, 2));
        assert_eq!(
            amount_text(row("Deposit in")),
            (format!("+{}", money(100_000)), Cash::In)
        );
        assert_eq!(amount_text(row("Rent out")), (money(-25_000), Cash::Out));
        assert_eq!(
            amount_text(row("Owner paid rent")),
            (money(4_000), Cash::None)
        );
        // The menus: "Copy cash effect" for cash moved, none for none.
        for (what, offered) in [("Deposit in", true), ("Owner paid rent", false)] {
            let items = copy_items(row(what));
            assert_eq!(
                items.iter().any(|(l, _)| *l == "Copy cash effect"),
                offered,
                "{what}"
            );
        }
    }
}
