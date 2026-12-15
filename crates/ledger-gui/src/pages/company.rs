//! The company: who it is, who owns it, and the standing machinery of the
//! books — periods, fixed assets, amortization schedules, recurring
//! entries, vendors and customers.

use crate::books::Books;
use crate::fmt;
use chrono::NaiveDate;
use ledger_core::assets::accumulated_scheduled_through;
use ledger_core::kernel::Amount;
use ledger_core::money::sub_in_range;
use ledger_core::{
    AccountType, AssetId, AssetStatus, ClassId, Decision1099, RecurringId, ScheduleConvention,
    ScheduleId, Side,
};
use ledger_store::Subject;
use rust_decimal::Decimal;

/// One row of the Profile card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileRow {
    pub key: String,
    pub label: String,
    pub value: String,
    pub provenance: Option<(String, NaiveDate)>,
}

/// Pure view model for the Profile card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileData {
    pub only_base_currency: bool,
    pub rows: Vec<ProfileRow>,
}

pub fn profile_data(b: &Books) -> ProfileData {
    let c = &b.settings.company;
    let kept = b.ledger.settings();
    let only_base_currency = c.profile.iter().all(|(k, _)| k == "base_currency");
    let mut rows = Vec::with_capacity(c.profile.len() + 4);
    for (k, v) in &c.profile {
        rows.push(ProfileRow {
            key: format!("profile-{k}"),
            label: fmt::label(k),
            value: v.clone(),
            provenance: kept
                .get(&format!("company.{k}"))
                .map(|r| (r.source.decided_by.clone(), r.source.decided_on)),
        });
    }
    rows.push(ProfileRow {
        key: "accounting-basis".into(),
        label: "Accounting basis".into(),
        value: c.basis.clone(),
        provenance: None,
    });
    rows.push(ProfileRow {
        key: "tax-return".into(),
        label: "Tax return".into(),
        value: c.tax_form.map(fmt::tax_form).unwrap_or("not set").into(),
        provenance: None,
    });
    rows.push(ProfileRow {
        key: "receipt-threshold".into(),
        label: "Receipt threshold".into(),
        value: fmt::dollars(b.receipt_threshold),
        provenance: None,
    });
    if let Some(z) = &b.settings.timezone {
        rows.push(ProfileRow {
            key: "timezone".into(),
            label: "Time zone".into(),
            value: z.clone(),
            provenance: None,
        });
    }
    ProfileData {
        only_base_currency,
        rows,
    }
}

/// Active convention for "How the books are kept".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConventionRow {
    pub id: String,
    pub title: String,
    pub kind_label: String,
    pub summary: String,
    pub body_md: String,
    pub decided_by: String,
    pub decided_on: NaiveDate,
}

/// Standing decision for the Decisions card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecisionRow {
    pub id: u64,
    pub subject: String,
    pub decision_md: String,
    pub projects: Vec<(ClassId, String)>,
    pub decided_by: String,
    pub decided_on: NaiveDate,
}

/// Open item for the Open items card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenItemRow {
    pub id: u64,
    pub title: String,
    pub due: Option<(NaiveDate, bool)>,
}

/// Active conventions, standing decisions, and unresolved open items.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptData {
    pub conventions: Vec<ConventionRow>,
    pub decisions: Vec<DecisionRow>,
    pub open_items: Vec<OpenItemRow>,
}

pub fn kept_data(b: &Books) -> KeptData {
    let kept = b.ledger.conventions();
    let conventions = kept
        .conventions()
        .filter(|c| c.retired.is_none())
        .map(|c| ConventionRow {
            id: c.id.clone(),
            title: c.title.clone(),
            kind_label: c.kind.key().replace('_', " "),
            summary: c.summary().to_string(),
            body_md: c.body_md.clone(),
            decided_by: c.source.decided_by.clone(),
            decided_on: c.source.decided_on,
        })
        .collect();
    let mut decisions: Vec<_> = kept
        .decisions()
        .filter(|d| d.superseded_by.is_none())
        .collect();
    decisions.reverse();
    let decisions = decisions
        .into_iter()
        .map(|d| DecisionRow {
            id: d.id,
            subject: d.new.subject.clone(),
            decision_md: d.new.decision_md.clone(),
            projects: d
                .new
                .projects
                .iter()
                .map(|&c| (c, b.project_label(c)))
                .collect(),
            decided_by: d.new.decided_by.join(" and "),
            decided_on: d.new.decided_on,
        })
        .collect();
    let open_items = kept
        .open_items()
        .filter(|i| i.resolved.is_none())
        .map(|i| OpenItemRow {
            id: i.id,
            title: i.new.title.clone(),
            due: i.new.due.map(|due| (due, due < b.today)),
        })
        .collect();
    KeptData {
        conventions,
        decisions,
        open_items,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberRow {
    pub name: String,
    pub share_pct: String,
    pub capital_account: Option<String>,
    pub balance: Decimal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EquityRow {
    pub label: String,
    pub balance: Decimal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OwnersData {
    Equity(Vec<EquityRow>),
    Members(Vec<MemberRow>),
}

pub fn owners_data(b: &Books) -> OwnersData {
    let c = &b.settings.company;
    if c.members.is_empty() {
        let rows = b
            .ledger
            .chart()
            .all()
            .filter(|a| a.account_type == AccountType::Equity)
            .map(|a| EquityRow {
                label: format!("{} {}", a.code, a.name),
                balance: b.balance_on(a.id, b.today),
            })
            .collect();
        return OwnersData::Equity(rows);
    }
    let rows = c
        .members
        .iter()
        .map(|m| {
            let cap = b.ledger.chart().find_by_code(&m.capital_account);
            let bal = cap.map(|a| b.balance_on(a.id, b.today)).unwrap_or_default();
            let share = Amount::checked_mul_rounded(m.share, Decimal::from(100))
                .expect("a member's share is at most one, so a hundred times it fits")
                .normalize();
            MemberRow {
                name: m.name.clone(),
                share_pct: format!("{share}%"),
                capital_account: cap.map(|a| format!("Capital account {} {}", a.code, a.name)),
                balance: bal,
            }
        })
        .collect();
    OwnersData::Members(rows)
}

/// Subjects shown in the Company documents card: the company itself, its periods, and its schedules.
pub fn company_document_subjects(b: &Books) -> Vec<Subject> {
    let mut subjects = vec![Subject::Company];
    subjects.extend(
        b.ledger
            .list_periods()
            .iter()
            .map(|x| Subject::Period(x.id)),
    );
    subjects.extend(b.ledger.schedules().map(|x| Subject::Schedule(x.id)));
    subjects
}

#[derive(Clone, Debug, PartialEq)]
pub struct AssetRow {
    pub id: AssetId,
    pub label: String,
    pub status_line: String,
    pub book_value_text: String,
    pub progress: Option<(f32, String)>,
}

pub fn asset_rows(b: &Books) -> Vec<AssetRow> {
    b.ledger
        .registered_assets()
        .map(|a| {
            // What the books carry (its runs, less reversals:
            // Ledger::accumulated_posted; zero once disposed, when the
            // asset left the books), so this ties to the balance
            // sheet; the schedule may run ahead of the books.
            let disposed = match &a.status {
                AssetStatus::Disposed { date, .. } if *date <= b.today => Some(*date),
                _ => None,
            };
            // Not on the books until its acquired date: no book value
            // yet (the register leaves it out the same way).
            let later = b.ledger.asset_acquired_date(a.id).filter(|d| *d > b.today);
            let acc = b.ledger.accumulated_posted(a.id, b.today);
            let scheduled = accumulated_scheduled_through(a, b.today);
            let dep = sub_in_range(a.cost.amount, a.salvage_value.amount);
            let status_line = format!(
                "in service {} · {} months · {}",
                fmt::date(a.in_service_date),
                a.useful_life_months,
                match &a.status {
                    AssetStatus::Active => "active".to_string(),
                    AssetStatus::Disposed { date, .. } => format!("disposed {}", fmt::date(*date)),
                }
            );
            let book_value_text = match (&acc, disposed) {
                _ if later.is_some() => {
                    format!(
                        "not on the books until {}",
                        fmt::date(later.expect("checked"))
                    )
                }
                (_, Some(_)) => format!("book value {}", fmt::dollars(Decimal::ZERO)),
                (Ok(acc), None) => {
                    format!(
                        "book value {}",
                        fmt::dollars(sub_in_range(a.cost.amount, *acc))
                    )
                }
                (Err(e), None) => format!("book value can't be computed: {e}"),
            };
            let progress = match (&acc, disposed) {
                (_, Some(date)) => Some((
                    1.0,
                    format!("disposed {}: it left the books", fmt::date(date)),
                )),
                (Ok(acc), None) => {
                    let frac: f32 = if dep.is_zero() {
                        1.0
                    } else {
                        Amount::checked_div(*acc, dep)
                            .and_then(|x| x.try_into().ok())
                            .unwrap_or(0.0)
                    };
                    let note = match scheduled {
                        Ok(s) if s > *acc => {
                            format!(
                                " · {} more scheduled through today",
                                fmt::dollars(sub_in_range(s, *acc))
                            )
                        }
                        Ok(_) => String::new(),
                        // An earlier version's asset: said, never guessed.
                        Err(_) => " · its schedule can't be computed".to_string(),
                    };
                    Some((
                        frac,
                        format!(
                            "{} of {} depreciated{note}",
                            fmt::dollars(*acc),
                            fmt::dollars(dep)
                        ),
                    ))
                }
                (Err(_), None) => None,
            };
            AssetRow {
                id: a.id,
                label: b.asset_label(a.id),
                status_line,
                book_value_text,
                progress,
            }
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScheduleMeta {
    pub subtitle: String,
    pub due_count: usize,
    pub frac: f32,
    pub progress_label: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScheduleRow {
    pub id: ScheduleId,
    pub description: String,
    pub plan: Result<ScheduleMeta, String>,
}

pub fn schedule_rows(b: &Books) -> Vec<ScheduleRow> {
    b.ledger
        .schedules()
        .map(|s| {
            let total = s.total.amount;
            // A schedule an earlier version journaled may not compute
            // (months past chrono's last day): said, never guessed.
            let plan = match (s.remaining(), s.due(b.today)) {
                (Ok(remaining), Ok(due)) => {
                    let recognized = Amount::checked_sub(total, remaining);
                    let frac: f32 = match recognized {
                        _ if total.is_zero() => 1.0,
                        Some(r) => Amount::checked_div(r, total)
                            .and_then(|x| x.try_into().ok())
                            .unwrap_or(0.0),
                        None => 0.0,
                    };
                    let subtitle = match s.convention {
                        ScheduleConvention::Daily => format!(
                            "{} · {} months from {}, by the day",
                            fmt::words(&format!("{:?}", s.kind)),
                            s.months,
                            fmt::date(s.start)
                        ),
                        ScheduleConvention::MonthlyEven => format!(
                            "{} · {} months from {}",
                            fmt::words(&format!("{:?}", s.kind)),
                            s.months,
                            fmt::month(s.start)
                        ),
                    };
                    let progress_label = format!(
                        "{} of {} recognized · {} left",
                        fmt::dollars_or(recognized),
                        fmt::dollars(total),
                        fmt::dollars(remaining)
                    );
                    Ok(ScheduleMeta {
                        subtitle,
                        due_count: due.len(),
                        frac,
                        progress_label,
                    })
                }
                (Err(e), _) | (_, Err(e)) => Err(format!("Its plan can't be computed: {e}.")),
            };
            ScheduleRow {
                id: s.id,
                description: s.description.clone(),
                plan,
            }
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringRow {
    pub id: RecurringId,
    pub description: String,
    pub subtitle: String,
    pub status_text: String,
    pub due_now: bool,
    pub generated_note: String,
}

pub fn recurring_rows(b: &Books) -> Vec<RecurringRow> {
    b.ledger
        .recurring_entries()
        .map(|r| {
            let amount = r
                .lines
                .iter()
                .filter(|(_, s, _)| *s == Side::Debit)
                .try_fold(Decimal::ZERO, |t, (_, _, m)| {
                    Amount::checked_add(t, m.amount)
                });
            let next = (0..)
                .map_while(|k| {
                    r.frequency
                        .nth(r.start, k)
                        .filter(|d| r.end.is_none_or(|e| *d <= e))
                })
                .find(|d| !r.generated.contains(d));
            let (status_text, due_now) = match next {
                Some(d) if d <= b.today => (format!("due {}", fmt::date(d)), true),
                Some(d) => (format!("next {}", fmt::date(d)), false),
                None => ("ended".into(), false),
            };
            RecurringRow {
                id: r.id,
                description: r.description.clone(),
                subtitle: format!(
                    "{} · {}",
                    fmt::words(&format!("{:?}", r.frequency)),
                    fmt::dollars_or(amount)
                ),
                status_text,
                due_now,
                generated_note: format!(
                    "{} generated so far · drafts only; each one is posted with its receipt",
                    r.generated.len()
                ),
            }
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vendor1099Badge {
    Files {
        form_label: &'static str,
        tin_on_file: bool,
    },
    NotReportable,
    Undecided,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VendorRow {
    pub id: u64,
    pub name: String,
    pub party: Option<u64>,
    pub badge: Vendor1099Badge,
    pub paid_text: Option<String>,
}

pub fn vendor_rows(b: &Books) -> Vec<VendorRow> {
    let year = chrono::Datelike::year(&b.today);
    let r1099 = b.vendor_1099(year).ok();
    b.ledger
        .list_vendors()
        .into_iter()
        .map(|v| {
            let paid = r1099
                .iter()
                .flat_map(|r| &r.vendors)
                .find(|x| x.vendor_id == v.id)
                .map(|x| x.paid)
                .unwrap_or_default();
            let badge = match v.decision_on(b.today) {
                Some(Decision1099::Files(f)) => Vendor1099Badge::Files {
                    form_label: f.label(),
                    tin_on_file: v.tin_on_file,
                },
                Some(Decision1099::NotReportable { .. }) => Vendor1099Badge::NotReportable,
                _ => Vendor1099Badge::Undecided,
            };
            VendorRow {
                id: v.id,
                name: v.name.clone(),
                party: b.ledger.party_of_vendor(v.id),
                badge,
                paid_text: (!paid.is_zero())
                    .then(|| format!("{} paid in {year}", fmt::dollars(paid))),
            }
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomerRow {
    pub id: u64,
    pub name: String,
    pub party: Option<u64>,
    pub owed_text: Option<String>,
}

pub fn customer_rows(b: &Books) -> Vec<CustomerRow> {
    b.ledger
        .list_customers()
        .into_iter()
        .map(|c| {
            // None: a balance, or their sum, can't be computed.
            let owed = (1..b.ledger.next_invoice_id())
                .filter_map(|i| b.ledger.get_invoice(i))
                .filter(|i| i.customer_id == c.id)
                .try_fold(Decimal::ZERO, |t, i| {
                    Amount::checked_add(t, b.owed_today(ledger_core::DocRef::Invoice(i.id)).ok()?)
                });
            CustomerRow {
                id: c.id,
                name: c.name.clone(),
                party: b.ledger.party_of_customer(c.id),
                owed_text: (!owed.is_some_and(|o| o.is_zero()))
                    .then(|| format!("owes {}", fmt::dollars_or(owed))),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Build, cents, d};
    use ledger_core::arap::DocumentLine;
    use ledger_core::{AccountType, Currency, Frequency, Money, NewRecurring, NewSchedule, Side};

    #[test]
    fn the_company_page_says_what_each_record_holds() {
        let mut b = Build::new("company");
        let (cash, capital, rent) = (b.cash, b.capital, b.rent);
        let prepaid =
            b.s.add_account("1300", "Prepaid", AccountType::Asset, None, false)
                .unwrap();
        let insurance =
            b.s.add_account("6300", "Insurance", AccountType::Expense, None, false)
                .unwrap();
        b.post(d(2026, 1, 2), cash, capital, 1_000_000);
        b.post(d(2026, 1, 2), prepaid, cash, 120_000);
        let usd = |c: i64| Money::new(cents(c), Currency::USD);
        b.s.register_schedule(NewSchedule {
            description: "Insurance plan".into(),
            kind: ledger_core::ScheduleKind::PrepaidExpense,
            total: usd(120_000),
            start: d(2026, 1, 1),
            months: 12,
            balance_account: prepaid,
            pl_account: insurance,
            convention: ledger_core::ScheduleConvention::MonthlyEven,
        })
        .unwrap();
        b.s.run_schedules(d(2026, 3, 31)).unwrap();
        b.s.register_recurring(NewRecurring {
            description: "Office rent".into(),
            lines: vec![
                (rent, Side::Debit, usd(50_000)),
                (cash, Side::Credit, usd(50_000)),
            ],
            frequency: Frequency::Monthly,
            start: d(2026, 1, 20),
            end: None,
        })
        .unwrap();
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
        let acme = b.s.add_customer("Acme").unwrap();
        let beta = b.s.add_customer("Beta").unwrap();
        b.s.add_customer("Gamma").unwrap();
        b.s.create_invoice(acme, d(2026, 9, 1), d(2026, 10, 1), line(120_000))
            .unwrap();
        b.s.create_invoice(beta, d(2026, 9, 1), d(2026, 10, 1), line(20_000))
            .unwrap();
        let (_dir, books) = b.books();
        // Three of twelve months posted: a quarter.
        let schedules = schedule_rows(&books);
        let plan = schedules[0].plan.as_ref().unwrap();
        assert!((plan.frac - 0.25).abs() < 0.001, "{}", plan.frac);
        assert_eq!(
            plan.progress_label,
            "$300.00 of $1,200.00 recognized \u{b7} $900.00 left"
        );
        assert!(
            recurring_rows(&books)
                .iter()
                .any(|r| r.description == "Office rent")
        );
        let owed: Vec<(String, Option<String>)> = customer_rows(&books)
            .into_iter()
            .map(|c| (c.name, c.owed_text))
            .collect();
        assert_eq!(
            owed,
            [
                ("Acme".to_string(), Some("owes $1,200.00".to_string())),
                ("Beta".to_string(), Some("owes $200.00".to_string())),
                ("Gamma".to_string(), None),
            ]
        );
    }
}
