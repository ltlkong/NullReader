//! A person's pace, the one hand of every input the actions module gives (owner, 2026-12-06): a
//! request's `click`, `move` and `type`, the walk's wheel, and the closed product's solver units
//! (through [`press`], [`hold`], [`wander`], [`strokes`] and [`point_in`]), and the drive's hand on
//! a check it waits out ([`Hand`]). Its numbers are constants here, but its strokes', which are the
//! actions seed's (`hand.yaml`, [`Strokes`]; 2026-12-07). The pointer glides from where it stands on a slightly curved path, a press
//! lands on a random point of a box's middle and holds the button a moment, keys follow one another
//! as a quick hand's, and the wheel turns in notches. Stealth is a default ability: nothing here is
//! an option. The pace is input, no wait for the page.

use std::future::Future;
use std::pin::Pin;

use std::time::Duration;

use serde::Deserialize;
use tokio::time::Instant;

use crate::actions::page::{Area, Page, PageError};

#[cfg(test)]
#[path = "../../../tests/unit/actions/run/pace.rs"]
mod tests;

/// The share of an element's box, about its middle, a click lands in.
const AIM_SHARE: f64 = 0.6;

/// How long the pointer's glide takes, ms: least and most.
const GLIDE_MS: (u64, u64) = (15, 25);

/// The points a glide passes through on its way, before the last.
const GLIDE_WAYPOINTS: u32 = 2;

/// How far a glide's path bends off the straight line at most, a share of its length.
const GLIDE_BEND: f64 = 0.15;

/// How far from its end a glide begins when where the pointer stands is not known yet, CSS px:
/// least and most.
const UNKNOWN_START_PX: (f64, f64) = (40.0, 120.0);

/// How long the button is held down in a click, ms: least and most.
const HOLD_MS: (u64, u64) = (10, 20);

/// The gap between two typed characters, ms: least and most.
const KEY_GAP_MS: (u64, u64) = (5, 15);

/// The share of the view, about its middle, a wandering pointer glides over: least and most of
/// each side.
const WANDER_SHARE: (f64, f64) = (0.15, 0.85);

/// The pause between two glides of a wandering pointer, ms: least and most.
const WANDER_PAUSE_MS: (u64, u64) = (100, 400);

/// The share of each side of the view, about its middle, the pointer is brought onto for the wheel
/// when where it stands is not known: least and most.
const WHEEL_SHARE: (f64, f64) = (0.3, 0.7);

/// A notch of the wheel, CSS pixels: what a browser on Linux scrolls for one.
const NOTCH_PX: f64 = 120.0;

/// About how long the hand takes to turn the wheel a screen.
const SCREEN_MS: f64 = 50.0;

/// How far each gap between two notches may fall short of its even share: a hand is not a clock.
const GAP_JITTER: f64 = 0.3;

/// Click the element `selector` matches, brought into view first, as a person does: the pointer
/// glides to a random point of the box's middle, presses, holds and releases.
pub(super) async fn click(page: &dyn Page, selector: &str) -> Result<(), PageError> {
    let (area, view) = aim(page, selector).await?;
    pressed(page, point_in(&area), Some(view)).await
}

/// Press at `at` as a person does: the pointer glides there, presses, holds the button a moment
/// and releases it.
///
/// # Errors
/// [`PageError`] of the first input the page refuses.
pub async fn press(page: &dyn Page, at: (f64, f64)) -> Result<(), PageError> {
    pressed(page, at, None).await
}

/// The pointer glided to `at` and pressed there (`view`: the view's size, read when not given).
async fn pressed(
    page: &dyn Page,
    at: (f64, f64),
    view: Option<(f64, f64)>,
) -> Result<(), PageError> {
    glide(page, at, view).await?;
    page.pointer_down(at.0, at.1).await?;
    pause(fastrand::u64(HOLD_MS.0..=HOLD_MS.1)).await;
    page.pointer_up(at.0, at.1).await
}

/// The pointer glided to `at`, the button pressed there and released once `held` is done, however
/// it ends.
///
/// # Errors
/// [`PageError`] of the first input the page refuses.
pub async fn hold<T>(
    page: &dyn Page,
    at: (f64, f64),
    held: impl Future<Output = T>,
) -> Result<T, PageError> {
    glide(page, at, None).await?;
    page.pointer_down(at.0, at.1).await?;
    let done = held.await;
    page.pointer_up(at.0, at.1).await?;
    Ok(done)
}

/// The pointer glides over the view's middle, one glide after another with a pause between, until
/// the future that runs it is dropped: a hand on the page while a check reads it.
///
/// # Errors
/// [`PageError`] of the first reading or input the page refuses.
pub async fn wander(page: &dyn Page) -> Result<(), PageError> {
    let view = view_of(page).await?;
    loop {
        let to = (
            view.0 * between(WANDER_SHARE),
            view.1 * between(WANDER_SHARE),
        );
        glide(page, to, Some(view)).await?;
        pause(fastrand::u64(WANDER_PAUSE_MS.0..=WANDER_PAUSE_MS.1)).await;
    }
}

/// The hand's strokes over a page whose check measures it, as a person's hand comes onto it: the
/// actions seed's `hand.yaml` (2026-12-07, the previous project's: an anti-bot vendor's
/// sensor scores the visitor on such input and refuses one that never moves).
#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Strokes {
    /// How many strokes.
    pub count: u32,
    /// The share of each side of the view, about its middle, each stroke glides to a point of:
    /// least and most.
    pub over: [f64; 2],
    /// The pause after each stroke, ms.
    pub pause_ms: u64,
}

impl Strokes {
    /// Whether they are strokes a hand makes: at least one, over a share of the view.
    ///
    /// # Errors
    /// A message saying what does not hold.
    pub fn check(&self) -> Result<(), String> {
        let [least, most] = self.over;
        if self.count == 0 {
            return Err("strokes: count is at least 1".into());
        }
        if !(0.0..=1.0).contains(&least) || !(least..=1.0).contains(&most) {
            return Err("strokes: over is a least and a most share of the view, from 0 to 1".into());
        }
        Ok(())
    }
}

/// The hand's `strokes` over the view: each a glide to a random point of its middle, then a pause.
///
/// # Errors
/// [`PageError`] of the first reading or input the page refuses.
pub async fn strokes(page: &dyn Page, strokes: &Strokes) -> Result<(), PageError> {
    let view = view_of(page).await?;
    let over = (strokes.over[0], strokes.over[1]);
    for _ in 0..strokes.count {
        let to = (view.0 * between(over), view.1 * between(over));
        glide(page, to, Some(view)).await?;
        pause(strokes.pause_ms).await;
    }
    Ok(())
}

/// The pointer wandering over a page ([`wander`]) while the page is waited on, as a person's hand
/// rests on a page they wait for (2026-12-07: a check that clears by itself reads whether a
/// person is there while it does). Put on, it moves only while a wait it is given runs
/// ([`Hand::during`]), and stops when taken off or dropped.
#[derive(Default)]
pub struct Hand<'p> {
    /// The wandering, while the hand is on.
    wandering: Option<WanderFuture<'p>>,
}

/// A wandering pointer's future ([`wander`]).
type WanderFuture<'p> = Pin<Box<dyn Future<Output = Result<(), PageError>> + Send + 'p>>;

impl std::fmt::Debug for Hand<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hand")
            .field("on", &self.wandering.is_some())
            .finish()
    }
}

impl<'p> Hand<'p> {
    /// Put the hand on `page`, unless it is on already.
    pub fn on(&mut self, page: &'p dyn Page) {
        if self.wandering.is_none() {
            self.wandering = Some(Box::pin(wander(page)));
        }
    }

    /// Take the hand off the page.
    pub fn off(&mut self) {
        self.wandering = None;
    }

    /// The outcome of `work`, the hand moving while it runs, if it is on. A page that went to
    /// another document under the hand ([`PageError::Moved`]) takes it off, and `work` goes on.
    ///
    /// # Errors
    /// [`PageError`] of a reading or input the page refused the hand (but [`PageError::Moved`]);
    /// the hand is then off and `work` dropped.
    pub async fn during<T>(&mut self, work: impl Future<Output = T>) -> Result<T, PageError> {
        let Some(wandering) = self.wandering.as_mut() else {
            return Ok(work.await);
        };
        tokio::pin!(work);
        let stopped = tokio::select! {
            done = &mut work => return Ok(done),
            stopped = wandering => stopped,
        };
        self.wandering = None;
        match stopped {
            Err(PageError::Moved(_)) | Ok(()) => Ok(work.await),
            Err(err) => Err(err),
        }
    }
}

/// Where the pointer stands, brought first onto a point about the middle of the view `view`
/// (width, height) when it is not known.
pub(super) async fn onto(page: &dyn Page, view: (f64, f64)) -> Result<(f64, f64), PageError> {
    if let Some(at) = page.pointer() {
        return Ok(at);
    }
    let at = (
        (view.0 * between(WHEEL_SHARE)).round(),
        (view.1 * between(WHEEL_SHARE)).round(),
    );
    page.pointer_move(at.0, at.1).await?;
    Ok(at)
}

/// The wheel turned `by` CSS pixels at `at` as a hand turns it: in notches of [`NOTCH_PX`], about
/// [`SCREEN_MS`] for a screen of a view `view` px high, each gap a little short of its share.
pub(super) async fn wheel(
    page: &dyn Page,
    at: (f64, f64),
    by: f64,
    view: f64,
) -> Result<(), PageError> {
    let started = Instant::now();
    let notches = ((by.abs() / NOTCH_PX).round() as u32).max(1);
    let notch = by.signum() * NOTCH_PX;
    let gap = SCREEN_MS * by.abs() / view.max(1.0) / f64::from(notches);
    let sent = (0..notches).map(|n| async move {
        if n > 0 {
            let due = (f64::from(n) - fastrand::f64() * GAP_JITTER) * gap;
            until(started + Duration::from_secs_f64(due / 1000.0)).await;
        }
        page.wheel(at.0, at.1, 0.0, notch).await
    });
    futures::future::try_join_all(sent).await?;
    Ok(())
}

/// Glide the pointer to `(x, y)`.
pub(super) async fn move_to(page: &dyn Page, x: f64, y: f64) -> Result<(), PageError> {
    glide(page, (x, y), None).await
}

/// Type `text` into whatever has the focus, a character at a time with a quick hand's gaps.
pub(super) async fn type_text(page: &dyn Page, text: &str) -> Result<(), PageError> {
    for (n, c) in text.chars().enumerate() {
        if n > 0 {
            pause(fastrand::u64(KEY_GAP_MS.0..=KEY_GAP_MS.1)).await;
        }
        let mut buf = [0; 4];
        page.type_text(c.encode_utf8(&mut buf)).await?;
    }
    Ok(())
}

/// The pointer moved from where it stands to `to` through [`GLIDE_WAYPOINTS`] points of a slightly
/// curved path, the whole glide [`GLIDE_MS`] long. With no known position it begins a short way
/// from `to`, inside the view (`view`, read when not given).
async fn glide(page: &dyn Page, to: (f64, f64), view: Option<(f64, f64)>) -> Result<(), PageError> {
    let from = if let Some(at) = page.pointer() {
        at
    } else {
        let view = match view {
            Some(view) => view,
            None => view_of(page).await?,
        };
        near(to, view)
    };
    let control = bend(from, to);
    let legs = GLIDE_WAYPOINTS + 1;
    let started = Instant::now();
    let took = fastrand::u64(GLIDE_MS.0..=GLIDE_MS.1);
    for n in 1..=legs {
        // The first point at once, the last as the glide ends.
        let due = took * u64::from(n - 1) / u64::from(GLIDE_WAYPOINTS);
        until(started + Duration::from_millis(due)).await;
        let (x, y) = on_curve(from, control, to, f64::from(n) / f64::from(legs));
        page.pointer_move(x, y).await?;
    }
    Ok(())
}

/// Let `ms` pass between two input events.
async fn pause(ms: u64) {
    until(Instant::now() + Duration::from_millis(ms)).await;
}

#[expect(
    clippy::disallowed_methods,
    reason = "input sent at a person's pace (a glide, a held button, the gap between keys, a notch of the wheel): no wait for the page"
)]
/// Send the next input event at `at`.
async fn until(at: Instant) {
    tokio::time::sleep_until(at).await;
}

/// A number between `range.0` and `range.1`.
fn between(range: (f64, f64)) -> f64 {
    range.0 + (range.1 - range.0) * fastrand::f64()
}

/// A random point of the middle [`AIM_SHARE`] of `area` (a box by its middle and size), where a
/// person's press lands.
pub fn point_in(area: &Area) -> (f64, f64) {
    let off = |side: f64| (fastrand::f64() - 0.5) * AIM_SHARE * side;
    (area.x + off(area.width), area.y + off(area.height))
}

/// A point a short way from `to` in a random direction, inside the view `(width, height)`.
fn near(to: (f64, f64), view: (f64, f64)) -> (f64, f64) {
    let away = between(UNKNOWN_START_PX);
    let angle = fastrand::f64() * std::f64::consts::TAU;
    (
        (to.0 + away * angle.cos()).clamp(0.0, (view.0 - 1.0).max(0.0)),
        (to.1 + away * angle.sin()).clamp(0.0, (view.1 - 1.0).max(0.0)),
    )
}

/// The control point of a path from `from` to `to` that bends a little to one side.
fn bend(from: (f64, f64), to: (f64, f64)) -> (f64, f64) {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let off = (fastrand::f64() * 2.0 - 1.0) * GLIDE_BEND;
    (
        f64::midpoint(from.0, to.0) - dy * off,
        f64::midpoint(from.1, to.1) + dx * off,
    )
}

/// The point at `t` (0 to 1) of the quadratic curve from `from` to `to` drawn toward `control`.
fn on_curve(from: (f64, f64), control: (f64, f64), to: (f64, f64), t: f64) -> (f64, f64) {
    let s = 1.0 - t;
    (
        s * s * from.0 + 2.0 * s * t * control.0 + t * t * to.0,
        s * s * from.1 + 2.0 * s * t * control.1 + t * t * to.1,
    )
}

/// The element `selector` matches brought into view, its box in the viewport's CSS pixels; and the
/// view's width and height.
const AIM: &str = "(() => { const e = document.querySelector(__SELECTOR__); if (!e) return null; \
     e.scrollIntoViewIfNeeded(true); const r = e.getBoundingClientRect(); \
     return [r.left + r.width / 2, r.top + r.height / 2, r.width, r.height, innerWidth, innerHeight]; })()";

/// The view's width and height.
const VIEW: &str = "[innerWidth, innerHeight]";

/// The box of the element `selector` matches, brought into view, and the view's size.
async fn aim(page: &dyn Page, selector: &str) -> Result<(Area, (f64, f64)), PageError> {
    let script = AIM.replace("__SELECTOR__", &super::literal(selector));
    let found = page.read(&script).await?;
    if found.is_null() {
        return Err(PageError::Misfit(format!(
            "no element matches {selector:?}"
        )));
    }
    let [x, y, width, height, view_width, view_height] =
        serde_json::from_value::<[f64; 6]>(found.clone()).map_err(|_| {
            PageError::Tool(format!("the box of {selector:?} was answered {found}"))
        })?;
    if width <= 0.0 || height <= 0.0 {
        return Err(PageError::Misfit(format!(
            "element {selector:?} has no box to click"
        )));
    }
    Ok((
        Area {
            x,
            y,
            width,
            height,
        },
        (view_width, view_height),
    ))
}

/// The view's width and height.
async fn view_of(page: &dyn Page) -> Result<(f64, f64), PageError> {
    let found = page.read(VIEW).await?;
    serde_json::from_value::<(f64, f64)>(found.clone())
        .map_err(|_| PageError::Tool(format!("the view's size was answered {found}")))
}
