//! The heartbeat registers an instance while it is there to serve.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::model::made_up_formats::{DOC, PAGE};
use crate::model::{EngineClass, Feature, ScraperKind, ScraperStatus};
use crate::producer::Declaration;
use crate::registry::MemoryRegistryStore;
use crate::stores::{self, Heard};

use super::*;

/// There to serve while its switch is on.
#[derive(Clone, Default)]
struct Switch(Arc<AtomicBool>);

impl Switch {
    fn set(&self, on: bool) {
        self.0.store(on, Ordering::SeqCst);
    }
}

#[async_trait]
impl Presence for Switch {
    async fn present(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

fn scraper() -> Registration {
    Registration::Scraper {
        instance: "light-a-1".into(),
        scraper: ScraperKind::parse("light-a").unwrap(),
        declaration: Declaration::scraper(
            EngineClass::Light,
            vec![Feature::Proxy],
            vec![PAGE],
            vec![DOC],
        ),
        status: ScraperStatus::default(),
    }
}

/// What the registry's followers were told since last asked.
fn said(heard: &mut stores::Changes<Said>) -> Vec<&'static str> {
    let mut said = Vec::new();
    while let Ok(next) = heard.try_recv() {
        match next {
            Heard::Change(Said::Up { .. }) => said.push("up"),
            Heard::Change(Said::Beat { .. }) => said.push("beat"),
            Heard::Change(Said::Down { .. }) => said.push("down"),
            Heard::Subscribed | Heard::Lost => {}
        }
    }
    said
}

/// Moves time on just past `by`, so whatever was due by then has run.
async fn after(by: Duration) {
    tokio::time::sleep(by + Duration::from_millis(1)).await;
}

#[tokio::test(start_paused = true)]
async fn an_instance_is_registered_only_while_it_is_there_to_serve() {
    let store = Arc::new(MemoryRegistryStore::default());
    let (hear, mut heard) = stores::changes();
    store.follow(CancellationToken::new(), hear);
    let key = scraper().key();
    let there = Switch::default();
    there.set(true);
    let changes = Changes::default();
    let shutdown = CancellationToken::new();
    spawn_heartbeat(
        store.clone(),
        scraper,
        there.clone(),
        changes.clone(),
        shutdown.clone(),
    );

    after(Duration::ZERO).await;
    assert_eq!(said(&mut heard), ["up"], "registered in full at once");
    after(BEAT).await;
    assert_eq!(said(&mut heard), ["beat"]);

    // Gone: withdrawn at the next beat, once, and nothing beats meanwhile.
    there.set(false);
    after(BEAT).await;
    assert_eq!(said(&mut heard), ["down"]);
    assert!(store.load_one(&key).await.unwrap().is_none());
    after(BEAT * 3).await;
    assert!(said(&mut heard).is_empty(), "nothing said while gone");

    // There again: registered in full at the next beat.
    there.set(true);
    after(BEAT).await;
    assert_eq!(said(&mut heard), ["up"]);
    assert!(store.load_one(&key).await.unwrap().is_some());

    // Asked at a change heard too, before the next beat.
    there.set(false);
    changes.changed();
    after(Duration::ZERO).await;
    assert_eq!(said(&mut heard), ["down"], "withdrawn at the change");
    there.set(true);
    changes.changed();
    after(Duration::ZERO).await;
    assert_eq!(said(&mut heard), ["up"], "registered in full at the change");

    // Withdrawn at shutdown.
    shutdown.cancel();
    after(Duration::ZERO).await;
    assert_eq!(said(&mut heard), ["down"]);
    assert!(store.load_one(&key).await.unwrap().is_none());
}

#[tokio::test(start_paused = true)]
async fn an_instance_that_depends_on_nothing_apart_is_always_registered() {
    let store = Arc::new(MemoryRegistryStore::default());
    let (hear, mut heard) = stores::changes();
    store.follow(CancellationToken::new(), hear);
    let shutdown = CancellationToken::new();
    spawn_heartbeat(
        store.clone(),
        scraper,
        Always,
        Changes::default(),
        shutdown.clone(),
    );
    after(BEAT * 2).await;
    assert_eq!(said(&mut heard), ["up", "beat", "beat"]);
    shutdown.cancel();
}
