//! A parent's pick (crawl, map, search): the site walk's or search's turn, never the route choice.

use nr_shared::model::TaskTypeSpec;
use nr_shared::pool::Handled;
use nr_shared::tasks::{Once, TaskSnapshot, Turn};

use super::Intake;
use crate::services::parent::Turned;

impl Intake {
    /// The turn of parent `task`, read whole, and its write.
    pub(super) async fn parent(&self, task: &TaskSnapshot) -> anyhow::Result<Handled> {
        let id = task.spec.id;
        let now = self.tasks.clock().now_ms();
        let turned = match &task.spec.type_spec {
            TaskTypeSpec::Search(_) => self.search.turn(task, now).await?,
            _ => self.site_walk.turn(task, now).await?,
        };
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
            Turned::Close { plan, result } => Ok(self.close(task, &plan, &result).await),
        }
    }

    /// Parent `task`, whose turns erred every try (`why`, the last error), closed as at its
    /// deadline, with what it got ([`SiteWalkService::cut`], a search's [`SearchService::cut`]),
    /// and ended.
    ///
    /// # Errors
    /// Its closing could not be decided.
    /// [`SiteWalkService::cut`]: crate::services::site_walk::SiteWalkService::cut
    /// [`SearchService::cut`]: crate::services::search::SearchService::cut
    pub(super) async fn cut(&self, task: &TaskSnapshot, why: &str) -> anyhow::Result<Handled> {
        let now = self.tasks.clock().now_ms();
        let closed = match &task.spec.type_spec {
            TaskTypeSpec::Search(_) => self.search.cut(task, why, now).await?,
            _ => self.site_walk.cut(task, why, now).await?,
        };
        Ok(self.close(task, &closed.plan, &closed.result).await)
    }
}
