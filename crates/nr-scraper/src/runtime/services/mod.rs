//! * `steps`: one picked step from start to its single `step_finished`:
//!   its work and its report
//! * `document`: the step's outputs: its own share stored, and the one
//!   file its parses read stored once
//! * `bundles`: session bundles loaded from and stored through the worker,
//!   and the cache of those loaded
//! * `templates`: a delivered page filed among its site's templates

pub(crate) mod bundles;
pub(crate) mod document;
pub(crate) mod steps;
pub(crate) mod templates;
