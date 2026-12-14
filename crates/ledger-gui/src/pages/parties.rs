//! Parties: everyone the company deals with (vendors, contractors,
//! customers, employees, members, payout platforms, tax agencies, banks,
//! landlords), and one party completely: who they are, their W-9 or W-4
//! facts (never more of a TIN than its last four digits), and everything
//! the company did with them. Every number is [`crate::books::PartyInfo`]'s
//! (built once per refresh from ledger-core) or ledger-core's own 1099
//! worksheet; this module only arranges them.

use super::icon;
use crate::books::{Books, PartyFlow, PartyInfo, PartyPeriod};
use crate::fmt;
use chrono::{Datelike, NaiveDate};
use ledger_core::money::add_in_range;
use ledger_core::{Party, PartyId, Role};
use rust_decimal::Decimal;

/// The directory's filters, kept across navigation.
#[derive(Default)]
pub struct State {
    /// Only parties with this role (None: every role).
    pub role: Option<Role>,
    /// Archived parties listed too.
    pub show_archived: bool,
    /// Search text: name or display name.
    pub query: String,
    /// The span the money columns and a party's page sum over.
    pub period: PartyPeriod,
    /// How the directory is ordered.
    pub sort: Sort,
}

/// The directory's order: by name, or by an amount, largest first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Name,
    PaidOut,
    ReceivedIn,
    Net,
}

/// The directory's rows for `st` in its order: [`listed`] by name, or by
/// the chosen amount over `st.period` largest first (ties by name), each
/// with its [`PartyFlow`] (totals only).
pub fn sorted<'a>(b: &'a Books, st: &State) -> Vec<(&'a Party, PartyFlow)> {
    let span = b.party_span(st.period);
    let mut rows: Vec<(&Party, PartyFlow)> = listed(b, st)
        .into_iter()
        .map(|p| (p, b.party_flow(p.id, span, false)))
        .collect();
    let key = |f: &PartyFlow| match st.sort {
        Sort::Name => Decimal::ZERO,
        Sort::PaidOut => f.paid,
        Sort::ReceivedIn => f.received,
        Sort::Net => f.net(),
    };
    // Stable: equal amounts keep the by-name order.
    rows.sort_by_key(|x| std::cmp::Reverse(key(&x.1)));
    rows
}

/// A role in words, capitalized: "Payout platform".
pub fn role_label(r: Role) -> &'static str {
    match r {
        Role::Vendor => "Vendor",
        Role::Contractor => "Contractor",
        Role::Customer => "Customer",
        Role::Employee => "Employee",
        Role::Member => "Member",
        Role::PayoutPlatform => "Payout platform",
        Role::TaxAgency => "Tax agency",
        Role::GovernmentAgency => "Government agency",
        Role::FinancialInstitution => "Bank or card issuer",
        Role::Landlord => "Landlord",
    }
}

/// A role with its article, for a sentence: "a contractor", "an employee".
pub fn role_noun(r: Role) -> &'static str {
    match r {
        Role::Vendor => "a vendor",
        Role::Contractor => "a contractor",
        Role::Customer => "a customer",
        Role::Employee => "an employee",
        Role::Member => "a member",
        Role::PayoutPlatform => "a payout platform",
        Role::TaxAgency => "a tax agency",
        Role::GovernmentAgency => "a government agency",
        Role::FinancialInstitution => "a bank or card issuer",
        Role::Landlord => "a landlord",
    }
}

/// Every role a party has ([`Party::all_roles`]), in display order:
/// "Vendor, contractor"; "No role yet" when none.
pub fn roles_text(p: &Party) -> String {
    let roles: Vec<&str> = p.all_roles().into_iter().map(role_label).collect();
    if roles.is_empty() {
        return "No role yet".into();
    }
    let mut out = roles.join(", ").to_lowercase();
    if let Some(first) = out.get(..1) {
        out = first.to_uppercase() + &out[1..];
    }
    out
}

/// The icon for a party, by its most telling role.
pub fn party_icon(p: &Party) -> &'static str {
    let r = p.all_roles();
    let has = |x| r.contains(&x);
    if has(Role::TaxAgency) {
        icon::BANK
    } else if has(Role::GovernmentAgency) {
        icon::SEAL_CHECK
    } else if has(Role::FinancialInstitution) {
        icon::BUILDING_OFFICE
    } else if has(Role::PayoutPlatform) {
        icon::DEVICE_MOBILE
    } else if has(Role::Landlord) {
        icon::HOUSE_LINE
    } else if has(Role::Member) {
        icon::CROWN
    } else if has(Role::Employee) || has(Role::Contractor) {
        icon::USER
    } else if has(Role::Customer) {
        icon::HANDSHAKE
    } else if has(Role::Vendor) {
        icon::STOREFRONT
    } else {
        icon::ADDRESS_BOOK
    }
}

/// The last four of a TIN, masked the way a truncated TIN is printed:
/// "•••-••-1234". The books never hold more than these four digits.
pub fn masked_tin(last4: &str) -> String {
    format!("•••-••-{last4}")
}

/// A party's taxpayer-ID facts as the viewer shows them: "TIN on file
/// ••••1234 (SSN)", never more than the last four; once purged from the
/// vault, "TIN ••••1234 (SSN), purged from the vault".
pub fn tin_on_file(t: &ledger_core::TinFacts) -> String {
    if t.vault_record.is_none() && t.purged.is_some() {
        format!(
            "TIN ••••{} ({}), purged from the vault",
            t.last4,
            t.tin_type.label()
        )
    } else {
        format!("TIN on file ••••{} ({})", t.last4, t.tin_type.label())
    }
}

/// Where a party stands on its W-9.
///
/// ```text
/// SOURCE: ledger_core::parties (W9Facts; a 1099 role carries them);
///         docs/parties-and-attachments.md (a contractor paid without
///         W-9 facts needs attention).
/// INVARIANTS:
///   1. OnFile when the party has W-9 facts (whatever its roles).
///   2. Otherwise NotNeeded when it doesn't file a 1099
///      (Books::files_1099 is false).
///   3. Otherwise MarkedOnFile when its vendor record says a W-9 is on
///      file (books from before the directory), else Missing.
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum W9Status {
    NotNeeded,
    OnFile { last4: String, received: NaiveDate },
    MarkedOnFile,
    Missing,
}

impl W9Status {
    /// For the directory's W-9 column: "On file · •••-••-1234",
    /// "Missing", "Marked on file", or empty.
    pub fn text(&self) -> String {
        match self {
            W9Status::NotNeeded => String::new(),
            W9Status::OnFile { last4, .. } => format!("On file · {}", masked_tin(last4)),
            W9Status::MarkedOnFile => "Marked on file, facts not recorded".into(),
            W9Status::Missing => "Missing".into(),
        }
    }
}

/// A party's [`W9Status`].
pub fn w9_status(b: &Books, p: &Party) -> W9Status {
    if let Some(w) = &p.w9 {
        return W9Status::OnFile {
            last4: w.tin_last4.clone(),
            received: w.received,
        };
    }
    if !b.files_1099(p) {
        return W9Status::NotNeeded;
    }
    let marked = p
        .vendor
        .and_then(|v| b.ledger.get_vendor(v))
        .is_some_and(|v| v.tin_on_file);
    if marked {
        W9Status::MarkedOnFile
    } else {
        W9Status::Missing
    }
}

/// The agent prompt that collects and records a party's W-9.
pub fn collect_w9_prompt(b: &Books, p: &Party) -> String {
    ledger_package::w9_prompt(
        p,
        b.party(p.id).map(|i| i.paid_ytd).unwrap_or_default(),
        b.today.year(),
    )
}

/// The parties the directory lists for `st`, by label (ignoring case):
/// archived ones only when shown, those with the chosen role (any of
/// [`Party::all_roles`]), and those whose name or display name holds
/// every word of the query (ignoring case).
pub fn listed<'a>(b: &'a Books, st: &State) -> Vec<&'a Party> {
    let q = st.query.trim().to_lowercase();
    let mut out: Vec<&Party> = b
        .ledger
        .parties()
        .filter(|p| st.show_archived || !p.archived)
        .filter(|p| st.role.is_none_or(|r| p.all_roles().contains(&r)))
        .filter(|p| {
            let hay = format!(
                "{} {}",
                p.name.to_lowercase(),
                p.display_name.as_deref().unwrap_or("").to_lowercase()
            );
            q.split_whitespace().all(|w| hay.contains(w))
        })
        .collect();
    out.sort_by(|a, b| {
        a.label()
            .to_lowercase()
            .cmp(&b.label().to_lowercase())
            .then(a.id.cmp(&b.id))
    });
    out
}

/// Each role some party (archived ones when shown) has, with how many.
pub fn role_counts(b: &Books, show_archived: bool) -> Vec<(Role, usize)> {
    Role::ALL
        .into_iter()
        .map(|r| {
            (
                r,
                b.ledger
                    .parties()
                    .filter(|p| (show_archived || !p.archived) && p.all_roles().contains(&r))
                    .count(),
            )
        })
        .filter(|(_, n)| *n > 0)
        .collect()
}

/// The line under a party's name in the directory: legal name when a
/// display name stands for it, website, "archived"; else its id.
pub fn listed_sub(x: &Party) -> String {
    let mut sub = Vec::new();
    if x.display_name.is_some() {
        sub.push(x.name.clone());
    }
    if let Some(site) = &x.website {
        sub.push(site.clone());
    }
    if x.archived {
        sub.push("archived".into());
    }
    if sub.is_empty() {
        sub.push(format!("Party {}", x.id));
    }
    sub.join(" · ")
}

/// One entry tagged with a party, as their page lists it.
pub struct EntryRow {
    pub id: u64,
    pub date: NaiveDate,
    pub description: String,
    pub draft: bool,
    /// Its origin in words, "· draft" added for a draft.
    pub kind: String,
    /// The accounts it touches, after their share when shared.
    pub sub: String,
    /// Their share when shared, else the entry's amount.
    pub amount: Option<Decimal>,
}

/// Every entry tagged with the party, newest first.
pub fn entry_rows(b: &Books, info: &PartyInfo) -> Vec<EntryRow> {
    info.entries
        .iter()
        .filter_map(|id| b.entry(*id))
        .map(|e| {
            let draft = e.status != ledger_core::EntryStatus::Posted;
            let accounts: Vec<String> = e.accounts.iter().map(|a| b.account_name(*a)).collect();
            let mut sub = accounts.join(" → ");
            let kind = if draft {
                format!("{} · draft", e.origin)
            } else {
                e.origin.to_string()
            };
            // Shared with other parties: show their part.
            let mut amount = e.amount;
            if e.parties.len() > 1
                && let Some(mine) = e.parties.iter().find(|x| x.id == info.id)
            {
                let others: Vec<&str> = e
                    .parties
                    .iter()
                    .filter(|x| x.id != info.id)
                    .map(|x| x.label.as_str())
                    .collect();
                sub = format!(
                    "Their share, {} of {}, with {} · {sub}",
                    super::entry::share_text(mine, true, e.reversal_of),
                    fmt::dollars_or(e.amount),
                    others.join(" & ")
                );
                amount = mine.resolved.map(|v| v.abs()).or(e.amount);
            }
            EntryRow {
                id: e.id,
                date: e.date,
                description: e.description.clone(),
                draft,
                kind,
                sub,
                amount,
            }
        })
        .collect()
}

/// One of a party's invoices or bills.
pub struct DocRow {
    pub name: String,
    pub date: NaiveDate,
    pub due: NaiveDate,
    /// Its status as of today, from the ledger lines tagged with it.
    pub status: &'static str,
    /// Still owed after its due date.
    pub late: bool,
    pub total: Option<Decimal>,
    pub owed: Option<Decimal>,
    pub entry: u64,
}

/// The party's invoices and bills, newest first.
pub fn party_documents(b: &Books, info: &PartyInfo) -> Vec<DocRow> {
    let row = |name: String,
               date: NaiveDate,
               due: NaiveDate,
               doc: ledger_core::DocRef,
               total: Option<Decimal>,
               entry: u64| {
        let state = b.doc_today(doc);
        DocRow {
            // BS-arap-2: a reversed payment makes it owed again, a void
            // never late.
            late: matches!(state, Ok(Some(st)) if st.overdue_days > 0),
            status: match state {
                // Read as of its own date (Books::doc_today).
                Ok(Some(_)) if date > b.today => "Dated ahead",
                Ok(Some(st)) => st.status.label(),
                Ok(None) => "Unknown",
                Err(_) => "Can't compute",
            },
            owed: crate::books::owed_of(&state),
            name,
            date,
            due,
            total,
            entry,
        }
    };
    let invoices = info
        .invoices
        .iter()
        .filter_map(|i| b.ledger.get_invoice(*i))
        .map(|i| {
            row(
                format!("Invoice {}", i.id),
                i.date,
                i.due_date,
                ledger_core::DocRef::Invoice(i.id),
                i.total().ok(),
                i.entry_id,
            )
        });
    let bills = info
        .bills
        .iter()
        .filter_map(|i| b.ledger.get_bill(*i))
        .map(|i| {
            row(
                format!("Bill {}", i.id),
                i.date,
                i.due_date,
                ledger_core::DocRef::Bill(i.id),
                i.total().ok(),
                i.entry_id,
            )
        });
    let mut docs: Vec<DocRow> = invoices.chain(bills).collect();
    docs.sort_by(|a, b| b.date.cmp(&a.date).then(a.name.cmp(&b.name)));
    docs
}

/// A party's line of one payroll run.
pub struct PayRow {
    pub date: NaiveDate,
    pub run: u64,
    pub employee: String,
    pub gross: Decimal,
    pub net: Option<Decimal>,
    pub entry: u64,
}

/// The payroll runs that name them, with their line of each.
pub fn payroll_rows(b: &Books, party: &Party, info: &PartyInfo) -> Vec<PayRow> {
    let key = ledger_core::parties::name_key(&party.name);
    let mut out = Vec::new();
    for run in b
        .ledger
        .list_payroll_runs()
        .into_iter()
        .filter(|r| info.payroll_runs.contains(&r.id))
    {
        for l in run.lines.iter().filter(|l| match l.employee {
            Some(e) => e == party.id,
            None => ledger_core::parties::name_key(&l.employee_name) == key,
        }) {
            out.push(PayRow {
                date: run.date,
                run: run.id,
                employee: l.employee_name.clone(),
                gross: l.gross_pay,
                net: l.net_pay().ok(),
                entry: run.entry_id,
            });
        }
    }
    out
}

/// What the Documents card lists: files linked to the party, and to their
/// invoices and bills.
pub fn document_subjects(info: &PartyInfo) -> Vec<ledger_store::Subject> {
    let mut subjects = vec![ledger_store::Subject::Party(info.id)];
    subjects.extend(
        info.invoices
            .iter()
            .map(|i| ledger_store::Subject::Invoice(*i)),
    );
    subjects.extend(info.bills.iter().map(|i| ledger_store::Subject::Bill(*i)));
    subjects
}

/// The Documents card's words when nothing is linked.
pub const NO_DOCUMENTS: &str =
    "No documents linked to them (contracts, a W-9 is kept in the vault, correspondence).";

/// Why an account can stand on the other side without money having moved.
pub fn what_for_note(b: &Books, account: u64) -> Option<&'static str> {
    [
        (ledger_core::PAYABLES, "billed, not yet paid"),
        (ledger_core::RECEIVABLES, "invoiced, not yet collected"),
    ]
    .into_iter()
    .find(|(r, _)| b.ledger.role_account(r) == Some(account))
    .map(|(_, n)| n)
}

/// Under "What for".
pub const WHAT_FOR_NOTE: &str = "Each entry's other side: what the money paid for, or (with a plus) where money received came from. Sums to the net exactly.";

/// Save the signed W-9 from the vault as a new file in `dir` (D-29: the
/// viewer hands out what the agent can), never over one there.
pub fn save_w9_in(b: &Books, party: PartyId, dir: &std::path::Path) -> Result<String, String> {
    let f = b.w9_file(party)?;
    let (stem, ext) = crate::export::split_name(&f.file_name);
    crate::export::save_in(dir, stem, ext, &f.bytes).map(|p| p.display().to_string())
}

/// The party's totals with property in kind (basis all, BS-partner-3
/// statement 5), when it gave or took any in the period: "With property
/// contributed or distributed: paid $X, received $Y". None when nothing
/// moved in kind (the cash totals are then the whole story).
pub fn in_kind_text(flow: &crate::books::PartyFlow) -> Option<String> {
    if flow.paid_in_kind.is_zero() && flow.received_in_kind.is_zero() {
        return None;
    }
    Some(format!(
        "With property contributed or distributed: paid {}, received {}",
        fmt::dollars(add_in_range(flow.paid, flow.paid_in_kind)),
        fmt::dollars(add_in_range(flow.received, flow.received_in_kind))
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Build, cents, d};
    use ledger_core::arap::DocumentLine;

    #[test]
    fn a_customers_page_lists_entries_and_marks_late_invoices() {
        let mut b = Build::new("party-docs");
        let cash = b.cash;
        let acme = b.s.add_customer("Acme").unwrap();
        let line = |c: i64| {
            vec![DocumentLine {
                description: "work".into(),
                amount: cents(c),
                class_id: None,
                account: None,
                quantity: None,
                unit_price: None,
            }]
        };
        // Owed, not yet due; owed, due today; paid, past due; owed, past
        // due.
        b.s.create_invoice(acme, d(2026, 10, 1), d(2026, 11, 30), line(10_000))
            .unwrap();
        b.s.create_invoice(acme, d(2026, 10, 1), d(2026, 10, 15), line(5_000))
            .unwrap();
        let paid =
            b.s.create_invoice(acme, d(2026, 8, 1), d(2026, 8, 31), line(20_000))
                .unwrap();
        b.s.receive_payment(paid, d(2026, 8, 20), cents(20_000), cash)
            .unwrap();
        b.s.create_invoice(acme, d(2026, 9, 1), d(2026, 9, 30), line(30_000))
            .unwrap();
        let (_dir, books) = b.books();
        let party = books.ledger.party_of_customer(acme).unwrap();
        let info = books.party(party).unwrap();
        // Four invoices and the payment.
        assert_eq!(entry_rows(&books, info).len(), 5);
        let docs = party_documents(&books, info);
        assert_eq!(docs.len(), 4);
        for (due, late) in [
            (d(2026, 11, 30), false),
            (d(2026, 10, 15), false),
            (d(2026, 8, 31), false),
            (d(2026, 9, 30), true),
        ] {
            let shown: Vec<bool> = docs
                .iter()
                .filter(|x| x.due == due)
                .map(|x| x.late)
                .collect();
            assert_eq!(shown, [late], "{due}");
        }
    }

    #[test]
    fn an_employees_page_lists_their_payroll_runs() {
        let mut b = Build::new("party-payroll");
        let (cash, capital) = (b.cash, b.capital);
        b.post(d(2026, 1, 2), cash, capital, 1_000_000);
        let pat = b.s.add_party("Pat", &[Role::Employee]).unwrap();
        b.s.run_payroll(
            d(2026, 3, 31),
            vec![ledger_core::PayrollLine {
                employee_name: "Pat".into(),
                employee: Some(pat),
                gross_pay: cents(100_000),
                federal_withholding: cents(10_000),
                state_withholding: Decimal::ZERO,
                ss_employee: Decimal::ZERO,
                medicare_employee: Decimal::ZERO,
                ss_employer: Decimal::ZERO,
                medicare_employer: Decimal::ZERO,
                other_deductions: Decimal::ZERO,
            }],
            cash,
        )
        .unwrap();
        let (_dir, books) = b.books();
        let info = books.party(pat).unwrap();
        let party = books.ledger.get_party(pat).unwrap();
        assert_eq!(payroll_rows(&books, party, info).len(), 1);
    }

    /// A party's "By month" chart: all time over more than two years shows
    /// its last 24 months (the page then says so); a shorter period, all
    /// of it.
    #[test]
    fn the_by_month_chart_says_when_it_shows_the_last_months() {
        for (tag, first, clipped) in [
            ("party-months", d(2023, 1, 2), true),
            ("party-months-short", d(2026, 1, 2), false),
        ] {
            let mut b = Build::new(tag);
            let (cash, capital, rent) = (b.cash, b.capital, b.rent);
            b.post(first, cash, capital, 1_000_000);
            let sam = b.s.add_party("Sam", &[Role::Contractor]).unwrap();
            let e = b.post(d(2026, 3, 1), rent, cash, 10_000);
            b.s.set_entry_party(e, Some(sam)).unwrap();
            let (_dir, books) = b.books();
            let span = books.party_span(PartyPeriod::AllTime);
            assert_eq!(Books::last_months(span, 24).0 > span.0, clipped, "{tag}");
        }
    }
}
