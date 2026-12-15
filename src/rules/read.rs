//! Reading format 3 files: their shape, into the model. What they say is checked in `check`.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use serde_json::Value;

use super::{
    Attribute, CATEGORIES_DIR, CategoryRules, Condition, Extra, ExtraKey, FileError, LoadError,
    Mode, Operator, Problem, ProblemKind, Project, RULES_FILE, RULES_VERSION, RulesRepo, Setting,
    SettingSeverity, Settings, SkipEntry, Type, category_files_in, category_path, digest_of,
    is_category_id,
};
use crate::json::Node;

const PROJECT_KEYS: &[&str] = &["version", "mode", "check", "skip", "requires", "categories"];
const SKIP_KEYS: &[&str] = &["label", "conditions"];
const CATEGORY_KEYS: &[&str] = &[
    "version", "category", "checker", "formats", "set", "mode", "defaults", "types",
];
const TYPE_KEYS: &[&str] = &["name", "mode", "conditions", "changes"];
const CONDITION_KEYS: &[&str] = &["attribute", "property", "operator", "values", "ignore_case"];
const SETTING_KEYS: &[&str] = &["severity", "params", "note"];

pub(super) fn load(path: &Path) -> Result<RulesRepo, LoadError> {
    let fail = |error, requires| LoadError {
        path: path.to_owned(),
        error,
        requires,
    };
    let bytes = fs::read(path).map_err(|e| fail(FileError::Read(e), BTreeMap::new()))?;
    let text = String::from_utf8_lossy(&bytes);
    let project = project(&text).map_err(|error| {
        let requires = match error {
            FileError::Version(_) => lenient_requires(&text),
            _ => BTreeMap::new(),
        };
        fail(error, requires)
    })?;
    let dir = path.parent().unwrap_or(Path::new(""));
    let mut files = vec![(RULES_FILE.to_owned(), bytes.clone())];
    let mut categories = Vec::new();
    let mut problems = Vec::new();
    for (i, id) in project.categories.iter().enumerate() {
        if !is_category_id(id) || project.categories[..i].contains(id) {
            // `check` reports it.
            continue;
        }
        let file = format!("{CATEGORIES_DIR}/{id}.json");
        let bytes = match fs::read(category_path(dir, id)) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                problems.push(Problem::new(
                    ProblemKind::MissingCategoryFile,
                    RULES_FILE,
                    format!("categories[{i}]"),
                    format!("\"{id}\" is listed, but {file} doesn't exist"),
                ));
                continue;
            }
            Err(error) => {
                problems.push(unreadable(&file, &FileError::Read(error)));
                continue;
            }
        };
        files.push((file.clone(), bytes.clone()));
        match category(&String::from_utf8_lossy(&bytes)) {
            Ok(rules) => {
                if rules.category != *id {
                    problems.push(Problem::new(
                        ProblemKind::BadCategoryFile,
                        &file,
                        "category",
                        format!(
                            "is \"{}\", but the file is named for \"{id}\"",
                            rules.category
                        ),
                    ));
                }
                categories.push(rules);
            }
            Err(error) => problems.push(unreadable(&file, &error)),
        }
    }
    for id in category_files_in(dir) {
        if !project.categories.contains(&id) {
            problems.push(Problem::new(
                ProblemKind::UnlistedCategoryFile,
                &format!("{CATEGORIES_DIR}/{id}.json"),
                "",
                format!("\"{id}\" isn't in rules.json's categories, so this file is ignored"),
            ));
        }
    }
    Ok(RulesRepo {
        path: path.to_owned(),
        digest: digest_of(&files),
        project,
        categories,
        load_problems: problems,
    })
}

fn unreadable(file: &str, error: &FileError) -> Problem {
    let kind = match error {
        FileError::Version(_) => ProblemKind::Version,
        _ => ProblemKind::UnreadableFile,
    };
    Problem::new(kind, file, "", error.to_string())
}

/// `requires` read from any JSON object, whatever its version: checker names with text values.
fn lenient_requires(text: &str) -> BTreeMap<String, String> {
    serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|root| root.get("requires").and_then(Value::as_object).cloned())
        .into_iter()
        .flatten()
        .filter_map(|(tool, version)| Some((tool, version.as_str()?.to_owned())))
        .collect()
}

/// Parses `text` and checks its `version` before anything else, so a newer format is refused
/// with the version message rather than whatever shape error it would cause.
fn versioned(text: &str) -> Result<Node, FileError> {
    let node = Node::parse(text).map_err(FileError::Json)?;
    if !matches!(node, Node::Object(_)) {
        return Err(shape("", "isn't a JSON object"));
    }
    match node.get("version") {
        Some(Node::Number(n)) if n.as_u64() == Some(RULES_VERSION) => Ok(node),
        Some(found) => Err(FileError::Version(Some(
            found.to_json().trim_end().to_owned(),
        ))),
        None => Err(FileError::Version(None)),
    }
}

pub(super) fn project(source: &str) -> Result<Project, FileError> {
    let node = versioned(source)?;
    let fields = Fields::new(&node, "")?;
    Ok(Project {
        mode: mode(fields.required("mode")?, "mode")?,
        check: fields
            .get("check")
            .map(|node| texts(node, "check"))
            .transpose()?
            .unwrap_or_default(),
        skip: fields
            .get("skip")
            .map(|node| list(node, "skip", skip_entry))
            .transpose()?
            .unwrap_or_default(),
        requires: fields
            .get("requires")
            .map(|node| text_map(node, "requires"))
            .transpose()?
            .unwrap_or_default(),
        categories: texts(fields.required("categories")?, "categories")?,
        extra: fields.extra(PROJECT_KEYS),
    })
}

fn skip_entry(node: &Node, at: &str) -> Result<SkipEntry, FileError> {
    let fields = Fields::new(node, at)?;
    Ok(SkipEntry {
        label: fields
            .get("label")
            .map(|node| text(node, &format!("{at}.label")))
            .transpose()?
            .unwrap_or_default(),
        conditions: conditions(&fields, at)?,
        extra: fields.extra(SKIP_KEYS),
    })
}

pub(super) fn category(source: &str) -> Result<CategoryRules, FileError> {
    let node = versioned(source)?;
    let fields = Fields::new(&node, "")?;
    Ok(CategoryRules {
        category: text(fields.required("category")?, "category")?,
        checker: text(fields.required("checker")?, "checker")?,
        formats: texts(fields.required("formats")?, "formats")?,
        set: fields.get("set").map(|n| text(n, "set")).transpose()?,
        mode: fields.get("mode").map(|n| mode(n, "mode")).transpose()?,
        defaults: fields
            .get("defaults")
            .map(|node| settings(node, "defaults"))
            .transpose()?
            .unwrap_or_default(),
        types: fields
            .get("types")
            .map(|node| list(node, "types", type_of))
            .transpose()?
            .unwrap_or_default(),
        extra: fields.extra(CATEGORY_KEYS),
    })
}

fn type_of(node: &Node, at: &str) -> Result<Type, FileError> {
    let fields = Fields::new(node, at)?;
    Ok(Type {
        name: fields
            .get("name")
            .map(|node| text(node, &format!("{at}.name")))
            .transpose()?
            .unwrap_or_default(),
        mode: fields
            .get("mode")
            .map(|node| mode(node, &format!("{at}.mode")))
            .transpose()?,
        conditions: conditions(&fields, at)?,
        changes: fields
            .get("changes")
            .map(|node| settings(node, &format!("{at}.changes")))
            .transpose()?
            .unwrap_or_default(),
        extra: fields.extra(TYPE_KEYS),
    })
}

fn conditions(fields: &Fields<'_>, at: &str) -> Result<Vec<Condition>, FileError> {
    Ok(fields
        .get("conditions")
        .map(|node| list(node, &format!("{at}.conditions"), condition))
        .transpose()?
        .unwrap_or_default())
}

fn condition(node: &Node, at: &str) -> Result<Condition, FileError> {
    let fields = Fields::new(node, at)?;
    let attribute_at = format!("{at}.attribute");
    let attribute = text(fields.required("attribute")?, &attribute_at)?;
    let attribute = Attribute::parse(&attribute).ok_or_else(|| {
        shape(
            &attribute_at,
            &format!("\"{attribute}\" isn't an attribute: name, folder, extension or property"),
        )
    })?;
    let operator_at = format!("{at}.operator");
    let operator = text(fields.required("operator")?, &operator_at)?;
    let operator = Operator::parse(&operator)
        .ok_or_else(|| shape(&operator_at, &format!("\"{operator}\" isn't an operator")))?;
    let values = match fields.get("values") {
        None => Vec::new(),
        Some(Node::Array(items)) => items
            .iter()
            .enumerate()
            .map(|(i, item)| match item {
                Node::Array(_) | Node::Object(_) | Node::Null => {
                    Err(shape(&format!("{at}.values[{i}]"), "isn't a single value"))
                }
                item => Ok(Value::from(item)),
            })
            .collect::<Result<_, _>>()?,
        Some(_) => return Err(shape(&format!("{at}.values"), "isn't a list")),
    };
    Ok(Condition {
        attribute,
        property: fields
            .get("property")
            .map(|node| text(node, &format!("{at}.property")))
            .transpose()?,
        operator,
        values,
        ignore_case: fields
            .get("ignore_case")
            .map(|node| flag(node, &format!("{at}.ignore_case")))
            .transpose()?
            .unwrap_or(false),
        extra: fields.extra(CONDITION_KEYS),
    })
}

fn settings(node: &Node, at: &str) -> Result<Settings, FileError> {
    let Node::Object(entries) = node else {
        return Err(shape(at, "isn't an object of rule settings"));
    };
    entries
        .iter()
        .map(|(rule, node)| Ok((rule.clone(), setting(node, &format!("{at}.{rule}"))?)))
        .collect()
}

fn setting(node: &Node, at: &str) -> Result<Setting, FileError> {
    let fields = Fields::new(node, at)?;
    let severity = match fields.get("severity") {
        None => None,
        Some(node) => {
            let at = format!("{at}.severity");
            let found = text(node, &at)?;
            Some(SettingSeverity::parse(&found).ok_or_else(|| {
                shape(
                    &at,
                    &format!("\"{found}\" isn't a severity: off, info, warning or error"),
                )
            })?)
        }
    };
    let params = match fields.get("params") {
        None => Vec::new(),
        Some(Node::Object(entries)) => entries
            .iter()
            .map(|(key, value)| (key.clone(), Value::from(value)))
            .collect(),
        Some(_) => return Err(shape(&format!("{at}.params"), "isn't an object")),
    };
    Ok(Setting {
        severity,
        params,
        note: fields
            .get("note")
            .map(|node| text(node, &format!("{at}.note")))
            .transpose()?,
        extra: fields.extra(SETTING_KEYS),
    })
}

/// An object's keys, read by name.
struct Fields<'a> {
    entries: &'a [(String, Node)],
    at: String,
}

impl<'a> Fields<'a> {
    fn new(node: &'a Node, at: &str) -> Result<Fields<'a>, FileError> {
        match node {
            Node::Object(entries) => Ok(Fields {
                entries,
                at: at.to_owned(),
            }),
            _ => Err(shape(at, "isn't an object")),
        }
    }

    fn get(&self, key: &str) -> Option<&'a Node> {
        self.entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    fn required(&self, key: &str) -> Result<&'a Node, FileError> {
        self.get(key)
            .ok_or_else(|| shape(&self.at, &format!("\"{key}\" is missing")))
    }

    /// The keys not in `known`, each with the known key before it.
    fn extra(&self, known: &[&str]) -> Extra {
        let mut after = None;
        let mut out = Vec::new();
        for (key, value) in self.entries {
            if known.contains(&key.as_str()) {
                after = Some(key.clone());
            } else {
                out.push(ExtraKey {
                    after: after.clone(),
                    key: key.clone(),
                    value: value.clone(),
                });
            }
        }
        Extra(out)
    }
}

fn shape(at: &str, message: &str) -> FileError {
    FileError::Shape {
        at: at.to_owned(),
        message: message.to_owned(),
    }
}

fn text(node: &Node, at: &str) -> Result<String, FileError> {
    node.as_str()
        .map(str::to_owned)
        .ok_or_else(|| shape(at, "isn't text"))
}

fn flag(node: &Node, at: &str) -> Result<bool, FileError> {
    match node {
        Node::Bool(b) => Ok(*b),
        _ => Err(shape(at, "isn't true or false")),
    }
}

fn mode(node: &Node, at: &str) -> Result<Mode, FileError> {
    let found = text(node, at)?;
    Mode::parse(&found)
        .ok_or_else(|| shape(at, &format!("\"{found}\" isn't a mode: advise or enforce")))
}

fn list<T>(
    node: &Node,
    at: &str,
    item: impl Fn(&Node, &str) -> Result<T, FileError>,
) -> Result<Vec<T>, FileError> {
    let Node::Array(items) = node else {
        return Err(shape(at, "isn't a list"));
    };
    items
        .iter()
        .enumerate()
        .map(|(i, node)| item(node, &format!("{at}[{i}]")))
        .collect()
}

fn texts(node: &Node, at: &str) -> Result<Vec<String>, FileError> {
    list(node, at, text)
}

fn text_map(node: &Node, at: &str) -> Result<BTreeMap<String, String>, FileError> {
    let Node::Object(entries) = node else {
        return Err(shape(at, "isn't an object"));
    };
    entries
        .iter()
        .map(|(key, value)| Ok((key.clone(), text(value, &format!("{at}.{key}"))?)))
        .collect()
}
