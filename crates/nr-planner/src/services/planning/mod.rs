//! Planning a task each time a planner picks it. Planning writes nothing but the plan.
//!
//! With nothing running, a full choice of one route. With routes running, each new end at its
//! address brings one replacement; other ends add nothing. An unreadable store fails the planning:
//! a task is never planned as if a store were empty.

mod build;
mod capabilities;
#[cfg(test)]
#[path = "../../../tests/live/services/planning/mod.rs"]
mod live;
mod parses;
mod pick;
/// The routes the planner takes on made-up sites, for its tests.
#[cfg(test)]
#[path = "../../../tests/support/services/planning/route_sim/mod.rs"]
mod route_sim;

use async_trait::async_trait;
use nr_shared::bus::BusError;
use nr_shared::held::budget::SiteHoldings;
use nr_shared::learning::HeldLearning;
use nr_shared::model::{
    Failure, FailureReason, Feature, Format, Plan, ProxyKind, ScraperKind, SiteKeys, TaskEnd,
    TaskSpec,
};
use nr_shared::proxy_pool::Standing;
use nr_shared::proxy_pool::choice::{Exits, ProxyPool};
use nr_shared::registry::{Ladder, Snapshot};
use nr_shared::sessions::{Ask, HeldSessions};
use nr_shared::tasks::TaskSnapshot;

pub(crate) use self::capabilities::Rungs;
use self::capabilities::Serving;
use self::parses::ParseTimes;
use self::pick::Pick;
use super::Infra;
use super::choice::Kind;
use super::intake::{PlanError, PlanSource};
use super::sites::HeldSites;
use super::templates::HeldTemplates;

/// What a planner's pick of a task comes to.
#[derive(Debug)]
pub(crate) enum Planned {
    /// Write the task's plan: the steps set so far, then those added (`plan.steps[from..]`), with
    /// the ends weighed ([`Plan::heard`]).
    Write { plan: Plan, from: usize },
    /// The task fails with this, ended so for why its [`TaskEnd`] says.
    Fail(Failure, TaskEnd),
    /// Its deadline passed with nothing of it running.
    Deadline,
}

#[derive(Debug, Clone)]
pub(crate) struct PlanningService {
    infra: Infra,
    templates: HeldTemplates,
    learning: HeldLearning,
    sessions: HeldSessions,
    proxies: ProxyPool,
    /// The site actions a task whose request sent none is given.
    sites: HeldSites,
    /// `planner.ladder`: the kinds that serve user requests, in order.
    ladder: Ladder,
    /// The kind a sitemap file goes to.
    files: FileKind,
    /// The usual time of each format's parse, heard from the tasks this planner ends.
    parses: ParseTimes,
}

/// The one kind a crawl's or a map's robots.txt and sitemap files go to (`planner.files_kind`).
#[derive(Debug, Clone)]
pub(crate) struct FileKind {
    format: Format,
    ladder: Ladder,
}

impl FileKind {
    /// Children of `format` alone go to `kind`.
    pub(crate) fn new(format: Format, kind: ScraperKind) -> Self {
        Self {
            format,
            ladder: Ladder(vec![kind]),
        }
    }

    /// The kinds a task asking `formats` is served by.
    pub(crate) fn rungs<'a>(
        &'a self,
        child: bool,
        formats: &[Format],
        ladder: &'a Ladder,
    ) -> Rungs<'a> {
        if child && formats == std::slice::from_ref(&self.format) {
            Rungs::FileKind(&self.ladder)
        } else {
            Rungs::Ladder(ladder)
        }
    }
}

impl PlanningService {
    #[expect(
        clippy::too_many_arguments,
        reason = "each is a store or a key planning reads, given once at start"
    )]
    pub(crate) fn new(
        infra: Infra,
        templates: HeldTemplates,
        learning: HeldLearning,
        proxies: ProxyPool,
        sites: HeldSites,
        held: &SiteHoldings,
        ladder: Ladder,
        files: FileKind,
    ) -> Self {
        let sessions = HeldSessions::new(infra.sessions.clone(), infra.clock, held);
        Self {
            infra,
            templates,
            learning,
            sessions,
            proxies,
            sites,
            ladder,
            files,
            parses: ParseTimes::default(),
        }
    }

    /// Hold what planning reads, kept by the changes their writers publish, until `shutdown`.
    pub(crate) async fn follow(&self, shutdown: tokio_util::sync::CancellationToken) {
        tokio::join!(
            self.templates.follow(shutdown.clone()),
            self.learning.follow(shutdown.clone()),
            self.proxies.follow(shutdown.clone()),
            self.sessions.follow(shutdown),
        );
    }

    async fn build(
        &self,
        spec: &TaskSpec,
        task: Option<&TaskSnapshot>,
    ) -> Result<Planned, PlanError> {
        let planned = task.and_then(|t| t.plan.as_ref());
        // The actions the task runs: the site actions it is given, else its request's own.
        let site_actions = self.sites.sites().for_task(spec, planned);
        let actions = site_actions
            .as_ref()
            .map_or(&spec.actions, |given| &given.steps);
        let snap = self.infra.directory.snapshot();
        let exits = self.proxies.exits(&spec.origin);
        let rungs = self
            .files
            .rungs(spec.parent.is_some(), &spec.formats, &self.ladder);
        let kinds = capabilities::candidates(&snap, &spec.formats, actions, rungs, exits);
        let kinds = match kinds {
            Ok(kinds) => kinds,
            Err(failure) => return Ok(Planned::Fail(failure, TaskEnd::NoRoute)),
        };
        // Who makes each requested format, decided once here for every kind a step may run on.
        let mut work = Vec::with_capacity(kinds.len());
        for Serving { scraper: kind, .. } in &kinds {
            match snap.assign(kind, &spec.formats) {
                Ok(assignment) => work.push((kind.clone(), assignment)),
                Err(format) => {
                    return Ok(Planned::Fail(
                        Failure::new(
                            FailureReason::Unavailable,
                            format!("no live producer makes {format} on {kind}"),
                        ),
                        TaskEnd::NoRoute,
                    ));
                }
            }
        }

        // The inputs are held in memory or read in as few round trips as their dependencies allow.
        let template = async {
            match planned {
                Some(plan) => Ok(plan.site.template.clone()),
                None => self.templates.match_url(&spec.origin, &spec.url).await,
            }
        };
        let (template, healthy, full) =
            tokio::join!(template, self.proxies.healthy(), self.full(&snap, &kinds),);
        let template =
            template.map_err(|e| PlanError::new("the site's templates could not be read", e))?;
        let full = full.map_err(|e| PlanError::new("the steps waiting could not be read", e))?;
        let site = SiteKeys {
            origin: spec.origin.clone(),
            template,
        };
        let now = self.infra.clock.now_ms();
        let seeds = async {
            let healthy = healthy?;
            self.proxies.on_site(healthy, &site, now).await
        };
        let (learned, sessions, seeds) = tokio::join!(
            self.learning.learned(Some(&spec.country), &site),
            self.sessions.site(&site.origin),
            seeds,
        );
        let sessions = sessions
            .map_err(|e| PlanError::new("the session pool could not be read for the site", e))?;
        let learned = learned
            .map_err(|e| PlanError::new("what was learned of the site could not be read", e))?;
        let seeds = seeds.map_err(|e| PlanError::new("the seeds could not be read", e))?;

        // The site's sessions that can be lent to this request now, by what its seeds can do now.
        let sessions = sessions.pick(&Ask {
            country: &spec.country,
            seeds: &seeds,
            exits,
            now_ms: now,
        });
        let options: Vec<Kind> = kinds
            .iter()
            .map(
                |Serving {
                     scraper: kind,
                     class,
                     rung,
                 }| {
                    let accepts_proxy = snap.kind_accepts(kind, Feature::Proxy);
                    // The warm state an instance of the kind advertised on the origin whose exit
                    // can be used now (the most free first).
                    let warm = snap
                        .warm_on(&site.origin, kind)
                        .into_iter()
                        .find(|page| match &page.key.exit {
                            Some(exit) => {
                                (accepts_proxy || exit.proxy.kind == ProxyKind::Local)
                                    && exit.standing(&seeds, now) == Standing::Usable
                            }
                            None => exits == Exits::Direct,
                        })
                        .cloned();
                    Kind {
                        scraper: kind.clone(),
                        class: *class,
                        accepts_proxy,
                        accepts_session: snap.kind_accepts(kind, Feature::Session),
                        session: None,
                        warm,
                        rung: *rung,
                        full: full.contains(kind),
                    }
                },
            )
            .collect();
        let lend = |kind: &ScraperKind, class, through_proxies, dead: &[String]| {
            sessions
                .for_step(kind, class, through_proxies, dead)
                .cloned()
        };
        // What the task keeps back of the time it gives a route.
        let parsed = work
            .iter()
            .flat_map(|(_, assignment)| &assignment.conversions)
            .flat_map(|conversion| &conversion.formats);
        let kept = self.parses.kept(parsed);
        let pick = Pick {
            spec,
            task,
            site,
            site_actions,
            kinds: options,
            lend: &lend,
            ladder: rungs.ladder(),
            seeds: &seeds,
            exits,
            learned: &learned,
            limit: self.proxies.limit(),
            seed_limit: self.proxies.seed_limit(),
            lifetime_ms: sessions.lifetime_ms,
            sessions_left_out: sessions.note(),
            work: &work,
            now_ms: now,
            budget_ms: self.infra.clock.remaining(spec.deadline_at_ms).as_millis() as u64,
            kept,
        };
        Ok(pick::planned(pick))
    }

    /// The kinds of `kinds` with no free place.
    async fn full(&self, snap: &Snapshot, kinds: &[Serving]) -> Result<Vec<ScraperKind>, BusError> {
        let taken = kinds
            .iter()
            .filter(|s| snap.free.get(&s.scraper).copied().unwrap_or(0) == 0)
            .map(|Serving { scraper: kind, .. }| async move {
                let waiting = self.infra.tasks.steps_waiting(kind).await?;
                Ok::<_, BusError>((waiting > 0).then(|| kind.clone()))
            });
        let taken = futures::future::try_join_all(taken).await?;
        Ok(taken.into_iter().flatten().collect())
    }
}

#[async_trait]
impl PlanSource for PlanningService {
    async fn plan(
        &self,
        spec: &TaskSpec,
        task: Option<&TaskSnapshot>,
    ) -> Result<Planned, PlanError> {
        self.build(spec, task).await
    }

    fn ended(&self, task: &TaskSnapshot) {
        self.parses.heard(&task.parses);
    }
}
