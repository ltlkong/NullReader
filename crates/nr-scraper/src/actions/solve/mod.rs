//! The solver plug-in interface: units per check kind (declared by the
//! judge's seed), acting in the given order, once per step. The base has
//! none ([`Solvers::none`]): an unsolved challenge is only waited on, then
//! the step fails as challenged. Units are supplied by the assembly.
//!
//! A unit may need a script from the document's start
//! ([`Solver::document_script`]), injected by the heavy engine into its
//! isolated world before navigation; what it holds is released
//! ([`Solver::let_go`]) after request actions and on judgements where the
//! unit won't act.
//!
//! Units that ask an outside service ([`Solver::asks_outside`]) act only on
//! steps allowed to (`ScrapeJob::may_ask_outside`, set only for background
//! jobs), and get the step deadline and exit ([`Outside`]); others get
//! neither ([`Given`]).

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use async_trait::async_trait;
use nr_shared::model::Failure;
use tokio::time::Instant;

use crate::actions::page::Page;
use crate::actions::pace::Strokes;
use crate::interfaces::helpers::Exit;

/// One unit: passes kinds of check on a page.
#[async_trait]
pub trait Solver: Send + Sync + 'static {
    /// Pass the check of kind `check` on `page`, drawn in the element
    /// `drawn_in` names when the judge's seed says where (a CSS selector),
    /// by `deadline` at the latest: done when the future is (it may wait on
    /// another service, for a token to put into the page, say). The page is
    /// judged again afterwards, whatever the unit says.
    ///
    /// What it is given of its step besides is `given`: the step's exit to
    /// a unit that asks an outside service alone.
    async fn solve(
        &self,
        page: &mut dyn Page,
        check: &str,
        drawn_in: Option<&str>,
        given: Given<'_>,
        deadline: Instant,
    ) -> Result<(), Failure>;

    /// Whether it asks an outside solving service for its answer: then it
    /// acts only on a step that may ask one ([`Outside`]). None does unless
    /// it says so.
    fn asks_outside(&self) -> bool {
        false
    }

    /// A script the heavy engine runs in its isolated world on every new
    /// document of the main frame of each page, before the document's own
    /// scripts, from before the page navigates: what the unit needs of a
    /// document from its start. None unless the unit has one.
    fn document_script(&self) -> Option<&'static str> {
        None
    }

    /// Let what the unit's document script holds of the document the page
    /// shows go on as the page made it: whether something went (the page
    /// then goes on from it). Nothing unless the unit has a document
    /// script.
    async fn let_go(&self, page: &dyn Page) -> bool {
        let _ = page;
        false
    }
}

/// What a unit is given of its step besides the page.
#[derive(Debug, Clone, Copy, Default)]
pub struct Given<'a> {
    /// The exit the step goes out through, which an outside service may go
    /// out through too: given to a unit that asks one alone
    /// ([`Solver::asks_outside`]); none for every other unit, and for a step
    /// out directly.
    pub exit: Option<&'a Exit>,
    /// The hand's strokes over a page whose check measures it, as the actions seed says
    /// ([`crate::actions::pace::strokes`]).
    pub strokes: Strokes,
}

/// What a step that may ask an outside solving service gives a unit that
/// asks one ([`Solver::asks_outside`]); a step that may not gives none, and
/// no such unit acts on it.
#[derive(Debug, Clone, Copy)]
pub struct Outside<'a> {
    /// Until when such a unit works on the page: the step's own deadline,
    /// not the page's time to become ready (a service takes longer).
    pub deadline: Instant,
    /// The step's exit; none for a step out directly.
    pub exit: Option<&'a Exit>,
}

/// The units an engine has, by the kinds of check each passes.
#[derive(Clone, Default)]
pub struct Solvers {
    /// Every unit, in the order given.
    units: Vec<Arc<dyn Solver>>,
    /// The units of each kind of check, by their place in `units`, in the
    /// order given.
    kinds: BTreeMap<String, Vec<usize>>,
}

impl std::fmt::Debug for Solvers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Solvers")
            .field("kinds", &self.kinds)
            .finish_non_exhaustive()
    }
}

impl Solvers {
    /// No unit: the base's.
    pub fn none() -> Self {
        Self::default()
    }

    /// These and `unit`, for checks of the kinds `checks`, after the units
    /// these have for each.
    #[must_use]
    pub fn with(mut self, checks: &[&str], unit: impl Solver) -> Self {
        let at = self.units.len();
        self.units.push(Arc::new(unit));
        for check in checks {
            self.kinds.entry(check.to_string()).or_default().push(at);
        }
        self
    }

    /// The first unit for checks of kind `check` that is none of `acted`
    /// (places in the order given), with its place; one that asks an
    /// outside service only when the step `may_ask` one.
    pub(crate) fn next(
        &self,
        check: &str,
        acted: &HashSet<usize>,
        may_ask: bool,
    ) -> Option<(usize, &dyn Solver)> {
        self.kinds
            .get(check)?
            .iter()
            .filter(|at| !acted.contains(at))
            .map(|&at| (at, self.units[at].as_ref()))
            .find(|(_, unit)| may_ask || !unit.asks_outside())
    }

    /// The units that have a document script, with their places.
    pub(crate) fn holding(&self) -> impl Iterator<Item = (usize, &dyn Solver)> {
        self.units
            .iter()
            .enumerate()
            .filter(|(_, unit)| unit.document_script().is_some())
            .map(|(at, unit)| (at, unit.as_ref()))
    }

    /// Whether the unit at `at` is for checks of kind `check`.
    pub(crate) fn is_for(&self, at: usize, check: &str) -> bool {
        self.kinds
            .get(check)
            .is_some_and(|units| units.contains(&at))
    }

    /// The kinds of check it has units for, in their order.
    pub fn checks(&self) -> impl Iterator<Item = &str> {
        self.kinds.keys().map(String::as_str)
    }

    /// The units' document scripts, in the order the units were given.
    pub fn document_scripts(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.units.iter().filter_map(|unit| unit.document_script())
    }
}
