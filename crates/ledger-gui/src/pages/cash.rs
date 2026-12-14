//! Cash: what's in the bank, where it's been going, how long it lasts, and
//! what's coming in and out next.

use crate::books::Books;
use crate::fmt;
use crate::nav::Route;
use chrono::{Datelike, Days, NaiveDate};
use ledger_core::analysis::{Interval, balance_history, flows_by_interval, interval_start};
use ledger_core::kernel::Amount;
use ledger_core::money::{add_in_range, neg, sub_in_range};
use rust_decimal::Decimal;

// ---- The page's model, every number it draws
// comes from here (ledger-core and the kernel), never from a
// second copy of the arithmetic.

/// Cash in and out of the cash accounts over the last 30 days.
pub fn last_30_days(b: &Books) -> (Decimal, Decimal) {
    let since = b.today - Days::new(30);
    let flows = flows_by_interval(
        &b.ledger,
        &b.cash_accounts,
        since + Days::new(1),
        b.today,
        Interval::Year,
    );
    flows.iter().fold((Decimal::ZERO, Decimal::ZERO), |a, f| {
        (add_in_range(a.0, f.2), add_in_range(a.1, f.3))
    })
}

/// The page's sentence.
pub fn headline(b: &Books) -> String {
    let (cin, cout) = last_30_days(b);
    format!(
        "{} across {}. In the last 30 days {} came in and {} went out.",
        fmt::dollars(b.kpis.cash),
        fmt::count(b.cash_accounts.len(), "account", "accounts"),
        fmt::dollars(cin),
        fmt::dollars(cout)
    )
}

/// One cash or card account's tile.
pub struct Tile {
    pub account: u64,
    pub card: bool,
    pub label: String,
    pub balance: Decimal,
    /// The change over the last 30 days.
    pub delta: Decimal,
    /// The last 40 balances, oldest first.
    pub spark: Vec<Decimal>,
}

impl Tile {
    /// The line under the balance.
    pub fn sub(&self) -> String {
        if self.card {
            "owed on the card".to_string()
        } else if self.delta.is_zero() {
            "no change in 30 days".to_string()
        } else {
            format!(
                "{}{} in 30 days",
                if self.delta > Decimal::ZERO { "+" } else { "" },
                fmt::dollars(self.delta)
            )
        }
    }
}

/// One tile per cash account, then per card account.
pub fn tiles(b: &Books) -> Vec<Tile> {
    let since = b.today - Days::new(30);
    let mut all: Vec<(u64, bool)> = b.cash_accounts.iter().map(|a| (*a, false)).collect();
    all.extend(b.card_accounts.iter().map(|a| (*a, true)));
    all.into_iter()
        .map(|(id, card)| {
            let hist = balance_history(&b.ledger, &[id]);
            let spark = hist.iter().rev().take(40).rev().map(|(_, v)| *v).collect();
            let balance = b.balance_on(id, b.today);
            let delta = sub_in_range(balance, b.balance_on(id, since));
            Tile {
                account: id,
                card,
                label: b.account_label(id),
                balance,
                delta,
                spark,
            }
        })
        .collect()
}

/// Money in and out of the cash accounts by month, over the last twelve
/// months the books cover: (month start, in, out).
pub fn months_in_out(b: &Books) -> Vec<(NaiveDate, Decimal, Decimal)> {
    let first = b.kpis.first_entry.unwrap_or(b.today);
    let (start, end) = b.trailing_months(12);
    let start = start.max(interval_start(first, Interval::Month));
    flows_by_interval(&b.ledger, &b.cash_accounts, start, end, Interval::Month)
        .into_iter()
        .map(|(s, _, i, o)| (s, i, o))
        .collect()
}

/// Burn and runway, from the last three full months.
#[derive(Clone, Debug, PartialEq)]
pub enum Runway {
    /// No full month of books yet.
    NeedsMonth,
    /// The figures are past exact arithmetic (BS-entry-4).
    TooLarge,
    /// Cash is shrinking: the average net, the months left (None: past
    /// exact arithmetic) and about when it runs out (None: beyond any
    /// calendar date).
    Burning {
        net: Decimal,
        months_left: Option<Decimal>,
        out: Option<NaiveDate>,
        months: usize,
    },
    /// Cash is growing (or flat).
    Growing { net: Decimal, months: usize },
}

pub fn runway_of(b: &Books) -> Runway {
    let ms = b.month_start();
    let three = ms - chrono::Months::new(3);
    let start = three.max(
        b.kpis
            .first_entry
            .map_or(three, |f| interval_start(f, Interval::Month)),
    );
    let months = flows_by_interval(
        &b.ledger,
        &b.cash_accounts,
        start,
        ms - Days::new(1),
        Interval::Month,
    );
    if months.is_empty() {
        return Runway::NeedsMonth;
    }
    // Exact or refused: books near the arithmetic's limit show a note,
    // never a crash (BS-entry-4).
    let Some(net) = ledger_core::kernel::total_try(&months, |&(_, _, i, o)| {
        ledger_core::kernel::Amount::checked_sub(i, o)
    })
    .and_then(|sum| Amount::checked_div(sum, Decimal::from(months.len() as u64))) else {
        return Runway::TooLarge;
    };
    let net = fmt::round_display(net, 2);
    let n = months.len();
    if net < Decimal::ZERO {
        // Checked: a sub-cent average (lines an earlier version booked)
        // makes a runway past any calendar.
        let months_left =
            Amount::checked_div(b.kpis.cash, neg(net)).map(|m| fmt::round_display(m, 1));
        let out = months_left
            .and_then(|m| Amount::checked_mul(m, Decimal::from(30)))
            .and_then(|d| u64::try_from(d).ok())
            .and_then(|d| b.today.checked_add_days(Days::new(d)));
        Runway::Burning {
            net,
            months_left,
            out,
            months: n,
        }
    } else {
        Runway::Growing { net, months: n }
    }
}

/// The line under the runway: how it is worked out.
pub fn runway_note(b: &Books, months: usize) -> String {
    format!(
        "Cash in minus cash out of {}, averaged over the last {} (owner contributions and draws included: this is what the bank sees).",
        b.cash_accounts
            .iter()
            .map(|a| b.account_name(*a))
            .collect::<Vec<_>>()
            .join(" and "),
        fmt::count(months, "full month", "full months")
    )
}

/// A signed amount with a plus when positive.
pub fn signed_dollars(net: Decimal) -> String {
    format!(
        "{}{}",
        if net > Decimal::ZERO { "+" } else { "" },
        fmt::dollars(net)
    )
}

/// A recurring entry's ungenerated occurrences dated `from..=to` (and on
/// or before its end), found from the occurrence just before `from`
/// rather than walking from its start: a weekly entry an earlier version
/// started at chrono's first day has millions of occurrences before today,
/// and this runs every frame.
fn occurrences_from(
    r: &ledger_core::RecurringEntry,
    from: NaiveDate,
    to: NaiveDate,
) -> Vec<NaiveDate> {
    use ledger_core::Frequency;
    let last = r.end.map_or(to, |e| e.min(to));
    // How many periods from the start to `from`, rounded down, less one
    // for a month-end clamp: never past the first occurrence on or after
    // `from`.
    let months = |d: NaiveDate| {
        (i64::from(d.year()) - i64::from(r.start.year())) * 12 + i64::from(d.month())
            - i64::from(r.start.month())
    };
    let k0 = match r.frequency {
        Frequency::Weekly => (from - r.start).num_days() / 7,
        Frequency::Monthly => months(from),
        Frequency::Quarterly => months(from) / 3,
        Frequency::Yearly => months(from) / 12,
    } - 1;
    let Ok(k0) = u32::try_from(k0.max(0)) else {
        return Vec::new();
    };
    (k0..)
        .map_while(|k| r.frequency.nth(r.start, k).filter(|d| *d <= last))
        .filter(|d| *d >= from && !r.generated.contains(d))
        .collect()
}

/// Something due in the next 45 days.
pub struct Upcoming {
    pub date: NaiveDate,
    pub label: String,
    /// None: it can't be computed exactly (a recurring template or a
    /// document an earlier version journaled, past exact arithmetic).
    pub amount: Option<Decimal>,
    pub route: Option<Route>,
}

/// Open invoices and bills, and recurring entries due in the next 45
/// days, by date.
pub fn upcoming(b: &Books) -> Vec<Upcoming> {
    let horizon = b.today + Days::new(45);
    let mut items: Vec<Upcoming> = Vec::new();
    for r in b.ledger.recurring_entries() {
        let cash = r
            .lines
            .iter()
            .filter(|(a, _, _)| b.cash_accounts.contains(a))
            .try_fold(Decimal::ZERO, |sum, (_, s, m)| {
                if *s == ledger_core::Side::Debit {
                    Amount::checked_add(sum, m.amount)
                } else {
                    Amount::checked_sub(sum, m.amount)
                }
            });
        for d in occurrences_from(r, b.today, horizon) {
            items.push(Upcoming {
                date: d,
                label: format!("{} (recurring)", r.description),
                amount: cash,
                route: Some(Route::Company),
            });
        }
    }
    // An open document: its balance, or None when it can't be computed
    // (shown as such, never left out).
    for id in 1..b.ledger.next_invoice_id() {
        let Some(inv) = b.ledger.get_invoice(id) else {
            continue;
        };
        // As of today, from the lines tagged with it (BS-arap-2): a
        // reversed payment reopens it, a void closes it.
        let state = b.doc_today(ledger_core::DocRef::Invoice(id));
        let balance = crate::books::owed_of(&state);
        if balance.is_some_and(|x| x.is_zero()) {
            continue;
        }
        let who = b
            .ledger
            .get_customer(inv.customer_id)
            .map(|c| c.name.clone())
            .unwrap_or_default();
        let late = matches!(state, Ok(Some(st)) if st.overdue_days > 0);
        items.push(Upcoming {
            date: inv.due_date,
            label: format!(
                "Invoice {id} from {who}{}",
                if late { " — overdue" } else { "" }
            ),
            amount: balance,
            route: Some(Route::Entry(inv.entry_id)),
        });
    }
    for id in 1..b.ledger.next_bill_id() {
        let Some(bill) = b.ledger.get_bill(id) else {
            continue;
        };
        let balance = crate::books::owed_of(&b.doc_today(ledger_core::DocRef::Bill(id)));
        if balance.is_some_and(|x| x.is_zero()) {
            continue;
        }
        let who = b
            .ledger
            .get_vendor(bill.vendor_id)
            .map(|v| v.name.clone())
            .unwrap_or_default();
        items.push(Upcoming {
            date: bill.due_date,
            label: format!("Bill {id} to {who}"),
            amount: balance.map(neg),
            route: Some(Route::Entry(bill.entry_id)),
        });
    }
    items.sort_by_key(|i| i.date);
    items
}

/// What the upcoming items bring in and take out; None: an item, or the
/// sum, can't be computed exactly.
pub fn upcoming_totals(items: &[Upcoming]) -> (Option<Decimal>, Option<Decimal>) {
    items.iter().fold(
        (Some(Decimal::ZERO), Some(Decimal::ZERO)),
        |(inflow, outflow), i| match i.amount {
            Some(a) if a > Decimal::ZERO => {
                (inflow.and_then(|x| Amount::checked_add(x, a)), outflow)
            }
            Some(a) => (inflow, outflow.and_then(|x| Amount::checked_sub(x, a))),
            None => (None, None),
        },
    )
}

/// The eight biggest payments out of cash in the last 30 days.
pub fn biggest_outflows_of(b: &Books) -> Vec<&crate::books::EntryInfo> {
    let since = b.today - Days::new(30);
    let mut out: Vec<&crate::books::EntryInfo> = b
        .entries
        .iter()
        .filter(|e| {
            e.status == ledger_core::EntryStatus::Posted
                && e.date > since
                && e.cash_effect.is_some_and(|c| c < Decimal::ZERO)
        })
        .collect();
    out.sort_by_key(|e| e.cash_effect);
    out.truncate(8);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ledger_core::{Frequency, RecurringEntry};

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    /// occurrences_from is the recurring entry's due dates in the window,
    /// exactly, without walking from the start: month ends clamped, ends
    /// and generated dates honored, a start after the window, and a start
    /// at chrono's first day.
    #[test]
    fn occurrences_in_a_window_are_the_due_dates_in_it() {
        for frequency in [
            Frequency::Weekly,
            Frequency::Monthly,
            Frequency::Quarterly,
            Frequency::Yearly,
        ] {
            for start in [
                d(2020, 1, 31),
                d(2024, 2, 29),
                d(2026, 1, 10),
                d(2026, 10, 20),
                d(2027, 1, 1),
                d(2027, 1, 15),
            ] {
                for (end, (from, to)) in [None, Some(d(2026, 11, 2))].into_iter().flat_map(|end| {
                    // Windows a few weeks long, years long, and one
                    // opening before the entry starts.
                    [
                        (d(2026, 10, 17), d(2026, 12, 1)),
                        (d(2026, 6, 1), d(2028, 12, 31)),
                        (d(2025, 12, 20), d(2027, 12, 31)),
                    ]
                    .map(|w| (end, w))
                }) {
                    let mut r = RecurringEntry {
                        id: 1,
                        description: "x".into(),
                        lines: vec![],
                        frequency,
                        start,
                        end,
                        generated: Default::default(),
                    };
                    if let Some(first) = frequency.nth(start, 3) {
                        r.generated.insert(first);
                    }
                    let want: Vec<NaiveDate> =
                        r.due(to).into_iter().filter(|x| *x >= from).collect();
                    assert_eq!(
                        occurrences_from(&r, from, to),
                        want,
                        "{frequency:?} {start} {end:?} {from}..{to}"
                    );
                }
            }
        }
        let far = RecurringEntry {
            id: 1,
            description: "weekly since chrono's first day".into(),
            lines: vec![],
            frequency: Frequency::Weekly,
            start: NaiveDate::MIN,
            end: None,
            generated: Default::default(),
        };
        let got = occurrences_from(&far, d(2026, 10, 17), d(2026, 11, 30));
        assert!((6..=7).contains(&got.len()), "{got:?}");
        assert!(got.iter().all(|x| x.weekday() == NaiveDate::MIN.weekday()));
    }

    #[test]
    fn runway_is_cash_over_the_average_burn() {
        use crate::test_support::Build;
        let mut b = Build::new("runway");
        let (cash, capital, rent) = (b.cash, b.capital, b.rent);
        b.post(d(2026, 1, 2), cash, capital, 1_000_000);
        for m in [7, 8, 9] {
            b.post(d(2026, m, 10), rent, cash, 100_000);
        }
        let (_dir, books) = b.books();
        let Runway::Burning { net, out, .. } = runway_of(&books) else {
            panic!("{:?}", runway_of(&books));
        };
        assert_eq!(net, Decimal::new(-100_000, 2));
        let out = out.expect("a date");
        assert_eq!((out.year(), out.month()), (2027, 5));
        let Runway::Burning {
            months_left: Some(left),
            ..
        } = runway_of(&books)
        else {
            panic!("months left");
        };
        assert_eq!(left.trunc(), Decimal::new(7, 0));
        // Zero on average: growing (July out, August in, September quiet).
        let mut b = Build::new("runway-flat");
        let (cash, capital, rent) = (b.cash, b.capital, b.rent);
        b.post(d(2026, 1, 2), cash, capital, 1_000_000);
        b.post(d(2026, 7, 10), rent, cash, 100_000);
        b.post(d(2026, 8, 10), cash, capital, 100_000);
        let (_dir, books) = b.books();
        assert!(matches!(runway_of(&books), Runway::Growing { .. }));
    }

    #[test]
    fn coming_up_is_what_cash_expects() {
        use crate::test_support::{Build, cents};
        use ledger_core::arap::DocumentLine;
        use ledger_core::{AccountType, Currency, Frequency, Money, NewRecurring, Side};
        let mut b = Build::new("coming-up");
        let (cash, capital, rent) = (b.cash, b.capital, b.rent);
        let accrued =
            b.s.add_account("2100", "Accrued", AccountType::Liability, None, false)
                .unwrap();
        b.post(d(2026, 1, 2), cash, capital, 1_000_000);
        let usd = |c: i64| Money::new(cents(c), Currency::USD);
        for (what, cr, c, day) in [("Rent", cash, 50_000, 20), ("Accrual", accrued, 5_000, 25)] {
            b.s.register_recurring(NewRecurring {
                description: what.into(),
                lines: vec![(rent, Side::Debit, usd(c)), (cr, Side::Credit, usd(c))],
                frequency: Frequency::Monthly,
                start: d(2026, 1, day),
                end: None,
            })
            .unwrap();
        }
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
        b.s.create_invoice(acme, d(2026, 9, 1), d(2026, 10, 1), line(120_000))
            .unwrap();
        b.s.create_invoice(beta, d(2026, 10, 1), d(2026, 10, 15), line(20_000))
            .unwrap();
        let supplier = b.s.add_vendor("Supplier").unwrap();
        b.s.create_bill(supplier, d(2026, 10, 1), d(2026, 11, 5), line(30_000))
            .unwrap();
        let (_dir, books) = b.books();
        let up = upcoming(&books);
        let amount = |label: &str| {
            up.iter()
                .find(|u| u.label == label)
                .unwrap_or_else(|| {
                    panic!(
                        "{label}: {up:?}",
                        up = up.iter().map(|u| &u.label).collect::<Vec<_>>()
                    )
                })
                .amount
        };
        assert_eq!(
            amount("Invoice 1 from Acme \u{2014} overdue"),
            Some(cents(120_000))
        );
        assert_eq!(amount("Invoice 2 from Beta"), Some(cents(20_000)));
        assert_eq!(amount("Bill 1 to Supplier"), Some(cents(-30_000)));
        assert_eq!(amount("Rent (recurring)"), Some(cents(-50_000)));
        assert_eq!(amount("Accrual (recurring)"), Some(Decimal::ZERO));
        assert!(up.windows(2).all(|w| w[0].date <= w[1].date));
        assert_eq!(
            upcoming_totals(&up),
            (Some(cents(140_000)), Some(cents(130_000)))
        );
    }

    #[test]
    fn biggest_payments_are_recent_posted_outflows() {
        use crate::test_support::Build;
        let mut b = Build::new("outflows");
        let (cash, capital, rent) = (b.cash, b.capital, b.rent);
        b.post_as("Opening", d(2026, 1, 2), cash, capital, 1_000_000);
        b.post_as("Old rent", d(2026, 9, 10), rent, cash, 25_000);
        b.post_as("October rent", d(2026, 10, 1), rent, cash, 25_000);
        b.post_as("Deposit", d(2026, 10, 5), cash, capital, 5_000);
        b.draft("Draft pay", d(2026, 10, 10), rent, cash, 7_000);
        // Thirty days before today exactly: not in the last 30 days.
        b.post_as("Edge payment", d(2026, 9, 15), rent, cash, 9_000);
        // An expense the owner paid: no cash out.
        b.post_as("Owner paid", d(2026, 10, 12), rent, capital, 4_000);
        let (_dir, books) = b.books();
        let names: Vec<&str> = biggest_outflows_of(&books)
            .iter()
            .map(|e| e.description.as_str())
            .collect();
        assert!(names.contains(&"October rent"), "{names:?}");
        for gone in [
            "Old rent",
            "Deposit",
            "Draft pay",
            "Edge payment",
            "Owner paid",
        ] {
            assert!(!names.contains(&gone), "{gone}");
        }
    }
}
