//! Fixed assets: the register (everything the company owns as a fixed
//! asset, reconciled to the books) and one asset completely (its label,
//! its schedule month by month, the entries and documents behind it).
//! Every number comes from `ledger-core` (`fixed_asset_register`,
//! `depreciation_schedule`, `Asset::basis_figures`), what is posted too
//! (`Ledger::accumulated_posted`, its runs). Book value is what the books
//! carry (cost less the depreciation posted), never the schedule's figure,
//! which sits beside it as "scheduled" (BS-asset-3). Book value and the federal
//! tax figures sit side by side and are never confused: book cost is what
//! was paid or, for a member's contribution, its fair market value; the
//! §723 basis, the depreciable basis and the §704(c) built-in gain follow
//! the basis rule (BS-asset-4).

use super::icon;
use crate::books::Books;
use crate::fmt;
use chrono::{Datelike, NaiveDate};
use ledger_core::money::{neg, sub_in_range};
use ledger_core::{
    Asset, AssetId, AssetRegister, AssetRegisterRow, AssetStatus, BasisRule, Sec704cMethod,
};
use rust_decimal::Decimal;

/// Something the register says about the books.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    /// A problem (warning colors) or just so (muted).
    pub problem: bool,
    pub text: String,
}

/// What the register says about the books on its date: depreciation not
/// yet posted, cost the register doesn't account for, or that they agree.
///
/// ```text
/// GOAL: the register and the general ledger agree, and when they don't,
///       say how and who fixes it.
/// SOURCE: ledger_core::fixed_asset_register (unposted_depreciation,
///         unregistered_cost); Books::depreciation_due (a month's
///         depreciation is due when the month ends).
/// INVARIANTS:
///   1. unposted_depreciation() > 0: a problem naming the amount due
///      through the last finished month (when any) and asking the
///      bookkeeper to run depreciation; the rest of it (the month under
///      way) a muted note that it posts when the month ends.
///   2. unposted_depreciation() < 0, unregistered_cost() != 0: a problem
///      each, with the exact amount.
///   3. Both zero: one note that the register agrees with the books.
///   4. unattributed_accumulated() != 0: a problem (accumulated
///      depreciation no asset's runs account for), with the exact amount.
///   5. missing_basis > 0: a problem, last, from [`missing_tax_notice`].
/// ```
pub fn notices(b: &Books, r: &AssetRegister) -> Vec<Notice> {
    let mut out = Vec::new();
    let unposted = r.unposted_depreciation();
    if unposted > Decimal::ZERO {
        let due = match b.depreciation_due(r.as_of) {
            Ok(due) => due,
            Err(e) => {
                out.push(Notice {
                    problem: true,
                    text: format!("Depreciation due can't be computed: {e}."),
                });
                return out;
            }
        };
        let due_amount = due.amount.clamp(Decimal::ZERO, unposted);
        if due_amount > Decimal::ZERO {
            out.push(Notice {
                problem: true,
                text: format!(
                    "Depreciation not yet posted through {}: {} — ask your assistant to run depreciation{}.",
                    fmt::date(due.through),
                    fmt::dollars(due_amount),
                    if due.periods.is_empty() {
                        String::new()
                    } else {
                        format!(" for {}", due.periods.join(", "))
                    }
                ),
            });
        }
        let accruing = sub_in_range(unposted, due_amount);
        if accruing > Decimal::ZERO {
            out.push(Notice {
                problem: false,
                text: format!(
                    "{} more accrues in {} through {}; it's posted when the month ends.",
                    fmt::dollars(accruing),
                    r.as_of.format("%B"),
                    fmt::date(r.as_of)
                ),
            });
        }
    } else if unposted < Decimal::ZERO {
        out.push(Notice {
            problem: true,
            text: format!(
                "The books carry {} more accumulated depreciation than the schedules through {} — ask your assistant to check the depreciation entries.",
                fmt::dollars(neg(unposted)),
                fmt::date(r.as_of)
            ),
        });
    }
    let unregistered = r.unregistered_cost();
    if unregistered > Decimal::ZERO {
        out.push(Notice {
            problem: true,
            text: format!(
                "{} in the asset cost accounts isn't in the register — ask your assistant to register it.",
                fmt::dollars(unregistered)
            ),
        });
    } else if unregistered < Decimal::ZERO {
        out.push(Notice {
            problem: true,
            text: format!(
                "{} of registered cost isn't in the books' asset cost accounts — ask your assistant to check the purchase entries.",
                fmt::dollars(neg(unregistered))
            ),
        });
    }
    let unattributed = r.unattributed_accumulated();
    if !unattributed.is_zero() {
        out.push(Notice {
            problem: true,
            text: format!(
                "{} of accumulated depreciation in the books isn't from any asset's depreciation runs — ask your assistant to find the entries behind it.",
                fmt::dollars(unattributed)
            ),
        });
    }
    if unposted.is_zero() && unregistered.is_zero() && unattributed.is_zero() {
        out.push(Notice {
            problem: false,
            text: format!(
                "{} The register agrees with the books: cost and accumulated depreciation match the general ledger to the cent.",
                icon::CHECK
            ),
        });
    }
    if let Some(text) = missing_tax_notice(r.missing_basis) {
        out.push(Notice {
            problem: true,
            text,
        });
    }
    out
}

/// "Tax basis not recorded for 2 assets — ask your assistant to record it", or `None` when every asset held has one.
pub fn missing_tax_notice(missing: usize) -> Option<String> {
    (missing > 0).then(|| {
        format!(
            "Tax basis not recorded for {} — ask your assistant to record {}: bought by the company, contributed by a member from business use, or contributed from personal use.",
            fmt::count(missing, "asset", "assets"),
            if missing == 1 { "it" } else { "each" }
        )
    })
}

/// A basis rule for a sentence: "purchase", "carryover", "personal-use
/// conversion".
pub fn rule_words(r: BasisRule) -> &'static str {
    match r {
        BasisRule::Purchase => "purchase",
        BasisRule::Carryover723 => "carryover",
        BasisRule::PersonalUseConversion => "personal-use conversion",
    }
}

/// What a rule means, in plain words, with the law it comes from.
pub fn rule_explained(r: BasisRule) -> &'static str {
    match r {
        BasisRule::Purchase => {
            "Bought by the company: its tax basis is what it paid (IRC §1012(a))."
        }
        BasisRule::Carryover723 => {
            "Contributed by a member from business use: the company's basis is the member's adjusted basis — cost plus improvements, less depreciation allowed or allowable (IRC §723, §1016(a)) — and tax depreciation starts from it."
        }
        BasisRule::PersonalUseConversion => {
            "Contributed by a member from personal use: the company's basis is the member's adjusted basis (IRC §723); tax depreciation starts from the lesser of its fair market value and that basis (Treas. Reg. §1.168(i)-4(b))."
        }
    }
}

/// Book value against the tax figures, in one sentence, for an asset
/// under `rule` (or none recorded).
pub fn book_vs_tax(rule: Option<BasisRule>) -> &'static str {
    match rule {
        Some(BasisRule::Purchase) => {
            "Book cost and tax basis are both what the company paid; tax depreciation starts from the tax basis — the CPA's."
        }
        Some(BasisRule::Carryover723 | BasisRule::PersonalUseConversion) => {
            "Book cost is the fair market value at contribution, and book value that cost less the depreciation posted; the tax figures are at contribution, and tax depreciation starts from the depreciable basis — the CPA's."
        }
        None => {
            "No tax basis is recorded: book value is cost less the depreciation posted; the tax figures follow once the basis is recorded."
        }
    }
}

/// An asset's basis facts and tax figures as the viewer shows them: every
/// figure is ledger-core's (`Asset::basis_figures`), never re-derived.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaxFacts {
    /// The rule, if recorded.
    pub rule: Option<BasisRule>,
    /// The contributing member's adjusted basis (a contribution only).
    pub contributor_adjusted_basis: Option<Decimal>,
    /// The value at contribution (a contribution only).
    pub fmv_at_contribution: Option<Decimal>,
    /// Whether that value was recorded (false: read as the book cost).
    pub fmv_recorded: bool,
    /// The §723 basis (a contribution only).
    pub tax_basis_723: Option<Decimal>,
    /// The depreciable tax basis, if recorded.
    pub depreciable_basis: Option<Decimal>,
    /// Built-in gain (+) or loss (−) at contribution, if any.
    pub built_in_gain_704c: Option<Decimal>,
    /// The §704(c) method, if chosen.
    pub sec704c_method: Option<Sec704cMethod>,
}

impl TaxFacts {
    /// An asset's.
    pub fn of(a: &Asset) -> Self {
        let f = a.basis_figures().ok().flatten();
        TaxFacts {
            rule: a.basis.as_ref().map(|b| b.rule),
            contributor_adjusted_basis: a.basis.as_ref().and_then(|b| b.contributor_adjusted_basis),
            fmv_at_contribution: a.fmv_at_contribution(),
            fmv_recorded: a.fmv_is_recorded(),
            tax_basis_723: f.and_then(|f| f.tax_basis_723),
            depreciable_basis: f.map(|f| f.depreciable_basis),
            built_in_gain_704c: f.and_then(|f| f.built_in_gain_704c),
            sec704c_method: a.basis.as_ref().and_then(|b| b.sec704c_method),
        }
    }

    /// A register row's.
    pub fn of_row(x: &AssetRegisterRow) -> Self {
        TaxFacts {
            rule: x.basis_rule,
            contributor_adjusted_basis: x.contributor_adjusted_basis,
            fmv_at_contribution: x.fmv_at_contribution,
            fmv_recorded: x.fmv_recorded,
            tax_basis_723: x.tax_basis_723,
            depreciable_basis: x.depreciable_basis,
            built_in_gain_704c: x.built_in_gain_704c,
            sec704c_method: x.sec704c_method,
        }
    }

    /// "Carryover · §723 basis $900.00", or "Tax basis not recorded": the
    /// line under an asset in the register.
    pub fn summary(&self) -> String {
        match self.rule {
            None => "Tax basis not recorded".into(),
            Some(r) => {
                let mut s = ledger_import::asset_register::rule_label(r).to_string();
                if let Some(b) = self.tax_basis_723 {
                    s.push_str(&format!(" · §723 basis {}", fmt::dollars(b)));
                }
                s
            }
        }
    }

    /// Everything, with the rule's citation, for a tooltip: "Depreciable
    /// basis $900.00: Carryover (IRC §723); §723 basis $1,000.00; value at
    /// contribution $1,100.00; built-in gain $100.00." or "Tax basis not
    /// recorded."
    pub fn detail(&self) -> String {
        let (Some(r), Some(t)) = (self.rule, self.depreciable_basis) else {
            return "Tax basis not recorded.".into();
        };
        let mut s = format!(
            "Depreciable basis {}: {}",
            fmt::dollars(t),
            ledger_import::asset_register::rule_cited(r)
        );
        if let Some(b) = self.tax_basis_723 {
            s.push_str(&format!("; §723 basis {}", fmt::dollars(b)));
        }
        if let Some(v) = self.fmv_at_contribution {
            s.push_str(&format!("; value at contribution {}", fmt::dollars(v)));
            if !self.fmv_recorded {
                s.push_str(" (the book cost: not recorded)");
            }
        }
        if let Some(g) = self.built_in_gain_704c {
            let (label, amount) = gain_or_loss(g);
            s.push_str(&format!(
                "; {} {}",
                label.to_lowercase(),
                fmt::dollars(amount)
            ));
        }
        if let Some(m) = self.sec704c_method {
            s.push_str(&format!(
                "; §704(c) method {}",
                ledger_import::asset_register::method_cited(m)
            ));
        }
        s.push('.');
        s
    }
}

/// "Built-in gain" or "Built-in loss", and the amount as a positive
/// figure, for a built-in gain (+) or loss (−).
pub fn gain_or_loss(g: Decimal) -> (&'static str, Decimal) {
    if g < Decimal::ZERO {
        ("Built-in loss", neg(g))
    } else {
        ("Built-in gain", g)
    }
}

/// The status column: "Active", or "Disposed Mar 3, 2026 for $400.00".
pub fn status_text(disposed: Option<(NaiveDate, Decimal)>) -> String {
    match disposed {
        None => "Active".into(),
        Some((d, proceeds)) => format!("Disposed {} for {}", fmt::date(d), fmt::dollars(proceeds)),
    }
}

/// How one month of an asset's schedule stands in the books.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MonthStatus {
    /// Posted, by this entry.
    Posted(ledger_core::EntryId),
    /// The month has ended, nothing is posted for it, and a run for it
    /// would post something.
    Due,
    /// The month has ended with no run of its own, and nothing is due for
    /// it: a later run caught it up, its run was reversed after it ended
    /// (the reversal's month catches it up), it rounds to nothing, or the
    /// asset's disposal took it.
    Covered,
    /// The month under way.
    ThisMonth,
    /// A month still to come.
    Scheduled,
}

/// Each month of the asset's full schedule (to the end of its life, or
/// its disposal) with how it stands on `today`.
///
/// ```text
/// INVARIANTS:
///   1. The lines are ledger_core::depreciation_schedule(asset, the end of
///      time), unchanged and in order: for a disposed asset, through its
///      disposal day.
///   2. A month with a run in effect (asset.depreciation_posted, not
///      reversed) is Posted(its entry); otherwise, once it has ended, Due
///      when a run for it would post something (ledger_core::run_amount,
///      over what the books carry, every run and reversal in its own
///      month) and Covered when not (a later run caught it up, its run was
///      reversed after it ended, or it rounds to nothing); ThisMonth when
///      today is in it, Scheduled after. A disposed asset's months are
///      never Due: its disposal took the schedule through its day.
///   3. A schedule the books can't compute (an asset an earlier version
///      took) is refused, never a panic: the page says why.
/// ```
pub fn schedule(
    b: &Books,
    id: AssetId,
) -> Result<Vec<(ledger_core::ScheduleLine, MonthStatus)>, ledger_core::LedgerError> {
    let Some(a) = b.ledger.get_asset(id) else {
        return Ok(Vec::new());
    };
    let trail = b.asset_trail(id);
    let this_month = b.today.format("%Y-%m").to_string();
    // What a run would post for each month ended before this one, in one
    // pass (a long life has many).
    let ended = b
        .today
        .with_day(1)
        .and_then(|d| d.pred_opt())
        .map_or((i32::MIN, 1), |d| (d.year(), d.month()));
    let disposed = matches!(a.status, AssetStatus::Disposed { .. });
    let due: std::collections::HashMap<(i32, u32), Decimal> = if disposed {
        Default::default()
    } else {
        ledger_core::run_amounts(a, ended, &trail.effects)?
            .into_iter()
            .map(|(y, m, r)| ((y, m), r.amount))
            .collect()
    };
    Ok(ledger_core::depreciation_schedule(a, NaiveDate::MAX)?
        .into_iter()
        .map(|l| {
            let st = match trail.depreciation.get(&l.period) {
                Some((e, _)) => MonthStatus::Posted(*e),
                None if disposed => MonthStatus::Covered,
                None if l.period < this_month => {
                    let owed = crate::books::period_month(&l.period)
                        .and_then(|ym| due.get(&ym).copied())
                        .unwrap_or(l.amount);
                    if owed.is_zero() {
                        MonthStatus::Covered
                    } else {
                        MonthStatus::Due
                    }
                }
                None if l.period == this_month => MonthStatus::ThisMonth,
                None => MonthStatus::Scheduled,
            };
            (l, st)
        })
        .collect())
}

/// Depreciation for finished months that the books don't carry yet: what
/// a run of the last month before today's would post
/// (ledger_core::run_amounts), every skipped or reversed month caught up.
/// Zero for a disposed asset (its disposal took the schedule through its
/// day) or one with nothing due.
pub fn unposted(b: &Books, id: AssetId) -> Result<Decimal, ledger_core::LedgerError> {
    let Some(a) = b
        .ledger
        .get_asset(id)
        .filter(|a| a.status == AssetStatus::Active)
    else {
        return Ok(Decimal::ZERO);
    };
    let ended = b
        .today
        .with_day(1)
        .and_then(|d| d.pred_opt())
        .map_or((i32::MIN, 1), |d| (d.year(), d.month()));
    Ok(
        ledger_core::run_amounts(a, ended, &b.asset_trail(id).effects)?
            .last()
            .map_or(Decimal::ZERO, |(_, _, r)| r.amount),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Build, cents, d, today};
    use ledger_core::{Currency, Money, NewAsset};

    /// Two assets bought 2026-01-01 for $1,200.00 over 12 months and
    /// $2,400.00 over 24 (both $100.00 a month), no depreciation posted.
    fn two_assets(tag: &str) -> (crate::test_support::TempDir, Books, Vec<AssetId>) {
        let mut b = Build::new(tag);
        let mut add =
            |code: &str, name: &str, ty| b.s.add_account(code, name, ty, None, false).unwrap();
        let equipment = add("1500", "Equipment", ledger_core::AccountType::Asset);
        let accum = add(
            "1510",
            "Accumulated Depreciation",
            ledger_core::AccountType::Asset,
        );
        let depreciation = add("6100", "Depreciation", ledger_core::AccountType::Expense);
        let (cash, capital) = (b.cash, b.capital);
        b.post(d(2026, 1, 1), cash, capital, 1_000_000);
        b.post(d(2026, 1, 1), equipment, cash, 360_000);
        let ids = [(120_000, 12), (240_000, 24)]
            .into_iter()
            .map(|(cost, months)| {
                b.s.register_asset(NewAsset {
                    description: format!("Thing {months}"),
                    in_service_date: d(2026, 1, 1),
                    cost: Money::new(cents(cost), Currency::USD),
                    salvage_value: Money::new(Decimal::ZERO, Currency::USD),
                    useful_life_months: months,
                    cost_account: equipment,
                    accum_depr_account: accum,
                    expense_account: depreciation,
                })
                .unwrap()
            })
            .collect();
        let (dir, books) = b.books();
        (dir, books, ids)
    }

    #[test]
    fn the_register_reconciles_to_the_books_on_its_date() {
        let (_dir, books, _) = two_assets("register");
        let on = |as_of| {
            let r = books.asset_register(as_of).unwrap();
            let due = books.depreciation_due(r.as_of).unwrap().amount;
            (r, due)
        };
        // Due through September: a problem.
        let (r, due) = on(today());
        assert_eq!(r.total_cost, cents(360_000));
        assert!(r.unposted_depreciation() > Decimal::ZERO);
        assert!(due > Decimal::ZERO);
        // January 15th: nothing due through December, half a month accruing.
        let (r, due) = on(d(2026, 1, 15));
        assert!(r.unposted_depreciation() > Decimal::ZERO);
        assert!(due <= Decimal::ZERO);
        // Before the purchase: nothing to post, the books agree.
        let (r, _) = on(d(2025, 12, 31));
        assert_eq!(r.unposted_depreciation(), Decimal::ZERO);
    }

    #[test]
    fn an_assets_page_shows_its_own_book_value() {
        for i in 0..2 {
            let (_dir, books, ids) = two_assets(&format!("asset-page-{i}"));
            let a = books.ledger.get_asset(ids[i]).unwrap().clone();
            let scheduled = ledger_core::accumulated_scheduled_through(&a, today()).unwrap();
            assert!(scheduled > Decimal::ZERO, "the schedule has run ahead");
            let register = books.asset_register(today()).unwrap();
            let row = register.rows.iter().find(|r| r.asset_id == ids[i]).unwrap();
            assert_eq!(row.book_value, a.cost.amount, "asset {i}");
            assert_eq!(row.accumulated_scheduled, scheduled, "asset {i}");
        }
    }
}
