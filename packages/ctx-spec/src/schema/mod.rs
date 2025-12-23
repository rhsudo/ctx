//! Data models for OpenSpec specs and changes.

mod change;
mod delta;
mod requirement;
mod spec;

pub use change::{Change, Task, TaskStatus};
pub use delta::{Delta, DeltaOperation};
pub use requirement::{Requirement, Scenario};
pub use spec::Spec;
