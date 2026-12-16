//! Rules set by law that change over time, and how far wanderbooks knows
//! them.
//!
//! The engine has no clock, so it never decides on its own that a rule is
//! out of date. Instead each dated rule says which years it is known for
//! and when it is due for review; callers that know today's date (the MCP
//! server, the viewer) ask [`stale_rules`] and surface what is due.
//!
//! ```text
//! GOAL: never apply a legal amount for a year it isn't known for, and say
//!       so before anyone needs it.
//! SOURCE: DECISION (owner, 2026-10-13): when what wanderbooks knows is
//!         stale, research it or ask the owner or CPA, and update the rule
//!         for everyone (a pull request, or at least an issue, on
//!         github.com/swaits/wanderbooks).
//! INVARIANTS:
//!   1. NEVER returns a rule's value for a year past `known_through`.
//!   2. MUST report a rule as stale from its review date on.
//! ```
//!
//! To update a rule: vendor the new official text beside the old in its
//! `source` file (docs/spec/README.md, "Vendoring rules"), extend the
//! rule's table and `known_through`, move `review_after` to when the next
//! change is expected, and say so in the commit.

use chrono::NaiveDate;

/// A rule set by law whose value changes over time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DatedRule {
    /// Plain name, e.g. "1099 reporting threshold".
    pub name: &'static str,
    /// Its bookspec rule id, e.g. "BS-1099-1" (indexed in docs/spec/rules.md;
    /// wanderbooks' claim is in docs/spec/claims/1099.md).
    pub catalog: &'static str,
    /// The vendored official text it comes from (a path in this repo,
    /// for the people who update the rule).
    pub source: &'static str,
    /// The authority itself, as an agent or a human can find it: the
    /// statute or publication, with its official address. What every
    /// agent-facing text names, never the repo's copy.
    pub authority: &'static str,
    /// The last year wanderbooks knows the rule for.
    pub known_through: i32,
    /// When to look again, as (year, month, day): the day the next value
    /// is expected to be published or to take effect.
    pub review: (i32, u32, u32),
    /// Why that date, and where the next value will come from.
    pub review_why: &'static str,
}

impl DatedRule {
    /// The review date.
    pub fn review_after(&self) -> NaiveDate {
        let (y, m, d) = self.review;
        NaiveDate::from_ymd_opt(y, m, d).expect("rule review dates are valid")
    }

    /// Whether the rule is due for review on `today`.
    pub fn is_stale(&self, today: NaiveDate) -> bool {
        today >= self.review_after()
    }
}

/// The 1099-NEC / 1099-MISC reporting threshold (BS-1099-1): $600 for
/// payments through 2025, $2,000 in 2026, $2,100 in 2027, then indexed
/// for inflation (each year's figure is added when the IRS publishes it).
pub const THRESHOLD_1099: DatedRule = DatedRule {
    name: "1099 reporting threshold",
    catalog: "BS-1099-1",
    source: "docs/spec/sources/irs-1099-thresholds.md",
    authority: "26 U.S.C. §6041(a) and (h), the IRS's yearly inflation-adjustment revenue procedure (2027: Rev. Proc. 2026-35 §3.52, https://www.irs.gov/pub/irs-drop/rp-26-35.pdf) and the Instructions for Forms 1099-MISC and 1099-NEC (https://www.irs.gov/instructions/i1099mec)",
    known_through: 2027,
    review: (2027, 11, 1),
    review_why: "26 U.S.C. §6041(h) indexes the threshold for calendar years after 2026, \
                 rounded to the nearest $100; the IRS publishes each year's inflation \
                 adjustments late in the year before (CONVENTION: the usual timing, not a \
                 cited date), so look for the 2028 figure from November 2027.",
};

/// Every dated rule the engine applies.
pub const DATED_RULES: &[DatedRule] = &[THRESHOLD_1099];

/// The dated rules due for review on `today`.
pub fn stale_rules(today: NaiveDate) -> Vec<&'static DatedRule> {
    DATED_RULES.iter().filter(|r| r.is_stale(today)).collect()
}
