//! A heavy page's screenshot (format `screenshot`).

mod compose;
mod frames;

use std::time::Duration;

use crate::actions::LOWEST_PX;
use crate::interfaces::ScrapeError;
use async_trait::async_trait;
use bytes::Bytes;
use cdp_pilot::Clip;
use nr_shared::error::chain;
use serde::Deserialize;
use tokio::time::Instant;

use self::frames::Laying;

#[cfg(test)]
#[path = "../../../../tests/unit/engine/cdp/shot.rs"]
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

    /// Take the window's top to `top`, CSS pixels down the page; why it could not.
    async fn to(&self, top: f64) -> Result<(), String>;

    /// The region `clip` of the page as a PNG, drawn beyond the window too when `beyond_view`.
    async fn capture(&self, clip: Clip, beyond_view: bool) -> Result<Vec<u8>, ScrapeError>;

    /// The values of `attribute` on the page's frame elements carrying it whose frame shows the
    /// browser's error page.
    async fn failed_frames(&self, attribute: &str) -> Result<Vec<String>, String>;
}

/// Where the window stands once the page is dressed, CSS pixels.
#[derive(Debug, Deserialize)]
struct Stand {
    x: f64,
    y: f64,
    width: f64,
    view: f64,
    height: f64,
    hidden: u32,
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

/// The page's screenshot through `camera` (see the module).
pub(super) async fn screenshot(camera: &impl Camera) -> Result<Bytes, ScrapeError> {
    let mut laying = Laying::begin();
    frames::bring_in(camera, &mut laying).await?;
    prepare(camera).await?;
    let stand: Stand = serde_json::from_value(camera.run(&call("dress", "")).await?)
        .map_err(|e| ScrapeError::engine("dress the page for its screenshot", e))?;
    let shot = match shoot(camera, &stand).await {
        Ok(Shot::Whole(whole)) => frames::lay_in(camera, whole, &stand, laying).await,
        Ok(Shot::Window(png)) => Ok(Bytes::from(png)),
        Err(err) => Err(err),
    };
    if let Err(err) = camera.run(&call("undress", "")).await {
        tracing::debug!(error = %chain(&err), "the screenshot's sheet was not taken off");
    }
    shot
}

/// Make the page ready for its picture (see the module).
async fn prepare(camera: &impl Camera) -> Result<(), ScrapeError> {
    let asked_at = Instant::now();
    camera.run(&call("ask", &LOWEST_PX.to_string())).await?;
    camera
        .to(0.0)
        .await
        .map_err(|why| ScrapeError::engine("screenshot: the window to the page's top", why))?;
    let images = call("images", &LOWEST_PX.to_string());
    if let Ok(arrived) = tokio::time::timeout_at(asked_at + IMAGES_WAIT, camera.run(&images)).await
    {
        arrived.map(drop)
    } else {
        tracing::debug!("the screenshot's images did not all arrive in time");
        Ok(())
    }
}

/// The window's screen, then the whole page up to [`LOWEST_PX`] when it is taller (see the module).
async fn shoot(camera: &impl Camera, stand: &Stand) -> Result<Shot, ScrapeError> {
    let width = stand.width.max(1.0);
    let height = stand.height.clamp(1.0, LOWEST_PX);
    let screen = Clip {
        x: stand.x,
        y: stand.y,
        width,
        height: height.min(stand.view.max(1.0)),
    };
    let window = camera.capture(screen, false).await?;
    if height <= screen.height {
        return Ok(Shot::Window(window));
    }
    let page = Clip {
        x: 0.0,
        y: 0.0,
        width,
        height,
    };
    let why = match tokio::time::timeout(WHOLE_WAIT, camera.capture(page, true)).await {
        Ok(Ok(png)) => return Ok(Shot::Whole(Whole { png, width, height })),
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
