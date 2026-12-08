//! A parent's pick (crawl, map, search, batch): the site walk's, a search's or a batch's turn, never
//! the route choice.

use nr_shared::pool::Handled;
use nr_shared::tasks::{Once, TaskSnapshot, Turn};

use super::Intake;
use crate::services::parent::{Cut, ParentTurns, Turned};

impl Intake {
    /// The turn of parent `task`, read whole, and its write.
    pub(super) async fn parent(&self, task: &TaskSnapshot) -> anyhow::Result<Handled> {
        let id = task.spec.id;
        let now = self.tasks.clock().now_ms();
        let turned = self.turns(task)?.turn(task, now).await?;
        match turned {
            Turned::Write {
                plan,
                state,
                children,
                pace_due_at_ms,
            } => {
                if !children.is_empty() {
                    self.records.insert_all(&children).await?;
                }
                let turn = Turn {
                    plan: &plan,
                    state: &state,
                    read: task.counters(),
                    heard: task.child_ends.len(),
                    at_ms: now,
                    children: &children,
                    pace_due_at_ms,
                };
                if self.tasks.turn(id, &turn).await? == Once::Now {
                    tracing::debug!(
                        task_id = %id,
                        heard = task.child_ends.len(),
                        made = children.len(),
                        "turned"
                    );
                }
                Ok(Handled::Removed)
            }
            Turned::Close(closed) => Ok(self.close(task, &closed.plan, &closed.result).await),
        }
    }

    /// Parent `task`, whose turns erred every try (`why`, the last error), closed as at its
    /// deadline, with what it got ([`ParentTurns::cut`]), and ended.
    ///
    /// # Errors
    /// Its closing could not be decided.
    pub(super) async fn cut(&self, task: &TaskSnapshot, why: &str) -> anyhow::Result<Handled> {
        let now = self.tasks.clock().now_ms();
        let cut = Cut::could_not_go_on(why);
        let closed = self.turns(task)?.cut(task, &cut, now).await?;
        Ok(self.close(task, &closed.plan, &closed.result).await)
    }

    /// The turns of parent `task`'s type, chosen once.
    fn turns(&self, task: &TaskSnapshot) -> anyhow::Result<&dyn ParentTurns> {
        self.parents
            .of(&task.spec.type_spec)
            .ok_or_else(|| anyhow::anyhow!("task {} is no parent", task.spec.id))
    }
}
