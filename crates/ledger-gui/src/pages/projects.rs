//! Projects: every class, with its facts (what it is, where it stands, who
//! it is for), and one project completely: its snapshot (revenue, direct
//! costs, contribution before overhead and its margin, to date or this
//! fiscal year, WB-statement-7), revenue and costs by month with the
//! running net, costs by category and by account, its entries, documents,
//! decisions and history (BS-statement-5). Every figure is ledger-core's (`project_figures`,
//! `project_to_date`, `project_entries`), the same the server's
//! `books.projects` and `books.project` return; this module only arranges
//! them, and never writes.

use crate::books::Books;
use crate::fmt;
use chrono::NaiveDate;
use ledger_core::kernel::Amount;
use ledger_core::money::neg;
use ledger_core::{ClassId, ProjectFacts, ProjectKind, ProjectStatus};
use rust_decimal::Decimal;

/// The list's filter, kept across navigation.
#[derive(Default)]
pub struct State {
    /// Only projects with this status (None: every one).
    pub status: Option<ProjectStatus>,
    /// A project's snapshot shows this fiscal year to date (BS-period-3's
    /// omitted dates), not to date.
    pub fiscal: bool,
    /// The project page's figures, kept against the load of the books they
    /// came from ([`State::figures`]).
    pub cache: std::cell::RefCell<Option<(Stamp, std::sync::Arc<PageFigures>)>>,
    /// The month of the by-month chart last pointed at.
    pub month: Option<(ClassId, usize)>,
}

/// What [`PageFigures`] were worked out from: these books, this load, this
/// day, this project and span.
#[derive(Clone, PartialEq, Eq)]
pub struct Stamp {
    data_dir: std::path::PathBuf,
    loaded_at: chrono::DateTime<chrono::Utc>,
    head: String,
    today: NaiveDate,
    id: ClassId,
    fiscal: bool,
}

impl State {
    /// [`page_figures`], worked out once per load of the books.
    pub fn figures(
        &self,
        b: &Books,
        id: ClassId,
        started_on: Option<NaiveDate>,
    ) -> std::sync::Arc<PageFigures> {
        let stamp = Stamp {
            data_dir: b.data_dir.clone(),
            loaded_at: b.loaded_at,
            head: b.head.clone(),
            today: b.today,
            id,
            fiscal: self.fiscal,
        };
        if let Some((was, figs)) = &*self.cache.borrow()
            && *was == stamp
        {
            return figs.clone();
        }
        let figs = std::sync::Arc::new(page_figures(b, id, started_on, self.fiscal));
        *self.cache.borrow_mut() = Some((stamp, figs.clone()));
        figs
    }
}

/// Direct costs by expense account, largest first, then by code.
pub fn costs_by_category(
    to_date: Option<&ledger_core::ProjectToDate>,
) -> Vec<&ledger_core::StatementLine> {
    let mut lines: Vec<&ledger_core::StatementLine> = to_date
        .map(|t| t.expenses_by_account.iter().collect())
        .unwrap_or_default();
    lines.sort_by(|x, y| y.amount.cmp(&x.amount).then_with(|| x.code.cmp(&y.code)));
    lines
}

/// Revenue then expense accounts as "By account" shows them: (code, name,
/// amount), spending negative.
pub fn account_lines(t: &ledger_core::ProjectToDate) -> Vec<(String, String, Decimal)> {
    let line = |l: &ledger_core::StatementLine, expense: bool| {
        let shown = if expense { neg(l.amount) } else { l.amount };
        (l.code.clone(), l.name.clone(), shown)
    };
    t.revenue_by_account
        .iter()
        .map(|l| line(l, false))
        .chain(t.expenses_by_account.iter().map(|l| line(l, true)))
        .collect()
}

/// Who decided, when, and what replaced it.
pub fn decided_by(d: &ledger_core::conventions::Decision) -> String {
    let mut by = format!(
        "{} · {}",
        d.new.decided_by.join(" and "),
        fmt::date(d.new.decided_on)
    );
    if let Some(n) = d.superseded_by {
        by.push_str(&format!(" · replaced by #{n}"));
    }
    by
}

/// One entry tagged to a project, as its page lists it.
pub struct EntryRow {
    pub id: u64,
    pub date: NaiveDate,
    pub description: String,
    pub draft: bool,
    pub kind: String,
    pub sub: String,
    /// The entry's tagged income less its tagged spending.
    pub amount: Decimal,
}

/// The entries of [`PageFigures::entries`], newest first.
pub fn entry_rows(b: &Books, entries: &[(u64, Decimal)]) -> Vec<EntryRow> {
    entries
        .iter()
        .filter_map(|(id, amount)| b.entry(*id).map(|e| (e, *amount)))
        .map(|(e, amount)| {
            let draft = e.status != ledger_core::EntryStatus::Posted;
            let kind = if draft {
                format!("{} · draft", e.origin)
            } else {
                e.origin.to_string()
            };
            let mut sub: Vec<String> = Vec::new();
            if e.amount != Some(amount.abs()) {
                sub.push(format!("of {}", fmt::dollars_or(e.amount)));
            }
            if !e.receipts.is_empty() {
                sub.push(fmt::count(e.receipts.len(), "receipt", "receipts"));
            }
            let accounts: Vec<String> = e.accounts.iter().map(|a| b.account_name(*a)).collect();
            sub.push(accounts.join(" → "));
            EntryRow {
                id: e.id,
                date: e.date,
                description: e.description.clone(),
                draft,
                kind,
                sub: sub.join(" · "),
                amount,
            }
        })
        .collect()
}

/// Under a project's entries.
pub const ENTRIES_NOTE: &str = "Project amount: the entry's tagged income less its tagged spending; a tagged balance-sheet line counts nothing.";
/// Under the by-month chart.
pub const MONTHS_NOTE: &str = "Net to date: every tagged line through each month's end, before overhead; above $0 it is in the black.";
/// Under costs by category, when one is below zero.
pub const NEGATIVE_COST_NOTE: &str =
    "Below zero: an account credited more than it cost (a reimbursement).";
/// The Documents card's words when nothing is linked.
pub const NO_DOCUMENTS: &str = "No documents linked to it (its contract, spec or pitch).";

/// One project on the list: its id, name, facts and net to date.
pub struct Listed {
    pub id: ClassId,
    pub name: String,
    pub facts: ProjectFacts,
    pub to_date: Option<ledger_core::ProjectToDate>,
}

/// Every project (every class), by name ignoring capitals, with its
/// figures to date through today.
pub fn listed(b: &Books) -> Vec<Listed> {
    let mut out: Vec<Listed> = b
        .ledger
        .list_classes()
        .into_iter()
        .map(|c| Listed {
            id: c.id,
            name: c.name.clone(),
            facts: b.ledger.project_facts(c.id).unwrap_or_default(),
            to_date: ledger_core::project_to_date(&b.ledger, c.id, b.today).ok(),
        })
        .collect();
    out.sort_by_key(|a| (a.name.to_lowercase(), a.id));
    out
}

/// A kind in words, or that it isn't recorded.
pub fn kind_words(k: Option<ProjectKind>) -> &'static str {
    k.map_or("Kind not recorded", ProjectKind::words)
}

/// The list's sentence: how many in each status, and the net across them.
pub fn summary(rows: &[Listed]) -> String {
    if rows.is_empty() {
        return "No projects yet.".into();
    }
    let parts: Vec<String> = ProjectStatus::ALL
        .into_iter()
        .filter_map(|s| {
            let n = rows.iter().filter(|r| r.facts.status == s).count();
            (n > 0).then(|| format!("{n} {}", s.key()))
        })
        .collect();
    let net: Option<Decimal> = rows
        .iter()
        .map(|r| r.to_date.as_ref().map(|t| t.net()))
        .try_fold(Decimal::ZERO, |t, n| Amount::checked_add(t, n?));
    let counts = if parts.len() == 1 && rows.len() > 1 {
        format!(
            "{}, all {}",
            fmt::count(rows.len(), "project", "projects"),
            rows[0].facts.status.key()
        )
    } else if rows.len() == 1 {
        format!("1 project, {}", rows[0].facts.status.key())
    } else {
        format!(
            "{}: {}",
            fmt::count(rows.len(), "project", "projects"),
            parts.join(", ")
        )
    };
    format!(
        "{counts}. Net to date across them: {}.",
        fmt::dollars_or(net)
    )
}

/// The journal events naming a project: its class and project records,
/// links of files to it, and decisions naming it (indexes into
/// [`Books::journal`], oldest first).
pub fn project_events(b: &Books, id: ClassId) -> Vec<usize> {
    let id64 = u64::from(id);
    let u = |v: &serde_json::Value, k: &str| v.get(k).and_then(|x| x.as_u64());
    b.journal
        .iter()
        .enumerate()
        .filter(|(_, line)| {
            let p = &line.payload;
            match line.line_type.as_str() {
                "class.added" | "project.set" => u(p, "id") == Some(id64),
                "attachment.linked" | "attachment.unlinked" => {
                    p.get("subject")
                        .and_then(|s| s.get("kind"))
                        .and_then(|k| k.as_str())
                        == Some("project")
                        && p.get("subject").and_then(|s| u(s, "id")) == Some(id64)
                }
                "decision.recorded" => p
                    .get("projects")
                    .and_then(|v| v.as_array())
                    .is_some_and(|a| a.iter().any(|x| x.as_u64() == Some(id64))),
                _ => false,
            }
        })
        .map(|(i, _)| i)
        .collect()
}

/// Where a project stands on its contribution before overhead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// Contribution above zero.
    Black,
    /// Contribution below zero.
    Red,
    /// Lines tagged, netting to zero (a cost and its reversal too).
    Even,
    /// No revenue or expense line tagged (in the span shown).
    Nothing,
}

impl Standing {
    /// From a contribution, and whether any posted revenue or expense
    /// line is tagged at all (counted lines, not accounts left with a
    /// balance: a reversed cost is tagged and breaks even).
    pub fn of(contribution: Decimal, any: bool) -> Self {
        if contribution > Decimal::ZERO {
            Standing::Black
        } else if contribution < Decimal::ZERO {
            Standing::Red
        } else if any {
            Standing::Even
        } else {
            Standing::Nothing
        }
    }

    /// Its words on a pill.
    pub fn words(self) -> &'static str {
        match self {
            Standing::Black => "In the black",
            Standing::Red => "In the red",
            Standing::Even => "Break-even",
            Standing::Nothing => "Nothing tagged yet",
        }
    }
}

/// What a snapshot shows, all ledger-core's: to date
/// (`project_to_date`) or for a period (`project_figures`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snap {
    /// Tagged revenue.
    pub revenue: Decimal,
    /// Tagged expenses: its direct costs.
    pub expenses: Decimal,
    /// Revenue less direct costs: its contribution before overhead.
    pub contribution: Decimal,
    /// Contribution as a percent of revenue (none without revenue).
    pub margin_pct: Option<Decimal>,
    /// Where it stands.
    pub standing: Standing,
}

impl Snap {
    /// To date.
    pub fn to_date(t: &ledger_core::ProjectToDate) -> Self {
        let any = t.any_tagged();
        Snap {
            revenue: t.revenue,
            expenses: t.expenses,
            contribution: t.net(),
            margin_pct: t.margin_pct(),
            standing: Standing::of(t.net(), any),
        }
    }

    /// For the figures' period.
    pub fn period(f: &ledger_core::ProjectFigures) -> Self {
        let pl = &f.period;
        let any = f.period_lines > 0;
        Snap {
            revenue: pl.total_revenue,
            expenses: pl.total_expenses,
            contribution: pl.net_income(),
            margin_pct: f.period_margin_pct(),
            standing: Standing::of(pl.net_income(), any),
        }
    }
}

/// The note on contribution: what it counts and what it leaves out.
pub const CONTRIBUTION_NOTE: &str = "Revenue less this project's direct costs: every expense line tagged to it, fixed and variable alike (what management accounting calls a segment margin, not a variable-cost contribution margin). Company overhead that isn't tagged to a project (rent, software, insurance, the owner's time) isn't counted, so a project in the black can still leave the company in the red. A management-accounting view (WB-statement-7), not a GAAP figure.";

/// The most months the by-month chart shows: the latest.
pub const CHART_MONTHS: usize = 24;

/// The months the by-month chart spans: from the month the project
/// started, or of its first posted tagged entry if earlier, through
/// today, the last [`CHART_MONTHS`] at most. None with neither date.
pub fn chart_span(
    today: NaiveDate,
    started_on: Option<NaiveDate>,
    first_entry: Option<NaiveDate>,
) -> Option<(NaiveDate, NaiveDate)> {
    let from = match (started_on, first_entry) {
        (Some(s), Some(e)) => s.min(e),
        (s, e) => s.or(e)?,
    };
    let start = ledger_core::analysis::interval_start(
        from.min(today),
        ledger_core::analysis::Interval::Month,
    );
    Some(Books::last_months((start, today), CHART_MONTHS as u32))
}

/// A project page's figures, all ledger-core's, worked out once per load
/// of the books (and the fiscal year's once it is asked for), not every
/// frame: a hovered chart repaints continuously.
#[derive(Clone)]
pub struct PageFigures {
    /// Through today (`project_to_date`).
    pub to_date: Option<ledger_core::ProjectToDate>,
    /// Every entry tagged to it (`project_entries`).
    pub entries: Vec<(u64, Decimal)>,
    /// The by-month chart's span ([`chart_span`]) and figures, when
    /// anything tagged is posted.
    pub months: Option<((NaiveDate, NaiveDate), ledger_core::ProjectFigures)>,
    /// The fiscal year to date (BS-period-3's omitted dates, as `books.project`),
    /// only when the snapshot shows it.
    pub year: Option<ledger_core::ProjectFigures>,
}

/// [`PageFigures`], worked out.
pub fn page_figures(
    b: &Books,
    id: ClassId,
    started_on: Option<NaiveDate>,
    fiscal: bool,
) -> PageFigures {
    let to_date = ledger_core::project_to_date(&b.ledger, id, b.today).ok();
    let entries = ledger_core::project_entries(&b.ledger, id);
    let first = entries
        .iter()
        .filter_map(|(e, _)| b.ledger.get_entry(*e))
        .filter(|e| e.status() == ledger_core::EntryStatus::Posted)
        .map(|e| e.date())
        .min();
    // Nothing posted yet: no bars to draw, however long ago it started.
    let months = chart_span(b.today, started_on, first)
        .filter(|_| first.is_some())
        .and_then(|(s, e)| {
            let fig = ledger_core::project_figures(&b.ledger, id, s, e).ok()?;
            Some(((s, e), fig))
        });
    let year = fiscal
        .then(|| b.periods().statement(None, None).ok())
        .flatten()
        .and_then(|(s, e)| ledger_core::project_figures(&b.ledger, id, s, e).ok());
    PageFigures {
        to_date,
        entries,
        months,
        year,
    }
}
