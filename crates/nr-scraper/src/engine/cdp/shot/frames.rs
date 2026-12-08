//! Cross-origin frames composited into a full-page screenshot.

use std::time::Duration;

use crate::interfaces::ScrapeError;
use bytes::Bytes;
use cdp_pilot::Clip;
use nr_shared::error::chain;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use tokio::time::Instant;

use super::compose::{self, Piece};
use super::{Camera, Stand, Whole, call};

#[cfg(test)]
#[path = "../../../../tests/unit/engine/cdp/shot/frames.rs"]
mod tests;

/// Total time budget for bringing in and compositing frames.
pub(super) const FRAMES_WAIT: Duration = Duration::from_secs(6);

/// How long the lazy frames scrolled near are waited for, at most.
pub(super) const LAZY_FRAME_WAIT: Duration = Duration::from_secs(4);

/// The most frames laid into one picture: a page shows a few frames of content.
pub(super) const MOST_FRAMES: usize = 12;

/// What `frames` lists: the attribute the frames are marked with, and each frame.
#[derive(Debug, Deserialize)]
struct Listing {
    marker: String,
    frames: Vec<Listed>,
}

/// A frame listed: its mark, its address, whether its document came and whether it waits to be
/// scrolled near, its box in the document.
#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Listed {
    mark: usize,
    src: String,
    loaded: bool,
    lazy: bool,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// Where a listed frame's top stands in the window as it stands now, and the window's scroll and
/// height, CSS pixels (what `frame` tells).
#[derive(Debug, Deserialize)]
struct InWindow {
    y: f64,
    top: f64,
    view: f64,
}

/// A frame fitted into the picture.
#[derive(Debug, Clone, PartialEq)]
struct Fitted {
    listed: Listed,
    left: u32,
    top: u32,
    width: u32,
    rows: u32,
}

/// Why a frame is not in the picture.
#[derive(Debug, Clone, PartialEq)]
enum LeftOut {
    /// Its document never came.
    NotLoaded,
    /// It shows the browser's error page: its load failed.
    ErrorPage,
    /// Whether it shows the browser's error page could not be told, and why.
    Unknown(String),
    /// It could not be shot, and why.
    NotShot(String),
    /// Past [`MOST_FRAMES`] or the frames' time.
    OverBudget,
    /// The picture could not be composed, and why.
    NotComposed(String),
}

/// What stopped a part of the laying.
enum Halt {
    /// The page went to another document: the shot's end.
    Moved(ScrapeError),
    /// The frames' time ran out.
    Over,
    /// It failed, and why.
    Failed(String),
}

/// A page's laying in of frames: the time it has left, within the shot's.
pub(super) struct Laying {
    left: Duration,
    /// When the shot is to be made by.
    shot_until: Instant,
}

impl Laying {
    /// A laying with all of [`FRAMES_WAIT`] before it, for a shot made by `shot_until`.
    pub(super) fn begin(shot_until: Instant) -> Self {
        Self {
            left: FRAMES_WAIT,
            shot_until,
        }
    }

    /// When what is left ends, from now, the shot's own time first.
    fn until(&self) -> Instant {
        (Instant::now() + self.left).min(self.shot_until)
    }

    /// The time since `started` spent.
    fn spent(&mut self, started: Instant) {
        self.left = self.left.saturating_sub(started.elapsed());
    }
}

/// What became of the frames to lay in.
#[derive(Debug, Default)]
struct Told {
    laid_in: Vec<String>,
    pieces: usize,
    left_out: Vec<(String, LeftOut)>,
}

impl Told {
    fn leave_out(&mut self, frames: &[Fitted], why: LeftOut) {
        self.left_out
            .extend(frames.iter().map(|f| (f.listed.src.clone(), why.clone())));
    }
}

/// A script of the shot's, by `until`.
async fn run<T: DeserializeOwned>(
    camera: &impl Camera,
    script: &str,
    until: Instant,
) -> Result<T, Halt> {
    match tokio::time::timeout_at(until, camera.run(script)).await {
        Err(_) => Err(Halt::Over),
        Ok(Err(moved @ ScrapeError::Moved(_))) => Err(Halt::Moved(moved)),
        Ok(Err(err)) => Err(Halt::Failed(chain(&err).to_string())),
        Ok(Ok(value)) => serde_json::from_value(value).map_err(|e| Halt::Failed(e.to_string())),
    }
}

/// The window's top taken to `top` at once by the shot's script, the page drawing the move, by
/// `until`.
async fn to(camera: &impl Camera, top: f64, until: Instant) -> Result<(), Halt> {
    run::<f64>(camera, &call("to", &top.to_string()), until)
        .await
        .map(drop)
}

/// The marks of the last listing taken off.
async fn unmark(camera: &impl Camera) {
    if let Err(err) = camera.run(&call("unmark", "")).await {
        tracing::debug!(error = %chain(&err), "the screenshot's frame marks were not taken off");
    }
}

/// Bring in the page's lazy frames that never came (see the module).
pub(super) async fn bring_in(camera: &impl Camera, laying: &mut Laying) -> Result<(), ScrapeError> {
    let started = Instant::now();
    let brought = bring(camera, laying.until()).await;
    unmark(camera).await;
    laying.spent(started);
    match brought {
        Err(Halt::Moved(err)) => return Err(err),
        Err(Halt::Over) => tracing::debug!("the screenshot's lazy frames did not all come in time"),
        Err(Halt::Failed(why)) => {
            tracing::debug!(%why, "the screenshot's lazy frames were not brought in");
        }
        Ok(0) => {}
        Ok(frames) => {
            tracing::debug!(frames, took = ?started.elapsed(), "the screenshot's lazy frames came");
        }
    }
    Ok(())
}

/// The window taken near each lazy frame not loaded, then all of them waited for: how many.
async fn bring(camera: &impl Camera, until: Instant) -> Result<usize, Halt> {
    let listing: Listing = run(camera, &call("frames", ""), until).await?;
    let mut waiting: Vec<&Listed> = listing
        .frames
        .iter()
        .filter(|f| f.lazy && !f.loaded)
        .collect();
    if waiting.is_empty() {
        return Ok(0);
    }
    waiting.sort_by(|a, b| a.y.total_cmp(&b.y));
    for frame in &waiting {
        to(camera, frame.y, until).await?;
    }
    let came = until.min(Instant::now() + LAZY_FRAME_WAIT);
    run::<serde_json::Value>(camera, &call("arrived", ""), came).await?;
    Ok(waiting.len())
}

/// `whole` with the page's frames laid in (see the module); as it is when there are none to lay in.
pub(super) async fn lay_in(
    camera: &impl Camera,
    whole: Whole,
    stand: &Stand,
    laying: Laying,
) -> Result<Bytes, ScrapeError> {
    let started = Instant::now();
    let mut told = Told::default();
    let laid = lay(camera, &whole, stand, laying.until(), &mut told).await;
    unmark(camera).await;
    let png = Bytes::from(whole.png);
    let pieces = match laid {
        Err(Halt::Moved(err)) => return Err(err),
        Err(Halt::Over) => {
            tracing::debug!("the screenshot's frames were not listed in time");
            return Ok(png);
        }
        Err(Halt::Failed(why)) => {
            tracing::debug!(%why, "the screenshot's frames were not listed");
            return Ok(png);
        }
        Ok(pieces) => pieces,
    };
    let picture = if pieces.is_empty() {
        png
    } else {
        let picture = png.clone();
        let composed =
            tokio::task::spawn_blocking(move || compose::compose(&picture, None, &pieces))
                .await
                .unwrap_or_else(|e| Err(format!("its task: {e}")));
        match composed {
            Ok(composed) => Bytes::from(composed),
            Err(why) => {
                let laid_in = std::mem::take(&mut told.laid_in);
                told.pieces = 0;
                told.left_out.extend(
                    laid_in
                        .into_iter()
                        .map(|src| (src, LeftOut::NotComposed(why.clone()))),
                );
                png
            }
        }
    };
    if !told.laid_in.is_empty() || !told.left_out.is_empty() {
        tracing::info!(
            laid_in = ?told.laid_in,
            pieces = told.pieces,
            left_out = ?told.left_out,
            took = ?started.elapsed(),
            "frames of other sites laid into the screenshot"
        );
    }
    Ok(picture)
}

/// The pieces of the frames to lay into `whole`, what became of each told.
async fn lay(
    camera: &impl Camera,
    whole: &Whole,
    stand: &Stand,
    until: Instant,
    told: &mut Told,
) -> Result<Vec<Piece>, Halt> {
    let listing: Listing = run(camera, &call("frames", ""), until).await?;
    let mut fitted: Vec<Fitted> = listing
        .frames
        .into_iter()
        .filter_map(|listed| fitted_into(listed, whole, stand))
        .collect();
    fitted.sort_by_key(|f| f.top);
    let (loaded, unloaded): (Vec<_>, Vec<_>) = fitted.into_iter().partition(|f| f.listed.loaded);
    told.leave_out(&unloaded, LeftOut::NotLoaded);
    if loaded.is_empty() {
        return Ok(Vec::new());
    }
    let failed = match tokio::time::timeout_at(until, camera.failed_frames(&listing.marker)).await {
        Ok(Ok(failed)) => failed,
        // Which show the browser's error page is not known: none is laid in.
        Ok(Err(why)) => {
            told.leave_out(&loaded, LeftOut::Unknown(why));
            return Ok(Vec::new());
        }
        Err(_) => {
            told.leave_out(&loaded, LeftOut::OverBudget);
            return Ok(Vec::new());
        }
    };
    let (errors, mut shown): (Vec<_>, Vec<_>) = loaded
        .into_iter()
        .partition(|f| failed.contains(&f.listed.mark.to_string()));
    told.leave_out(&errors, LeftOut::ErrorPage);
    let over = shown.split_off(MOST_FRAMES.min(shown.len()));
    told.leave_out(&over, LeftOut::OverBudget);
    shoot(camera, &shown, stand, until, told).await
}

/// `listed` fitted into `whole`, when part of it lies there and it does not lie wholly within the
/// window as it stood (`stand`).
fn fitted_into(listed: Listed, whole: &Whole, stand: &Stand) -> Option<Fitted> {
    let (x, y) = (listed.x, listed.y);
    let (right, bottom) = (x + listed.width, y + listed.height);
    let in_window = x >= stand.x
        && y >= stand.y
        && right <= stand.x + stand.width
        && bottom <= stand.y + stand.view;
    let left = x.round().max(0.0);
    let top = y.round().max(0.0);
    let right = right.round().min(whole.width.floor());
    let bottom = bottom.round().min(whole.height.floor());
    if in_window || right <= left || bottom <= top {
        return None;
    }
    Some(Fitted {
        listed,
        left: left as u32,
        top: top as u32,
        width: (right - left) as u32,
        rows: (bottom - top) as u32,
    })
}

/// The frames shot, top to bottom, the boxes pinned to the window hidden once the window stands at
/// the first.
async fn shoot(
    camera: &impl Camera,
    frames: &[Fitted],
    stand: &Stand,
    until: Instant,
    told: &mut Told,
) -> Result<Vec<Piece>, Halt> {
    let Some(first) = frames.first() else {
        return Ok(Vec::new());
    };
    let hidden = async {
        to(camera, f64::from(first.top), until).await?;
        run::<serde_json::Value>(camera, &call("hidePinned", ""), until).await
    };
    match hidden.await {
        Ok(_) => {}
        Err(Halt::Moved(err)) => return Err(Halt::Moved(err)),
        Err(Halt::Over) => {
            told.leave_out(frames, LeftOut::OverBudget);
            return Ok(Vec::new());
        }
        Err(Halt::Failed(why)) => {
            tracing::debug!(%why, "the boxes pinned to the window were not hidden for the frames");
        }
    }
    let mut pieces = Vec::new();
    for frame in frames {
        let src = frame.listed.src.clone();
        match pieces_of(camera, frame, until).await {
            Ok(mut more) => {
                told.pieces += more.len();
                told.laid_in.push(src);
                pieces.append(&mut more);
            }
            Err(Halt::Moved(err)) => return Err(Halt::Moved(err)),
            Err(Halt::Over) => told.left_out.push((src, LeftOut::OverBudget)),
            Err(Halt::Failed(why)) => told.left_out.push((src, LeftOut::NotShot(why))),
        }
    }
    if let Err(err) = camera.run(&call("showPinned", "")).await {
        tracing::debug!(error = %chain(&err), "the boxes pinned to the window were not shown again");
    }
    if let Err(err) = camera.run(&call("to", &stand.y.to_string())).await {
        tracing::debug!(error = %chain(&err), "the window was not taken back after the frames' shots");
    }
    Ok(pieces)
}

/// The pieces `frame` is shot in, as the window stands at each, taken there at once by the shot's
/// script (see the module).
async fn pieces_of(
    camera: &impl Camera,
    frame: &Fitted,
    until: Instant,
) -> Result<Vec<Piece>, Halt> {
    let mut pieces = Vec::new();
    let mut row = 0;
    while row < frame.rows {
        if Instant::now() >= until {
            return Err(Halt::Over);
        }
        to(camera, f64::from(frame.top + row), until).await?;
        let at: Option<InWindow> = run(
            camera,
            &call("frame", &frame.listed.mark.to_string()),
            until,
        )
        .await?;
        let at =
            at.ok_or_else(|| Halt::Failed("its frame element is gone or not laid out".into()))?;
        let (clip, last) = piece(frame, row, &at)
            .ok_or_else(|| Halt::Failed("its rows were not in the window taken to them".into()))?;
        let png = shot_of_piece(camera, clip, until).await?;
        pieces.push(Piece {
            png,
            left: frame.left,
            top: frame.top + row,
        });
        row = last;
    }
    Ok(pieces)
}

/// The region of the document holding `frame`'s rows from `row` that the window shows where it
/// stands (`at`), and the row after them.
fn piece(frame: &Fitted, row: u32, at: &InWindow) -> Option<(Clip, u32)> {
    // Where the fitted rows begin in the window.
    let rows_top = at.y.round() + f64::from(frame.top) - frame.listed.y.round();
    let last = f64::from(frame.rows).min(at.view.floor() - rows_top);
    let first = rows_top + f64::from(row);
    if last <= f64::from(row) || first < 0.0 {
        return None;
    }
    let last = last as u32;
    let clip = Clip {
        x: f64::from(frame.left),
        y: at.top + first,
        width: f64::from(frame.width),
        height: f64::from(last - row),
    };
    Some((clip, last))
}

/// A piece's capture of `clip` by `until`.
async fn shot_of_piece(camera: &impl Camera, clip: Clip, until: Instant) -> Result<Vec<u8>, Halt> {
    match tokio::time::timeout_at(until, camera.capture(clip, false)).await {
        Err(_) => Err(Halt::Over),
        Ok(Ok(png)) => Ok(png),
        Ok(Err(moved @ ScrapeError::Moved(_))) => Err(Halt::Moved(moved)),
        Ok(Err(err)) => Err(Halt::Failed(format!("its capture failed: {}", chain(&err)))),
    }
}
