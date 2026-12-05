//! CPU used by the process's whole container (child browsers included), from cgroup v2.

use std::path::{Path, PathBuf};

use tokio::time::Instant;

/// Where cgroup v2 is mounted.
const CGROUP_ROOT: &str = "/sys/fs/cgroup";
/// Which cgroup the process is in.
const OWN_CGROUP: &str = "/proc/self/cgroup";

/// The container's CPU, read again on each ask.
pub(crate) struct Cpu {
    stat: PathBuf,
    max: PathBuf,
    /// The cores the process may run on: the container's when it has no quota.
    parallelism: f64,
    /// The CPU time last read, µs, and when.
    last: Option<(u64, Instant)>,
}

impl Cpu {
    /// The process's own cgroup's CPU, when it is in a cgroup v2 whose `cpu.stat` reads.
    pub(crate) fn open(parallelism: usize) -> Option<Self> {
        let own = std::fs::read_to_string(OWN_CGROUP).ok()?;
        let dir = group_of(&own)?;
        let cpu = Self {
            stat: dir.join("cpu.stat"),
            max: dir.join("cpu.max"),
            parallelism: parallelism.max(1) as f64,
            last: None,
        };
        used_of(&std::fs::read_to_string(&cpu.stat).ok()?)?;
        Some(cpu)
    }

    /// The share of the CPU the container may use that its processes used since the last ask,
    /// `now`.
    pub(crate) fn share(&mut self, now: Instant) -> Option<f64> {
        let Some(used) = std::fs::read_to_string(&self.stat)
            .ok()
            .and_then(|stat| used_of(&stat))
        else {
            self.last = None;
            return None;
        };
        // The quota is read each time: it can change while the container runs.
        let cores = cores_of(
            std::fs::read_to_string(&self.max).ok().as_deref(),
            self.parallelism,
        );
        let last = self.last.replace((used, now));
        let (before, at) = last?;
        let elapsed = now.saturating_duration_since(at).as_secs_f64() * 1e6;
        (elapsed > 0.0).then(|| used.saturating_sub(before) as f64 / (elapsed * cores))
    }
}

/// The directory of the cgroup (v2) that `own`, the text of `/proc/self/cgroup`, names (its
/// `0::<path>` line).
pub(crate) fn group_of(own: &str) -> Option<PathBuf> {
    let path = own.lines().find_map(|line| line.strip_prefix("0::"))?;
    let path = path.trim().trim_start_matches('/');
    Some(Path::new(CGROUP_ROOT).join(path))
}

/// The cores a cgroup's `cpu.max` lets it use.
pub(crate) fn cores_of(cpu_max: Option<&str>, parallelism: f64) -> f64 {
    let mut parts = cpu_max.unwrap_or_default().split_whitespace();
    let quota = parts.next().and_then(|q| q.parse::<f64>().ok());
    let period = parts.next().and_then(|p| p.parse::<f64>().ok());
    match (quota, period) {
        (Some(quota), Some(period)) if quota > 0.0 && period > 0.0 => quota / period,
        _ => parallelism,
    }
}

/// `cpu.stat`'s `usage_usec`: the CPU time the group's processes ran, µs.
pub(crate) fn used_of(stat: &str) -> Option<u64> {
    stat.lines()
        .find_map(|line| line.strip_prefix("usage_usec "))
        .and_then(|used| used.trim().parse().ok())
}

#[cfg(test)]
#[path = "../tests/unit/cpu.rs"]
mod tests;
