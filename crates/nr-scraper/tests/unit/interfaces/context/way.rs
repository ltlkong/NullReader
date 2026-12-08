use std::convert::Infallible;
use std::sync::Arc;

use tokio::sync::Notify;
use tower::{Layer, Service};

use super::*;

/// A connector whose connection opens when told.
#[derive(Clone)]
struct Opens(Arc<Notify>);

impl Service<()> for Opens {
    type Response = ();
    type Error = Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<(), Infallible>> + Send>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, (): ()) -> Self::Future {
        let open = self.0.clone();
        Box::pin(async move {
            open.notified().await;
            Ok(())
        })
    }
}

/// A connection a client opens for a step's request sent through its exit is the step's way being
/// opened until it is open, or given up (2026-12-07).
#[tokio::test]
async fn a_connection_opened_for_a_steps_request_is_its_way_being_opened() {
    let notes = EngineNotes::default();
    let open = Arc::new(Notify::new());
    let mut way = WayLayer.layer(Opens(open.clone()));
    {
        let mut sending = std::pin::pin!(notes.sending(async { way.call(()).await }));
        assert!(futures::poll!(&mut sending).is_pending());
        assert!(notes.noted().at_exit(), "its proxy opens the way");
        assert!(notes.noted().way_asked && !notes.noted().way_opened);
        assert!(
            futures::poll!(std::pin::pin!(
                notes.reached(crate::interfaces::Signal::WayAsked)
            ))
            .is_ready(),
            "whoever waits is told it was asked"
        );
        open.notify_one();
        assert!(futures::poll!(&mut sending).is_ready());
        assert!(!notes.noted().at_exit(), "the way open");
        assert!(notes.noted().way_opened, "noted open (owner, 2026-12-08)");
    }
    let notes = EngineNotes::default();
    {
        let mut given_up = std::pin::pin!(notes.sending(async { way.call(()).await }));
        assert!(futures::poll!(&mut given_up).is_pending());
        assert!(notes.noted().at_exit());
    }
    assert!(!notes.noted().at_exit(), "given up");
    assert!(!notes.noted().way_opened, "a way given up never opened");
    // A connection opened for no step's request is none of its.
    let mut elsewhere = std::pin::pin!(way.call(()));
    assert!(futures::poll!(&mut elsewhere).is_pending());
    assert_eq!(notes.noted().opening_ways, 0);
}
