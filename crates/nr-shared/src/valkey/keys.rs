//! The Valkey key space.

use crate::learning::Of;
use crate::model::{GroupKey, ScraperKind, TaskId};
use crate::proxy_pool::ExitAddress;

/// The prefix of every key and channel, as the literal `concat!` takes.
macro_rules! prefix {
    () => {
        "nr"
    };
}

/// A key or channel of a fixed name: the prefix, `:` and `rest`.
macro_rules! fixed {
    ($rest:literal) => {
        concat!(prefix!(), ":", $rest)
    };
}

/// The prefix of every key and channel, which every name built here starts with.
const P: &str = prefix!();

// ---- timetables (`crate::sched`) -------------------------------------------

/// A timetable: a sorted set of its entries (JSON) scored by when each is due (unix ms).
pub fn timetable(name: &str) -> String {
    format!("{P}:sched:{name}")
}

/// Published (payload: the due unix ms) whenever an entry added to the [`timetable`] `name` is its
/// earliest, by the write that adds it.
pub fn timetable_added(name: &str) -> String {
    format!("{}{TIMETABLE_ADDED}", timetable(name))
}

/// What a [`timetable_added`] channel adds to its timetable's key.
pub const TIMETABLE_ADDED: &str = ":set";

// ---- pools (`crate::pool`) ---------------------------------------------------

/// A part of pool `pool`.
pub fn pool(pool: &str, part: &str) -> String {
    format!("{POOL_PREFIX}{pool}:{part}")
}

/// What every [`pool`] key starts with.
pub const POOL_PREFIX: &str = fixed!("pool:");

// ---- leases and minute counts (`crate::stores`) -----------------------------

/// A lease: its holder's token, expiring with the lease.
pub fn lease(name: &str) -> String {
    format!("{P}:lease:{name}")
}

/// Set of every name a lease was ever asked for.
pub const LEASES: &str = fixed!("leases");

/// Hash of a name's counts: unix minute -> count.
pub fn minute_counts(name: &str) -> String {
    format!("{P}:minute-counts:{name}")
}

// ---- pub/sub ---------------------------------------------------------------

/// Cancel fan-out to every scraper and parser.
pub const CH_CANCEL: &str = fixed!("cancel");

/// Published for every task once it is in Postgres and its live data is wiped, by the write that
/// wipes it.
pub const CH_TASK_ENDED: &str = fixed!("task:ended");

/// The answers to the sync requests of the planner instance that holds them (`TaskSpec::reply_to`).
pub fn ch_done(planner_id: &str) -> String {
    format!("{P}:done:{planner_id}")
}

// ---- registry --------------------------------------------------------------

/// Prefix of live service registrations.
pub const REGISTRY_PREFIX: &str = fixed!("reg:");

/// Set of registration keys, so readers list instances without scanning the keyspace.
pub const REGISTRY_INDEX: &str = fixed!("reg:index");

/// Pub/sub channel on which instances say they registered, beat, changed their status and withdrew
/// (`registry::heartbeat`).
pub const CH_REGISTRY: &str = fixed!("registry");

/// A live registration: its JSON under its id, expiring unless its instance beats again.
pub fn registration(id: &str) -> String {
    format!("{REGISTRY_PREFIX}{id}")
}

// ---- task state ------------------------------------------------------------

/// Live task hash (status, spec, plan, winner...).
pub fn task(id: TaskId) -> String {
    format!("{TASK_PREFIX}{id}")
}

/// What every [`task`] key starts with.
pub const TASK_PREFIX: &str = fixed!("task:");

/// Set of cancelled step ids.
pub fn task_cancel(id: TaskId) -> String {
    format!("{TASK_PREFIX}{id}{CANCEL_SUFFIX}")
}

/// What a [`task_cancel`] key adds to its task's key.
pub const CANCEL_SUFFIX: &str = ":cancel";

// ---- session pool (`crate::sessions`) ---------------------------------------

/// Hash of an origin's sessions: storage key -> JSON `sessions::PooledSession`.
pub fn sessions(origin: &str) -> String {
    format!("{P}:sessions:{origin}")
}

/// Hash of the sessions captured through a seed.
pub fn sessions_of_seed(seed_id: &str) -> String {
    format!("{P}:sessions-of-exit:{seed_id}")
}

/// Hash of how long an origin's sessions live for the tasks of each country, as measured.
pub fn session_lifetimes(origin: &str) -> String {
    format!("{P}:session-lifetimes:{origin}")
}

// ---- stored resources (`crate::resources`) ----------------------------------

/// JSON `resources::Head` of an entry (`resources::entry_key`).
pub fn resource_head(entry_key: &str) -> String {
    format!("{P}:res:head:{entry_key}")
}

/// The storage key of the body of a digest, set when the body was stored.
pub fn resource_body_put(digest: &str) -> String {
    format!("{P}:res:put:{digest}")
}

// ---- proxy pool ------------------------------------------------------------

/// Hash of every proxy seed: seed id -> JSON state (definition + health).
pub const PROXY_SEEDS: &str = fixed!("proxy:seeds");

/// Sorted set of healthy proxy seed ids scored by latency (lower is better).
pub const PROXY_RANK: &str = fixed!("proxy:rank");

/// Set when the proxy seed file has been loaded into [`PROXY_SEEDS`].
pub const PROXY_SEED_FILE_LOADED: &str = fixed!("proxy:seed-file-loaded");

// ---- seed data (`crate::seed`) --------------------------------------------

/// A kind of seed data's sets, each as it was loaded, uploaded or fetched.
pub fn seed_sets(kind: &str) -> String {
    format!("{P}:seed:{kind}:sets")
}

/// The names of a kind's sets, in the order its readers merge them (JSON), written with them in one
/// step.
pub fn seed_order(kind: &str) -> String {
    format!("{P}:seed:{kind}:order")
}

/// A new value on every write of a kind, published on [`CH_SEED`].
pub fn seed_version(kind: &str) -> String {
    format!("{P}:seed:{kind}:version")
}

/// Fixed-window counter of how often an exit's address was used against a site (its origin).
pub fn proxy_usage(address: &ExitAddress, origin: &str, window: u64) -> String {
    format!("{}{address}", proxy_usage_on(origin, window))
}

/// What the counter of every address's uses against a site in a window starts with
/// ([`proxy_usage`]), for a script that names the address itself.
pub fn proxy_usage_on(origin: &str, window: u64) -> String {
    format!("{P}:proxy:use:{origin}:{window}:")
}

/// Fixed-window counter of how often the seeds of a named group were used against a site, like
/// [`proxy_usage`].
pub fn proxy_group_usage(group: &GroupKey, origin: &str, window: u64) -> String {
    format!("{P}:proxy:group-use:{group}:{origin}:{window}")
}

/// Hash: seed id -> unix ms it was last given a step, on any site.
pub const PROXY_LAST_USED: &str = fixed!("proxy:last-used");

/// Sorted set of the steps running through an exit's address, on any site, of any kind.
pub fn proxy_running(address: &ExitAddress) -> String {
    format!("{PROXY_RUNNING}{address}")
}

/// What every address's set of the steps running through it starts with ([`proxy_running`]), for
/// a script that names the address itself.
pub const PROXY_RUNNING: &str = fixed!("proxy:running:");

/// Hash: seed id -> unix ms until which the seed is down: its proxy failed by itself.
pub const PROXY_DOWN: &str = fixed!("proxy:down");

/// Hash: seed id -> unix ms until which the seed is held up: its proxy held a step up on the way to
/// a site, any site.
pub const PROXY_HELD_UP: &str = fixed!("proxy:held-up");

/// Hash: seed id -> length in ms of the seed's last held-up mark, kept past the mark so the next
/// doubles it.
pub const PROXY_HELD_UP_WAIT: &str = fixed!("proxy:held-up-wait");

/// Hash of a site (origin): seed id -> unix ms until which the seed is slowed there by the site's
/// rate limit.
pub fn proxy_origin_slowed(origin: &str) -> String {
    format!("{P}:proxy:site-slowed:{origin}")
}

/// Hash of a site (origin): seed id -> length in ms of the seed's last slowing there, kept past the
/// slowing so the next rate limit doubles it.
pub fn proxy_origin_slow_wait(origin: &str) -> String {
    format!("{P}:proxy:site-slow-wait:{origin}")
}

/// Hash of a site (origin): seed id -> unix ms until which the seed is marked refused there.
pub fn proxy_origin_refused(origin: &str) -> String {
    format!("{P}:proxy:site-refused:{origin}")
}

/// Hash of a site (origin): seed id -> length in ms of the seed's last refusal mark there, kept
/// past the mark so the next refusal doubles it.
pub fn proxy_origin_refused_wait(origin: &str) -> String {
    format!("{P}:proxy:site-refused-wait:{origin}")
}

/// Hash of a site (origin): seed group (`model::GroupKey`) -> unix ms until which the group is left
/// out there.
pub fn proxy_origin_left_out(origin: &str) -> String {
    format!("{P}:proxy:site-left-out:{origin}")
}

/// Sorted set: the sites' origins with seed marks, scored by when the latest of them ends (unix
/// ms).
pub const PROXY_MARKED_ORIGINS: &str = fixed!("proxy:marked-sites");

/// Hash of a site (origin): the site's tokens of the rotating seeds
/// ([`crate::proxy_pool::ProxyStore::take_token`]), each as its address (`ExitAddress`: the seed's
/// id, `/` and the token) -> unix ms it was given, each field expiring with its window and the hash
/// with its last token.
pub fn site_tokens(origin: &str) -> String {
    format!("{P}:site-tokens:{origin}")
}

/// JSON `model::ProxyRef`: the exit a kind's recent success on an origin went through.
pub fn exit_of_origin(scraper: &ScraperKind, origin: &str) -> String {
    format!("{}{scraper}:{origin}", exit_of_origin_prefix())
}

/// What every [`exit_of_origin`] key starts with.
pub fn exit_of_origin_prefix() -> String {
    format!("{P}:proxy:exit:site:")
}

// ---- held state's changes (`crate::held`) ------------------------------------

/// A proxy seed's state written: `<id>\t<state JSON>`, or `<id>` when the seed was deleted.
pub const CH_HELD_SEEDS: &str = fixed!("held:seeds");

/// A seed mark's change ([`crate::proxy_pool::MarkSet`]).
pub const CH_HELD_MARKS: &str = fixed!("held:marks");

/// What a learning count wrote ([`crate::learning::Changed`]): `<hash>\t<field>\t<value>`, a line
/// each.
pub const CH_HELD_LEARNING: &str = fixed!("held:learning");

/// A change of the session pool ([`crate::sessions::Change`]).
pub const CH_HELD_SESSIONS: &str = fixed!("held:sessions");

/// An exit binding written: `<key>\t<ms left>\t<JSON>`.
pub const CH_HELD_EXITS: &str = fixed!("held:exits");

/// Site templates ([`crate::templates`]): a page filed, `filed\t<origin>\t<version>\t<JSON>`.
pub const CH_HELD_TEMPLATES: &str = fixed!("held:templates");

/// A kind of seed data written ([`crate::seed`]): `<kind>\t<its new version stamp>`.
pub const CH_SEED: &str = fixed!("seed:changed");

// ---- planner caches / schedules --------------------------------------------

/// Hash: a level of what is learned ([`crate::learning::Of`]), field `<row> <day> <counter>` ->
/// count, each field removed by Valkey `learning::KEPT_DAYS` after its day began.
pub fn learning(of: &Of) -> String {
    match of {
        Of::Site { country, key } => format!("{P}:learn:site:{country}:{key}"),
        Of::Vendor(vendor) => format!("{P}:learn:vendor:{vendor}"),
        Of::Everywhere { country } => format!("{P}:learn:everywhere:{country}"),
        Of::VendorOf(origin) => format!("{P}:learn:vendor-of:{origin}"),
    }
}

/// The level a key of [`learning`] names.
pub fn learning_of(key: &str) -> Option<Of> {
    let rest = key.strip_prefix(&format!("{P}:learn:"))?;
    let (level, rest) = rest.split_once(':')?;
    Some(match level {
        "site" => {
            let (country, key) = rest.split_once(':')?;
            Of::Site {
                country: country.to_string(),
                key: key.to_string(),
            }
        }
        "vendor" => Of::Vendor(rest.to_string()),
        "everywhere" => Of::Everywhere {
            country: rest.to_string(),
        },
        "vendor-of" => Of::VendorOf(rest.to_string()),
        _ => return None,
    })
}

/// Hash: template id -> JSON `templates::StoredTemplate` of an origin, each field expiring with its
/// template, and its version.
pub fn templates(origin: &str) -> String {
    format!("{P}:templates:{origin}")
}

/// Hash: what an origin keeps of the elements a request's selectors found
/// ([`crate::element_traces`]), fields `<place> <selector> trace`, `<place> <selector> missed` and
/// `<place> <selector> optional`, each forgotten `element_traces::KEPT_MS` after it was last
/// written.
pub fn element_traces(origin: &str) -> String {
    format!("{P}:element-traces:{origin}")
}

/// JSON `StepRecord` of a background (non-task) step, kept briefly for the part that set the step.
pub fn background_result(job_id: TaskId) -> String {
    format!("{P}:background-result:{job_id}")
}

/// Prefix of [`background_job`].
pub const BACKGROUND_JOB_PREFIX: &str = fixed!("background-job:");

/// JSON `ScrapeJob` of a background (non-task) step, kept while its item is in its pool, for the
/// scraper's claim to read.
pub fn background_job(job_id: TaskId) -> String {
    format!("{BACKGROUND_JOB_PREFIX}{job_id}")
}

/// Published (payload: the job id) by the write that keeps a background step's record
/// ([`background_result`]).
pub const CH_BACKGROUND_RESULTS: &str = fixed!("background-results");
