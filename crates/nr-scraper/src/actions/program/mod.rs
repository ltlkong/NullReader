//! Action programs: steps in the request action vocabulary, run on a page matching the program's
//! `on`, and the program's runner ([`run`]); `choose`: the option a `select` of the country means.

pub(crate) mod choose;

use nr_shared::model::{Action, Country, Failure, FailureReason, Seeded, Verb};
use regex::Regex;
use serde::{Deserialize, Serialize};
use tokio::time::Instant;

use crate::actions::page::Page;
use crate::actions::pace::Strokes;
use crate::actions::run::{Place, Ran, Runs, Sight, action};

/// What a step writes for the country it is for.
pub const COUNTRY: &str = "{country}";

/// A program as written.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Program {
    /// Unique across the sets.
    pub id: String,
    /// When it applies.
    pub on: On,
    /// What it does, in order, in the vocabulary a request's actions use.
    pub steps: Vec<Action>,
}

/// When a program applies.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct On {
    /// The kind of check the judge said the page is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<String>,
    /// The vendor the judge said the page came through.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vendor: Option<String>,
    /// A pattern (a regular expression) the page's address matches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
    /// A CSS selector some element of the page matches now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub present: Option<String>,
}

/// What the judge said of a page, and where it is: what a program is matched against.
#[derive(Debug, Clone, Copy, Default)]
pub struct Seen<'a> {
    /// The judgement's kind of check, if it names one.
    pub check: Option<&'a str>,
    /// The judgement's vendor, if it names one.
    pub vendor: Option<&'a str>,
    /// Where the page draws its kind of check (a CSS selector).
    pub drawn_in: Option<&'a str>,
    /// The page's address now.
    pub url: &'a str,
}

/// A program checked and ready to match.
#[derive(Debug)]
pub(crate) struct Ready {
    pub program: Program,
    site: Option<Regex>,
    verbs: Vec<Verb>,
    /// Whether its steps write `{country}`.
    country: bool,
}

impl Ready {
    fn new(program: Program) -> Result<Ready, String> {
        let on = &program.on;
        if on.check.is_none() && on.vendor.is_none() && on.site.is_none() {
            return Err("its `on` names no check, vendor or site".into());
        }
        if let Some(present) = on.present.as_deref() {
            // Read by the page's own engine as it runs (`run::present`): one it reads as no
            // selector does not fit the page.
            if present.trim().is_empty() {
                return Err("its `on.present` is empty".into());
            }
        }
        let site = on
            .site
            .as_deref()
            .map(Regex::new)
            .transpose()
            .map_err(|e| format!("its `on.site` is no pattern: {e}"))?;
        Action::check_seeded(&program.steps, Seeded::Program)?;
        let country = program.steps.iter().any(|s| writes(s, COUNTRY));
        Ok(Ready {
            verbs: Verb::of(&program.steps),
            site,
            country,
            program,
        })
    }

    /// Whether it is on what was seen, and can be run by a page that runs `can`.
    fn matches(&self, seen: &Seen<'_>, can: &[Verb]) -> bool {
        let on = &self.program.on;
        on.check.as_deref().is_none_or(|c| seen.check == Some(c))
            && on.vendor.as_deref().is_none_or(|v| seen.vendor == Some(v))
            && self.site.as_ref().is_none_or(|s| s.is_match(seen.url))
            && self.verbs.iter().all(|v| can.contains(v))
    }

    /// Its steps, `{country}` written as `country` (as nothing for none).
    pub(crate) fn steps(&self, country: Option<Country>) -> Vec<Action> {
        let country = country.as_ref().map_or("", Country::as_str);
        if self.country {
            self.program
                .steps
                .iter()
                .map(|s| filled(s, country))
                .collect()
        } else {
            self.program.steps.clone()
        }
    }
}

/// Whether a step's text writes `what`.
fn writes(step: &Action, what: &str) -> bool {
    match step {
        Action::WaitFor { selector, .. } | Action::Click { selector, .. } => {
            selector.contains(what)
        }
        Action::Type { selector, text, .. } => selector.contains(what) || text.contains(what),
        Action::Select {
            selector, value, ..
        } => selector.contains(what) || value.contains(what),
        Action::Visit { url } => url.contains(what),
        Action::Press { key } => key.contains(what),
        Action::Wait { .. }
        | Action::Scroll { .. }
        | Action::Move { .. }
        | Action::Reload {}
        | Action::Capture { .. }
        // Refused in a program's steps (`Action::check_seeded`).
        | Action::Loop { .. }
        | Action::Judge {} => false,
    }
}

fn filled(step: &Action, country: &str) -> Action {
    let fill = |s: &String| s.replace(COUNTRY, country);
    match step {
        Action::WaitFor {
            selector,
            timeout_ms,
            optional,
        } => Action::WaitFor {
            selector: fill(selector),
            timeout_ms: *timeout_ms,
            optional: *optional,
        },
        Action::Click { selector, optional } => Action::Click {
            selector: fill(selector),
            optional: *optional,
        },
        Action::Type {
            selector,
            text,
            optional,
        } => Action::Type {
            selector: fill(selector),
            text: fill(text),
            optional: *optional,
        },
        Action::Select {
            selector,
            value,
            optional,
        } => Action::Select {
            selector: fill(selector),
            value: match value.as_str() {
                COUNTRY => value.clone(),
                _ => fill(value),
            },
            optional: *optional,
        },
        Action::Visit { url } => Action::Visit { url: fill(url) },
        Action::Press { key } => Action::Press { key: fill(key) },
        other => other.clone(),
    }
}

/// The action programs' seed checked: its programs, in their order, and the hand's strokes.
#[derive(Debug, Default)]
pub struct Set {
    pub(crate) programs: Vec<Ready>,
    strokes: Strokes,
}

impl Set {
    /// The `programs`, checked, and the hand's `strokes`.
    ///
    /// # Errors
    /// A message naming the first program that does not check, or saying why the strokes do not.
    pub fn new(programs: Vec<Program>, strokes: Strokes) -> Result<Set, String> {
        strokes.check()?;
        let mut ready: Vec<Ready> = Vec::with_capacity(programs.len());
        for program in programs {
            if ready.iter().any(|r| r.program.id == program.id) {
                return Err(format!("program {:?} is written twice", program.id));
            }
            let id = program.id.clone();
            ready.push(Ready::new(program).map_err(|why| format!("program {id:?}: {why}"))?);
        }
        Ok(Set {
            programs: ready,
            strokes,
        })
    }

    /// The hand's strokes over a page whose check measures it ([`crate::actions::pace::strokes`]).
    pub fn strokes(&self) -> Strokes {
        self.strokes
    }

    /// How many programs it has.
    pub fn len(&self) -> usize {
        self.programs.len()
    }

    /// Whether it has no program.
    pub fn is_empty(&self) -> bool {
        self.programs.is_empty()
    }

    /// Its programs as written, in their order.
    pub fn programs(&self) -> impl Iterator<Item = &Program> {
        self.programs.iter().map(|r| &r.program)
    }

    /// The programs on what was seen that a page running `can` can run, in their order.
    pub(crate) fn matching<'a>(
        &'a self,
        seen: &'a Seen<'_>,
        can: &'a [Verb],
    ) -> impl Iterator<Item = &'a Ready> {
        self.programs.iter().filter(move |r| r.matches(seen, can))
    }
}

/// The set in use (its programs), shared by everything in a process that reads it, replaced whole
/// when the seed changes: the actions seed as it is held.
pub type Programs = nr_shared::seed::Held<crate::actions::seed::ActionSeed>;

/// Run a program's `steps` on `page`, seen through `sight`, in order, for a step for `country` (its
/// task's market): each as a step's own action runs ([`action`]); a step after which the page went
/// to another document ends the program.
pub(crate) async fn run(
    page: &mut dyn Page,
    sight: &mut dyn Sight,
    steps: &[Action],
    country: Option<Country>,
    deadline: Instant,
) -> Result<(), Failure> {
    for (index, step) in steps.iter().enumerate() {
        let at = Place::of(index);
        let runs = Runs::Program { country };
        let misfit = FailureReason::SiteActionMisfit;
        if action(page, sight, at, step, misfit, runs, deadline).await? == Ran::Moved {
            return Ok(());
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../../tests/unit/actions/program/mod.rs"]
mod tests;
