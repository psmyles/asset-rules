//! Rules format 3: `rules.json` and `categories/<category>.json`.
//!
//! The format is defined in Lookout's `docs/FORMAT.md` (psmyles/lookout). Its terms:
//! - the **project** settings, in `rules.json`: the mode, which files are checked, and the
//!   categories the project uses;
//! - a **category** (Textures, Models), in `categories/<category>.json`: its checker, its formats,
//!   its **defaults** (a setting for every rule) and its **types**;
//! - a **type**: a name, **conditions** that all hold for its files, and its **changes** to the
//!   defaults.
//!
//! [`RulesRepo::load`] reads a rules repository. Reading checks only the shape of each file; what
//! the files say is checked by [`RulesRepo::problems`]. [`RulesRepo::save`] writes it back in the
//! one house layout every tool uses. [`explain`] says in words how a file is checked, and
//! [`check_report`] is what a checker's `rules check` prints.

mod check;
pub(crate) mod condition;
mod explain;
mod matching;
mod read;
mod write;

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::digest::sha256;
use crate::json::Node;
use crate::results::{Finding, Severity, ToolInfo, too_old};

pub use check::{Level, Problem, ProblemKind, check_exit_code, check_report};
pub use condition::{
    AssetPath, CompiledCondition, NoProperties, Outcome, Properties, PropertyValue, Tested,
};
pub use explain::explain;
pub use matching::{
    EffectiveSetting, FileMatch, Matched, MatchedCondition, Matcher, SkippedBy, effective_settings,
};

/// The rules format version this crate reads and writes.
pub const RULES_VERSION: u64 = 3;

/// The project settings' file, at the top of a rules repository.
pub const RULES_FILE: &str = "rules.json";

/// The folder beside [`RULES_FILE`] that holds one file per category.
pub const CATEGORIES_DIR: &str = "categories";

/// Whether findings only advise the artist or can stop a commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// The artist can always commit.
    Advise,
    /// An Error finding stops the commit until it's fixed.
    Enforce,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Advise => "advise",
            Mode::Enforce => "enforce",
        }
    }

    pub fn parse(text: &str) -> Option<Mode> {
        match text {
            "advise" => Some(Mode::Advise),
            "enforce" => Some(Mode::Enforce),
            _ => None,
        }
    }
}

/// A rule's severity in a setting: Off, or the severity of its findings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SettingSeverity {
    /// The rule isn't checked.
    Off,
    Info,
    Warning,
    Error,
}

impl SettingSeverity {
    pub fn as_str(self) -> &'static str {
        match self {
            SettingSeverity::Off => "off",
            SettingSeverity::Info => "info",
            SettingSeverity::Warning => "warning",
            SettingSeverity::Error => "error",
        }
    }

    pub fn parse(text: &str) -> Option<SettingSeverity> {
        match text {
            "off" => Some(SettingSeverity::Off),
            "info" => Some(SettingSeverity::Info),
            "warning" => Some(SettingSeverity::Warning),
            "error" => Some(SettingSeverity::Error),
            _ => None,
        }
    }

    /// The severity of the rule's findings, or `None` when it's Off.
    pub fn finding(self) -> Option<Severity> {
        match self {
            SettingSeverity::Off => None,
            SettingSeverity::Info => Some(Severity::Info),
            SettingSeverity::Warning => Some(Severity::Warning),
            SettingSeverity::Error => Some(Severity::Error),
        }
    }
}

impl From<Severity> for SettingSeverity {
    fn from(severity: Severity) -> SettingSeverity {
        match severity {
            Severity::Info => SettingSeverity::Info,
            Severity::Warning => SettingSeverity::Warning,
            Severity::Error => SettingSeverity::Error,
        }
    }
}

/// What a condition tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Attribute {
    /// The file name without its extension: `T_Rock_N` for `T_Rock_N.png`.
    Name,
    /// The folder the file is in, from the project's root: `Assets/Content/Rocks`.
    Folder,
    /// The extension without the dot, ignoring case: `png`.
    Extension,
    /// A fact the category's checker reads from the file, or from its Unity `.meta` file. The
    /// condition's `property` names it.
    Property,
}

impl Attribute {
    pub fn as_str(self) -> &'static str {
        match self {
            Attribute::Name => "name",
            Attribute::Folder => "folder",
            Attribute::Extension => "extension",
            Attribute::Property => "property",
        }
    }

    pub fn parse(text: &str) -> Option<Attribute> {
        match text {
            "name" => Some(Attribute::Name),
            "folder" => Some(Attribute::Folder),
            "extension" => Some(Attribute::Extension),
            "property" => Some(Attribute::Property),
            _ => None,
        }
    }

    /// The operators this attribute takes. A property's depend on its kind as well, which only
    /// its checker's catalog says; these are all of them.
    pub fn operators(self) -> &'static [Operator] {
        use Operator::*;
        match self {
            Attribute::Name => &[
                Is,
                IsNot,
                StartsWith,
                NotStartsWith,
                EndsWith,
                NotEndsWith,
                Contains,
                NotContains,
                Matches,
                NotMatches,
            ],
            Attribute::Folder => &[In, NotIn, Matches, NotMatches],
            Attribute::Extension => &[In, NotIn],
            Attribute::Property => &[Is, Eq, Ne, Lt, Le, Gt, Ge, In, NotIn],
        }
    }

    /// Whether `ignore_case` applies: Name and Folder only. Extensions always ignore case.
    pub fn takes_ignore_case(self) -> bool {
        matches!(self, Attribute::Name | Attribute::Folder)
    }
}

/// How a condition compares the attribute with its values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Operator {
    Is,
    IsNot,
    StartsWith,
    NotStartsWith,
    EndsWith,
    NotEndsWith,
    Contains,
    NotContains,
    /// A pattern: `*`, `**`, `?` and `[0-9]`.
    Matches,
    NotMatches,
    /// For Folder, the folder or one below it; for Extension and a choice, one of the values.
    In,
    NotIn,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Operator {
    pub fn as_str(self) -> &'static str {
        match self {
            Operator::Is => "is",
            Operator::IsNot => "is_not",
            Operator::StartsWith => "starts_with",
            Operator::NotStartsWith => "not_starts_with",
            Operator::EndsWith => "ends_with",
            Operator::NotEndsWith => "not_ends_with",
            Operator::Contains => "contains",
            Operator::NotContains => "not_contains",
            Operator::Matches => "matches",
            Operator::NotMatches => "not_matches",
            Operator::In => "in",
            Operator::NotIn => "not_in",
            Operator::Eq => "eq",
            Operator::Ne => "ne",
            Operator::Lt => "lt",
            Operator::Le => "le",
            Operator::Gt => "gt",
            Operator::Ge => "ge",
        }
    }

    pub fn parse(text: &str) -> Option<Operator> {
        const ALL: [Operator; 18] = [
            Operator::Is,
            Operator::IsNot,
            Operator::StartsWith,
            Operator::NotStartsWith,
            Operator::EndsWith,
            Operator::NotEndsWith,
            Operator::Contains,
            Operator::NotContains,
            Operator::Matches,
            Operator::NotMatches,
            Operator::In,
            Operator::NotIn,
            Operator::Eq,
            Operator::Ne,
            Operator::Lt,
            Operator::Le,
            Operator::Gt,
            Operator::Ge,
        ];
        ALL.into_iter().find(|operator| operator.as_str() == text)
    }

    /// Whether it holds when none of its values matches (`is_not`, `not_…`), rather than when
    /// any does.
    pub fn is_negative(self) -> bool {
        matches!(
            self,
            Operator::IsNot
                | Operator::NotStartsWith
                | Operator::NotEndsWith
                | Operator::NotContains
                | Operator::NotMatches
                | Operator::NotIn
        )
    }

    /// Whether its values are patterns.
    pub fn takes_patterns(self) -> bool {
        matches!(self, Operator::Matches | Operator::NotMatches)
    }
}

/// Keys a reader didn't know, kept so they're written back where they were: a newer tool's data
/// survives an older tool's save.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Extra(pub Vec<ExtraKey>);

/// One key [`Extra`] keeps.
#[derive(Clone, Debug, PartialEq)]
pub struct ExtraKey {
    /// The known key it came after, or `None` if it came before every known key.
    pub after: Option<String>,
    pub key: String,
    pub value: Node,
}

impl Extra {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// One condition: an attribute, an operator and one or more values.
#[derive(Clone, Debug, PartialEq)]
pub struct Condition {
    pub attribute: Attribute,
    /// For [`Attribute::Property`]: the property's ID from the catalog, such as
    /// `texture.has_alpha`.
    pub property: Option<String>,
    pub operator: Operator,
    /// Text for Name, Folder and Extension; for a property, of its kind.
    pub values: Vec<Value>,
    /// Compare ignoring case (Name and Folder only).
    pub ignore_case: bool,
    pub extra: Extra,
}

impl Condition {
    /// A condition on `attribute` with text values.
    pub fn new<S: Into<String>>(
        attribute: Attribute,
        operator: Operator,
        values: impl IntoIterator<Item = S>,
    ) -> Condition {
        Condition {
            attribute,
            property: None,
            operator,
            values: values
                .into_iter()
                .map(|value| Value::String(value.into()))
                .collect(),
            ignore_case: false,
            extra: Extra::default(),
        }
    }

    /// The values that are text.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        self.values.iter().filter_map(Value::as_str)
    }
}

/// A rule's setting: in a category's defaults, a full one; in a type's changes, only what differs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Setting {
    pub severity: Option<SettingSeverity>,
    /// Parameter key to value, in the order written.
    pub params: Vec<(String, Value)>,
    /// The technical artist's note. In a change, `Some("")` means "no note for this type", where
    /// `None` means the default's note.
    pub note: Option<String>,
    pub extra: Extra,
}

impl Setting {
    pub fn param(&self, key: &str) -> Option<&Value> {
        self.params.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// Whether it sets nothing.
    pub fn is_empty(&self) -> bool {
        self.severity.is_none() && self.params.is_empty() && self.note.is_none()
    }
}

/// Rule ID to setting, in the order written.
pub type Settings = Vec<(String, Setting)>;

/// The setting for rule `id` in `settings`.
pub fn setting<'a>(settings: &'a Settings, id: &str) -> Option<&'a Setting> {
    settings.iter().find(|(rule, _)| rule == id).map(|(_, s)| s)
}

/// One of `skip`: files that meet its conditions aren't checked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkipEntry {
    /// What it's for, such as "Baked lighting".
    pub label: String,
    /// All must hold, as a type's do. Name, Folder and Extension only.
    pub conditions: Vec<Condition>,
    pub extra: Extra,
}

/// `rules.json`: the project settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    /// The project's mode, which a category or a type can override.
    pub mode: Mode,
    /// Patterns of the paths to check, from the project's root. A file whose path matches none
    /// isn't checked.
    pub check: Vec<String>,
    pub skip: Vec<SkipEntry>,
    /// Checker name to the oldest version that reads these rules.
    pub requires: BTreeMap<String, String>,
    /// The IDs of the categories the project uses, each with its file in [`CATEGORIES_DIR`].
    pub categories: Vec<String>,
    pub extra: Extra,
}

/// `categories/<category>.json`: one category's rules.
#[derive(Clone, Debug, PartialEq)]
pub struct CategoryRules {
    /// The category's ID from its checker's catalog, which names the file.
    pub category: String,
    /// The program that checks this category, and whose catalog describes its rules.
    pub checker: String,
    /// Extensions, lower case and without the dot.
    pub formats: Vec<String>,
    /// The catalog's default set the defaults started from, such as `unity`: the texts a set
    /// words differently (why a rule matters in that engine) are that set's. `None`: the
    /// catalog's own texts.
    pub set: Option<String>,
    /// The category's own mode; `None` takes the project's.
    pub mode: Option<Mode>,
    /// A full setting for every rule in the catalog.
    pub defaults: Settings,
    /// In match order: a file gets the first type whose conditions all hold.
    pub types: Vec<Type>,
    pub extra: Extra,
}

impl CategoryRules {
    /// The type named `name`.
    pub fn type_named(&self, name: &str) -> Option<&Type> {
        self.types.iter().find(|t| t.name == name)
    }

    /// Whether `extension` (any case, without the dot) is one of its formats.
    pub fn takes(&self, extension: &str) -> bool {
        self.formats
            .iter()
            .any(|format| format.eq_ignore_ascii_case(extension))
    }
}

/// One type in a category.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Type {
    /// Unique within the category: how everything refers to the type.
    pub name: String,
    /// The type's own mode; `None` takes the category's, then the project's.
    pub mode: Option<Mode>,
    /// All must hold for a file to get the type.
    pub conditions: Vec<Condition>,
    /// What differs from the category's defaults.
    pub changes: Settings,
    pub extra: Extra,
}

/// A rules repository: `rules.json` and the category files it lists.
#[derive(Clone, Debug)]
pub struct RulesRepo {
    path: PathBuf,
    digest: String,
    pub project: Project,
    /// The category files that could be read, in the order `rules.json` lists them.
    pub categories: Vec<CategoryRules>,
    /// What loading found: category files missing, unreadable or not listed.
    load_problems: Vec<Problem>,
}

impl RulesRepo {
    /// Reads the `rules.json` at `path` and the category files it lists.
    ///
    /// Fails only if `rules.json` itself can't be used. A category file that's missing or can't
    /// be read is left out, and [`RulesRepo::problems`] reports it.
    pub fn load(path: &Path) -> Result<RulesRepo, LoadError> {
        read::load(path)
    }

    /// A repository made of rules already in memory, as an editor holds them, to be checked or
    /// matched against. `path` is where its `rules.json` is, or would be.
    pub fn from_parts(path: &Path, project: Project, categories: Vec<CategoryRules>) -> RulesRepo {
        RulesRepo {
            path: path.to_owned(),
            digest: String::new(),
            project,
            categories,
            load_problems: Vec::new(),
        }
    }

    /// The path of its `rules.json`.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The folder `rules.json` is in.
    pub fn dir(&self) -> &Path {
        self.path.parent().unwrap_or(Path::new(""))
    }

    /// Where category `id`'s file is.
    pub fn category_path(&self, id: &str) -> PathBuf {
        category_path(self.dir(), id)
    }

    /// `sha256:<hex>` of the files as loaded: `rules.json`, then each category file in order.
    /// Empty for a repository made with [`RulesRepo::from_parts`].
    pub fn digest(&self) -> &str {
        &self.digest
    }

    /// The category with ID `id`.
    pub fn category(&self, id: &str) -> Option<&CategoryRules> {
        self.categories.iter().find(|c| c.category == id)
    }

    /// The finding for `tool` when it's older than `requires` asks: a warning, or an error when
    /// the project's mode is Enforce. `None` when it's new enough or isn't listed.
    pub fn too_old(&self, tool: &ToolInfo) -> Option<Finding> {
        let severity = match self.project.mode {
            Mode::Advise => Severity::Warning,
            Mode::Enforce => Severity::Error,
        };
        too_old(tool, self.project.requires.get(&tool.name)?, severity)
    }
}

/// Where category `id`'s file is in the rules repository at `dir`.
pub fn category_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(CATEGORIES_DIR).join(format!("{id}.json"))
}

/// Whether `id` can be a category's ID, and so a file name: a lowercase word, `[a-z0-9_]`,
/// starting with a letter.
pub fn is_category_id(id: &str) -> bool {
    id.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Why a rules file couldn't be read.
#[derive(Debug)]
pub enum FileError {
    Read(io::Error),
    /// Not JSON.
    Json(serde_json::Error),
    /// Its `version` is missing (`None`) or isn't [`RULES_VERSION`] (the value as written).
    Version(Option<String>),
    /// Not shaped like the file: a key missing, or a value of the wrong kind.
    Shape {
        at: String,
        message: String,
    },
}

impl fmt::Display for FileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FileError::Read(error) => write!(f, "can't be read: {error}"),
            FileError::Json(error) => write!(f, "isn't valid JSON: {error}"),
            FileError::Version(None) => write!(
                f,
                "has no \"version\"; this tool reads rules version {RULES_VERSION}"
            ),
            FileError::Version(Some(found)) => match found.parse::<u64>() {
                Ok(older) if older < RULES_VERSION => write!(
                    f,
                    "is rules version {found}, an older format this tool doesn't read: it reads \
                     rules version {RULES_VERSION}, so these rules need writing again in it"
                ),
                Ok(_) => write!(
                    f,
                    "is rules version {found}, newer than this tool reads (version \
                     {RULES_VERSION}); the tool may need updating"
                ),
                Err(_) => write!(
                    f,
                    "is rules version {found}, but this tool reads version {RULES_VERSION}"
                ),
            },
            FileError::Shape { at, message } if at.is_empty() => f.write_str(message),
            FileError::Shape { at, message } => write!(f, "{at}: {message}"),
        }
    }
}

/// Why a `rules.json` couldn't be used.
#[derive(Debug)]
pub struct LoadError {
    pub path: PathBuf,
    pub error: FileError,
    /// `requires` read from the file whatever its version, so a tool too old for newer rules can
    /// still say what to update ([`LoadError::too_old`]).
    pub requires: BTreeMap<String, String>,
}

impl LoadError {
    /// For rules this tool can't read because of their version: the finding saying what to
    /// update, if `requires` asks for a newer `tool`. An error, since nothing could be checked.
    pub fn too_old(&self, tool: &ToolInfo) -> Option<Finding> {
        match self.error {
            FileError::Version(_) => too_old(tool, self.requires.get(&tool.name)?, Severity::Error),
            _ => None,
        }
    }
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.path.display(), self.error)
    }
}

impl Error for LoadError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match &self.error {
            FileError::Read(error) => Some(error),
            FileError::Json(error) => Some(error),
            FileError::Version(_) | FileError::Shape { .. } => None,
        }
    }
}

impl Project {
    /// Reads `rules.json`'s text.
    pub fn parse(text: &str) -> Result<Project, FileError> {
        read::project(text)
    }
}

impl CategoryRules {
    /// Reads a category file's text.
    pub fn parse(text: &str) -> Result<CategoryRules, FileError> {
        read::category(text)
    }
}

/// The digest of the files a repository was loaded from: each file's name and bytes, in order.
fn digest_of(files: &[(String, Vec<u8>)]) -> String {
    let mut all = Vec::new();
    for (name, bytes) in files {
        all.extend_from_slice(name.as_bytes());
        all.push(0);
        all.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        all.extend_from_slice(bytes);
    }
    sha256(&all)
}

/// The category files in `dir`'s [`CATEGORIES_DIR`], by ID, sorted.
fn category_files_in(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir.join(CATEGORIES_DIR)) else {
        return Vec::new();
    };
    let mut ids: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.strip_suffix(".json").map(str::to_owned)
        })
        .collect();
    ids.sort();
    ids
}
