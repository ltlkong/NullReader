//! A process's capacity for work, moved by its measured load.
//!
//! One [`Sampler`] per process measures each second: task scheduling delay
//! (work given to [`Capacity::instrument`]), free memory and the CPU its work runs on: the busier
//! of its container and the machine.
//! Each [`Capacity`] follows the curve ([`Pace`]):
//! starts at the core count, grows while used and on time, and backs off by
//! up to a tenth a second under lateness, low memory or saturated CPU.
//! [`Machine`] is what the process runs on; [`Machine::sampler`] on
//! [`Machine::of`] measures lateness only.
//!
//! ```
//! # #[tokio::main(flavor = "current_thread")]
//! # async fn main() -> Result<(), load_pace::ReadError> {
//! let sampler = load_pace::Sampler::start()?;
//! let work = sampler.capacity();
//! let place = work.place().await;
//! work.instrument(async { /* the work */ }).await;
//! drop(place);
//! # Ok(())
//! # }
//! ```

mod capacity;
mod cpu;
mod curve;
mod machine;
mod sampler;

pub use capacity::{Capacity, Place};
pub use curve::{MOST_FALL, MOST_GROWTH, Pace, Sample, TARGET};
pub use machine::{Bytes, Machine, ReadError, Source};
pub use sampler::Sampler;
