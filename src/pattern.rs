//! Glob patterns: in conditions, `check`, and patterns parameters.

use globset::{GlobBuilder, GlobMatcher};
use serde::Deserialize;

/// A glob from the rules: a `check` path, a Name or Folder condition's value, or a patterns parameter.
///
/// Every pattern is compiled the same way, on every platform, so every caller gets the same
/// answer:
/// - matching is case-sensitive, unless made with [`Pattern::new`] to ignore case;
/// - `*`, `?` and `[...]` never match `/`, and `**` matches across folders;
/// - `\` escapes the next character (globset does this by default only on Unix).
///
/// A pattern that isn't a valid glob never matches anything;
/// [`RulesRepo::problems`](crate::rules::RulesRepo::problems) reports it.
#[derive(Clone, Debug, Deserialize)]
#[serde(from = "String")]
pub struct Pattern {
    text: String,
    glob: Result<GlobMatcher, String>,
}

impl From<String> for Pattern {
    fn from(text: String) -> Pattern {
        Pattern::new(text, false)
    }
}

impl Pattern {
    /// The pattern `text`, matched case-sensitively unless `ignore_case`.
    pub fn new(text: impl Into<String>, ignore_case: bool) -> Pattern {
        let text = text.into();
        let glob = GlobBuilder::new(&text)
            .case_insensitive(ignore_case)
            .literal_separator(true)
            .backslash_escape(true)
            .build()
            .map(|glob| glob.compile_matcher())
            .map_err(|error| error.kind().to_string());
        Pattern { text, glob }
    }
}

impl From<&str> for Pattern {
    fn from(text: &str) -> Pattern {
        Pattern::from(text.to_owned())
    }
}

impl PartialEq for Pattern {
    fn eq(&self, other: &Pattern) -> bool {
        self.text == other.text
    }
}

impl Eq for Pattern {}

impl Pattern {
    /// The pattern as written in `rules.json`.
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Whether `candidate` (a file name without its extension, a repository-relative path with
    /// `/` separators, or a branch name) matches. Always `false` for an invalid pattern.
    pub fn is_match(&self, candidate: &str) -> bool {
        self.glob
            .as_ref()
            .is_ok_and(|glob| glob.is_match(candidate))
    }

    /// Why the pattern isn't a valid glob, or `None` if it is.
    pub fn error(&self) -> Option<&str> {
        self.glob.as_ref().err().map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::Pattern;

    #[test]
    fn matching_is_case_sensitive_and_stars_stay_in_one_folder() {
        assert!(Pattern::from("T_*_N").is_match("T_Crate_N"));
        assert!(!Pattern::from("T_*_N").is_match("t_crate_n"));
        assert!(!Pattern::from("Assets/*").is_match("Assets/Art/T_Crate.png"));
        assert!(Pattern::from("Assets/**").is_match("Assets/Art/T_Crate.png"));
        assert!(Pattern::from("proto/*").is_match("proto/crates"));
        assert!(!Pattern::from("proto/*").is_match("proto/crates/v2"));
    }

    #[test]
    fn an_invalid_pattern_reports_why_and_never_matches() {
        let pattern = Pattern::from("T_[");
        assert!(pattern.error().is_some());
        assert!(!pattern.is_match("T_["));
        assert_eq!(Pattern::from("T_*").error(), None);
    }
}
