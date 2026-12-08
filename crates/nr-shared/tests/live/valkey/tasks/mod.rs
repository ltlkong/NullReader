//! Cancel signals against a real Valkey (a marker set plus pub/sub), so
//! ignored by default:
//!
//! `NR_CANCEL_SMOKE_VALKEY=redis://valkey:6379/15 cargo test -p nr-shared -- --ignored valkey::tasks::live`
//!
//! Markers and signals are written here in the scripts' format (a step id
//! in the set, the `cjson` payload on the channel) to test what a step
//! reads. The channel is server-wide, so listeners ignore other tasks.
//! Nothing waits: expiry is simulated by deletion, and in-flight signals
//! are resent (cancel is idempotent).

use super::*;
use crate::cancel::CancelRegistry;
use crate::tasks::Tasks;
use crate::time::Clock;

async fn valkey() -> Kv {
    let url = std::env::var("NR_CANCEL_SMOKE_VALKEY").expect("NR_CANCEL_SMOKE_VALKEY");
    Kv::connect(&url).await.unwrap()
}

async fn canceled(kv: &Kv, task: TaskId, step: StepId) -> bool {
    ValkeyTaskStore::new(kv.clone())
        .step_start(task, step)
        .await
        .unwrap()
        .canceled
}

/// What the finishing script sends for a step.
async fn signal(kv: &Kv, task: TaskId, step: StepId) {
    let script = redis::Script::new(
        "redis.call('PUBLISH', KEYS[1], cjson.encode({task_id = ARGV[1], step_id = tonumber(ARGV[2])}))",
    );
    let mut call = script.prepare_invoke();
    call.key(keys::CH_CANCEL)
        .arg(task.to_string())
        .arg(step.to_string());
    let _: () = call.invoke_async(&mut kv.conn()).await.unwrap();
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_CANCEL_SMOKE_VALKEY"]
async fn a_step_start_sees_the_marker_naming_its_step() {
    let kv = valkey().await;
    let (task, other) = (
        crate::time::Clock::Wall.new_id(),
        crate::time::Clock::Wall.new_id(),
    );
    let key = keys::task_cancel(task);
    let mut conn = kv.conn();
    let _: () = conn.del(&key).await.unwrap();

    assert!(!canceled(&kv, task, 3).await, "no marker");
    let _: () = conn.sadd(&key, "3").await.unwrap();
    assert!(canceled(&kv, task, 3).await);
    assert!(!canceled(&kv, task, 4).await, "only that step");
    assert!(!canceled(&kv, other, 3).await, "only that task");

    // The marker's end, simulated: nothing is cancelled any more.
    let _: () = conn.del(&key).await.unwrap();
    assert!(!canceled(&kv, task, 3).await);
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_CANCEL_SMOKE_VALKEY"]
async fn a_signal_reaches_the_steps_it_names_in_a_listening_process() {
    let kv = valkey().await;
    let task = crate::time::Clock::Wall.new_id();
    // The task runs: a step of a task gone is stopped as the subscription comes.
    let mut conn = kv.conn();
    let _: () = conn
        .hset(keys::task(task), fields::STATUS, "running")
        .await
        .unwrap();
    let registry = CancelRegistry::new();
    let (first, second) = (registry.register(task, 1), registry.register(task, 2));
    let shutdown = CancellationToken::new();
    Tasks::new(Arc::new(ValkeyTaskStore::new(kv.clone())), Clock::Wall)
        .follow_cancels(registry.clone(), shutdown.clone());

    // The subscription is not yet there when the first signal goes out: send until it is heard.
    for _ in 0..10_000 {
        signal(&kv, task, 1).await;
        if first.token().is_cancelled() {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert!(first.token().is_cancelled());
    assert!(!second.token().is_cancelled(), "step 2 was not named");

    for _ in 0..10_000 {
        signal(&kv, task, 2).await;
        if second.token().is_cancelled() {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert!(second.token().is_cancelled(), "step 2 named now");

    shutdown.cancel();
    let _: () = conn.del(keys::task(task)).await.unwrap();
}

/// A cancel sent while the subscription was down is not missed.
#[tokio::test]
#[ignore = "needs Valkey: set NR_CANCEL_SMOKE_VALKEY"]
async fn once_subscribed_the_work_whose_task_ended_is_stopped() {
    let kv = valkey().await;
    let (gone, marked, job) = (
        crate::time::Clock::Wall.new_id(),
        crate::time::Clock::Wall.new_id(),
        crate::time::Clock::Wall.new_id(),
    );
    let mut conn = kv.conn();
    let _: () = conn
        .hset(keys::task(marked), fields::STATUS, "running")
        .await
        .unwrap();
    let _: () = conn.sadd(keys::task_cancel(marked), "1").await.unwrap();
    let _: () = conn.set(keys::background_job(job), "{}").await.unwrap();

    let registry = CancelRegistry::new();
    let of_gone = registry.register(gone, 1);
    let named = registry.register(marked, 1);
    let unnamed = registry.register(marked, 2);
    let background = registry.register(job, 0);
    let shutdown = CancellationToken::new();
    Tasks::new(Arc::new(ValkeyTaskStore::new(kv.clone())), Clock::Wall)
        .follow_cancels(registry.clone(), shutdown.clone());

    // Nothing is sent: the subscription coming is what stops them.
    for _ in 0..10_000 {
        if of_gone.token().is_cancelled() && named.token().is_cancelled() {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert!(of_gone.token().is_cancelled(), "its task is gone");
    assert!(named.token().is_cancelled(), "its task's marker names it");
    assert!(!unnamed.token().is_cancelled(), "its task runs on");
    assert!(!background.token().is_cancelled(), "its job is kept");

    shutdown.cancel();
    let _: () = conn
        .del(&[
            keys::task(marked),
            keys::task_cancel(marked),
            keys::background_job(job),
        ])
        .await
        .unwrap();
}
