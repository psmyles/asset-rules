//! What makes format 3 files invalid (FORMAT.md, "What makes the files invalid").

use std::collections::BTreeMap;
use std::fmt;

use serde_json::Value;

use super::{
    Attribute, CATEGORIES_DIR, CategoryRules, Condition, Operator, Project, RULES_FILE, RulesRepo,
    Setting, SettingSeverity, Settings, is_category_id,
};
use crate::Pattern;
use crate::catalog::{self, Catalog, PropertyKind, PropertySource};
use crate::version::Version;

/// How serious a [`Problem`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// The rules still work.
    Warning,
    /// A checker refuses the rules until it's fixed.
    Error,
}

impl fmt::Display for Level {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Level::Warning => "warning",
            Level::Error => "error",
        })
    }
}

/// What kind of problem it is. FORMAT.md's errors and warnings, by number, are noted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProblemKind {
    /// Error 1: a category file whose `version` isn't 3. (`rules.json`'s own refuses to load.)
    Version,
    /// Error 2: a category in `rules.json` without its file.
    MissingCategoryFile,
    /// Error 2: a category whose checker's catalog doesn't provide it.
    CategoryNotProvided,
    /// A category file that can't be read: not JSON, or not shaped like one.
    UnreadableFile,
    /// Error 3: a format in two categories.
    FormatInTwoCategories,
    /// Error 4: a missing or duplicated type name.
    TypeName,
    /// Error 5: a type with no conditions, or only `.meta` conditions.
    NoConditions,
    /// Error 6: a condition with an unknown property, an operator that doesn't belong to its
    /// attribute, no values, values of the wrong kind, or a pattern that can't be read.
    BadCondition,
    /// Error 7: a setting with an unknown rule ID or parameter, a value of the wrong kind or out
    /// of its range, or (in `defaults`) no severity.
    BadSetting,
    /// `check` lists no paths, or a pattern that can't be read.
    BadCheck,
    /// A `skip` entry with no label or no conditions, or a condition on a property.
    BadSkip,
    /// A `requires` value that isn't a version.
    BadRequires,
    /// A category ID in `rules.json` that can't name a file, or is listed twice.
    BadCategoryList,
    /// A category file whose `category` isn't its file's name, whose `checker` is empty, whose
    /// `formats` are empty, repeated or not lower-case extensions without the dot (or not ones
    /// the checker reads), or whose `set` the checker doesn't offer.
    BadCategoryFile,
    /// Warning 1: a rule the catalog has that `defaults` lacks. It's Off.
    RuleNotInDefaults,
    /// Warning 2: a file in `categories/` that `rules.json` doesn't list. It's ignored.
    UnlistedCategoryFile,
    /// Warning 3: `requires` lower than what the rules need.
    RequiresTooLow,
}

impl ProblemKind {
    pub fn level(self) -> Level {
        match self {
            ProblemKind::RuleNotInDefaults
            | ProblemKind::UnlistedCategoryFile
            | ProblemKind::RequiresTooLow => Level::Warning,
            _ => Level::Error,
        }
    }
}

/// One problem in a rules repository.
///
/// Displays as `<level>: <file>: <at>: <message>`, such as
/// `error: categories/textures.json: types[1].conditions[0]: has no values`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub kind: ProblemKind,
    /// The file, from the rules repository's top: `rules.json`, `categories/textures.json`.
    pub file: String,
    /// Where in the file: `types[1].conditions[0]`, `defaults.texture.max_size`. Empty for the
    /// whole file.
    pub at: String,
    /// What's wrong, for the technical artist.
    pub message: String,
}

impl Problem {
    pub(crate) fn new(
        kind: ProblemKind,
        file: &str,
        at: impl Into<String>,
        message: impl Into<String>,
    ) -> Problem {
        Problem {
            kind,
            file: file.to_owned(),
            at: at.into(),
            message: message.into(),
        }
    }

    pub fn level(&self) -> Level {
        self.kind.level()
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.at.is_empty() {
            write!(f, "{}: {}: {}", self.level(), self.file, self.message)
        } else {
            write!(
                f,
                "{}: {}: {}: {}",
                self.level(),
                self.file,
                self.at,
                self.message
            )
        }
    }
}

impl RulesRepo {
    /// Every problem in the rules: `rules.json`'s, what loading found, then each category's, in
    /// file order. A category whose checker's catalog is among `catalogs` is also read against
    /// it: its rules, parameters and properties, and what `requires` must ask for.
    pub fn problems(&self, catalogs: &[&Catalog]) -> Vec<Problem> {
        let mut out = Out {
            file: RULES_FILE.to_owned(),
            list: Vec::new(),
        };
        project(&self.project, &mut out);
        requires(&self.project, &self.required_versions(catalogs), &mut out);
        out.list.extend(self.load_problems.iter().cloned());
        for (i, category) in self.categories.iter().enumerate() {
            out.file = format!("{CATEGORIES_DIR}/{}.json", category.category);
            category_file(category, &mut out);
            formats_taken(category, &self.categories[..i], &mut out);
            if let Some(catalog) = catalog_for(catalogs, &category.checker) {
                against_catalog(category, catalog, &mut out);
            }
        }
        out.list
    }

    /// The errors among [`RulesRepo::problems`]: while there are any, a checker refuses the rules.
    pub fn errors(&self, catalogs: &[&Catalog]) -> Vec<Problem> {
        let mut problems = self.problems(catalogs);
        problems.retain(|problem| problem.level() == Level::Error);
        problems
    }

    /// For each checker of a category whose catalog is among `catalogs`, the oldest version that
    /// reads these rules: the first that read the rules format, or that has a rule switched on
    /// or a property a condition uses, whichever is newest. What `requires` should ask for.
    pub fn required_versions(&self, catalogs: &[&Catalog]) -> BTreeMap<String, String> {
        let mut out: BTreeMap<String, String> = BTreeMap::new();
        for category in &self.categories {
            let Some(catalog) = catalog_for(catalogs, &category.checker) else {
                continue;
            };
            let mut versions = vec![catalog.rules_format.since.as_str()];
            let on = |setting: &Setting| {
                setting
                    .severity
                    .is_some_and(|severity| severity != SettingSeverity::Off)
            };
            let changes = category.types.iter().flat_map(|kind| &kind.changes);
            for (id, setting) in category.defaults.iter().chain(changes) {
                if on(setting)
                    && let Some(rule) = catalog.rule(id)
                {
                    versions.push(&rule.since);
                }
            }
            let provided = catalog.category(&category.category);
            let conditions = category.types.iter().flat_map(|kind| &kind.conditions);
            for condition in conditions {
                let property = condition.property.as_deref().and_then(|id| {
                    provided?
                        .properties
                        .iter()
                        .find(|property| property.id == id)
                });
                if let Some(since) = property.and_then(|property| property.since.as_deref()) {
                    versions.push(since);
                }
            }
            let mut newest = out.get(&catalog.tool).cloned();
            for version in versions {
                let newer = match (&newest, Version::parse(version)) {
                    (_, None) => false,
                    (None, Some(_)) => true,
                    (Some(old), Some(new)) => Version::parse(old).is_none_or(|old| new > old),
                };
                if newer {
                    newest = Some(version.to_owned());
                }
            }
            if let Some(newest) = newest {
                out.insert(catalog.tool.clone(), newest);
            }
        }
        out
    }
}

/// What `<checker> rules check` prints: each problem on its own line, then how many there are.
pub fn check_report(problems: &[Problem]) -> String {
    let mut out = String::new();
    for problem in problems {
        out.push_str(&problem.to_string());
        out.push('\n');
    }
    let errors = problems
        .iter()
        .filter(|p| p.level() == Level::Error)
        .count();
    let warnings = problems.len() - errors;
    let count = |n: usize, word: &str| match n {
        1 => format!("1 {word}"),
        n => format!("{n} {word}s"),
    };
    out.push_str(&match (errors, warnings) {
        (0, 0) => "No problems.".to_owned(),
        (0, w) => format!("{}. The rules still work.", count(w, "warning")),
        (e, 0) => format!(
            "{}. The checkers refuse these rules until they're fixed.",
            count(e, "error")
        ),
        (e, w) => format!(
            "{} and {}. The checkers refuse these rules until the errors are fixed.",
            count(e, "error"),
            count(w, "warning")
        ),
    });
    out.push('\n');
    out
}

/// The exit code `<checker> rules check` gives: 2 with an error (the rules are wrong), 1 with
/// only warnings, 0 with none.
pub fn check_exit_code(problems: &[Problem]) -> u8 {
    if problems.iter().any(|p| p.level() == Level::Error) {
        2
    } else {
        u8::from(!problems.is_empty())
    }
}

fn catalog_for<'a>(catalogs: &[&'a Catalog], checker: &str) -> Option<&'a Catalog> {
    catalogs
        .iter()
        .copied()
        .find(|catalog| catalog.tool == checker)
}

struct Out {
    file: String,
    list: Vec<Problem>,
}

impl Out {
    fn push(&mut self, kind: ProblemKind, at: impl Into<String>, message: impl Into<String>) {
        let problem = Problem::new(kind, &self.file, at, message);
        self.list.push(problem);
    }
}

fn project(project: &Project, out: &mut Out) {
    if project.check.is_empty() {
        out.push(
            ProblemKind::BadCheck,
            "check",
            "lists no paths, so no file would be checked",
        );
    }
    for (i, pattern) in project.check.iter().enumerate() {
        if let Some(why) = path_pattern_problem(pattern) {
            out.push(ProblemKind::BadCheck, format!("check[{i}]"), why);
        }
    }
    for (i, entry) in project.skip.iter().enumerate() {
        let at = format!("skip[{i}]");
        if entry.label.trim().is_empty() {
            out.push(ProblemKind::BadSkip, &at, "has no label");
        }
        if entry.conditions.is_empty() {
            out.push(
                ProblemKind::BadSkip,
                &at,
                "has no conditions, so it would skip every file",
            );
        }
        for (j, condition) in entry.conditions.iter().enumerate() {
            let at = format!("{at}.conditions[{j}]");
            if condition.attribute == Attribute::Property {
                out.push(
                    ProblemKind::BadSkip,
                    &at,
                    "is on a property; skip conditions use name, folder and extension only",
                );
            } else {
                self::condition(condition, &at, out);
            }
        }
    }
    for (checker, version) in &project.requires {
        if Version::parse(version).is_none() {
            out.push(
                ProblemKind::BadRequires,
                format!("requires.{checker}"),
                format!("\"{version}\" isn't a version like 0.10.0"),
            );
        }
    }
    for (i, id) in project.categories.iter().enumerate() {
        let at = format!("categories[{i}]");
        if !is_category_id(id) {
            out.push(
                ProblemKind::BadCategoryList,
                at,
                format!(
                    "\"{id}\" isn't a category ID: lower-case letters, digits and _, starting \
                     with a letter"
                ),
            );
        } else if project.categories[..i].contains(id) {
            out.push(
                ProblemKind::BadCategoryList,
                at,
                format!("\"{id}\" is listed twice"),
            );
        }
    }
}

fn category_file(category: &CategoryRules, out: &mut Out) {
    if category.checker.trim().is_empty() {
        out.push(ProblemKind::BadCategoryFile, "checker", "is empty");
    }
    if category.formats.is_empty() {
        out.push(
            ProblemKind::BadCategoryFile,
            "formats",
            "lists no formats, so no file would be in this category",
        );
    }
    for (i, format) in category.formats.iter().enumerate() {
        let at = format!("formats[{i}]");
        let plain = !format.is_empty()
            && format
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
        if !plain {
            out.push(
                ProblemKind::BadCategoryFile,
                at,
                format!("\"{format}\" isn't an extension in lower case, without the dot"),
            );
        } else if category.formats[..i].contains(format) {
            out.push(
                ProblemKind::BadCategoryFile,
                at,
                format!("\"{format}\" is listed twice"),
            );
        }
    }
    defaults(&category.defaults, out);
    for (i, kind) in category.types.iter().enumerate() {
        let at = format!("types[{i}]");
        if kind.name.trim().is_empty() {
            out.push(ProblemKind::TypeName, &at, "has no name");
        } else if let Some(j) = category.types[..i].iter().position(|t| t.name == kind.name) {
            out.push(
                ProblemKind::TypeName,
                &at,
                format!("\"{}\" is also the name of types[{j}]", kind.name),
            );
        }
        if kind.conditions.is_empty() {
            out.push(
                ProblemKind::NoConditions,
                &at,
                "has no conditions, so it would take every file left",
            );
        }
        for (j, condition) in kind.conditions.iter().enumerate() {
            self::condition(condition, &format!("{at}.conditions[{j}]"), out);
        }
    }
}

fn defaults(defaults: &Settings, out: &mut Out) {
    for (rule, setting) in defaults {
        if setting.severity.is_none() {
            out.push(
                ProblemKind::BadSetting,
                format!("defaults.{rule}"),
                "has no severity; every default needs one",
            );
        }
    }
}

/// Error 3: a format of `category` that one of the `earlier` categories already takes.
fn formats_taken(category: &CategoryRules, earlier: &[CategoryRules], out: &mut Out) {
    for (i, format) in category.formats.iter().enumerate() {
        if let Some(other) = earlier.iter().find(|other| other.formats.contains(format)) {
            out.push(
                ProblemKind::FormatInTwoCategories,
                format!("formats[{i}]"),
                format!(
                    "\"{format}\" is also a format of {}; a format belongs to one category",
                    other.category
                ),
            );
        }
    }
}

/// Error 6, as far as it can be told without the catalog.
fn condition(condition: &Condition, at: &str, out: &mut Out) {
    let attribute = condition.attribute;
    let operator = condition.operator;
    let bad = |out: &mut Out, message: String| {
        out.push(ProblemKind::BadCondition, at, message);
    };
    if !attribute.operators().contains(&operator) {
        let allowed: Vec<&str> = attribute.operators().iter().map(|o| o.as_str()).collect();
        bad(
            out,
            format!(
                "\"{}\" isn't an operator for {}; it takes {}",
                operator.as_str(),
                attribute.as_str(),
                allowed.join(", ")
            ),
        );
    }
    match (&condition.property, attribute) {
        (Some(property), Attribute::Property) => {
            if property.trim().is_empty() {
                bad(out, "names no property".to_owned());
            }
        }
        (None, Attribute::Property) => bad(out, "names no property".to_owned()),
        (Some(_), _) => bad(
            out,
            format!(
                "has a property, but its attribute is {}, not property",
                attribute.as_str()
            ),
        ),
        _ => {}
    }
    if condition.ignore_case && !attribute.takes_ignore_case() {
        bad(
            out,
            format!(
                "ignore_case is only for name and folder; {} {}",
                attribute.as_str(),
                if attribute == Attribute::Extension {
                    "always ignores case"
                } else {
                    "doesn't take it"
                }
            ),
        );
    }
    if condition.values.is_empty() {
        bad(out, "has no values".to_owned());
        return;
    }
    if attribute == Attribute::Property {
        property_values(condition, out, at);
        return;
    }
    for (i, value) in condition.values.iter().enumerate() {
        let Some(text) = value.as_str() else {
            bad(out, format!("values[{i}] is {value}, not text"));
            continue;
        };
        if text.is_empty() {
            bad(out, format!("values[{i}] is empty"));
            continue;
        }
        let why = match attribute {
            Attribute::Folder if operator.takes_patterns() => path_pattern_problem(text),
            Attribute::Folder => folder_problem(text),
            Attribute::Extension if text.contains('.') => {
                Some(format!("\"{text}\": give the extension without the dot"))
            }
            Attribute::Name if operator.takes_patterns() => pattern_problem(text),
            _ => None,
        };
        if let Some(why) = why {
            bad(out, format!("values[{i}]: {why}"));
        }
    }
}

/// What can be told of a property condition's values without the catalog: yes/no and
/// comparisons take one value each, of the right kind.
fn property_values(condition: &Condition, out: &mut Out, at: &str) {
    let one = condition.values.len() == 1;
    let message = match condition.operator {
        Operator::Is if !(one && condition.values[0].is_boolean()) => {
            Some("\"is\" takes one value, true or false")
        }
        Operator::Eq | Operator::Ne | Operator::Lt | Operator::Le | Operator::Gt | Operator::Ge
            if !(one && condition.values[0].is_number()) =>
        {
            Some("a comparison takes one value, a number")
        }
        Operator::In | Operator::NotIn
            if !condition
                .values
                .iter()
                .all(|v| matches!(v, Value::String(_) | Value::Number(_))) =>
        {
            Some("a choice's values are its options' values")
        }
        _ => None,
    };
    if let Some(message) = message {
        out.push(ProblemKind::BadCondition, at, message);
    }
}

/// Warning 3: `requires` asks for less than `needed`, or nothing, for a checker.
fn requires(project: &Project, needed: &BTreeMap<String, String>, out: &mut Out) {
    for (checker, version) in needed {
        match project.requires.get(checker) {
            None => out.push(
                ProblemKind::RequiresTooLow,
                "requires",
                format!("doesn't name {checker}; these rules need {version} or later"),
            ),
            Some(asked) => {
                let lower = match (Version::parse(asked), Version::parse(version)) {
                    (Some(asked), Some(needed)) => asked < needed,
                    _ => false,
                };
                if lower {
                    out.push(
                        ProblemKind::RequiresTooLow,
                        format!("requires.{checker}"),
                        format!("is {asked}, but these rules need {version} or later"),
                    );
                }
            }
        }
    }
}

/// What can only be told with the category's checker's catalog.
fn against_catalog(category: &CategoryRules, catalog: &Catalog, out: &mut Out) {
    let Some(provided) = catalog.category(&category.category) else {
        let known: Vec<&str> = catalog.categories.iter().map(|c| c.id.as_str()).collect();
        out.push(
            ProblemKind::CategoryNotProvided,
            "category",
            format!(
                "{} doesn't provide \"{}\"; it provides {}",
                catalog.tool,
                category.category,
                known.join(", ")
            ),
        );
        return;
    };
    for (i, format) in category.formats.iter().enumerate() {
        if !provided.formats.contains(format) {
            out.push(
                ProblemKind::BadCategoryFile,
                format!("formats[{i}]"),
                format!("{} can't read \"{format}\" files", catalog.tool),
            );
        }
    }
    if let Some(set) = &category.set
        && !provided.default_sets.contains(set)
    {
        let offered = if provided.default_sets.is_empty() {
            "none".to_owned()
        } else {
            provided.default_sets.join(", ")
        };
        out.push(
            ProblemKind::BadCategoryFile,
            "set",
            format!(
                "\"{set}\" isn't one of the default sets {} offers for {} ({offered})",
                catalog.tool, provided.name
            ),
        );
    }
    for (id, setting) in &category.defaults {
        setting_against(
            id,
            setting,
            &format!("defaults.{id}"),
            provided,
            catalog,
            out,
        );
    }
    for rule in catalog.rules_of(&provided.id) {
        if super::setting(&category.defaults, &rule.id).is_none() {
            out.push(
                ProblemKind::RuleNotInDefaults,
                "defaults",
                format!(
                    "\"{}\" ({}, new in {} {}) isn't in the defaults, so it's off",
                    rule.id, rule.title, catalog.tool, rule.since
                ),
            );
        }
    }
    for (i, kind) in category.types.iter().enumerate() {
        let at = format!("types[{i}]");
        let mut sources = Vec::new();
        for (j, condition) in kind.conditions.iter().enumerate() {
            let source =
                property_against(condition, &format!("{at}.conditions[{j}]"), provided, out);
            sources.push(source);
        }
        if !sources.is_empty() && sources.iter().all(|s| *s == Some(PropertySource::Meta)) {
            out.push(
                ProblemKind::NoConditions,
                &at,
                "has only .meta conditions; it needs one that holds without a .meta file",
            );
        }
        for (id, setting) in &kind.changes {
            setting_against(
                id,
                setting,
                &format!("{at}.changes.{id}"),
                provided,
                catalog,
                out,
            );
        }
    }
}

/// Error 7: a setting's rule and parameters, against the catalog.
fn setting_against(
    id: &str,
    setting: &Setting,
    at: &str,
    category: &catalog::Category,
    catalog: &Catalog,
    out: &mut Out,
) {
    let Some(rule) = catalog.rule(id).filter(|rule| rule.category == category.id) else {
        out.push(
            ProblemKind::BadSetting,
            at,
            format!(
                "{} has no rule \"{id}\" for {}",
                catalog.tool, category.name
            ),
        );
        return;
    };
    for (key, value) in &setting.params {
        match rule.param(key) {
            None => out.push(
                ProblemKind::BadSetting,
                at,
                format!("\"{key}\" isn't a parameter of {id}"),
            ),
            Some(param) => {
                if let Err(why) = param.check_value(value, false) {
                    out.push(ProblemKind::BadSetting, format!("{at}.params.{key}"), why);
                }
            }
        }
    }
}

/// Error 6, for a property condition: the property, its operator and values, against the
/// catalog. The property's source, if it's known.
fn property_against(
    condition: &Condition,
    at: &str,
    category: &catalog::Category,
    out: &mut Out,
) -> Option<PropertySource> {
    if condition.attribute != Attribute::Property {
        return None;
    }
    let id = condition.property.as_deref()?;
    let Some(property) = category.properties.iter().find(|p| p.id == id) else {
        out.push(
            ProblemKind::BadCondition,
            at,
            format!("\"{id}\" isn't a property of {}", category.name),
        );
        return None;
    };
    use Operator::*;
    let (allowed, names): (&[Operator], &str) = match property.kind {
        PropertyKind::Flag => (&[Is], "is"),
        PropertyKind::Number => (&[Eq, Ne, Lt, Le, Gt, Ge], "eq, ne, lt, le, gt or ge"),
        PropertyKind::Choice => (&[In, NotIn], "in or not_in"),
    };
    if !allowed.contains(&condition.operator) {
        out.push(
            ProblemKind::BadCondition,
            at,
            format!(
                "\"{}\" isn't an operator for {id}; it takes {names}",
                condition.operator.as_str()
            ),
        );
    } else if property.kind == PropertyKind::Choice {
        for (i, value) in condition.values.iter().enumerate() {
            if !property.options.iter().any(|option| option.value == *value) {
                let values: Vec<String> = property
                    .options
                    .iter()
                    .map(|o| o.value.to_string())
                    .collect();
                out.push(
                    ProblemKind::BadCondition,
                    at,
                    format!("values[{i}] {value} isn't one of {}", values.join(", ")),
                );
            }
        }
    }
    Some(property.source)
}

/// Why `text` can't be a pattern, if it can't.
fn pattern_problem(text: &str) -> Option<String> {
    Pattern::from(text)
        .error()
        .map(|why| format!("\"{text}\" can't be read as a pattern: {why}"))
}

/// Why `text` can't be a pattern of paths from the project's root, if it can't.
fn path_pattern_problem(text: &str) -> Option<String> {
    folder_problem(text).or_else(|| pattern_problem(text))
}

/// Why `text` can't be a folder from the project's root, if it can't.
fn folder_problem(text: &str) -> Option<String> {
    if text.contains('\\') {
        Some(format!("\"{text}\" uses \\; folders are separated by /"))
    } else if text.starts_with('/') {
        Some(format!(
            "\"{text}\" starts with /; paths are from the project's root"
        ))
    } else if text.ends_with('/') {
        Some(format!("\"{text}\" ends with /"))
    } else {
        None
    }
}
