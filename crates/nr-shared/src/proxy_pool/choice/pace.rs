//! An exit's pace (2026-12-08): how much longer or shorter a route through it takes than
//! its kind's usual time, by the one measure of an exit's speed, the upkeep check's download
//! ([`ProxyState::download_ms`]).
//!
//! A kind's usual time was measured through a mix of exits, so the median speed of the healthy
//! seeds is the neutral point: an exit's pace is its speed over that median. A seed whose speed is
//! not measured is at the median (pace 1).

use crate::proxy_pool::ProxyState;

/// The median speed of `healthy`, of those whose speed is measured; none when none is.
pub fn median_speed_ms(healthy: &[ProxyState]) -> Option<f64> {
    let mut speeds: Vec<u64> = healthy
        .iter()
        .filter(|s| s.healthy)
        .filter_map(|s| s.download_ms)
        .collect();
    if speeds.is_empty() {
        return None;
    }
    speeds.sort_unstable();
    let middle = speeds.len() / 2;
    Some(if speeds.len() % 2 == 1 {
        speeds[middle] as f64
    } else {
        f64::midpoint(speeds[middle - 1] as f64, speeds[middle] as f64)
    })
}

/// The pace of an exit of speed `speed_ms` among seeds of median speed `median_ms`: its speed over
/// the median; 1, the median's, when either is not measured.
pub fn pace(speed_ms: Option<u64>, median_ms: Option<f64>) -> f64 {
    match (speed_ms, median_ms) {
        (Some(speed), Some(median)) if median > 0.0 => speed as f64 / median,
        _ => 1.0,
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/proxy_pool/choice/pace.rs"]
mod tests;
