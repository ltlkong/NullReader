//! A page that scrolls in an element: its scroller's further screens laid below the window's.
//!
//! A capture beyond the window draws the document, not what an element holds out of view, so the
//! picture of a page that scrolls in an element is its window's screen and below it the screens
//! of its scroller (the earlier project's rule): the scroller moved at once a box's height at a
//! time (`shot.js`'s `screen`, which waits for the page to draw each move), each screen its box as
//! the window shows it, laid at its place (the box's top and how far the scroller stands), the
//! window's rows below the box moved below them. What is pinned in or over the scroller is hidden
//! once for all of them.

use bytes::Bytes;
use cdp_pilot::Clip;
use nr_shared::error::chain;
use tokio::time::Instant;

use crate::actions::LOWEST_PX;
use crate::interfaces::ScrapeError;

use super::compose::{self, Opened, Piece};
use super::{Camera, Scroller, Stand, call};

/// The most further screens laid below the scroller's box (owner in the earlier project,
/// 2026-11-17): a screen costs 60 to 100 ms.
pub(super) const MOST_FURTHER_SCREENS: u32 = 8;

/// The scroller's box in the window's screen, whole CSS pixels from its top left, and where its
/// further screens end.
#[derive(Debug)]
struct Column {
    left: u32,
    top: u32,
    width: u32,
    height: u32,
    /// Where its content ends, [`MOST_FURTHER_SCREENS`] below the box or with the tallest picture,
    /// the first of them.
    end: u32,
}

impl Column {
    /// `scroller`'s column in a window's screen `rows` high; none when its content goes no lower
    /// than its box.
    fn of(scroller: &Scroller, rows: f64) -> Option<Self> {
        let rows = rows.floor();
        let left = scroller.x.round().max(0.0);
        let top = scroller.y.round().max(0.0);
        let bottom = (scroller.y + scroller.height).round().min(rows);
        let (width, height) = (scroller.width.round(), bottom - top);
        if width < 1.0 || height < 1.0 {
            return None;
        }
        // The window's rows below the box go below its screens, within the tallest picture too.
        let end = (top + scroller.content.round())
            .min(bottom + f64::from(MOST_FURTHER_SCREENS) * height)
            .min(LOWEST_PX - (rows - bottom));
        (end > bottom).then_some(Self {
            left: left as u32,
            top: top as u32,
            width: width as u32,
            height: height as u32,
            end: end as u32,
        })
    }

    fn bottom(&self) -> u32 {
        self.top + self.height
    }
}

/// The scroller's further screens as shot: each one's piece, the row of the picture opened below
/// the box they reach down to, and why they stopped short when one could not be shot.
#[derive(Default)]
struct Laid {
    pieces: Vec<Piece>,
    reach: u32,
    short: Option<String>,
}

/// `window`, the window's screen, with the further screens of the page's scroller laid below it
/// (see the module); as it is when the page scrolls in none or none of them could be laid in.
pub(super) async fn lay_in(
    camera: &impl Camera,
    window: Vec<u8>,
    stand: &Stand,
) -> Result<Bytes, ScrapeError> {
    let window = Bytes::from(window);
    let column = stand
        .scroller
        .as_ref()
        .and_then(|scroller| Column::of(scroller, stand.screen().height));
    let Some(column) = column else {
        return Ok(window);
    };
    let started = Instant::now();
    let laid = shoot(camera, stand, &column).await?;
    let screens = laid.pieces.len();
    if let Some(why) = &laid.short {
        tracing::info!(%why, screens, "a further screen of the page's scroller was not shot");
    }
    if screens == 0 {
        return Ok(window);
    }
    let opened = Opened {
        at: column.bottom(),
        by: laid.reach.saturating_sub(column.bottom()),
    };
    let picture = window.clone();
    let composed =
        tokio::task::spawn_blocking(move || compose::compose(&picture, Some(opened), &laid.pieces))
            .await
            .unwrap_or_else(|e| Err(format!("its task: {e}")));
    match composed {
        Ok(png) => {
            tracing::debug!(screens, took = ?started.elapsed(), "the page's scroller's screens laid into the screenshot");
            Ok(Bytes::from(png))
        }
        Err(why) => {
            tracing::info!(%why, screens, "the screenshot holds the window's screen alone: its scroller's screens were not put in");
            Ok(window)
        }
    }
}

/// The scroller's further screens, what is pinned hidden meanwhile. A page gone to another
/// document ends the shot.
async fn shoot(camera: &impl Camera, stand: &Stand, column: &Column) -> Result<Laid, ScrapeError> {
    match camera.run(&call("hidePinned", "")).await {
        Err(moved @ ScrapeError::Moved(_)) => return Err(moved),
        Err(err) => {
            tracing::debug!(error = %chain(&err), "the boxes pinned to the window were not hidden for the scroller's screens");
        }
        Ok(_) => {}
    }
    let mut laid = Laid {
        reach: column.bottom(),
        ..Laid::default()
    };
    let shot = further(camera, stand, column, &mut laid).await;
    if let Err(err) = camera.run(&call("showPinned", "")).await {
        tracing::debug!(error = %chain(&err), "the boxes pinned to the window were not shown again");
    }
    match shot {
        Err(moved @ ScrapeError::Moved(_)) => Err(moved),
        Err(err) => Ok(Laid {
            short: Some(chain(&err).to_string()),
            ..laid
        }),
        Ok(()) => Ok(laid),
    }
}

/// The screens laid into `laid` down to the column's end, a box's height at a time, until the
/// scroller goes no further; the first that cannot be shot ends them.
async fn further(
    camera: &impl Camera,
    stand: &Stand,
    column: &Column,
    laid: &mut Laid,
) -> Result<(), ScrapeError> {
    let mut stood = 0;
    let mut asked = column.height;
    while column.top + asked < column.end {
        let moved = camera.run(&call("screen", &asked.to_string())).await?;
        let at: Option<f64> = serde_json::from_value(moved)
            .map_err(|e| ScrapeError::engine("screenshot: the page's scroller moved", e))?;
        // Gone, or no further than it stood: its content ended.
        let Some(at) = at
            .map(|at| at.round().max(0.0) as u32)
            .filter(|at| *at > stood)
        else {
            return Ok(());
        };
        let rows = column
            .height
            .min(column.end.saturating_sub(column.top + at));
        if rows == 0 {
            return Ok(());
        }
        let clip = Clip {
            x: stand.x + f64::from(column.left),
            y: stand.y + f64::from(column.top),
            width: f64::from(column.width),
            height: f64::from(rows),
        };
        let png = camera.capture(clip, false).await?;
        laid.pieces.push(Piece {
            png,
            left: column.left,
            top: column.top + at,
        });
        laid.reach = column.top + at + rows;
        stood = at;
        asked += column.height;
    }
    Ok(())
}
