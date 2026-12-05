//! Everything that acts on a page.

mod act;
mod capture;
mod check;
/// A page in memory for this crate's tests.
#[cfg(test)]
#[path = "../../tests/support/actions/page.rs"]
mod fake;
mod page;
mod program;
mod run;
pub mod seed;
mod solve;

pub use act::{Act, Acting, Done, check_names};
pub use capture::{Snapshot, Snapshots};
pub use page::{Area, Page, PageError, Posts, ScreenFrame};
pub use program::{COUNTRY, On, Program, Programs, Seen, Set};
pub use run::{Below, LOWEST_PX, PAGE_ACTIVE_LIMIT, Sight, Sighting, WALK_SCREENS, Walk};
pub use solve::{Given, Outside, Solver, Solvers};
