//! The in-page probe (`probe.js`), which measures what a live page's main thread does and what it
//! shows, called with the judge's parameters and whether the page is a renderer's.

use crate::judge::{Probe, Runs};

const PROBE: &str = include_str!("probe.js");

/// The probe called with `params`, for a page the tool that `runs` it runs.
pub(crate) fn probe_script(params: &Probe, runs: Runs) -> String {
    let params = serde_json::to_string(params).expect("the probe's parameters are JSON");
    let rendered = runs == Runs::Renderer;
    format!("{}({params}, {rendered});\n", PROBE.trim_end())
}

#[cfg(test)]
#[path = "../../../tests/unit/engine/ready/probe.rs"]
mod tests;
