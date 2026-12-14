//! Where files are checked.

use std::path::{Path, PathBuf};

use crate::rules::AssetPath;
use crate::rules::condition::relative_to;

/// Where files are checked: the repository, and the branch they're committed to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Context {
    /// The repository's top folder (`git rev-parse --show-toplevel`). Absolute paths are made
    /// relative to it.
    pub repo_root: PathBuf,
    /// The branch the files are being committed to, or a pull request's target branch. `None`
    /// for a detached HEAD.
    pub branch: Option<String>,
}

impl Context {
    /// `path` relative to the repository's top folder with `/` separators, as results use it, or
    /// `None` if it lies outside. `path` is relative to the top folder, as git prints it, or
    /// absolute.
    pub fn repo_path(&self, path: &Path) -> Option<String> {
        relative_to(&self.repo_root, path)
    }

    /// The file at `path`, as conditions test it.
    pub fn asset(&self, path: &Path) -> AssetPath {
        AssetPath::new(&self.repo_root, path)
    }
}
