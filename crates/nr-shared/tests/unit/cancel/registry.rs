use super::*;

#[test]
fn a_guard_removes_its_own_entry_and_a_signal_names_one_step() {
    let registry = CancelRegistry::new();
    let task = TaskId::nil();
    let first = registry.register(task, 1);
    let again = registry.register(task, 1);
    let other = registry.register(task, 2);
    drop(first);
    assert_eq!(registry.active_steps(), 2);
    registry.cancel(CancelSignal {
        task_id: task,
        step_id: 1,
    });
    assert!(
        again.token().is_cancelled(),
        "the entry left is the other one"
    );
    assert!(!other.token().is_cancelled());
    drop((again, other));
    assert_eq!(registry.active_steps(), 0);
}

/// What runs is each step once, however many hold it, as the signals that would stop it.
#[test]
fn what_runs_is_each_step_once() {
    let registry = CancelRegistry::new();
    let (task, other) = (TaskId::nil(), TaskId::max());
    let held = [
        registry.register(task, 1),
        registry.register(task, 1),
        registry.register(task, 2),
        registry.register(other, 0),
    ];
    let mut running: Vec<(TaskId, StepId)> = registry
        .running()
        .into_iter()
        .map(|signal| (signal.task_id, signal.step_id))
        .collect();
    running.sort();
    assert_eq!(running, [(task, 1), (task, 2), (other, 0)]);
    drop(held);
    assert!(registry.running().is_empty());
}

#[tokio::test]
async fn filling_the_room_and_leaving_room_again_are_told() {
    let changes = Changes::default();
    let room = crate::machine::places::places(2);
    let registry = CancelRegistry::telling(changes.clone(), room);
    let told = || async {
        tokio::time::timeout(std::time::Duration::ZERO, changes.heard())
            .await
            .is_ok()
    };
    let first = registry.register(TaskId::nil(), 1);
    assert!(!told().await, "room left");
    let second = registry.register(TaskId::nil(), 2);
    assert!(told().await, "full");
    drop(first);
    assert!(told().await, "room again");
    drop(second);
    assert!(!told().await);
}
