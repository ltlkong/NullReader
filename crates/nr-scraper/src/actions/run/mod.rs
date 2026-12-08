//! Runs actions on a page in order, each bounded by the step deadline.

pub mod pace;
mod scroll;

#[cfg(test)]
#[path = "../../../tests/unit/actions/run/mod.rs"]
mod tests;

use std::sync::Arc;
use std::time::Duration;

use nr_shared::model::{Action, Country, Failure, FailureReason, TARGET_WAIT_MS, WaitedOn};
use tokio::time::Instant;

use crate::actions::Snapshots;
use crate::actions::page::{Acts, Page, PageError};
use crate::actions::program::{COUNTRY, choose};

pub use self::scroll::{Below, LOWEST_PX, Sight, Sighting, WALK_SCREENS, Walk};

/// How long an action's target is waited for on a page that stays active.
pub const PAGE_ACTIVE_LIMIT: Duration = Duration::from_millis(TARGET_WAIT_MS);

/// Where an action stands among a step's actions: its index, and for one of a loop's actions, its
/// index among them and the turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Place {
    index: usize,
    looped: Option<(usize, u32)>,
}

impl Place {
    /// The `index`th action of a step's.
    pub(crate) fn of(index: usize) -> Self {
        Self {
            index,
            looped: None,
        }
    }

    /// The `at`th action of the loop that is the step's `index`th, at its `turn` (from 1).
    pub(crate) fn looped(index: usize, at: usize, turn: u32) -> Self {
        Self {
            index,
            looped: Some((at, turn)),
        }
    }
}

impl std::fmt::Display for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.looped {
            None => write!(f, "#{}", self.index),
            Some((at, turn)) => write!(f, "#{}.{at} (turn {turn})", self.index),
        }
    }
}

/// Whose action runs: a step's own, with what it runs with, or a program's step.
pub(crate) enum Runs<'a> {
    /// One of the step's own actions (or the site actions it was given).
    Request(Own<'a>),
    /// A program's step, for a step for `country` (its task's market): a `select` of
    /// [`COUNTRY`] takes the country's option; its acts are told to none.
    Program { country: Option<Country> },
}

/// What a step's own action runs with that a program's step does not.
pub(crate) struct Own<'a> {
    /// Where its capture's snapshot is kept.
    pub(crate) snapshots: &'a mut Snapshots,
    /// What is told as each of its acts begins.
    pub(crate) acts: &'a Arc<dyn Acts>,
}

/// How a step's action ended that did not fail it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ran {
    /// Done, or passed over: optional, and the page lacks its target.
    Done,
    /// One of a loop's actions, not optional, whose target the page lacks (why): its loop ends.
    Lacked(String),
    /// A program's step after which the page went to another document: the program ends.
    Moved,
}

/// Run `action`, at `at` among its list, on `page`, seen through `sight`, bounded by `deadline`, as
/// `runs` says whose it is; a target it does not fit is a failure of the reason `misfit`.
pub(crate) async fn action(
    page: &mut dyn Page,
    sight: &mut dyn Sight,
    at: Place,
    action: &Action,
    misfit: FailureReason,
    runs: Runs<'_>,
    deadline: Instant,
) -> Result<Ran, Failure> {
    let program = matches!(runs, Runs::Program { .. });
    let run = one(page, sight, action, runs, deadline);
    match tokio::time::timeout_at(deadline, run).await {
        Ok(Ok(())) => Ok(Ran::Done),
        Ok(Err(Stop::Page(PageError::Moved(_)))) if program => Ok(Ran::Moved),
        Ok(Err(Stop::Page(PageError::Misfit(why)) | Stop::Missing(why))) if action.optional() => {
            passed_over(at, action, &why);
            Ok(Ran::Done)
        }
        Ok(Err(Stop::Missing(why))) if at.looped.is_some() => Ok(Ran::Lacked(why)),
        Ok(Err(Stop::Missing(why))) => Err(failed(at, action, PageError::Misfit(why), misfit)),
        Ok(Err(Stop::Page(err))) => Err(failed(at, action, err, misfit)),
        Ok(Err(Stop::Deadline)) | Err(_) => Err(out_of_time(at, action)),
    }
}

/// The optional `action`, at `at` among its list, did not fit the page (`why`).
fn passed_over(at: Place, action: &Action, why: &str) {
    tracing::info!(
        action = %action.describe(),
        at = %at,
        %why,
        "an optional action is passed over: the page lacks its target"
    );
}

/// Why one action stopped.
enum Stop {
    Page(PageError),
    /// The page lacks its target (why): no element matches it, the page at rest or active its
    /// time without it.
    Missing(String),
    /// The step's deadline came during it.
    Deadline,
}

impl From<PageError> for Stop {
    fn from(err: PageError) -> Self {
        Stop::Page(err)
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "the caller's own `wait` action: the time the request asked for"
)]
/// Run `action` on `page`, seen through `sight`, bounded by `deadline`, as `runs` says whose it is:
/// a step's own action has each of its acts told as it begins; a program's step none.
async fn one(
    page: &mut dyn Page,
    sight: &mut dyn Sight,
    action: &Action,
    runs: Runs<'_>,
    deadline: Instant,
) -> Result<(), Stop> {
    let acts = match &runs {
        Runs::Request(own) => Some(own.acts.clone()),
        Runs::Program { .. } => None,
    };
    let act = || {
        if let Some(acts) = &acts {
            acts.begin();
        }
    };
    match action {
        Action::Wait { ms } => tokio::time::sleep(Duration::from_millis(*ms)).await,
        Action::WaitFor {
            selector,
            timeout_ms,
            ..
        } => target(&*page, sight, selector, *timeout_ms, deadline).await?,
        Action::Click { selector, .. } => {
            target(&*page, sight, selector, None, deadline).await?;
            act();
            pace::click(&*page, selector).await?;
        }
        Action::Type { selector, text, .. } => {
            target(&*page, sight, selector, None, deadline).await?;
            act();
            pace::click(&*page, selector).await?;
            pace::type_text(&*page, text).await?;
        }
        Action::Press { key } => {
            act();
            page.press(key).await?;
        }
        Action::Scroll { screens } => {
            let walk = Walk::new(screens.unwrap_or(WALK_SCREENS));
            let mut walk = match acts.clone() {
                Some(acts) => walk.acting(acts),
                None => walk,
            };
            walk.down(page, None).await?;
        }
        Action::Move { x, y } => {
            act();
            pace::move_to(&*page, *x, *y).await?;
        }
        Action::Select {
            selector, value, ..
        } => {
            target(&*page, sight, selector, None, deadline).await?;
            act();
            match runs {
                Runs::Program { country } if value == COUNTRY => {
                    choose::country(&*page, selector, country).await?;
                }
                _ => page.select_option(selector, value).await?,
            }
        }
        Action::Reload {} => page.reload().await?,
        Action::Visit { url } => page.visit(url, deadline).await?,
        Action::Capture { name } => match runs {
            Runs::Request(own) => own.snapshots.take(&*page, name, deadline).await?,
            // Refused in a program's steps when they are taken.
            Runs::Program { .. } => {
                return Err(PageError::Misfit("a program takes no snapshot".into()).into());
            }
        },
        // Run by the step's actions, a loop a turn at a time and a judge by the page's engine
        // (`Acting::request`); refused in a program's steps when they are taken, and a loop inside
        // a loop when the request is taken.
        Action::Loop { .. } | Action::Judge {} => {
            let alone = "a loop or a judge is run by the step's actions alone";
            return Err(PageError::Misfit(alone.into()).into());
        }
    }
    Ok(())
}

/// Wait for an element `selector` matches, woken by the document's change that brings it.
async fn target(
    page: &dyn Page,
    sight: &mut dyn Sight,
    selector: &str,
    timeout_ms: Option<u64>,
    deadline: Instant,
) -> Result<(), Stop> {
    let began = Instant::now();
    let wait = timeout_ms.map_or(PAGE_ACTIVE_LIMIT, Duration::from_millis);
    let until = deadline.min(began + wait);
    let rested = tokio::select! {
        biased;
        found = page.wait_for(selector, until) => match found {
            Ok(()) => return Ok(()),
            // Its time came.
            Err(PageError::Misfit(_)) => false,
            Err(err) => return Err(err.into()),
        },
        rested = sight.rest(page, until) => rested?,
    };
    match present(page, &[Some(selector)]).await?.pop() {
        Some(Present::Matched) => return Ok(()),
        Some(Present::Unmatched) => {}
        Some(Present::Refused(why)) => {
            return Err(PageError::Misfit(format!(
                "{selector:?} is no selector the page reads: {why}"
            ))
            .into());
        }
        None => unreachable!("one answer a selector asked"),
    }
    if !rested && until == deadline {
        return Err(Stop::Deadline);
    }
    let why = if rested {
        "the page came to rest without it".to_string()
    } else {
        format!(
            "the page was active {} ms without it",
            began.elapsed().as_millis()
        )
    };
    Err(Stop::Missing(format!(
        "no element matches {selector:?}: {why}"
    )))
}

/// `action`, at `at` among its list, failed with `err`.
fn failed(at: Place, action: &Action, err: PageError, misfit: FailureReason) -> Failure {
    let reason = match err {
        PageError::Misfit(_) => misfit,
        PageError::Moved(_) => FailureReason::PageMoved,
        PageError::Tool(_) => FailureReason::Engine,
    };
    Failure::new(
        reason,
        format!("action {at} {} failed: {err}", action.describe()),
    )
}

/// The page, on which the action was being carried out, used up the step's time.
fn out_of_time(at: Place, action: &Action) -> Failure {
    Failure::new(
        FailureReason::Timeout,
        format!(
            "step deadline reached during action {at} {}",
            action.describe()
        ),
    )
    .waiting_on(WaitedOn::Site)
}

/// `text` as a script's string literal.
pub(crate) fn literal(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

/// Whether an element of the page matches a selector now, as the page's own engine reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Present {
    Matched,
    Unmatched,
    /// The page's engine reads it as no selector (why).
    Refused(String),
}

/// Whether an element of `page` matches each of `selectors` now (none: the page itself, matched),
/// read by the page's own engine in one reading.
pub(crate) async fn present(
    page: &dyn Page,
    selectors: &[Option<&str>],
) -> Result<Vec<Present>, PageError> {
    let list = selectors
        .iter()
        .map(|s| s.map_or_else(|| "null".to_string(), literal))
        .collect::<Vec<_>>()
        .join(",");
    let found = page
        .read(&format!(
            "[{list}].map((s) => {{ if (s === null) return 1; \
             try {{ return document.querySelector(s) === null ? 0 : 1; }} \
             catch (e) {{ return String((e && e.message) || e); }} }})"
        ))
        .await?;
    let answered = || PageError::Tool(format!("whether selectors match was answered {found}"));
    let each = found.as_array().ok_or_else(answered)?;
    if each.len() != selectors.len() {
        return Err(answered());
    }
    each.iter()
        .map(|one| match one {
            serde_json::Value::String(why) => Ok(Present::Refused(why.clone())),
            _ => match one.as_i64() {
                Some(1) => Ok(Present::Matched),
                Some(0) => Ok(Present::Unmatched),
                _ => Err(answered()),
            },
        })
        .collect()
}
