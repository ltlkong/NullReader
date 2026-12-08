//! The shared measure of a route from what was learned of a site: each part's chance, a kind's and
//! a route's times, and a route's expected time, reckoned by one function ([`route`]) that the
//! planner's choice and the earning service's choice of an exit both call.

use strum::VariantArray as _;

use super::{Counts, Learned, Row, Rows, State};
use crate::model::{GroupKey, ScraperKind};

/// A part's chance before anything is known of it.
pub const EVEN_ODDS: f64 = 0.5;
/// How many routes a part's start weighs as.
const STARTING_WEIGHT: f64 = 2.0;

/// Where a part's row is read: a scope of what was learned of a site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// The page's template on the site.
    Template,
    /// The site (its origin).
    Site,
    /// The anti-bot vendor last seen on the site.
    Vendor,
    /// Every site of the country.
    Everywhere,
}

impl Scope {
    /// The rows of `learned` at this scope.
    pub fn rows(self, learned: &Learned) -> &Rows {
        match self {
            Scope::Template => &learned.template,
            Scope::Site => &learned.site,
            Scope::Vendor => &learned.vendor,
            Scope::Everywhere => &learned.everywhere,
        }
    }

    /// The site's own scopes: what it did, not what its like did.
    pub fn here(self) -> bool {
        matches!(self, Scope::Template | Scope::Site)
    }
}

/// Where an exit's or a group's row is read.
pub const EXIT_SCOPES: [Scope; 2] = [Scope::Site, Scope::Vendor];
/// Where a door's row is read.
pub const DOOR_SCOPES: [Scope; 1] = [Scope::Site];

/// A part's own row: its row at the first of `scopes` that judged it, and that scope.
pub fn own(learned: &Learned, row: &Row, scopes: &[Scope]) -> Option<(Counts, Scope)> {
    scopes.iter().find_map(|scope| {
        let counts = scope.rows(learned).get(row).copied()?;
        counts.judged().then_some((counts, *scope))
    })
}

/// An exit's or a group's own row ([`EXIT_SCOPES`]).
pub fn exit(learned: &Learned, row: &Row) -> Option<Counts> {
    own(learned, row, &EXIT_SCOPES).map(|(counts, _)| counts)
}

/// A seed's door's own row, or its group's ([`DOOR_SCOPES`]).
pub fn door(learned: &Learned, row: &Row) -> Option<Counts> {
    own(learned, row, &DOOR_SCOPES).map(|(counts, _)| counts)
}

/// The chance of a part with `passed` and `refused` that starts at `s`.
pub fn chance(passed: f64, refused: f64, s: f64) -> f64 {
    (STARTING_WEIGHT * s + passed) / (STARTING_WEIGHT + passed + refused)
}

/// The start of a part whose parent passed and refused so.
pub fn start(parent: Option<(f64, f64)>) -> f64 {
    parent.map_or(EVEN_ODDS, |(passed, refused)| {
        chance(passed, refused, EVEN_ODDS)
    })
}

/// A row's counts as read, and the scope they were read at ([`own`]).
type Read = Option<(Counts, Scope)>;

/// `parent`'s passes and refusals less those of `child`'s that are among them (2026-12-08: logic
/// fix). A node starts from its parent's counts less its own and then counts its own, so each
/// step's count enters a route's chance once. A row is the sum of its steps' counts, each day's
/// weighed alike on every row, and a step counted on a child row is counted on its parent row at
/// the same scope: a child read at its parent's scope is taken off whole. Read at the site under a
/// parent read at the page's template, it may hold steps of the site's other templates, which its
/// parent does not: taken off whole, clamped at none, no step counts twice, though some of the
/// parent's may count less. Read at the vendor under a parent read at the site's own scopes, it
/// was never judged on the site, so it holds none of its parent's steps.
fn less(parent: Read, child: Read) -> (f64, f64) {
    let Some((parent, at)) = parent else {
        return (0.0, 0.0);
    };
    let among = child
        .filter(|(_, child_at)| !(*child_at == Scope::Vendor && at.here()))
        .map_or_default(|(c, _)| c);
    (
        (parent.passed - among.passed).max(0.0),
        (parent.refused - among.refused).max(0.0),
    )
}

/// A row's passes alone: what speaks for a kept exit, whose refusals do not.
fn passes(read: Read) -> Read {
    read.map(|(c, at)| {
        let passes = Counts {
            passed: c.passed,
            ..Counts::default()
        };
        (passes, at)
    })
}

/// The row of `kind`'s new visitors through the seeds of `group`, when the operator named it and
/// the site judged it ([`EXIT_SCOPES`]).
fn group_row(learned: &Learned, kind: &ScraperKind, group: &GroupKey) -> Read {
    group.named().then(|| group.clone()).and_then(|group| {
        let row = Row::Group {
            scraper: kind.clone(),
            group,
        };
        own(learned, &row, &EXIT_SCOPES)
    })
}

/// The row of `kind` through `seed`, as a new visitor or `kept` ([`EXIT_SCOPES`]).
fn exit_row(learned: &Learned, kind: &ScraperKind, seed: &str, kept: bool) -> Read {
    let row = Row::Exit {
        scraper: kind.clone(),
        kept,
        seed: seed.to_string(),
    };
    own(learned, &row, &EXIT_SCOPES)
}

/// The node of `visitor`, a new visitor, through `seed` of `group` (2026-12-08: logic fix): from
/// its kind's start, its kind's counts less its group's (else its exit's); then, for a group the
/// operator named that the site judged, its group's counts less its exit's; then its exit's own.
/// Each level counts its own steps alone ([`less`]): an exit the site never judged is at its
/// group's node, and a group never judged at its kind's.
fn new_exit(learned: &Learned, visitor: &Visitor<'_>, seed: &str, group: &GroupKey) -> f64 {
    let group = group_row(learned, visitor.kind, group);
    let exit = exit_row(learned, visitor.kind, seed, false);
    let (passed, refused) = less(visitor.own, group.or(exit));
    let mut node = chance(passed, refused, visitor.start);
    if group.is_some() {
        let (passed, refused) = less(group, exit);
        node = chance(passed, refused, node);
    }
    let own = exit.map_or_default(|(c, _)| c);
    chance(own.passed, own.refused, node)
}

/// The node of `visitor`, carrying a session or on a warm page, through the exit `seed` of `group`
/// it was kept with (2026-12-08: logic fix). From even odds: what its kind's other states say for
/// its state (its new visitors' passes, [`kind_from`]) less its new visitors' passes through the
/// group (else through the seed); its kind's counts in its state less the kept exit's; the
/// passes of its new visitors through the group less those through the seed; those through the
/// seed; then the kept exit's own counts. A new visitor's refusals through the seed do not speak
/// against it: what it carries was kept through the seed. Each level counts its own steps alone
/// ([`less`]). A kept exit's row holds a session's and a warm page's steps alike, so taken off its
/// kind's in one state no step counts twice, though some may count less.
fn kept_exit(learned: &Learned, visitor: &Visitor<'_>, seed: &str, group: &GroupKey) -> f64 {
    let group = passes(group_row(learned, visitor.kind, group));
    let plain = passes(exit_row(learned, visitor.kind, seed, false));
    let kept = exit_row(learned, visitor.kind, seed, true);
    let (passed, refused) = less(visitor.from, group.or(plain));
    let mut node = chance(passed, refused, EVEN_ODDS);
    let (passed, refused) = less(visitor.own, kept);
    node = chance(passed, refused, node);
    if group.is_some() {
        let (passed, refused) = less(group, plain);
        node = chance(passed, refused, node);
    }
    let lifted = plain.map_or(0.0, |(c, _)| c.passed);
    node = chance(lifted, 0.0, node);
    let own = kept.map_or_default(|(c, _)| c);
    chance(own.passed, own.refused, node)
}

/// Every seed's door ([`Row::Door`]) at the first of [`DOOR_SCOPES`] that judged one, pooled.
fn doors_pooled(learned: &Learned) -> Read {
    DOOR_SCOPES.iter().find_map(|scope| {
        let mut pooled = Counts::default();
        for (row, c) in scope.rows(learned) {
            if matches!(row, Row::Door { .. }) {
                pooled.add_all(c, 1.0);
            }
        }
        pooled.judged().then_some((pooled, *scope))
    })
}

/// A seed's door on the site, as a new visitor through it meets it ([`seed_door`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Door {
    /// Its chance to let the seed's address in.
    pub chance: f64,
    /// Its time to turn the address away ([`failed_ms`]): what a failure at the door costs.
    pub failed_ms: Option<f64>,
}

/// The door of `seed`, of `group`, on the site (2026-12-08: logic fix), its chance and its time
/// each read the one way: its own counts, its group's door's for a group the operator named, and
/// every seed's door on the site pooled. Its chance: from even odds, the site's doors pooled less
/// its group's door (else less its own), then its group's door less its own, then its own, so each
/// step's count enters it once ([`less`]): a door never seen starts from what the site's doors
/// say. Its time to turn the address away is its own, else its group's door's, else the site's
/// doors' pooled.
pub fn seed_door(learned: &Learned, seed: &str, group: &GroupKey) -> Door {
    let row = Row::Door {
        seed: seed.to_string(),
    };
    let own_door = own(learned, &row, &DOOR_SCOPES);
    let of_group = group.named().then(|| group.clone()).and_then(|group| {
        let row = Row::GroupDoor { group };
        own(learned, &row, &DOOR_SCOPES)
    });
    let pooled = doors_pooled(learned);
    let (passed, refused) = less(pooled, of_group.or(own_door));
    let mut node = chance(passed, refused, EVEN_ODDS);
    if of_group.is_some() {
        let (passed, refused) = less(of_group, own_door);
        node = chance(passed, refused, node);
    }
    let counts = own_door.map_or_default(|(c, _)| c);
    let time = |read: Read| read.and_then(|(c, _)| failed_ms(&c));
    Door {
        chance: chance(counts.passed, counts.refused, node),
        failed_ms: time(own_door)
            .or_else(|| time(of_group))
            .or_else(|| time(pooled)),
    }
}

/// Where a kind's row is read, nearest first.
pub const KIND_SCOPES: [Scope; 3] = [Scope::Template, Scope::Site, Scope::Vendor];

/// A kind in a state's own row: at the first of [`KIND_SCOPES`] that judged it, and that scope.
pub fn kind_own(learned: &Learned, kind: &ScraperKind, state: State) -> Option<(Counts, Scope)> {
    let row = Row::Kind {
        scraper: kind.clone(),
        state,
    };
    own(learned, &row, &KIND_SCOPES)
}

/// What a kind in `state` starts from: what its other states did on the site (the template's rows,
/// else the site's), as far as they speak for this one ([`State::passes_of`],
/// [`State::refusals_of`]), and the scope it was read at.
pub fn kind_from(learned: &Learned, kind: &ScraperKind, state: State) -> Read {
    [Scope::Template, Scope::Site].into_iter().find_map(|scope| {
        let rows = scope.rows(learned);
        let mut spoken = Counts::default();
        for other in State::VARIANTS.iter().copied().filter(|s| *s != state) {
            let row = Row::Kind {
                scraper: kind.clone(),
                state: other,
            };
            if let Some(c) = rows.get(&row) {
                if state.passes_of(other) {
                    spoken.passed += c.passed;
                }
                if state.refusals_of(other) {
                    spoken.refused += c.refused;
                }
            }
        }
        (spoken.passed + spoken.refused > 0.0).then_some((spoken, scope))
    })
}

/// Where a kind in `state` starts: what its other states say for it ([`kind_from`]), from even
/// odds.
pub fn kind_start(learned: &Learned, kind: &ScraperKind, state: State) -> f64 {
    start(kind_from(learned, kind, state).map(|(c, _)| (c.passed, c.refused)))
}

/// A route's chance from its nodes' (2026-12-08: logic fix): its door's chance `door` (a new
/// visitor's through a seed) times its exit's node's `exit`, which starts from its kind's
/// ([`new_exit`], [`kept_exit`]); a route out directly, its kind's node's `kind`. The door is a
/// gate before the rest: a route passes only if the site lets its address in and then lets its
/// visitor pass. It replaces the geometric mean of the kind's node and the exit's, capped at the
/// kind's where the site judged the kind: an exit the site never judged started at even odds or at
/// its group's, and lifted a kind the site judged low (on realtor a browser's 0 for 7 to 0.27); the
/// cap only covered that start, which now starts from the kind.
fn route_chance(kind: f64, exit: Option<f64>, door: Option<f64>) -> f64 {
    exit.unwrap_or(kind) * door.unwrap_or(1.0)
}

/// The usual time to a page ready of a row: its whole pages' time, made longer by the pages it
/// collected not whole; none before a whole page.
pub fn usual_ms(c: &Counts) -> Option<f64> {
    (c.whole > 0.0).then(|| c.whole_ms / c.whole * collected_per_whole(c))
}

/// How many pages a row collected for each whole one, as `(collected + 1) / (whole + 1)`.
pub fn collected_per_whole(c: &Counts) -> f64 {
    (c.collected + 1.0) / (c.whole + 1.0)
}

/// The usual time to a failed end of a row: its refused steps' time on average; none before a
/// refusal's time was counted.
pub fn failed_ms(c: &Counts) -> Option<f64> {
    (c.refused > 0.0 && c.refused_ms > 0.0).then(|| c.refused_ms / c.refused)
}

/// How long a part ran at least, by its stopped steps: their time on average.
pub fn stopped_ms(c: &Counts) -> Option<f64> {
    (c.stopped > 0.0).then(|| c.stopped_ms / c.stopped)
}

/// The usual time to its document whole and parsed of a row (`Timings::document_ms`): its
/// documents' time on average; none before one came.
pub fn document_ms(c: &Counts) -> Option<f64> {
    (c.documents > 0.0).then(|| c.document_ms / c.documents)
}

/// A kind's times on a site in a state, before an exit's pace ([`kind_times`]).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct KindTimes {
    /// Its usual time to a page ready ([`usual_ms`]).
    pub usual_ms: Option<f64>,
    /// Its usual time to a failed end ([`failed_ms`]).
    pub failed_ms: Option<f64>,
    /// Its usual time to its document whole and parsed ([`document_ms`]): what its late bound
    /// waits for (`tasks.md`).
    pub document_ms: Option<f64>,
}

/// The times of `kind` in `state` on a site, each read one way (owner, 2026-12-08), in that state
/// alone at every scope (2026-12-08: logic fix):
///
/// * its own on the site: the template's row, else the site's;
/// * else the same time the site knows of its other kinds in the state, each made this kind's by
///   the ratio between the two kinds' times everywhere in the state, then the mean over those
///   kinds: never another scope's time as it is, and nothing from a kind either has no time of
///   everywhere;
/// * only where the site knows that time of no kind in the state, the vendor's, then everywhere.
///
/// The least over the kind's states, read before, gave a new visitor with no row of its own its
/// warm page's time, too short for its rank and its late bound. A new visitor's time is never a
/// kept state's: that would understate it. A kept state (a session, a warm page) with no time in
/// it at any scope is read as its kind's new visitor (2026-12-08: logic fix): a kept state is
/// never slower than a new visitor, so the new visitor's time bounds it from above until it learns
/// its own. With none, it would rank last on every site seen, never be taken, and never learn one.
pub fn kind_times(learned: &Learned, kind: &ScraperKind, state: State) -> KindTimes {
    KindTimes {
        usual_ms: kind_time(learned, kind, state, usual_ms),
        failed_ms: kind_time(learned, kind, state, failed_ms),
        document_ms: kind_time(learned, kind, state, document_ms),
    }
}

/// One time of `kind` in `state` on the site, by `time` of its rows ([`kind_times`]): in its
/// state, else, for a kept state, its new visitor's.
fn kind_time(
    learned: &Learned,
    kind: &ScraperKind,
    state: State,
    time: fn(&Counts) -> Option<f64>,
) -> Option<f64> {
    in_state(learned, kind, state, time).or_else(|| {
        (state != State::New)
            .then(|| in_state(learned, kind, State::New, time))
            .flatten()
    })
}

/// One time of `kind` read in `state` alone ([`kind_times`]).
fn in_state(
    learned: &Learned,
    kind: &ScraperKind,
    state: State,
    time: fn(&Counts) -> Option<f64>,
) -> Option<f64> {
    if let Some(ms) = site_time(learned, kind, state, time) {
        return Some(ms);
    }
    let mut others: Vec<&ScraperKind> = [Scope::Template, Scope::Site]
        .into_iter()
        .flat_map(|scope| scope.rows(learned).keys())
        .filter_map(|row| match row {
            Row::Kind { scraper, .. } if scraper != kind => Some(scraper),
            _ => None,
        })
        .collect();
    others.sort();
    others.dedup();
    let known: Vec<(&ScraperKind, f64)> = others
        .into_iter()
        .filter_map(|other| Some((other, site_time(learned, other, state, time)?)))
        .collect();
    if known.is_empty() {
        return [Scope::Vendor, Scope::Everywhere]
            .into_iter()
            .find_map(|scope| time_at(scope.rows(learned), kind, state, time));
    }
    let mine = time_at(&learned.everywhere, kind, state, time);
    let scaled: Vec<f64> = known
        .into_iter()
        .filter_map(|(other, ms)| {
            let theirs = time_at(&learned.everywhere, other, state, time).filter(|t| *t > 0.0)?;
            Some(ms * mine? / theirs)
        })
        .collect();
    (!scaled.is_empty()).then(|| scaled.iter().sum::<f64>() / scaled.len() as f64)
}

/// `time` of `kind` in `state` on the site: the template's row, else the site's.
fn site_time(
    learned: &Learned,
    kind: &ScraperKind,
    state: State,
    time: fn(&Counts) -> Option<f64>,
) -> Option<f64> {
    [Scope::Template, Scope::Site]
        .into_iter()
        .find_map(|scope| time_at(scope.rows(learned), kind, state, time))
}

/// `time` of `kind` in `state` in `rows`.
fn time_at(
    rows: &Rows,
    kind: &ScraperKind,
    state: State,
    time: fn(&Counts) -> Option<f64>,
) -> Option<f64> {
    let row = Row::Kind {
        scraper: kind.clone(),
        state,
    };
    rows.get(&row).and_then(time)
}

/// A route's times at its exit's pace ([`route_times`]).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RouteTimes {
    /// Its own usual time to a page ready: its kind in its state's on the site.
    pub own_ms: Option<f64>,
    /// The time it is taken to take to a page ready: its own, else its kind's.
    pub taken_ms: Option<f64>,
    /// Its time to a failed end: its own, else its kind's.
    pub failed_ms: Option<f64>,
    /// Its time to its document whole and parsed: its kind's in its state. None when nothing tells
    /// one: such a route has no late bound (`tasks.md`).
    pub document_ms: Option<f64>,
}

/// The times of a route at its exit's `pace`, from its kind in its state's row `own`
/// ([`kind_own`]) and its kind's times in its state `kind` ([`kind_times`]). Its own row's times
/// count only when the site itself judged it (owner, 2026-12-08: never another scope's time as it
/// is): else its kind's, made longer by the pages it collected not whole, and never shorter than
/// its stopped steps ran. Its time to its document is its kind's.
pub fn route_times(own: Option<&(Counts, Scope)>, kind: KindTimes, pace: f64) -> RouteTimes {
    let here = own.filter(|(_, scope)| scope.here()).map(|(c, _)| c);
    let own_ms = here.and_then(usual_ms).map(|ms| ms * pace);
    let taken_ms = own_ms.or_else(|| {
        let own = here.copied().unwrap_or_default();
        kind.usual_ms.map(|ms| {
            let taken = ms * pace * collected_per_whole(&own);
            taken.max(stopped_ms(&own).unwrap_or(0.0))
        })
    });
    let failed_ms = here
        .and_then(failed_ms)
        .or(kind.failed_ms)
        .map(|ms| ms * pace);
    RouteTimes {
        own_ms,
        taken_ms,
        failed_ms,
        document_ms: kind.document_ms.map(|ms| ms * pace),
    }
}

/// A route's expected time to a whole page (owner, 2026-12-08): its time `taken_ms`, and for each
/// failure its `chance` lets come before, `1 / chance - 1` of them, what the failure costs. A
/// failure at its `door` (a new visitor's through a seed) costs the door's time to turn the address
/// away (2026-12-08: logic fix); any other its time to a failed end `failed_ms`. Of every try,
/// `1 - door.chance` fail at the door and `door.chance - chance` past it. As built, a failure whose
/// time is not known costs what the route's others do, and with none known its time to a page. A
/// route with no time takes forever.
pub fn expected(
    taken_ms: Option<f64>,
    chance: f64,
    failed_ms: Option<f64>,
    door: Option<Door>,
) -> f64 {
    let Some(taken) = taken_ms else {
        return f64::INFINITY;
    };
    let failed = failed_ms.unwrap_or(taken);
    let (let_in, at_door_ms) = door.map_or((1.0, failed), |door| {
        (door.chance, door.failed_ms.unwrap_or(failed))
    });
    taken + ((1.0 - let_in) * at_door_ms + (let_in - chance) * failed) / chance
}

/// A kind in a state on a site, as the learned rows say of it: what is the same through every exit
/// it may go out through ([`route`]).
#[derive(Debug, Clone, Copy)]
pub struct Visitor<'a> {
    /// Its kind.
    pub kind: &'a ScraperKind,
    /// What it is to the site.
    pub state: State,
    /// Its own row, and the scope it was read at ([`kind_own`]).
    pub own: Option<(Counts, Scope)>,
    /// What its kind's other states say for it, and the scope it was read at ([`kind_from`]).
    pub from: Option<(Counts, Scope)>,
    /// Where its node starts: what its kind's other states say for it, from even odds
    /// ([`kind_start`]).
    pub start: f64,
    /// Its node's chance: its own row's counts from its start.
    pub chance: f64,
    /// Its times on the site ([`kind_times`]).
    pub times: KindTimes,
}

impl<'a> Visitor<'a> {
    /// `kind` in `state`, by `learned`.
    pub fn of(learned: &Learned, kind: &'a ScraperKind, state: State) -> Self {
        let own = kind_own(learned, kind, state);
        let from = kind_from(learned, kind, state);
        let start = start(from.map(|(c, _)| (c.passed, c.refused)));
        let counts = own.map_or_default(|(c, _)| c);
        Self {
            kind,
            state,
            own,
            from,
            start,
            chance: chance(counts.passed, counts.refused, start),
            times: kind_times(learned, kind, state),
        }
    }
}

/// The exit a route goes out through, as the learned rows read it: the seed a new visitor goes out
/// through, or the exit a session was captured through or a warm page was left on.
#[derive(Debug, Clone, Copy)]
pub struct Exit<'a> {
    /// Its seed's id.
    pub seed: &'a str,
    /// The group its seed is counted with.
    pub group: &'a GroupKey,
    /// Its pace: its speed over the healthy seeds' median (`proxy_pool::choice::pace`; 1 when not
    /// measured).
    pub pace: f64,
}

/// What the learned rows say of a route ([`route`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reckoned {
    /// Its chance to be let in ([`route_chance`]).
    pub chance: f64,
    /// The seed's door a new visitor through a seed meets on the site ([`seed_door`]).
    pub door: Option<Door>,
    /// Its times at its exit's pace ([`route_times`]).
    pub times: RouteTimes,
    /// Its expected time to a whole page ([`expected`]).
    pub expected: f64,
}

/// The route of `visitor` through `exit` (none: directly), by `learned`: the one reckoning of a
/// route, the planner's choice's and the earning service's choice of an earn's exit (2026-12-08:
/// one function, where each had assembled it line for line). A new visitor through a seed meets the
/// seed's door, and its exit's node is counted from its kind's through the seed's group
/// ([`new_exit`]); a visitor carrying a session or on a warm page goes out through the exit it was
/// kept with, whose node is counted from its kind's and the seed's new visitors' passes
/// ([`kept_exit`]). Each step's count enters its chance once ([`less`]). Its chance is the door's
/// times the exit's node ([`route_chance`]); its times are its own on the site, else its kind's in
/// its state, at its exit's pace ([`route_times`]).
pub fn route(learned: &Learned, visitor: &Visitor<'_>, exit: Option<Exit<'_>>) -> Reckoned {
    let new = visitor.state == State::New;
    let exit_node = exit.map(|exit| {
        if new {
            new_exit(learned, visitor, exit.seed, exit.group)
        } else {
            kept_exit(learned, visitor, exit.seed, exit.group)
        }
    });
    // A new visitor through a seed meets the seed's door on the site.
    let door = exit
        .filter(|_| new)
        .map(|exit| seed_door(learned, exit.seed, exit.group));
    let chance = route_chance(visitor.chance, exit_node, door.map(|door| door.chance));
    let pace = exit.map_or(1.0, |exit| exit.pace);
    let times = route_times(visitor.own.as_ref(), visitor.times, pace);
    Reckoned {
        chance,
        door,
        times,
        expected: expected(times.taken_ms, chance, times.failed_ms, door),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/learning/measure.rs"]
mod tests;
