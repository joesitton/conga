//! Check and fix declaration order: public before private, callers above their helpers.

pub mod cli;
pub mod config;
mod files;
pub mod findings;
pub mod fix;
pub mod git;
mod glob;
pub mod languages;
mod load_order;
pub mod model;
pub mod plan;
mod syntax;
mod text;
