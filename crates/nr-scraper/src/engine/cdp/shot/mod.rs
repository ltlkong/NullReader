//! A heavy page's screenshot (format `screenshot`).

mod compose;
mod frames;
mod screens;

use std::time::Duration;

use crate::actions::LOWEST_PX;
use crate::interfaces::ScrapeError;
use async_trait::async_trait;
use bytes::Bytes;
use cdp_pilot::Clip;
use nr_shared::error::chain;
use nr_shared::model::{Failure, FailureReason, WaitedOn};
use serde::Deserialize;
use tokio::time::Instant;

use self::frames::Laying;

#[cfg(test)]
#[path = "../../../../tests/unit/engine/cdp/shot/mod.rs"]
mod tests;

/// The shot's in-page functions (`shot.js`), an object of them.
const SCRIPT: &str = include_str!("shot.js");

/// How long the images the picture holds are waited for, at most, from when they were asked for.
pub(super) const IMAGES_WAIT: Duration = Duration::from_secs(3);

/// How long the shot of the whole page may take, at most.
pub(super) const WHOLE_WAIT: Duration = Duration::from_secs(15);

/// What a screenshot is taken through.
#[async_trait]
pub(super) trait Camera: Send + Sync {
    /// Evaluate `script` in the page's isolated world.
    async fn run(&self, script: &str) -> Result<serde_json::Value, ScrapeError>;

    /// The region `clip` of the page as a PNG, drawn beyond the window too when `beyond_view`.
    async fn capture(&self, clip: Clip, beyond_view: bool) -> Result<Vec<u8>, ScrapeError>;

    /// The values of `attribute` on the page's frame elements carrying it whose frame shows the
    /// browser's error page.
    async fn failed_frames(&self, attribute: &str) -> Result<Vec<String>, String>;
}

/// Where the window stands once the page is dressed, CSS pixels, and the page's own scroller.
#[derive(Debug, Deserialize)]
struct Stand {
    x: f64,
    y: f64,
    width: f64,
    view: f64,
    height: f64,
    hidden: u32,
    /// The element the page scrolls in where the window does not scroll it, at its top.
    scroller: Option<Scroller>,
}

impl Stand {
    /// The window's screen: the part of the page the window shows, no taller than the page.
    fn screen(&self) -> Clip {
        Clip {
            x: self.x,
            y: self.y,
            width: self.width.max(1.0),
            height: self.height.clamp(1.0, LOWEST_PX).min(self.view.max(1.0)),
        }
    }
}

/// The page's own scroller at its top: the box the window shows its content in (its padding box
/// cut to the window), whole CSS pixels from the window's top left, and how far its content goes.
#[derive(Debug, Deserialize)]
struct Scroller {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    content: f64,
}

/// The picture as captured: the window's screen, or the whole page.
enum Shot {
    Window(Vec<u8>),
    Whole(Whole),
}

/// The whole page's picture: its PNG and its size, CSS pixels.
struct Whole {
    png: Vec<u8>,
    width: f64,
    height: f64,
}

/// A call of one of the script's functions with `arg`, a JavaScript value.
fn call(function: &str, arg: &str) -> String {
    format!("({}).{function}({arg})", SCRIPT.trim_end())
}

/// The page's screenshot through `camera` (see the module), made by `until`, the step's time to
/// watch its page: the shot is one with its scrape, so each of its waits ends by then, and a shot
/// not made by then fails its step (owner, 2026-12-06). No page goes without the shot it asked.
pub(super) async fn screenshot(camera: &impl Camera, until: Instant) -> Result<Bytes, ScrapeError> {
    let shot = tokio::time::timeout_at(until, taken(camera, until)).await;
    match shot {
        // A shot made only as one of its waits was cut by `until` is not the shot it would be.
        Ok(Ok(_)) if Instant::now() >= until => Err(not_in_time()),
        Ok(shot) => shot,
        Err(_) => Err(not_in_time()),
    }
}

/// The step's time ran out before its page's screenshot was made: the step fails as a whole.
fn not_in_time() -> ScrapeError {
    Failure::new(
        FailureReason::Timeout,
        "step deadline reached while the page's screenshot was made",
    )
    .waiting_on(WaitedOn::Site)
    .into()
}

/// The shot itself, each of its waits ending by `until` too.
async fn taken(camera: &impl Camera, until: Instant) -> Result<Bytes, ScrapeError> {
    let mut laying = Laying::begin(until);
    frames::bring_in(camera, &mut laying).await?;
    prepare(camera, until).await?;
    let stand: Stand = serde_json::from_value(camera.run(&call("dress", "")).await?)
        .map_err(|e| ScrapeError::engine("dress the page for its screenshot", e))?;
    let shot = match shoot(camera, &stand, until).await {
        Ok(Shot::Whole(whole)) => frames::lay_in(camera, whole, &stand, laying).await,
        Ok(Shot::Window(png)) => screens::lay_in(camera, png, &stand).await,
        Err(err) => Err(err),
    };
    if let Err(err) = camera.run(&call("undress", "")).await {
        tracing::debug!(error = %chain(&err), "the screenshot's sheet was not taken off");
    }
    shot
}

/// Make the page ready for its picture (see the module), by `until`: the window taken to the page's
/// top at once by the shot's script (the page was walked already), the page drawing the move.
async fn prepare(camera: &impl Camera, until: Instant) -> Result<(), ScrapeError> {
    let asked_at = Instant::now();
    camera.run(&call("ask", &LOWEST_PX.to_string())).await?;
    camera
        .run(&call("to", "0"))
        .await
        .map_err(|err| match err {
            moved @ ScrapeError::Moved(_) => moved,
            err => ScrapeError::engine("screenshot: the window to the page's top", err),
        })?;
    let images = call("images", &LOWEST_PX.to_string());
    let by = (asked_at + IMAGES_WAIT).min(until);
    if let Ok(arrived) = tokio::time::timeout_at(by, camera.run(&images)).await {
        arrived.map(drop)
    } else {
        tracing::debug!("the screenshot's images did not all arrive in time");
        Ok(())
    }
}

/// The window's screen, then the whole page up to [`LOWEST_PX`] when it is taller (see the module),
/// by `until`. A page that scrolls in an element is its window's screen here: its scroller's
/// further screens are laid below it (`screens.rs`).
async fn shoot(camera: &impl Camera, stand: &Stand, until: Instant) -> Result<Shot, ScrapeError> {
    let screen = stand.screen();
    let window = camera.capture(screen, false).await?;
    let height = stand.height.clamp(1.0, LOWEST_PX);
    if height <= screen.height || stand.scroller.is_some() {
        return Ok(Shot::Window(window));
    }
    let page = Clip {
        x: 0.0,
        y: 0.0,
        width: screen.width,
        height,
    };
    let by = (Instant::now() + WHOLE_WAIT).min(until);
    let why = match tokio::time::timeout_at(by, camera.capture(page, true)).await {
        Ok(Ok(png)) => {
            let whole = Whole {
                png,
                width: screen.width,
                height,
            };
            return Ok(Shot::Whole(whole));
        }
        Ok(Err(err)) => chain(&err).to_string(),
        Err(_) => format!("not taken within {WHOLE_WAIT:?}"),
    };
    tracing::info!(
        %why,
        height,
        hidden = stand.hidden,
        "the screenshot holds the window's screen alone"
    );
    Ok(Shot::Window(window))
}
