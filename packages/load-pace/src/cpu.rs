//! The CPU the process's work runs on, as a share of what it may use: the busier of its container
//! (cgroup v2: its quota, else the cores it may run on; a child process, such as a browser, is in
//! it) and the machine (`/proc/stat`, the machine's in any container), which it shares with the
//! tools it drives in containers of their own, such as a renderer it speaks to over the network.

use std::path::{Path, PathBuf};

use tokio::time::Instant;

/// Where cgroup v2 is mounted.
const CGROUP_ROOT: &str = "/sys/fs/cgroup";
/// Which cgroup the process is in.
const OWN_CGROUP: &str = "/proc/self/cgroup";
/// The machine's CPU times.
const MACHINE_STAT: &str = "/proc/stat";

/// The CPU the process's work runs on, read again on each ask.
pub(crate) struct Cpu {
    container: Option<ContainerCpu>,
    machine: Option<MachineCpu>,
}

impl Cpu {
    /// The CPU of the process's own cgroup, when it is in a cgroup v2 whose `cpu.stat` reads, and
    /// the machine's, when `/proc/stat` reads: either, when the other does not.
    pub(crate) fn open(parallelism: usize) -> Option<Self> {
        let cpu = Self {
            container: ContainerCpu::open(parallelism),
            machine: MachineCpu::open(),
        };
        (cpu.container.is_some() || cpu.machine.is_some()).then_some(cpu)
    }

    /// The share of the CPU the process may use that was used since the last ask, `now`: the
    /// busier of its container and the machine.
    pub(crate) fn share(&mut self, now: Instant) -> Option<f64> {
        let container = self.container.as_mut().and_then(|cpu| cpu.share(now));
        let machine = self.machine.as_mut().and_then(MachineCpu::share);
        busier(container, machine)
    }
}

/// The busier of two shares read, or the one read.
pub(crate) fn busier(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    }
}

/// The container's CPU.
struct ContainerCpu {
    stat: PathBuf,
    max: PathBuf,
    /// The cores the process may run on: the container's when it has no quota.
    parallelism: f64,
    /// The CPU time last read, µs, and when.
    last: Option<(u64, Instant)>,
}

impl ContainerCpu {
    fn open(parallelism: usize) -> Option<Self> {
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
    fn share(&mut self, now: Instant) -> Option<f64> {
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

/// The machine's CPU.
struct MachineCpu {
    /// Its times last read.
    last: Option<Times>,
}

impl MachineCpu {
    fn open() -> Option<Self> {
        times_of(&std::fs::read_to_string(MACHINE_STAT).ok()?)?;
        Some(Self { last: None })
    }

    /// The share of the machine's CPU time since the last ask that was busy.
    fn share(&mut self) -> Option<f64> {
        let Some(times) = std::fs::read_to_string(MACHINE_STAT)
            .ok()
            .and_then(|stat| times_of(&stat))
        else {
            self.last = None;
            return None;
        };
        busy_between(self.last.replace(times)?, times)
    }
}

/// The machine's CPU times, in its clock ticks: in all, and busy (all but idle and waiting for
/// input or output; time a hypervisor gave others is busy, as the machine had none of it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Times {
    pub(crate) all: u64,
    pub(crate) busy: u64,
}

/// The machine's times in `stat`, the text of `/proc/stat`: its `cpu` line's user, nice, system,
/// idle, iowait, irq, softirq and steal (its guest times are in user and nice already).
pub(crate) fn times_of(stat: &str) -> Option<Times> {
    let line = stat.lines().find_map(|line| line.strip_prefix("cpu "))?;
    let fields: Vec<u64> = line
        .split_whitespace()
        .take(8)
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    let [user, nice, system, idle, iowait, irq, softirq, steal] = fields[..] else {
        return None;
    };
    let all = user + nice + system + idle + iowait + irq + softirq + steal;
    Some(Times {
        all,
        busy: all - idle - iowait,
    })
}

/// The share of the time from `before` to `after` that was busy, when any time passed.
pub(crate) fn busy_between(before: Times, after: Times) -> Option<f64> {
    let all = after.all.checked_sub(before.all)?;
    let busy = after.busy.saturating_sub(before.busy);
    (all > 0).then(|| busy as f64 / all as f64)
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
