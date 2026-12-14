//! Testing conditions on a file: every attribute and operator, `ignore_case`, patterns, and
//! properties through a hook the checker fills.

use std::borrow::Cow;
use std::fs;
use std::path::{Component, Path};

use serde_json::Value;

use super::{Attribute, Condition, Operator};
use crate::Pattern;

/// The parts of a file's path that conditions test.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetPath {
    /// From the project's root, with `/` between folders. `None` for a file outside the project.
    path: Option<String>,
    /// The folder it's in, from the project's root: `Assets/Content/Rocks`, or `""` at the root.
    folder: Option<String>,
    /// The file name without its extension.
    name: String,
    /// Lower case, without the dot; `""` for none.
    extension: String,
}

impl AssetPath {
    /// The file at `path`, which is relative to the project's root (`repo_root`) or absolute.
    /// An absolute path outside `repo_root` has no project path, so Folder conditions don't hold
    /// for it.
    pub fn new(repo_root: &Path, path: &Path) -> AssetPath {
        AssetPath::of(relative_to(repo_root, path), path)
    }

    /// The file at `path`, from the project's root with `/` between folders.
    pub fn from_relative(path: &str) -> AssetPath {
        AssetPath::of(Some(path.to_owned()), Path::new(path))
    }

    fn of(relative: Option<String>, path: &Path) -> AssetPath {
        let folder = relative.as_deref().map(|relative| {
            relative
                .rsplit_once('/')
                .map_or("", |(folder, _)| folder)
                .to_owned()
        });
        AssetPath {
            path: relative,
            folder,
            name: path
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default(),
            extension: path
                .extension()
                .map(|extension| extension.to_string_lossy().to_lowercase())
                .unwrap_or_default(),
        }
    }

    /// From the project's root, with `/` between folders; `None` outside the project.
    pub fn path(&self) -> Option<&str> {
        self.path.as_deref()
    }

    /// The folder it's in, from the project's root; `""` at the root, `None` outside the project.
    pub fn folder(&self) -> Option<&str> {
        self.folder.as_deref()
    }

    /// The file name without its extension.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Lower case, without the dot; `""` for none.
    pub fn extension(&self) -> &str {
        &self.extension
    }
}

/// `path` relative to `root` with `/` separators, or `None` if it lies outside `root`.
///
/// A relative `path` is taken as relative to `root` already. An absolute one is compared with
/// `root` as written first and, failing that, with both resolved through the file system, so a
/// symlinked or differently spelled root still matches.
pub(crate) fn relative_to(root: &Path, path: &Path) -> Option<String> {
    let relative: Cow<'_, Path> = if path.is_absolute() {
        match path.strip_prefix(root) {
            Ok(rest) => Cow::Borrowed(rest),
            Err(_) => {
                let root = fs::canonicalize(root).ok()?;
                let path = fs::canonicalize(path).ok()?;
                Cow::Owned(path.strip_prefix(&root).ok()?.to_path_buf())
            }
        }
    } else {
        Cow::Borrowed(path)
    };
    let mut parts: Vec<Cow<'_, str>> = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(part) => parts.push(part.to_string_lossy()),
            Component::CurDir => {}
            // `..` past the top folder leaves the project.
            Component::ParentDir => {
                parts.pop()?;
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(parts.join("/"))
}

/// A property's value for one file, as its checker reads it.
#[derive(Clone, Debug, PartialEq)]
pub enum PropertyValue {
    Value(Value),
    /// A `.meta` property of a file without a `.meta` file: conditions on it are left out.
    NoMeta,
    /// The checker couldn't read the file: conditions on it don't hold.
    Unreadable,
    /// Not known here, such as in an editor that doesn't read the files.
    Unknown,
}

/// Where conditions get properties from. The checker reads them from the file, asked only for
/// the properties a condition uses.
pub trait Properties {
    /// Property `id`'s value for the file being matched.
    fn property(&mut self, id: &str) -> PropertyValue;
}

/// No properties: every one is [`PropertyValue::Unknown`].
#[derive(Clone, Copy, Debug, Default)]
pub struct NoProperties;

impl Properties for NoProperties {
    fn property(&mut self, _id: &str) -> PropertyValue {
        PropertyValue::Unknown
    }
}

/// How a condition came out for a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Holds,
    Fails,
    /// On a `.meta` property of a file without a `.meta` file: left out, so the type's other
    /// conditions decide.
    LeftOut,
    /// On a property not known here ([`PropertyValue::Unknown`]).
    Unknown,
}

/// A condition tested on a file: how it came out, and the value it was tested on.
#[derive(Clone, Debug, PartialEq)]
pub struct Tested {
    pub outcome: Outcome,
    /// The file's name, folder, extension or property value; `None` when there was none (a
    /// folder outside the project, a property that couldn't be read).
    pub tested: Option<Value>,
}

/// A condition made ready to test many files: its patterns compiled, its values lowered for
/// `ignore_case`.
#[derive(Clone, Debug)]
pub struct CompiledCondition<'a> {
    condition: &'a Condition,
    /// The values as text, lowered when the condition ignores case.
    texts: Vec<String>,
    /// For `matches` and `not_matches`.
    patterns: Vec<Pattern>,
}

impl Condition {
    /// The condition made ready to test files.
    pub fn compile(&self) -> CompiledCondition<'_> {
        let lower = self.ignore_case && self.attribute.takes_ignore_case();
        let texts: Vec<String> = self
            .texts()
            .map(|text| match (self.attribute, lower) {
                (Attribute::Extension, _) => text.to_lowercase(),
                (_, true) => text.to_lowercase(),
                _ => text.to_owned(),
            })
            .collect();
        let patterns = if self.operator.takes_patterns() {
            self.texts().map(|text| Pattern::new(text, lower)).collect()
        } else {
            Vec::new()
        };
        CompiledCondition {
            condition: self,
            texts,
            patterns,
        }
    }

    /// Tests the condition on `file`. To test many files, [`Condition::compile`] it once.
    pub fn test(&self, file: &AssetPath, properties: &mut dyn Properties) -> Tested {
        self.compile().test(file, properties)
    }
}

impl CompiledCondition<'_> {
    pub fn condition(&self) -> &Condition {
        self.condition
    }

    pub fn test(&self, file: &AssetPath, properties: &mut dyn Properties) -> Tested {
        let condition = self.condition;
        let operator = condition.operator;
        let subject = match condition.attribute {
            Attribute::Name => Some(file.name()),
            Attribute::Folder => file.folder(),
            Attribute::Extension => Some(file.extension()),
            Attribute::Property => return self.test_property(properties),
        };
        let Some(subject) = subject else {
            return Tested {
                outcome: Outcome::Fails,
                tested: None,
            };
        };
        let tested = Some(Value::String(subject.to_owned()));
        // An operator that doesn't belong to the attribute never holds; `rules check` reports
        // it.
        if !condition.attribute.operators().contains(&operator) {
            return Tested {
                outcome: Outcome::Fails,
                tested,
            };
        }
        let lowered;
        let text = if condition.ignore_case && condition.attribute.takes_ignore_case() {
            lowered = subject.to_lowercase();
            lowered.as_str()
        } else {
            subject
        };
        let any = match operator {
            Operator::Matches | Operator::NotMatches => self.patterns.iter().any(|pattern| {
                pattern.is_match(subject)
                    || (condition.attribute == Attribute::Folder
                        && pattern.is_match(&format!("{subject}/")))
            }),
            _ => self.texts.iter().any(|value| match operator {
                Operator::Is | Operator::IsNot => text == value,
                Operator::StartsWith | Operator::NotStartsWith => text.starts_with(value.as_str()),
                Operator::EndsWith | Operator::NotEndsWith => text.ends_with(value.as_str()),
                Operator::Contains | Operator::NotContains => text.contains(value.as_str()),
                Operator::In | Operator::NotIn if condition.attribute == Attribute::Folder => {
                    in_folder(text, value)
                }
                Operator::In | Operator::NotIn => text == value,
                _ => false,
            }),
        };
        Tested {
            outcome: holds(any != operator.is_negative()),
            tested,
        }
    }

    fn test_property(&self, properties: &mut dyn Properties) -> Tested {
        let condition = self.condition;
        let Some(id) = condition.property.as_deref() else {
            return Tested {
                outcome: Outcome::Fails,
                tested: None,
            };
        };
        let value = match properties.property(id) {
            PropertyValue::Value(value) => value,
            PropertyValue::NoMeta => {
                return Tested {
                    outcome: Outcome::LeftOut,
                    tested: None,
                };
            }
            PropertyValue::Unreadable => {
                return Tested {
                    outcome: Outcome::Fails,
                    tested: None,
                };
            }
            PropertyValue::Unknown => {
                return Tested {
                    outcome: Outcome::Unknown,
                    tested: None,
                };
            }
        };
        let number = |v: &Value| v.as_f64();
        let compare = |test: fn(f64, f64) -> bool| match (number(&value), condition.values.first())
        {
            (Some(a), Some(b)) => number(b).is_some_and(|b| test(a, b)),
            _ => false,
        };
        let result = match condition.operator {
            Operator::Is => condition.values.first() == Some(&value) && value.is_boolean(),
            Operator::Eq => compare(|a, b| a == b),
            Operator::Ne => compare(|a, b| a != b),
            Operator::Lt => compare(|a, b| a < b),
            Operator::Le => compare(|a, b| a <= b),
            Operator::Gt => compare(|a, b| a > b),
            Operator::Ge => compare(|a, b| a >= b),
            Operator::In => condition.values.iter().any(|v| same(v, &value)),
            Operator::NotIn => !condition.values.iter().any(|v| same(v, &value)),
            _ => false,
        };
        Tested {
            outcome: holds(result),
            tested: Some(value),
        }
    }
}

fn holds(result: bool) -> Outcome {
    if result {
        Outcome::Holds
    } else {
        Outcome::Fails
    }
}

/// Whether `folder` is `value` or a folder below it.
fn in_folder(folder: &str, value: &str) -> bool {
    folder == value
        || (folder.len() > value.len()
            && folder.starts_with(value)
            && folder.as_bytes()[value.len()] == b'/')
}

/// Whether two property values are the same, numbers compared as numbers.
fn same(a: &Value, b: &Value) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(a), Some(b)) => a == b,
        _ => a == b,
    }
}
