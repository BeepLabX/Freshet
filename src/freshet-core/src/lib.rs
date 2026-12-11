//! Freshet's platform-neutral core, ported from the C# 1.x app.

pub mod elevation;
pub mod engine;
pub mod explain;
#[cfg(feature = "net")]
pub mod feed;
pub mod icons;
pub mod known_issues;
pub mod list;
pub mod metadata;
pub mod model;
pub mod notes;
#[cfg(feature = "net")]
pub mod net;
pub mod process;
pub mod progress;
pub mod running;
pub mod self_updaters;
pub mod sizes;
pub mod storage;
pub mod table;
pub mod version;
pub mod winget;

#[cfg(test)]
mod tests;
