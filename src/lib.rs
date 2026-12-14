//! The shared core of Asset Check's checkers, such as `fire-cli` (textures) and `review3d-cli`
//! (models).
//!
//! It answers one question the same way for every caller (the commit hook, Fork, Lookout, a
//! plugin in another app): *how is this file checked?* It also defines the catalog every checker
//! describes its rules in, and the results every checker writes.
//!
//! It doesn't contain the rules (they live in a rules repository, a git submodule of the
//! project), and doesn't run the checks: each checker reads its own files and runs its own rules.
//!
//! - [`rules`] is rules format 3 (`rules.json` and `categories/<category>.json`):
//!   [`rules::RulesRepo::load`] reads a rules repository, [`rules::RulesRepo::problems`] lists
//!   what makes it invalid, read against the checkers' catalogs, [`rules::RulesRepo::matcher`]
//!   says how each file is checked, [`rules::explain`] says why in words, and
//!   [`rules::RulesRepo::save`] writes the rules in the one house layout.
//! - [`catalog`] reads each checker's rule catalog (format 2): the categories it provides and its
//!   rules; [`codegen`] generates the code a checker's `build.rs` makes from its catalog.
//! - [`results`] is the format every checker writes with `--results`.
//! - [`git`] lists the staged files, the branch, and where to read each file's staged content.
//! - [`cache`] keeps each file's results entry until something that decides it changes.
//! - [`json`] keeps JSON's key order, and lays JSON out in the house style.

pub mod cache;
pub mod catalog;
pub mod codegen;
mod context;
mod digest;
mod file;
pub mod git;
pub mod json;
mod pattern;
pub mod results;
pub mod rules;
mod version;

pub use context::Context;
pub use pattern::Pattern;
