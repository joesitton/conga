//! Check and fix declaration order: public before private, callers above their helpers.

pub mod cli;
pub mod config;
pub mod findings;
pub mod fix;
mod glob;
pub mod languages;
pub mod model;
pub mod plan;
