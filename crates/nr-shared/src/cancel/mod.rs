//! Standard cancellation for work on a task's step or on a parse of a step's document.

mod registry;

use serde::{Deserialize, Serialize};

pub use registry::{CancelGuard, CancelRegistry};

use crate::model::{StepId, TaskId};

/// One step to stop.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct CancelSignal {
    /// The task the step belongs to.
    pub task_id: TaskId,
    /// The step to stop.
    pub step_id: StepId,
}
