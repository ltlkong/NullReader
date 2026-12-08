//! Steps are picked only while the engine's tool is reached.

#![expect(
    clippy::disallowed_methods,
    reason = "tests run on simulated time: a sleep moves the paused clock"
)]

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use super::*;

/// Lets every task run on to where it waits.
async fn settle() {
    tokio::time::sleep(Duration::from_millis(1)).await;
}

#[tokio::test(start_paused = true)]
async fn steps_are_picked_only_while_the_tool_is_reached() {
    let (tell, reach) = watch::channel(None);
    let shutdown = CancellationToken::new();
    // How many times picking began, and whether it runs now.
    let began = Arc::new(AtomicUsize::new(0));
    let picking = Arc::new(AtomicBool::new(false));
    let picker = tokio::spawn(pick_while_reached(reach, shutdown.clone(), {
        let (began, picking) = (began.clone(), picking.clone());
        move |stop: CancellationToken| {
            let (began, picking) = (began.clone(), picking.clone());
            async move {
                began.fetch_add(1, Ordering::SeqCst);
                picking.store(true, Ordering::SeqCst);
                stop.cancelled().await;
                picking.store(false, Ordering::SeqCst);
            }
        }
    }));

    settle().await;
    assert_eq!(began.load(Ordering::SeqCst), 0, "not before it is asked");
    tell.send_replace(Some(false));
    settle().await;
    assert_eq!(
        began.load(Ordering::SeqCst),
        0,
        "not while it is not reached"
    );

    tell.send_replace(Some(true));
    settle().await;
    assert_eq!(began.load(Ordering::SeqCst), 1);
    assert!(picking.load(Ordering::SeqCst));

    // Gone: picking stops; back: it begins again.
    tell.send_replace(Some(false));
    settle().await;
    assert!(!picking.load(Ordering::SeqCst));
    tell.send_replace(Some(true));
    settle().await;
    assert_eq!(began.load(Ordering::SeqCst), 2);
    assert!(picking.load(Ordering::SeqCst));

    shutdown.cancel();
    picker.await.unwrap();
    assert!(!picking.load(Ordering::SeqCst), "stopped at shutdown");
    assert_eq!(began.load(Ordering::SeqCst), 2);
}
