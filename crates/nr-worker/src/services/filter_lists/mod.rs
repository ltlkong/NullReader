//! Filter lists (EasyList syntax) downloaded by the worker and kept in Valkey as fetched seed data
//! ([`nr_shared::seed::fetched`]).

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use nr_shared::error::chain;
use nr_shared::retry::Backoff;
use nr_shared::sched::{self, Failed, TimetableStore};
use nr_shared::seed::fetched::{BLOCK_LISTS, NOTICE_LISTS};
use nr_shared::seed::{SeedStore, Take, fetched};
use nr_shared::stores::{BusError, Stores};
use nr_shared::time::Clock;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

/// How long (ms) a downloaded list is kept before it is downloaded again.
const KEPT_MS: u64 = 24 * 3_600_000;
/// The waits before the lists that could not be downloaded are tried again: 5 minutes, doubling
/// while they fail, up to a day.
const AGAIN: Backoff = Backoff::new(Duration::from_mins(5), Duration::from_millis(KEPT_MS));
/// How long a list's server has to answer, the whole text included.
const TIMEOUT: Duration = Duration::from_secs(60);

/// A kind of filter lists the worker downloads.
#[derive(Debug)]
pub(crate) struct Fetched {
    /// The fetched seed kind its texts are kept as.
    pub kind: &'static str,
    /// The name of its timetable.
    pub timetable: &'static str,
    /// What one of its lists is, in the log.
    pub what: &'static str,
    /// What one of its lists with no copy does, said loudly.
    pub without_copy: &'static str,
}

/// The block lists: the worker's configuration names them, and every scraper compiles them.
pub(crate) static BLOCK: Fetched = Fetched {
    kind: BLOCK_LISTS,
    timetable: "block-lists",
    what: "block list",
    without_copy: "THIS LIST BLOCKS NOTHING",
};

/// The notice lists: the worker's configuration names them, and every parser compiles them.
pub(crate) static NOTICE: Fetched = Fetched {
    kind: NOTICE_LISTS,
    timetable: "notice-lists",
    what: "notice list",
    without_copy: "THIS LIST TELLS NO NOTICE",
};

/// An entry of a kind's timetable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Due {
    /// Every list named: the daily download.
    All,
    /// These lists only: those that failed, or that have no copy.
    Only(BTreeSet<String>),
}

/// What a round asks of the network.
pub(crate) trait Download: Send + Sync + 'static {
    /// The text at `url`, or why there is none.
    fn text(&self, url: &str) -> impl Future<Output = Result<String, String>> + Send;
}

/// A plain HTTPS GET, no proxy.
pub(crate) struct Https(reqwest::Client);

impl Https {
    pub(crate) fn new() -> anyhow::Result<Self> {
        Ok(Self(nr_shared::http::outside(TIMEOUT).build()?))
    }
}

impl Download for Https {
    async fn text(&self, url: &str) -> Result<String, String> {
        let reply = self
            .0
            .get(url)
            .send()
            .await
            .map_err(|e| chain(&e).to_string())?;
        let reply = reply
            .error_for_status()
            .map_err(|e| chain(&e).to_string())?;
        let text = reply.text().await.map_err(|e| chain(&e).to_string())?;
        if text.trim().is_empty() {
            return Err("an empty list".into());
        }
        Ok(text)
    }
}

/// What a round brought: the texts downloaded, the lists that failed with why, and the copies to
/// drop (no longer named).
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Round {
    pub texts: Vec<(String, String)>,
    pub failed: Vec<(String, String)>,
    pub dropped: Vec<String>,
}

/// Download `due`'s lists among those named (`named`), all at once; `held`.
pub(crate) async fn round(
    download: &impl Download,
    named: &[String],
    held: &[String],
    due: &Due,
) -> Round {
    let wanted: Vec<&String> = named
        .iter()
        .filter(|a| match due {
            Due::All => true,
            Due::Only(only) => only.contains(*a),
        })
        .collect();
    let got = futures::future::join_all(wanted.iter().map(|a| download.text(a))).await;
    let mut round = Round {
        dropped: held
            .iter()
            .filter(|a| !named.contains(a))
            .cloned()
            .collect(),
        ..Round::default()
    };
    for (address, got) in wanted.into_iter().zip(got) {
        match got {
            Ok(text) => round.texts.push((address.clone(), text)),
            Err(why) => round.failed.push((address.clone(), why)),
        }
    }
    round
}

/// The lists of a kind failing now, each said loudly once per run of failures.
#[derive(Debug, Default)]
pub(crate) struct Failing(BTreeSet<String>);

impl Failing {
    /// Take what `round` brought of the lists of `of`; `held`: the addresses that had a copy before
    /// it.
    pub(crate) fn take(
        &mut self,
        of: &Fetched,
        round: &Round,
        held: &[String],
    ) -> Vec<(String, String)> {
        for (address, _) in &round.texts {
            if self.0.remove(address) {
                tracing::info!(list = %address, "{} downloaded again", of.what);
            }
        }
        let mut loud = Vec::new();
        for (address, why) in &round.failed {
            if self.0.insert(address.clone()) {
                let line = if held.contains(address) {
                    format!("not downloaded ({why}); its previous copy is kept")
                } else {
                    format!(
                        "not downloaded ({why}); no copy: {} until it is downloaded",
                        of.without_copy
                    )
                };
                loud.push((address.clone(), line));
            }
        }
        loud
    }
}

/// Download the lists of `of` at the addresses `named` when due, until `shutdown`; and the taker
/// that sets the lists with no copy due whenever the kind changes (one of the worker's seed takers,
/// [`nr_shared::seed::follow`]).
pub(crate) fn spawn(
    stores: &Stores,
    of: &'static Fetched,
    named: Arc<[String]>,
    shutdown: CancellationToken,
) -> anyhow::Result<Box<dyn Take>> {
    let lists = Lists {
        of,
        named,
        store: stores.seeds(),
        timetable: stores.timetable(of.timetable),
        download: Arc::new(Https::new()?),
        failing: Arc::default(),
        again: Arc::new(Mutex::new(AGAIN)),
        clock: stores.clock(),
    };
    let due = lists.clone();
    tokio::spawn(sched::run(
        lists.timetable.clone(),
        lists.clock,
        sched::Taking::Once,
        vec![Due::All],
        shutdown,
        move |entry: Due, now| {
            let lists = due.clone();
            async move { lists.due(entry, now).await.map_err(Failed::of) }
        },
    ));
    Ok(Box::new(Missing(lists)))
}

/// The kind of lists, the lists named, where they and their timetable are, how they are downloaded,
/// and which fail now.
#[derive(Clone)]
struct Lists {
    of: &'static Fetched,
    named: Arc<[String]>,
    store: Arc<dyn SeedStore>,
    timetable: Arc<dyn TimetableStore>,
    download: Arc<Https>,
    failing: Arc<Mutex<Failing>>,
    /// The waits before what failed is tried again.
    again: Arc<Mutex<Backoff>>,
    clock: Clock,
}

impl Lists {
    /// The addresses that have a copy.
    async fn held(&self) -> Result<Vec<String>, BusError> {
        let (_, names) = self.store.names(self.of.kind).await?;
        Ok(names.into_iter().collect())
    }

    fn failing(&self) -> std::sync::MutexGuard<'_, Failing> {
        self.failing.lock().expect("failing lock")
    }

    /// The lists named with no copy due now (but those failing, whose retry is set).
    async fn missing(&self) -> anyhow::Result<()> {
        let held = self.held().await?;
        let missing: BTreeSet<String> = {
            let failing = self.failing();
            self.named
                .iter()
                .filter(|a| !held.contains(*a) && !failing.0.contains(*a))
                .cloned()
                .collect()
        };
        if !missing.is_empty() {
            let now = self.clock.now_ms();
            self.timetable.schedule(&Due::Only(missing), now).await?;
        }
        Ok(())
    }

    /// Download what `due` names, taken at `now`; set the daily download and the retry of what
    /// failed.
    async fn due(&self, due: Due, now: u64) -> anyhow::Result<()> {
        if due == Due::All {
            let next = now + KEPT_MS;
            self.timetable.schedule(&Due::All, next).await?;
        }
        let held = self.held().await?;
        let round = round(self.download.as_ref(), &self.named, &held, &due).await;
        let loud = self.failing().take(self.of, &round, &held);
        for (address, line) in loud {
            tracing::error!(list = %address, "{} {line}", self.of.what);
        }
        if !round.texts.is_empty() || !round.dropped.is_empty() {
            let bytes: usize = round.texts.iter().map(|(_, t)| t.len()).sum();
            let version =
                fetched::write(&self.store, self.of.kind, &round.texts, &round.dropped).await?;
            tracing::info!(
                kind = self.of.kind,
                downloaded = round.texts.len(),
                failed = round.failed.len(),
                dropped = round.dropped.len(),
                bytes,
                %version,
                "filter lists written"
            );
        }
        if round.failed.is_empty() {
            self.again.lock().expect("again lock").reset();
        } else {
            let failed = round.failed.into_iter().map(|(a, _)| a).collect();
            let wait = self.again.lock().expect("again lock").next_wait();
            let next = now + wait.as_millis() as u64;
            self.timetable.schedule(&Due::Only(failed), next).await?;
        }
        Ok(())
    }
}

/// What sets the lists with no copy due.
struct Missing(Lists);

#[async_trait]
impl Take for Missing {
    fn takes(&self, kind: &str) -> bool {
        kind == self.0.of.kind
    }

    async fn take(&mut self) {
        if let Err(err) = self.0.missing().await {
            tracing::error!(
                kind = self.0.of.kind,
                error = %chain(&*err),
                "the filter lists with no copy were not set due"
            );
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/filter_lists/mod.rs"]
mod tests;
