//! Runs actions on a page in order, each bounded by the step deadline.

mod choose;
mod scroll;

#[cfg(test)]
#[path = "../../../tests/unit/actions/run/mod.rs"]
mod tests;

use std::time::Duration;

use nr_shared::model::{Action, Failure, FailureReason, TARGET_WAIT_MS, WaitedOn};
use tokio::time::Instant;

use crate::actions::capture::Snapshots;
use crate::actions::page::{Page, PageError};
use crate::actions::program::COUNTRY;

pub use self::scroll::{Below, LOWEST_PX, Sight, Sighting, WALK_SCREENS, Walk};

/// How long an action's target is waited for on a page that stays active.
pub const PAGE_ACTIVE_LIMIT: Duration = Duration::from_millis(TARGET_WAIT_MS);

/// Run a program's `steps` on `page`, seen through `sight`, in order, for a step for `country` (its
/// task's market).
pub(crate) async fn program(
    page: &mut dyn Page,
    sight: &mut dyn Sight,
    steps: &[Action],
    country: &str,
    deadline: Instant,
) -> Result<(), Failure> {
    for (index, action) in steps.iter().enumerate() {
        let step = async {
            match action {
                Action::Select {
                    selector, value, ..
                } if value == COUNTRY => {
                    target(&*page, sight, selector, None, deadline).await?;
                    Ok(choose::country(&*page, selector, country).await?)
                }
                _ => one(&mut *page, sight, action, None, deadline).await,
            }
        };
        match tokio::time::timeout_at(deadline, step).await {
            Ok(Ok(())) => {}
            Ok(Err(Stop::Page(PageError::Moved(_)))) => return Ok(()),
            Ok(Err(Stop::Page(PageError::Misfit(why)))) if action.optional() => {
                passed_over(index, action, &why);
            }
            Ok(Err(Stop::Page(err))) => {
                return Err(failed(index, action, err, FailureReason::SiteActionMisfit));
            }
            Ok(Err(Stop::Deadline)) | Err(_) => return Err(out_of_time(index, action)),
        }
    }
    Ok(())
}

/// Run a step's `action`, the `index`th of its list, on `page`, seen through `sight`, bounded by
/// `deadline`, a capture's snapshot kept in `snapshots`.
pub(crate) async fn action(
    page: &mut dyn Page,
    sight: &mut dyn Sight,
    index: usize,
    action: &Action,
    misfit: FailureReason,
    snapshots: &mut Snapshots,
    deadline: Instant,
) -> Result<(), Failure> {
    let run = one(page, sight, action, Some(snapshots), deadline);
    match tokio::time::timeout_at(deadline, run).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(Stop::Page(PageError::Misfit(why)))) if action.optional() => {
            passed_over(index, action, &why);
            Ok(())
        }
        Ok(Err(Stop::Page(err))) => Err(failed(index, action, err, misfit)),
        Ok(Err(Stop::Deadline)) | Err(_) => Err(out_of_time(index, action)),
    }
}

/// The optional `action`, the `index`th of its list, did not fit the page (`why`).
fn passed_over(index: usize, action: &Action, why: &str) {
    tracing::info!(
        action = %action.describe(),
        index,
        %why,
        "an optional action is passed over: the page lacks its target"
    );
}

/// Why one action stopped.
enum Stop {
    Page(PageError),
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
async fn one(
    page: &mut dyn Page,
    sight: &mut dyn Sight,
    action: &Action,
    snapshots: Option<&mut Snapshots>,
    deadline: Instant,
) -> Result<(), Stop> {
    match action {
        Action::Wait { ms } => tokio::time::sleep(Duration::from_millis(*ms)).await,
        Action::WaitFor {
            selector,
            timeout_ms,
            ..
        } => target(&*page, sight, selector, *timeout_ms, deadline).await?,
        Action::Click { selector, .. } => {
            target(&*page, sight, selector, None, deadline).await?;
            page.click(selector).await?;
        }
        Action::Type { selector, text, .. } => {
            target(&*page, sight, selector, None, deadline).await?;
            page.click(selector).await?;
            page.type_text(text).await?;
        }
        Action::Press { key } => page.press(key).await?,
        Action::Scroll { screens } => {
            Walk::new(screens.unwrap_or(WALK_SCREENS))
                .down(page, None)
                .await?;
        }
        Action::Move { x, y } => page.pointer_move(*x, *y).await?,
        Action::Select {
            selector, value, ..
        } => {
            target(&*page, sight, selector, None, deadline).await?;
            page.select_option(selector, value).await?;
        }
        Action::Reload {} => page.reload().await?,
        Action::Visit { url } => page.visit(url, deadline).await?,
        Action::Capture { name } => match snapshots {
            Some(snapshots) => snapshots.take(&*page, name, deadline).await?,
            // Refused in a program's steps when they are taken.
            None => {
                return Err(PageError::Misfit("a program takes no snapshot".into()).into());
            }
        },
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
    let found = page.read(&first_present(&[Some(selector)])).await?;
    match found.as_i64() {
        Some(0) => return Ok(()),
        Some(-1) => {}
        _ => {
            return Err(PageError::Tool(format!(
                "whether {selector:?} matches was answered {found}"
            ))
            .into());
        }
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
    Err(PageError::Misfit(format!("no element matches {selector:?}: {why}")).into())
}

/// `action`, the `index`th of its list, failed with `err`.
fn failed(index: usize, action: &Action, err: PageError, misfit: FailureReason) -> Failure {
    let reason = match err {
        PageError::Misfit(_) => misfit,
        PageError::Moved(_) => FailureReason::PageMoved,
        PageError::Tool(_) => FailureReason::Engine,
    };
    Failure::new(
        reason,
        format!("action #{index} {} failed: {err}", action.describe()),
    )
}

/// The page, on which the action was being carried out, used up the step's time.
fn out_of_time(index: usize, action: &Action) -> Failure {
    Failure::new(
        FailureReason::Timeout,
        format!(
            "step deadline reached during action #{index} {}",
            action.describe()
        ),
    )
    .waiting_on(WaitedOn::Site)
}

/// `text` as a script's string literal.
pub(crate) fn literal(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

/// The index of the first of `present` an element of the page matches now, -1 when none is.
pub(crate) fn first_present(present: &[Option<&str>]) -> String {
    let list = present
        .iter()
        .map(|p| p.map_or_else(|| "null".to_string(), literal))
        .collect::<Vec<_>>()
        .join(",");
    format!("[{list}].findIndex((s) => s === null || document.querySelector(s) !== null)")
}
