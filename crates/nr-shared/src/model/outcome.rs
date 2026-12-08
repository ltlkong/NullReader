use serde::{Deserialize, Serialize};

use super::{
    CheckId, ContentKind, Format, NotMade, RouteState, ScraperKind, ServedFrom, SessionRef,
    SiteKeys, StepId, TaskId, Verdict,
};

/// Why a step failed, one meaning each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, strum::IntoStaticStr)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum FailureReason {
    /// The site turned the visitor away: a block, a page withheld, a refusal status, a check not
    /// passed.
    Blocked,
    /// The site showed a check only a person gets past, not passed.
    Captcha,
    /// The site turned the exit's address away.
    ExitRefused,
    /// The site limited the exit's requests (a `429`, a rate-limit page).
    RateLimited,
    /// The site refused the session the step carried, which had led to whole pages before: it
    /// expired.
    SessionExpired,
    /// The session the step was planned with could not be used.
    SessionUnusable,
    /// The page came, its content not all there: the site's page not whole.
    NotWhole,
    /// The engine could not make the render the page needed.
    RenderFailed,
    /// The site answered with a status that is no page.
    HttpStatus,
    /// The site says the address asked for does not exist: the request's.
    NoSuchPage,
    /// The site answered with no content.
    EmptyBody,
    /// The reply is no page the scraper takes as one.
    NotAPage,
    /// The host name does not resolve, going out directly: the request's address.
    NoSuchHost,
    /// The exit's proxy could not resolve the host name.
    ExitDns,
    /// The connection to the site failed or broke on the way, through the step's exit (the local
    /// address's too): the exit's proxy did not reach the site (its tunnel answered with a status
    /// that is no refusal of its own, or with none heard).
    Connect,
    /// The exit's proxy itself could not be used.
    ProxyUnavailable,
    /// The exit's proxy refused, by its own word, to open the way to this destination (a `403` or
    /// a redirect to its tunnel).
    ProxyConnect,
    /// The TLS handshake with the site failed.
    Tls,
    /// The time the planner gave ran out (a step's deadline, the task's); `waited_on` says where it
    /// went.
    Timeout,
    /// No scraper or parser took the work from its pool before its deadline.
    NotTaken,
    /// The task's traffic is spent.
    UsageLimit,
    /// A warm route's warm state was gone when its step began.
    NoParkedPage,
    /// A cached route's stored page was gone when the planner ran its step.
    NoStoredPage,
    /// The step or parse was stopped: it lost the race, or its task was over.
    Canceled,
    /// An action of the request does not fit the page (its target is not there): the request's.
    ActionMisfit,
    /// An action the site's own program or site actions run does not fit the page: the site's.
    SiteActionMisfit,
    /// The page went to another document under an action.
    PageMoved,
    /// A solver unit could not pass the check.
    Unsolved,
    /// No request can be made of the address asked for, or a crawl cannot write the address its
    /// page replied at.
    BadAddress,
    /// No format the task asked for can be made of what the page's reply is: the request's.
    NotMade,
    /// The site's robots.txt disallows the address, which the request keeps to.
    Disallowed,
    /// Converting the page into a requested format failed.
    Parser,
    /// Storing or reading a file failed.
    Storage,
    /// A part of the service the work needed was not running or could not be reached.
    Unavailable,
    /// The page or an output is larger than a limit this deployment configured.
    TooLarge,
    /// The scraper itself failed.
    Engine,
    /// The scraper or parser that took the work stopped or lost its connection before reporting.
    Lost,
    /// Something else broke inside the service.
    Internal,
}

impl FailureReason {
    /// The name as written (`rate_limited`).
    pub fn as_str(self) -> &'static str {
        self.into()
    }

    /// Whom a failure for this reason is held against: derived from the reason, never written by
    /// anyone.
    pub fn blame(self) -> Blame {
        use FailureReason as R;
        match self {
            R::Blocked
            | R::Captcha
            | R::NotWhole
            | R::HttpStatus
            | R::EmptyBody
            | R::Tls
            | R::SiteActionMisfit
            | R::PageMoved
            | R::Unsolved
            | R::RateLimited => Blame::Site,
            R::ExitRefused | R::ExitDns | R::Connect | R::ProxyUnavailable | R::ProxyConnect => {
                Blame::Exit
            }
            R::SessionExpired | R::SessionUnusable => Blame::Session,
            R::NoSuchPage
            | R::NoSuchHost
            | R::ActionMisfit
            | R::BadAddress
            | R::NotMade
            | R::Disallowed => Blame::Request,
            R::Timeout
            | R::NotTaken
            | R::UsageLimit
            | R::NoParkedPage
            | R::NoStoredPage
            | R::Canceled => Blame::Planner,
            R::RenderFailed
            | R::NotAPage
            | R::Parser
            | R::Storage
            | R::Unavailable
            | R::TooLarge
            | R::Engine
            | R::Lost
            | R::Internal => Blame::Service,
        }
    }
}

/// Whom a failure is held against, as its reason says ([`FailureReason::blame`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, strum::IntoStaticStr)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum Blame {
    /// The target site's reply.
    Site,
    /// The exit the step went out through.
    Exit,
    /// The session the step carried.
    Session,
    /// The request itself.
    Request,
    /// The budgets the planner gave (time, traffic), or a view of its that was out of date.
    Planner,
    /// Our own parts: a scraper, a renderer, a parser, storage, the worker, Valkey, Postgres, a
    /// fault in our code.
    Service,
}

impl Blame {
    /// The name as written (`site`).
    pub fn as_str(self) -> &'static str {
        self.into()
    }
}

/// What a judged reply that does not fail its step is to it, as the judge says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    /// The page the step is for (for a background session step: a reply the session got).
    Page,
    /// The site's own answer that there is no such page: a `404` judged `not-found`.
    NotFound,
}

/// Whom the site turned away when it refused a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// The visitor: its kind in its state (a check not passed, a block, a page withheld).
    Visitor,
    /// The address it came from, the exit's: the seed it went out through.
    Address,
}

/// Why a step or a task did not succeed: its reason, one meaning each, and the facts its writer
/// saw.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Failure {
    /// What went wrong.
    pub reason: FailureReason,
    /// What happened, in words, with credentials in URLs masked.
    pub message: String,
    /// `RateLimited` only: how long the site asked to wait, when it said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_after_ms: Option<u64>,
    /// The vendor the refused reply came through, when the judge named one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vendor: Option<String>,
    /// A challenge's kind of check, when the reply was one. Boxed: a
    /// failure is the error of most of the planning and the parsing, and
    /// stays small (clippy's `result_large_err`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<Box<CheckId>>,
    /// What the step or task waited on when it stopped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waited_on: Option<Box<WaitedOn>>,
}

/// What a task or step was waiting on when it stopped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum WaitedOn {
    /// A planner: the task was not planned yet.
    Planner,
    /// A scraper of this kind to take the step from its pool.
    Scraper {
        /// The kind the step was set in the pool of.
        #[cfg_attr(feature = "openapi", schema(value_type = String))]
        #[serde(rename = "kind")]
        scraper: ScraperKind,
    },
    /// The scraper of this kind that took the step, before the page was fetched or after it was
    /// handed on (starting, reporting).
    Step {
        /// The kind of the scraper that took the step.
        #[cfg_attr(feature = "openapi", schema(value_type = String))]
        #[serde(rename = "kind")]
        scraper: ScraperKind,
    },
    /// The exit: its proxy had not yet opened the way to the site (its answer to the tunnel's
    /// `CONNECT` not come), or gave it up with its own server error.
    Exit,
    /// The site: the page was being fetched, rendered or read.
    Site,
    /// A parser converting the page into the formats it makes.
    Parser {
        /// The parser type.
        parser: String,
    },
    /// The worker storing the step's outputs.
    Storage,
    /// The worker handing over the session bundle the step was planned with.
    Session,
}

impl Failure {
    /// The message is masked here because it is built from external error text and ends up in logs,
    /// Postgres and API answers.
    pub fn new(reason: FailureReason, message: impl Into<String>) -> Self {
        Self {
            reason,
            message: crate::mask::mask_text(&message.into()),
            retry_after_ms: None,
            vendor: None,
            check: None,
            waited_on: None,
        }
    }

    /// A failure inside the service itself (`Internal`), its message masked as `new` masks it.
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(FailureReason::Internal, message)
    }

    /// Whom it is held against, as its reason says.
    pub fn blame(&self) -> Blame {
        self.reason.blame()
    }

    /// The same failure, its message said after `words` (`<words>: <message>`).
    #[must_use]
    pub fn said_after(&self, words: &str) -> Self {
        Self {
            message: format!("{words}: {}", self.message),
            ..self.clone()
        }
    }

    /// The same failure, saying what was being waited on.
    #[must_use]
    pub fn waiting_on(mut self, on: WaitedOn) -> Self {
        self.waited_on = Some(Box::new(on));
        self
    }
}

/// How long the phases of a step took, as the scraper measured them on its monotonic clock.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timings {
    /// From the engine starting the fetch until the document's reply came.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttfb_ms: Option<u64>,
    /// From the reply until the detection rules had judged the document and it was released to the
    /// outputs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold_ms: Option<u64>,
    /// Light steps only: the renderer's time on a document the rules judged incomplete (a
    /// JavaScript shell), from handing it the page until it returned the drawn document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub render_ms: Option<u64>,
    /// A page the scraper ran, from the engine starting the fetch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit_ms: Option<u64>,
    /// Until that document was parsed (its DOMContentLoaded).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dom_content_loaded_ms: Option<u64>,
    /// From the scraper taking the step until its document came whole and was parsed (owner,
    /// 2026-12-08): its page's first DOMContentLoaded, a browser's or a renderer's; a reply taken as
    /// it was sent, which nothing parses, at the end of its body. The stage a late route is told
    /// by (`Step::late_after_ms`), and its kind's time to its document learned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document_ms: Option<u64>,
    /// Until the page's last document was first ready: the rules of a live page found it at rest,
    /// or its time to become ready was up; what was done on it after (actions, the walk) is not in
    /// it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready_ms: Option<u64>,
    /// The readiness rule of a live page that held it last; absent when none held it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready_held_by: Option<String>,
    /// From the engine starting the fetch until the whole document was read and passed on to the
    /// outputs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetch_ms: Option<u64>,
    /// From the document's release until the worker confirmed the last output the scraper stores
    /// itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub store_ms: Option<u64>,
    /// From the scraper taking the step until its record was known.
    pub total_ms: u64,
}

impl Timings {
    /// The time to the step's page, the route's time: until its last document was first ready,
    /// else until its document was read whole, else the step's whole time.
    pub fn page_ms(&self) -> u64 {
        self.ready_ms.or(self.fetch_ms).unwrap_or(self.total_ms)
    }
}

/// What became of the requests of a page a scraper ran ([`StepRecord::requests`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PageRequests {
    /// Sent: through the step's session (light), or as the browser told them (heavy), those blocked
    /// not counted.
    pub sent: u64,
    /// Kept from going out by the interception.
    pub blocked: u64,
    /// An anti-bot vendor's requests not sent (light).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub vendor_requests: u64,
    /// Another site's requests not sent by a page that sends only its own site's (a sister site's
    /// too) and its anti-bot vendors' (heavy, a page that loads the least: an earn).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub other_site: u64,
    /// The hosts of those requests, each once, by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other_site_hosts: Vec<String>,
    /// An anti-bot vendor's scripts that came and were not given to the page (light).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub vendor_scripts: u64,
    /// Given to the page from the stored resources ([`crate::resources`]), not sent.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub from_store: u64,
    /// The bytes of the bodies given from the stored resources.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub from_store_bytes: u64,
    /// Style sheets the page asked for again, given from memory as its document's load of each
    /// brought it, not sent (light).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub from_memory: u64,
    /// The bytes of the bodies given from memory.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub from_memory_bytes: u64,
    /// Sent, with what came back offered to the stored resources to keep.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub offered: u64,
    /// Failed unasked: paused with a body the browser could not give.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub body_unread: u64,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's `skip_serializing_if` passes the field by reference"
)]
fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// How a `loop` of a step's actions went ([`StepRecord::loops`], [`super::Action::Loop`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LoopRun {
    /// The loop's place among the actions the step ran (its request's, or its site actions').
    pub action: usize,
    /// The turns it ran whole.
    pub turns: u32,
    /// Why it ended before its `times` turns: the turn and the action of it whose target the page
    /// lacked; none when it ran them all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<String>,
}

/// A stored output of a task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artifact {
    /// The format it is.
    pub format: Format,
    /// The key it is stored under, by which it is fetched.
    pub storage_key: String,
    /// Size of the content in bytes.
    pub size: u64,
    /// Media type of the content.
    pub content_type: String,
}

/// The file a step stored for its parses, once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredDocument {
    /// The kind of file it is, as its reply is.
    #[serde(rename = "kind")]
    pub content: ContentKind,
    /// The key it is stored under, by which it is read.
    pub storage_key: String,
    /// Its size in bytes.
    pub size: u64,
    /// The charset it is written in, where known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charset: Option<String>,
    /// The snapshots the request's `capture` actions took of the page, in the order taken, each
    /// stored as a file of the step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub snapshots: Vec<StoredSnapshot>,
    /// The style sheets the page links to that the step read, in the page's order, each stored as
    /// a file of the step, for the parses that read how the page looks ([`super::Step::sheets`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sheets: Vec<StoredSheet>,
}

/// A style sheet a step's page links to, stored beside its document ([`StoredDocument::sheets`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredSheet {
    /// Its address, as the page's link names it, absolute.
    pub url: String,
    /// The key it is stored under, by which it is read.
    pub storage_key: String,
    /// Its size in bytes.
    pub size: u64,
}

/// A snapshot a `capture` action took of a step's page ([`super::Action::Capture`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredSnapshot {
    /// The capture's name, by which a selector reads it.
    pub name: String,
    /// The key it is stored under, by which it is read.
    pub storage_key: String,
    /// Its size in bytes.
    pub size: u64,
}

/// A step set in its pool and given up without a record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GivenUpStep {
    /// The step's id in its task's plan.
    pub step_id: StepId,
    /// The failure it was given up with.
    pub failure: Failure,
}

/// Everything a scraper knows after running a step.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepRecord {
    /// The task the step was for.
    pub task_id: TaskId,
    /// The step's id in its task's plan.
    pub step_id: StepId,
    /// The scraper kind that ran the step.
    #[serde(rename = "kind")]
    pub scraper: ScraperKind,
    /// The scraper instance that ran the step (its registry id).
    #[serde(default)]
    pub instance: String,
    /// When that scraper claimed the step from its pool (unix ms).
    #[serde(default)]
    pub claimed_at_ms: u64,
    /// The URL fetched, after redirects once the response arrived.
    pub url: String,
    /// The site the step's page belongs to, as its plan named it.
    pub site: SiteKeys,
    /// The id of the proxy seed the step went out through; absent when it was given none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_id: Option<String>,
    /// The site's token of the rotating seed the step went out through: the one address the site
    /// sees from the seed while it lives, which the step's end drops when its row says so
    /// (`nr_shared::tasks::ends::Row::drops_site_token`); absent through any other exit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site_token: Option<String>,
    /// What the step was to the site as it ran.
    pub state: RouteState,
    /// Who a light step presented itself as.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<String>,
    /// The HTTP status of the document's reply; absent when no reply came.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http_status: Option<u16>,
    /// The judge's verdict on the page; absent when the step stopped before a page was judged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<Verdict>,
    /// The page of the document the step ended on opened to the step.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub page_opened: bool,
    /// The check a document of the step showed before a later document of it opened as its page:
    /// the visitor was put to that check and got past it. A session the step carried had lost what
    /// it held when it was earned (its earn ended at the first document that showed no check), so
    /// it was refused at its age, whatever the step then ended with (owner, 2026-12-08;
    /// `nr_shared::tasks::ends::session_dies`). Absent when no check stood before the page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passed_check: Option<CheckId>,
    /// What the page a stopped step stood on came to (its failure's row learns it stopped: a
    /// timeout, a cancel; `nr_shared::tasks::ends`): the reason of the failure the judge's outcome
    /// makes of that page as it was judged last, as it would end a step on it, read by learning as
    /// an ended step's reason is (`learning::said`; 2026-12-08: logic fix). Absent when that
    /// judgement makes none, no page was judged, the page was handed over, or the step was not
    /// stopped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_on: Option<FailureReason>,
    /// What the judge said its reply is to the step, once it succeeded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<Answer>,
    /// Why the step did not succeed; absent when it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
    /// Where the step stood when it went late (its document not whole and parsed in its time,
    /// `Step::late_after_ms`, or its way through its exit not open in its time,
    /// `Step::exit_late_after_ms`): its exit, the site or its own scraper; absent when it never
    /// did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub late: Option<WaitedOn>,
    /// How long each phase of the step took.
    pub timings: Timings,
    /// Bytes of the page's document read.
    pub bytes: u64,
    /// The bytes the step sent and received through its exit (or directly, with none).
    #[serde(default)]
    pub traffic_bytes: u64,
    /// The outputs the step stored itself, one per format of its own share of the task's formats
    /// (`Step::work`).
    #[serde(default)]
    pub artifacts: Vec<Artifact>,
    /// The document the step stored for the parses its task's formats need, once it succeeded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document: Option<StoredDocument>,
    /// The formats of the task that its page could not be made into, once it succeeded, each with
    /// why.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_made: Vec<NotMade>,
    /// Session bundle captured by this step, already stored in the pool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_captured: Option<SessionRef>,
    /// Why the session the step was to capture was not captured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capture_failure: Option<Failure>,
    /// What became of the requests of a page the scraper ran; absent for a document fetched alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requests: Option<PageRequests>,
    /// How each `loop` of the actions the step ran went, in their order, once they were done.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub loops: Vec<LoopRun>,
    /// What the step's scraper noted of it for whoever reads the task: a style sheet of its page
    /// left out, and why.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// The earlier step whose stored page the step took, when it was served from the cache: its
    /// page, artifacts and document are that step's, their storage keys referenced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub served_from: Option<ServedFrom>,
}

impl StepRecord {
    /// Succeeded: it ended with no failure.
    pub fn ok(&self) -> bool {
        self.failure.is_none()
    }

    /// Succeeded with its page judged whole.
    pub fn whole(&self) -> bool {
        self.ok() && self.verdict.as_ref().is_some_and(Verdict::is_whole)
    }

    /// Succeeded with the site's own answer that there is no such page, delivered as it is.
    pub fn sites_answer(&self) -> bool {
        self.answer == Some(Answer::NotFound)
    }

    /// Failed because it was canceled: it lost the race, or its task was over.
    pub fn canceled(&self) -> bool {
        self.failure
            .as_ref()
            .is_some_and(|f| f.reason == FailureReason::Canceled)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/model/outcome.rs"]
mod tests;
