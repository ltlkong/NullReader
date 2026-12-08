//! The process's sampler: once a second it measures the process and moves every capacity made of
//! it.

use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use tokio::time::{Instant, MissedTickBehavior};
use tokio_metrics::TaskMonitor;

use crate::capacity::{self, Capacity};
use crate::cpu::Cpu;
use crate::curve::{Pace, Sample};
use crate::machine::{Machine, Memory, ReadError, Source};

/// How often the process is measured.
const EVERY: Duration = Duration::from_secs(1);

impl Machine {
    /// Start the process's sampler on this machine: once at start, inside the tokio runtime it
    /// measures. On a machine given ([`Machine::of`]) it measures lateness only.
    ///
    /// # Errors
    /// [`ReadError`] when the memory of a machine read cannot be read.
    pub fn sampler(self) -> Result<Sampler, ReadError> {
        let cores = self.cores();
        let (memory, cpu) = if self.source() == Source::Given {
            (None, None)
        } else {
            (Some(Memory::open()?), Cpu::open(cores))
        };
        let shared = Arc::new(Shared {
            cores,
            monitor: TaskMonitor::new(),
            capacities: Mutex::default(),
        });
        tokio::spawn(run(shared.clone(), memory, cpu));
        Ok(Sampler { shared })
    }
}

/// The process's sampler (see the module).
#[derive(Clone)]
pub struct Sampler {
    shared: Arc<Shared>,
}

struct Shared {
    cores: usize,
    monitor: TaskMonitor,
    capacities: Mutex<Vec<Weak<capacity::Shared>>>,
}

impl Sampler {
    /// Start the process's sampler on the machine it reads.
    ///
    /// # Errors
    /// [`ReadError`] when the machine's memory or cores cannot be read.
    pub fn start() -> Result<Self, ReadError> {
        Machine::read()?.sampler()
    }

    /// The cores the process may run on: where every capacity starts.
    pub fn cores(&self) -> usize {
        self.shared.cores
    }

    /// A capacity with no ceiling but its load's.
    pub fn capacity(&self) -> Capacity {
        self.made(None)
    }

    /// A capacity of at most `ceiling` (at least one): a bound a resource sets.
    pub fn capacity_within(&self, ceiling: usize) -> Capacity {
        self.made(Some(ceiling))
    }

    fn made(&self, ceiling: Option<usize>) -> Capacity {
        let capacity = Capacity::new(
            Pace::starting(self.shared.cores, ceiling),
            self.shared.monitor.clone(),
        );
        self.shared
            .capacities
            .lock()
            .expect("capacities lock")
            .push(Arc::downgrade(capacity.shared()));
        capacity
    }
}

impl std::fmt::Debug for Sampler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sampler")
            .field("cores", &self.shared.cores)
            .finish_non_exhaustive()
    }
}

/// Measure the process each second and move its capacities.
async fn run(shared: Arc<Shared>, mut memory: Option<Memory>, mut cpu: Option<Cpu>) {
    let mut ticks = tokio::time::interval_at(Instant::now() + EVERY, EVERY);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut work = shared.monitor.intervals();
    loop {
        let now = ticks.tick().await;
        let waited = work
            .next()
            .filter(|second| second.total_scheduled_count > 0)
            .map_or(Duration::ZERO, |second| second.mean_scheduled_duration());
        let sample = Sample {
            late: waited,
            memory_free: memory.as_mut().and_then(Memory::free_share),
            cpu: cpu.as_mut().and_then(|cpu| cpu.share(now)),
        };
        shared
            .capacities
            .lock()
            .expect("capacities lock")
            .retain(|capacity| {
                capacity.upgrade().is_some_and(|capacity| {
                    capacity.apply(&sample);
                    true
                })
            });
    }
}

#[cfg(test)]
#[path = "../tests/unit/sampler.rs"]
mod tests;
