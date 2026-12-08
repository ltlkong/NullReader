//! The connection to Valkey: one multiplexed connection shared by every clone of [`Kv`], with the
//! process's one subscription connection ([`super::signals`]), a count of what goes over it for
//! tests ([`Traffic`]), and commands of different things sent in one round trip ([`Batch`]).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use redis::aio::{ConnectionLike, ConnectionManager, ConnectionManagerConfig};
use redis::io::tcp::TcpSettings;
use redis::io::tcp::socket2::TcpKeepalive;
use redis::{
    Client, Cmd, Pipeline, RedisFuture, RedisResult, Script, ScriptInvocation, ServerErrorKind,
    Value,
};

use super::signals::Signals;

/// How long Valkey has to accept a connection or answer a command.
const ANSWER_WITHIN: Duration = Duration::from_secs(5);

/// Keepalive probes unanswered before a connection is dropped as dead.
const PROBES_UNANSWERED: u32 = 3;

/// Every connection to Valkey, the subscription's included, is probed once it has been idle
/// [`ANSWER_WITHIN`], and again as often, so a path dropped without a reset (a NAT forgetting it,
/// the host gone) is found dead after [`PROBES_UNANSWERED`] probes unanswered; on Linux, data
/// sent and not acknowledged for as long drops it too (`TCP_USER_TIMEOUT`). A subscription found
/// dead is heard lost and made again ([`super::signals`]). A liveness bound, not a wait.
fn live_tcp(settings: TcpSettings) -> TcpSettings {
    let keepalive = TcpKeepalive::new()
        .with_time(ANSWER_WITHIN)
        .with_interval(ANSWER_WITHIN)
        .with_retries(PROBES_UNANSWERED);
    unacknowledged_bound(settings.set_keepalive(keepalive))
}

/// Data unacknowledged as long as the keepalive probes take drops the connection.
#[cfg(target_os = "linux")]
fn unacknowledged_bound(settings: TcpSettings) -> TcpSettings {
    settings.set_user_timeout(ANSWER_WITHIN * (PROBES_UNANSWERED + 1))
}

/// `TCP_USER_TIMEOUT` is Linux's alone.
#[cfg(not(target_os = "linux"))]
fn unacknowledged_bound(settings: TcpSettings) -> TcpSettings {
    settings
}

/// Handle to Valkey.
#[derive(Clone)]
pub struct Kv {
    conn: ConnectionManager,
    signals: Arc<Signals>,
    traffic: Option<Arc<Traffic>>,
}

impl std::fmt::Debug for Kv {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Kv")
            .field("conn", &self.conn)
            .field("traffic", &self.traffic)
            .finish_non_exhaustive()
    }
}

impl Kv {
    /// Connect to the Valkey at `url`.
    ///
    /// # Errors
    /// [`redis::RedisError`] when `url` is not a Valkey address, or the server cannot be reached.
    pub async fn connect(url: &str) -> RedisResult<Self> {
        let info = Client::open(url)?.get_connection_info().clone();
        let tcp = live_tcp(info.tcp_settings().clone());
        let client = Client::open(info.set_tcp_settings(tcp))?;
        let config = ConnectionManagerConfig::new()
            .set_connection_timeout(Some(ANSWER_WITHIN))
            .set_response_timeout(Some(ANSWER_WITHIN));
        let conn = ConnectionManager::new_with_config(client.clone(), config).await?;
        Ok(Self {
            conn,
            signals: Arc::new(Signals::new(client)),
            traffic: None,
        })
    }

    /// Shared pipelined connection for ordinary commands.
    pub fn conn(&self) -> KvConn {
        KvConn {
            conn: self.conn.clone(),
            traffic: self.traffic.clone(),
        }
    }

    /// The process's subscription connection.
    pub(crate) fn signals(&self) -> &Signals {
        &self.signals
    }
}

/// The shared connection as callers use it (every command and pipeline goes through
/// [`ConnectionLike`]).
#[derive(Debug, Clone)]
pub struct KvConn {
    conn: ConnectionManager,
    traffic: Option<Arc<Traffic>>,
}

impl ConnectionLike for KvConn {
    fn req_packed_command<'a>(&'a mut self, cmd: &'a Cmd) -> RedisFuture<'a, Value> {
        let sent = self.traffic.as_ref().map(|t| t.request(1));
        Box::pin(async move {
            let reply = self.conn.req_packed_command(cmd).await;
            drop(sent);
            reply
        })
    }

    fn req_packed_commands<'a>(
        &'a mut self,
        pipeline: &'a Pipeline,
        offset: usize,
        count: usize,
    ) -> RedisFuture<'a, Vec<Value>> {
        // An atomic pipeline is wrapped in MULTI / EXEC.
        let wrapped = if offset > 0 { 2 } else { 0 };
        let sent = self
            .traffic
            .as_ref()
            .map(|t| t.request(pipeline.len() + wrapped));
        Box::pin(async move {
            let reply = self.conn.req_packed_commands(pipeline, offset, count).await;
            drop(sent);
            reply
        })
    }

    fn get_db(&self) -> i64 {
        self.conn.get_db()
    }
}

// Commands sent together, scripts among them.

/// Commands sent in one round trip, each run on its own (not a transaction), scripts among them.
pub(crate) struct Batch {
    pipe: Pipeline,
    /// The script of each call in it, by the call's place.
    scripts: Vec<(usize, &'static Script)>,
}

impl Batch {
    pub(super) fn new() -> Self {
        Self {
            pipe: redis::pipe(),
            scripts: Vec::new(),
        }
    }

    /// Add `cmd`; its reply is at the place returned.
    pub(super) fn cmd(&mut self, cmd: Cmd) -> usize {
        self.pipe.add_command(cmd);
        self.pipe.len() - 1
    }

    /// Add a call of `script`; its reply is at the place returned.
    pub(super) fn script(&mut self, script: &'static Script, call: &ScriptInvocation<'_>) -> usize {
        self.pipe.invoke_script(call);
        let at = self.pipe.len() - 1;
        self.scripts.push((at, script));
        at
    }

    pub(super) fn is_empty(&self) -> bool {
        self.pipe.is_empty()
    }

    /// Send them: each command's reply, or what it failed with, in order.
    pub(super) async fn run(mut self, kv: &Kv) -> RedisResult<Vec<RedisResult<Value>>> {
        if self.pipe.is_empty() {
            return Ok(Vec::new());
        }
        let mut conn = kv.conn();
        let replies: Vec<Value> = self.pipe.ignore_errors().query_async(&mut conn).await?;
        let mut out = Vec::with_capacity(replies.len());
        for (at, reply) in replies.into_iter().enumerate() {
            let unknown = matches!(&reply, Value::ServerError(e) if e.kind() == Some(ServerErrorKind::NoScript));
            let script = self.scripts.iter().find(|(place, _)| *place == at);
            let reply = match (unknown, script, self.pipe.cmd_iter().nth(at)) {
                (true, Some((_, script)), Some(cmd)) => match script.load_async(&mut conn).await {
                    Ok(_) => cmd.query_async::<Value>(&mut conn).await,
                    Err(err) => Err(err),
                },
                _ => reply.extract_error(),
            };
            out.push(reply);
        }
        Ok(out)
    }
}

// What goes over a counted connection (`Kv::counted`), for tests that hold a code path to a budget
// of Valkey commands and round trips.

/// Counts of the requests sent over a counted connection.
#[derive(Debug, Default)]
pub struct Traffic {
    commands: AtomicUsize,
    requests: AtomicUsize,
    rounds: AtomicUsize,
    in_flight: AtomicUsize,
}

/// One request on the wire; dropped when its reply arrived (or it failed).
struct InFlight(Arc<Traffic>);

impl Drop for InFlight {
    fn drop(&mut self) {
        self.0.in_flight.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A snapshot of the counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Commands sent.
    pub commands: usize,
    /// Requests sent: a command, a pipeline or a script call each.
    pub requests: usize,
    /// Round trips one after the other.
    pub rounds: usize,
}

impl std::ops::Sub for Counts {
    type Output = Counts;

    fn sub(self, earlier: Counts) -> Counts {
        Counts {
            commands: self.commands - earlier.commands,
            requests: self.requests - earlier.requests,
            rounds: self.rounds - earlier.rounds,
        }
    }
}

impl Traffic {
    fn request(self: &Arc<Self>, commands: usize) -> InFlight {
        self.commands.fetch_add(commands, Ordering::SeqCst);
        self.requests.fetch_add(1, Ordering::SeqCst);
        if self.in_flight.fetch_add(1, Ordering::SeqCst) == 0 {
            self.rounds.fetch_add(1, Ordering::SeqCst);
        }
        InFlight(self.clone())
    }

    /// The counts so far.
    pub fn counts(&self) -> Counts {
        Counts {
            commands: self.commands.load(Ordering::SeqCst),
            requests: self.requests.load(Ordering::SeqCst),
            rounds: self.rounds.load(Ordering::SeqCst),
        }
    }
}

/// A failed command, as the storage interfaces report it.
impl From<redis::RedisError> for crate::stores::BusError {
    fn from(err: redis::RedisError) -> Self {
        let unreached = matches!(
            err.kind(),
            redis::ErrorKind::Io
                | redis::ErrorKind::ClusterConnectionNotFound
                | redis::ErrorKind::Server(
                    ServerErrorKind::BusyLoading
                        | ServerErrorKind::TryAgain
                        | ServerErrorKind::MasterDown
                        | ServerErrorKind::ClusterDown
                )
        );
        if unreached {
            crate::stores::BusError::Unreached(Box::new(err))
        } else {
            crate::stores::BusError::Refused(Box::new(err))
        }
    }
}

#[cfg(any(test, feature = "testing"))]
#[path = "../../tests/support/valkey/conn.rs"]
mod scratch;
