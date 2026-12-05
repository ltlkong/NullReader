//! The walk down a page ([`Walk`]), used for a request's `scroll` and for the engine's default
//! walk.

use std::time::Duration;

use async_trait::async_trait;
use tokio::time::Instant;

use crate::actions::page::{Page, PageError};

#[cfg(test)]
#[path = "../../../tests/unit/actions/run/scroll.rs"]
mod tests;

/// Default walk length: eight screens.
pub const WALK_SCREENS: u32 = 8;

/// A notch of the wheel, CSS pixels: what a browser on Linux scrolls for one.
const NOTCH_PX: f64 = 120.0;

/// About how long the hand takes to turn the wheel a screen.
const SCREEN_MS: f64 = 50.0;

/// How far each gap between two notches may fall short of its even share: a hand is not a clock.
const GAP_JITTER: f64 = 0.3;

/// How far loaders standing in the view are taken out of it before they are brought back, in
/// screens.
const BRING_BACK_SCREENS: f64 = 2.0;

/// How far down a page is ever taken, CSS px from its top.
pub const LOWEST_PX: f64 = 30_000.0;

/// Where the window stands: how far it is scrolled, the view's width and height, and the page's
/// height, CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Stand {
    pub top: f64,
    pub width: f64,
    pub view: f64,
    pub height: f64,
}

impl Stand {
    /// The page goes on below the view.
    fn below(&self) -> bool {
        self.top + self.view < self.height - 1.0
    }

    /// How far to take the view to have what it shows out of it ([`BRING_BACK_SCREENS`]).
    fn away(&self) -> f64 {
        let away = BRING_BACK_SCREENS * self.view;
        let up = self.top;
        let down = (self.height - self.view - self.top).max(0.0);
        if up >= away {
            -away
        } else if down >= away {
            away
        } else if up >= down {
            -up
        } else {
            down
        }
    }
}

/// Loaders reaching below the view with the page's content lower than them, CSS px in the document.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Below {
    /// The highest one's top.
    pub first_top: f64,
    /// The lowest one's bottom.
    pub lowest_bottom: f64,
}

/// What the walk sees of a page at one moment ([`Sight`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sighting {
    /// How far the window is scrolled down.
    pub top: f64,
    /// The view's width.
    pub width: f64,
    /// The view's height.
    pub view: f64,
    /// The page's height.
    pub height: f64,
    /// Loaders the view shows that were not brought back.
    pub in_view: u64,
    /// Loaders reaching below the view with content lower; `None`: none.
    pub below: Option<Below>,
    /// The top of the highest loader wholly above the view; `None`: none.
    pub above: Option<f64>,
    /// Pieces of content new since the sighting before.
    pub new_content: u64,
    /// Requests of the page's activity on their way.
    pub requests_open: u64,
}

impl Sighting {
    fn stand(&self) -> Stand {
        Stand {
            top: self.top,
            width: self.width,
            view: self.view,
            height: self.height,
        }
    }
}

/// What the module sees of `page` beyond what it reads of it itself, its caller's.
#[async_trait]
pub trait Sight: Send {
    /// The page as it is now.
    async fn sight(&mut self, page: &dyn Page) -> Result<Sighting, PageError>;
    /// The loaders standing in the view were taken out of it and brought back.
    async fn brought_back(&mut self, page: &dyn Page) -> Result<(), PageError>;
    /// Wait while the page is active.
    async fn rest(&mut self, page: &dyn Page, until: Instant) -> Result<bool, PageError>;
}

/// What a step of the walk does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Step {
    /// The wheel turned down by this many pixels.
    Wheel(f64),
    /// The page's script scrolls down by this many pixels.
    Script(f64),
    /// The page is seen ([`Sight`]) and the step decided again with it.
    Sight,
    /// The walk is over.
    Over,
}

/// What the walk does once it is over and the page is at rest.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum AtRest {
    /// Walk on down.
    WalkOn,
    /// The loaders in the view taken this many pixels out of it and back.
    BringBack(f64),
    /// The wheel turned by this many pixels, up to a loader above.
    LookBack(f64),
    /// Nothing more.
    Done,
}

/// Where the walk is.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    /// The bounded walk down.
    Down,
    /// On to the loaders standing below once it ended.
    Below { until: f64, first_top: f64 },
    /// Over, the page `height` high then.
    Over { height: f64 },
}

/// A walk down a page (see the module).
#[derive(Debug, Clone)]
pub struct Walk {
    screens: u32,
    /// Where the window's top stood at the first step.
    start: Option<f64>,
    /// The lowest the window's top may go: `screens` screens below it.
    end: f64,
    phase: Phase,
    /// Where the window's top stood before the last turn of the wheel.
    from: Option<f64>,
    /// The last step had the page's script scroll.
    scripted: bool,
    /// The lowest the window's lower edge reached.
    seen_to: f64,
    /// It looked back.
    looked_back: bool,
    /// Where the pointer was brought onto the page.
    pointer: Option<(f64, f64)>,
    /// The walk moved the window.
    moved: bool,
}

impl Walk {
    /// A walk of `screens` screens, not begun.
    pub fn new(screens: u32) -> Self {
        Self {
            screens,
            start: None,
            end: 0.0,
            phase: Phase::Down,
            from: None,
            scripted: false,
            seen_to: 0.0,
            looked_back: false,
            pointer: None,
            moved: false,
        }
    }

    /// The next step on the way down from where the window stands (`at`), with what was seen of the
    /// page when the step before asked ([`Step::Sight`]).
    pub(crate) fn next(&mut self, at: &Stand, seen: Option<&Sighting>) -> Step {
        if self.start.is_none() {
            self.start = Some(at.top);
            self.end = at.top + f64::from(self.screens) * at.view;
        }
        self.seen_to = self.seen_to.max(at.top + at.view);
        if matches!(self.phase, Phase::Over { .. }) {
            return Step::Over;
        }
        let stood = self.from.is_some_and(|from| at.top <= from);
        if stood && at.below() && at.top < self.end {
            if self.scripted {
                return self.ended(at);
            }
            self.scripted = true;
            return Step::Script(at.view);
        }
        self.scripted = false;
        // On the way to the loaders below, a screen that did not move the window ends the walk.
        if matches!(self.phase, Phase::Below { .. }) {
            return if stood {
                self.ended(at)
            } else {
                self.toward_below(at, seen)
            };
        }
        if at.top < self.end && at.below() {
            return self.wheel(at, (self.end - at.top).min(at.view));
        }
        match seen {
            None => Step::Sight,
            Some(seen) => self.loaders_below(at, seen),
        }
    }

    /// What the walk does once it is over, the page at rest and seen as `seen` (see the module).
    pub(crate) fn rest(&mut self, seen: &Sighting) -> AtRest {
        let at = seen.stand();
        self.seen_to = self.seen_to.max(at.top + at.view);
        let Phase::Over { height } = self.phase else {
            return AtRest::WalkOn;
        };
        if at.height > height && self.unseen_within_reach(&at) {
            self.phase = Phase::Down;
            self.from = None;
            return AtRest::WalkOn;
        }
        if seen.in_view > 0 {
            return AtRest::BringBack(at.away());
        }
        if !self.looked_back
            && let Some(top) = seen.above
        {
            self.looked_back = true;
            return AtRest::LookBack(top - at.top);
        }
        AtRest::Done
    }

    /// The page has a stretch within the walk's reach the window's lower edge never reached.
    fn unseen_within_reach(&self, at: &Stand) -> bool {
        self.seen_to < at.height.min(self.end + at.view) - 1.0
    }

    /// The loaders standing below the view the bounded walk ended over (`seen`), walked to.
    fn loaders_below(&mut self, at: &Stand, seen: &Sighting) -> Step {
        let Some(below) = seen.below else {
            return self.ended(at);
        };
        self.phase = Phase::Below {
            until: below.lowest_bottom.min(LOWEST_PX),
            first_top: below.first_top,
        };
        self.toward_below(at, None)
    }

    /// The next screen on to the loaders below, the page seen for it (`seen`) when it was.
    fn toward_below(&mut self, at: &Stand, seen: Option<&Sighting>) -> Step {
        let Phase::Below { until, first_top } = self.phase else {
            return self.ended(at);
        };
        let bottom = at.top + at.view;
        if !at.below() || bottom >= until {
            return self.ended(at);
        }
        if bottom > first_top {
            match seen {
                None => return Step::Sight,
                Some(seen) if seen.new_content == 0 && seen.requests_open == 0 => {
                    return self.ended(at);
                }
                Some(_) => {}
            }
        }
        self.wheel(at, at.view.min(until - bottom))
    }

    fn wheel(&mut self, at: &Stand, by: f64) -> Step {
        self.from = Some(at.top);
        Step::Wheel(by)
    }

    fn ended(&mut self, at: &Stand) -> Step {
        self.phase = Phase::Over { height: at.height };
        Step::Over
    }

    /// Whether the walk moved the window.
    pub fn moved(&self) -> bool {
        self.moved
    }

    /// Walk down `page` until the walk is over (see the module), seeing it through `sight` when
    /// there is one.
    ///
    /// # Errors
    /// [`PageError`] of the first operation on `page` that fails (a script of the walk that fails,
    /// or a page with no root element to measure, is [`PageError::Tool`]), or of `sight` when it
    /// cannot see the page.
    pub async fn down(
        &mut self,
        page: &dyn Page,
        mut sight: Option<&mut dyn Sight>,
    ) -> Result<(), PageError> {
        let mut at = stand(page).await?;
        let mut seen = None;
        loop {
            let before = at.top;
            let step = self.next(&at, seen.as_ref());
            seen = None;
            at = match step {
                Step::Over => return Ok(()),
                Step::Sight => {
                    // A walk that sees nothing of the page is over with its bounded walk.
                    let Some(sight) = sight.as_deref_mut() else {
                        self.ended(&at);
                        return Ok(());
                    };
                    seen = Some(sight.sight(page).await?);
                    continue;
                }
                Step::Wheel(by) => self.turn(page, &at, by).await?,
                Step::Script(by) => scroll_by(page, by).await?,
            };
            self.moved |= at.top != before;
        }
    }

    /// What the walk does with `page` at rest, seen through `sight` (see the module).
    ///
    /// # Errors
    /// [`PageError`] of the first operation on `page` that fails (a script of the walk that fails,
    /// or a page with no root element to measure, is [`PageError::Tool`]), or of `sight` when it
    /// cannot see the page.
    pub async fn at_rest(
        &mut self,
        page: &dyn Page,
        sight: &mut dyn Sight,
    ) -> Result<bool, PageError> {
        let seen = sight.sight(page).await?;
        let at = seen.stand();
        match self.rest(&seen) {
            AtRest::Done => Ok(false),
            AtRest::WalkOn => {
                let moved = std::mem::take(&mut self.moved);
                self.down(page, Some(sight)).await?;
                let walked = self.moved;
                self.moved |= moved;
                Ok(walked)
            }
            AtRest::BringBack(away) => {
                if away != 0.0 {
                    self.to(page, at.top + away).await?;
                    self.to(page, at.top).await?;
                    self.moved = true;
                }
                sight.brought_back(page).await?;
                Ok(true)
            }
            AtRest::LookBack(by) => {
                self.turn(page, &at, by).await?;
                self.moved = true;
                Ok(true)
            }
        }
    }

    /// Take the window back to where the walk began, when it moved it.
    ///
    /// # Errors
    /// [`PageError`] of the first operation on `page` that fails (a script of the walk that fails,
    /// or a page with no root element to measure, is [`PageError::Tool`]).
    pub async fn back(&mut self, page: &dyn Page) -> Result<(), PageError> {
        let Some(start) = self.start.filter(|_| self.moved) else {
            return Ok(());
        };
        self.to(page, start).await
    }

    /// Take the window's top to `top`, CSS pixels down the page, the way [`Walk::back`] goes.
    ///
    /// # Errors
    /// [`PageError`] of the first operation on `page` that fails (a script of the walk that fails,
    /// or a page with no root element to measure, is [`PageError::Tool`]).
    pub async fn window_to(page: &dyn Page, top: f64) -> Result<(), PageError> {
        Walk::new(0).to(page, top).await
    }

    /// Take the window's top to `top`.
    async fn to(&mut self, page: &dyn Page, top: f64) -> Result<(), PageError> {
        let at = stand(page).await?;
        if (at.top - top).abs() < 1.0 {
            return Ok(());
        }
        let after = self.turn(page, &at, top - at.top).await?;
        if (after.top - top).abs() >= 1.0 {
            scroll_by(page, top - after.top).await?;
        }
        Ok(())
    }

    /// The wheel turned by `by` pixels from where `at` stands, the pointer brought onto the page
    /// first.
    async fn turn(&mut self, page: &dyn Page, at: &Stand, by: f64) -> Result<Stand, PageError> {
        let (x, y) = if let Some(point) = self.pointer {
            point
        } else {
            let point = (in_the_middle(at.width), in_the_middle(at.view));
            page.pointer_move(point.0, point.1).await?;
            self.pointer = Some(point);
            point
        };
        read(page, ARM).await?;
        let started = Instant::now();
        let notches = notches(by);
        let notch = by.signum() * NOTCH_PX;
        let gap = SCREEN_MS * by.abs() / at.view.max(1.0) / f64::from(notches);
        let sent = (0..notches).map(|n| async move {
            // The hand's pace: a person's input, not a wait for the page.
            if n > 0 {
                let due = (f64::from(n) - random() * GAP_JITTER) * gap;
                #[expect(
                    clippy::disallowed_methods,
                    reason = "a notch of the wheel sent at a person's pace (about 50 ms a screen): input as a hand gives it, no wait for the page, whose scroll is waited for by `scrollend` or two frames at rest"
                )]
                tokio::time::sleep_until(started + Duration::from_secs_f64(due / 1000.0)).await;
            }
            page.wheel(x, y, 0.0, notch).await
        });
        futures::future::try_join_all(sent).await?;
        stand_of(&read(page, AT_REST).await?)
    }
}

/// How many notches turn the wheel `by` pixels: at least one.
fn notches(by: f64) -> u32 {
    ((by.abs() / NOTCH_PX).round() as u32).max(1)
}

/// A point between three and seven tenths of a side.
fn in_the_middle(side: f64) -> f64 {
    (side * (0.3 + 0.4 * random())).round()
}

/// A number in [0, 1).
fn random() -> f64 {
    fastrand::f64()
}

/// Where the window stands, as `[top, width, view, height]`.
const STAND: &str = "(() => { const r = document.scrollingElement ?? document.documentElement; \
     return [scrollY, innerWidth, innerHeight, r ? r.scrollHeight : null]; })()";

/// Armed before a scroll: `__nrRest()` resolves with where the window stands once the scroll came
/// to rest.
const ARM: &str = "(() => { let done = false; let end; \
     const rest = new Promise((resolve) => { end = () => { if (done) return; done = true; \
       const r = document.scrollingElement ?? document.documentElement; \
       resolve([scrollY, innerWidth, innerHeight, r ? r.scrollHeight : null]); }; }); \
     addEventListener('scrollend', end, { once: true }); \
     globalThis.__nrRest = () => { let last = NaN; \
       const frame = () => requestAnimationFrame(() => { \
         if (scrollY === last) end(); else { last = scrollY; frame(); } }); \
       frame(); return rest; }; \
     return true; })()";

/// Where the window stands once the scroll armed came to rest.
const AT_REST: &str = "__nrRest()";

/// The page's script scrolls the window down by `by` pixels at once.
async fn scroll_by(page: &dyn Page, by: f64) -> Result<Stand, PageError> {
    read(page, ARM).await?;
    let script = format!("scrollBy({{ top: {by}, left: 0, behavior: 'instant' }}), {AT_REST}");
    stand_of(&read(page, &script).await?)
}

async fn stand(page: &dyn Page) -> Result<Stand, PageError> {
    stand_of(&read(page, STAND).await?)
}

/// A script of the walk's: one that fails is the tool's.
async fn read(page: &dyn Page, script: &str) -> Result<serde_json::Value, PageError> {
    match page.read(script).await {
        Err(PageError::Misfit(m)) => Err(PageError::Tool(m)),
        read => read,
    }
}

fn stand_of(value: &serde_json::Value) -> Result<Stand, PageError> {
    if value.get(3).is_some_and(serde_json::Value::is_null) {
        return Err(PageError::Tool(
            "the page has no root element to measure its height by".into(),
        ));
    }
    let number = |i: usize| {
        value
            .get(i)
            .and_then(serde_json::Value::as_f64)
            .ok_or_else(|| PageError::Tool(format!("not where the window stands: {value}")))
    };
    Ok(Stand {
        top: number(0)?,
        width: number(1)?,
        view: number(2)?,
        height: number(3)?,
    })
}
