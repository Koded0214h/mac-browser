//! Resource Manager primitives (PRD FR-03): process sampling, bounded sample
//! history, and tab activity tracking.
//!
//! Engine-independent: the browser feeds tab activity in and reads samples out.

mod activity;
mod history;
mod sampler;
mod thread;

pub use activity::{ActivityState, TabActivity};
pub use history::SampleHistory;
pub use sampler::{ProcessSample, ProcessSampler};
pub use thread::SamplerThread;
