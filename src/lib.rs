//! The shared core of Asset Check's two checkers, `fire-cli` (images) and `review3d-cli`
//! (models).
//!
//! It answers one question the same way for every caller: *which rules apply to this file?*
//! It also defines the results format both CLIs write.
//!
//! It does not contain the rules (they live in the rules repo, a separate git submodule) and
//! does not know what a rule means: it hands each CLI the path of the rules file that applies,
//! and the CLI parses that file and runs the checks.
//!
//! - [`rules`] is rules format 3 (`rules.json` and `categories/<category>.json`):
//!   [`rules::RulesRepo::load`] reads a rules repository, [`rules::RulesRepo::problems`] lists
//!   what makes it invalid, read against the checkers' catalogs, [`rules::RulesRepo::matcher`]
//!   says how each file is checked, and [`rules::RulesRepo::save`] writes it. It replaces the
//!   format below, which goes once nothing here uses it.
//! - [`Rules::load`] reads `rules.json` version 2, and [`Rules::check`] lists the problems in
//!   it.
//! - [`resolve`] says which type, profile, stage and rules file apply to a file; [`explain`]
//!   says why, for each CLI's `rules explain` command.
//! - [`results`] is the format both CLIs write with `--results`.
//! - [`git`] lists the staged files, the branch, and where to read each file's staged content.
//! - [`cache`] keeps each file's results entry until something that decides it changes.
//! - [`catalog`] reads each checker's rule catalog (format 2): the categories it provides and its
//!   rules; [`codegen`] generates the code a checker's `build.rs` makes from its catalog.
//! - [`json`] writes `rules.json` and rules files in the one style every tool uses.

pub mod cache;
pub mod catalog;
mod check;
pub mod codegen;
mod context;
mod digest;
mod explain;
mod file;
pub mod git;
pub mod json;
mod legacy;
mod pattern;
mod resolve;
pub mod results;
pub mod rules;
mod version;

pub use check::{Level, Problem, ProblemKind};
pub use context::Context;
pub use explain::explain;
pub use legacy::{
    ANY_STAGE, BranchStage, CHECKERS, FileType, Mode, Profile, RULES_VERSION, Rules, RulesError,
    SKIP_VERSION, Skip, TOOLS,
};
pub use pattern::Pattern;
pub use resolve::{Resolution, Resolved, SkippedBy, StageFrom, resolve};
