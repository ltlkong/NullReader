//! Valkey pub/sub: one subscription connection per process ([`Signals`], shared by every clone of
//! [`Kv`]).

use std::collections::HashMap;
use std::time::Duration;

use futures::StreamExt;
use redis::Client;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::conn::Kv;
use crate::retry::Backoff;
use crate::stores::{Hear, Heard};

/// Waits before connecting again after the server could not be reached.
const RECONNECT: Backoff = Backoff::new(Duration::from_millis(250), Duration::from_secs(5));

/// What hears a channel: given each thing heard.
type Hearer = Box<dyn FnMut(Heard<&str>) + Send>;

/// What the connection's task is asked.
enum Ask {
    /// Hear `channel` with the hearer numbered `id`.
    Hear {
        channel: String,
        id: u64,
        hearer: Hearer,
    },
    /// The hearer numbered `id` hears no more.
    Leave { channel: String, id: u64 },
}

/// The process's subscription connection, as its users hold it.
pub(crate) struct Signals {
    asks: mpsc::UnboundedSender<Ask>,
    ids: std::sync::atomic::AtomicU64,
}

impl Signals {
    /// The connection to `client`'s server, made at the first subscription.
    pub(crate) fn new(client: Client) -> Self {
        let (asks, asked) = mpsc::unbounded_channel();
        tokio::spawn(run(client, asked));
        Self {
            asks,
            ids: std::sync::atomic::AtomicU64::default(),
        }
    }

    fn hear(&self, channel: &str, hearer: Hearer, shutdown: CancellationToken) {
        let id = self.ids.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let channel = channel.to_string();
        let _ = self.asks.send(Ask::Hear {
            channel: channel.clone(),
            id,
            hearer,
        });
        let asks = self.asks.clone();
        tokio::spawn(async move {
            shutdown.cancelled().await;
            let _ = asks.send(Ask::Leave { channel, id });
        });
    }
}

/// Hear `channel` until `shutdown`.
pub(crate) fn hear<C, R>(
    kv: &Kv,
    channel: &str,
    shutdown: CancellationToken,
    read: R,
    hear: Hear<C>,
) where
    C: 'static,
    R: Fn(&str) -> Result<Vec<C>, String> + Send + 'static,
{
    kv.signals()
        .hear(channel, hearer(channel, read, hear), shutdown);
}

/// What hears `channel` for `hear`, each message read by `read`.
fn hearer<C, R>(channel: &str, read: R, mut hear: Hear<C>) -> Hearer
where
    C: 'static,
    R: Fn(&str) -> Result<Vec<C>, String> + Send + 'static,
{
    let channel = channel.to_string();
    Box::new(move |heard| match heard {
        Heard::Subscribed => hear(Heard::Subscribed),
        Heard::Lost => hear(Heard::Lost),
        Heard::Change(message) => match read(message) {
            Ok(changes) => changes
                .into_iter()
                .for_each(|change| hear(Heard::Change(change))),
            Err(what) => {
                tracing::error!(%channel, %message, %what, "a message heard does not read; what is held of its store is read again");
                hear(Heard::Subscribed);
            }
        },
    })
}

/// The hearers, by channel.
#[derive(Default)]
struct Hearers(HashMap<String, Vec<(u64, Hearer)>>);

impl Hearers {
    fn add(&mut self, channel: String, id: u64, hearer: Hearer) {
        self.0.entry(channel).or_default().push((id, hearer));
    }

    fn remove(&mut self, channel: &str, id: u64) {
        if let Some(hearers) = self.0.get_mut(channel) {
            hearers.retain(|(other, _)| *other != id);
        }
    }

    /// Tell the hearers of `channel` (each of them, without one) what was heard.
    fn tell(&mut self, channel: Option<&str>, heard: Heard<&str>) {
        let tell = |hearers: &mut Vec<(u64, Hearer)>| {
            for (_, hearer) in hearers.iter_mut() {
                hearer(heard.clone());
            }
        };
        match channel {
            Some(channel) => {
                if let Some(hearers) = self.0.get_mut(channel) {
                    tell(hearers);
                }
            }
            None => self.0.values_mut().for_each(tell),
        }
    }

    fn channels(&self) -> Vec<&str> {
        self.0.keys().map(String::as_str).collect()
    }
}

/// The connection's task: connect at the first subscription, subscribe to every channel heard, tell
/// each message to its channel's hearers, and connect again when the connection is lost.
async fn run(client: Client, mut asked: mpsc::UnboundedReceiver<Ask>) {
    let mut hearers = Hearers::default();
    // Nothing is connected before the first subscription.
    match asked.recv().await {
        Some(ask) => take(&mut hearers, ask),
        None => return,
    }
    let mut backoff = RECONNECT;
    loop {
        match client.get_async_pubsub().await {
            Ok(pubsub) => {
                let (mut sink, mut stream) = pubsub.split();
                let channels = hearers.channels();
                let subscribed = channels.is_empty() || sink.subscribe(&channels).await.is_ok();
                if subscribed {
                    tracing::debug!(channels = channels.len(), "subscribed");
                    backoff.reset();
                    hearers.tell(None, Heard::Subscribed);
                    loop {
                        tokio::select! {
                            ask = asked.recv() => match ask {
                                None => return,
                                Some(Ask::Hear { channel, id, mut hearer }) => {
                                    let new = !hearers.0.contains_key(&channel);
                                    if new && sink.subscribe(&channel).await.is_err() {
                                        hearers.add(channel, id, hearer);
                                        break;
                                    }
                                    hearer(Heard::Subscribed);
                                    hearers.add(channel, id, hearer);
                                }
                                Some(Ask::Leave { channel, id }) => hearers.remove(&channel, id),
                            },
                            message = stream.next() => match message {
                                Some(message) => {
                                    let channel = message.get_channel_name();
                                    match message.get_payload::<String>() {
                                        Ok(payload) => hearers.tell(Some(channel), Heard::Change(&payload)),
                                        // Missed, as a message that does not read.
                                        Err(err) => {
                                            tracing::error!(%channel, error = %crate::error::chain(&err), "a message heard is not text; what is held of its store is read again");
                                            hearers.tell(Some(channel), Heard::Subscribed);
                                        }
                                    }
                                }
                                None => break,
                            },
                        }
                    }
                    tracing::warn!("the subscription connection was lost; subscribing again");
                    hearers.tell(None, Heard::Lost);
                } else {
                    tracing::warn!("subscribing failed");
                }
            }
            Err(err) => {
                tracing::warn!(error = %crate::error::chain(&err), "the subscription connection was not made");
            }
        }
        // Wait before connecting again, taking what is asked meanwhile. Not `retry::until`: the
        // connection's task keeps taking its hearers' asks while it waits, and a connection made
        // is not the end of its tries (it is lost again later).
        let wait = tokio::time::sleep(backoff.next_wait());
        tokio::pin!(wait);
        loop {
            tokio::select! {
                () = &mut wait => break,
                ask = asked.recv() => match ask {
                    Some(ask) => take(&mut hearers, ask),
                    None => return,
                },
            }
        }
    }
}

/// Take what is asked while no connection is in place: the hearers are told once it is.
fn take(hearers: &mut Hearers, ask: Ask) {
    match ask {
        Ask::Hear {
            channel,
            id,
            hearer,
        } => hearers.add(channel, id, hearer),
        Ask::Leave { channel, id } => hearers.remove(&channel, id),
    }
}

/// A change as published: fields separated by tabs (keys, origins and JSON carry none).
pub(crate) fn fields(message: &str) -> Vec<&str> {
    message.split('\t').collect()
}

#[cfg(test)]
#[path = "../../tests/unit/valkey/signals.rs"]
mod tests;
