//! Writing format 3 files in the one house layout (FORMAT.md, "How the files are written"), so
//! the same rules always give the same bytes, and a change shows in git as the lines it changed.
//!
//! - Two-space indents, LF and a final newline; keys in the order FORMAT.md gives them.
//! - The lists of skip entries, types and conditions, and the objects of defaults, changes, each
//!   skip entry and each type, always put one item on a line. Anything else stays on one line
//!   when it fits in 100 columns, and breaks the same fixed way when it doesn't ([`Node`]).
//! - Rule settings in catalog order, rule set by rule set, and each setting's parameters too; rules and parameters the
//!   catalog doesn't have follow, in the order they were.
//! - Unknown keys are written back after the key they followed.
//! - A type's changes equal to the defaults are dropped.

use std::io;

use serde_json::Value;

use super::{
    CategoryRules, Condition, Extra, Project, RULES_FILE, RULES_VERSION, RulesRepo, Setting,
    Settings, SkipEntry, Type, setting,
};
use crate::catalog::Catalog;
use crate::file::write_replacing;
use crate::json::Node;

impl Project {
    /// `rules.json`'s text.
    pub fn to_json(&self) -> String {
        let skip = self.skip.iter().map(skip_entry).collect();
        let requires = self
            .requires
            .iter()
            .map(|(checker, version)| (checker.clone(), Node::String(version.clone())))
            .collect();
        let node = object(
            vec![
                ("version", Some(Node::Number(RULES_VERSION.into()))),
                ("mode", Some(text(self.mode.as_str()))),
                ("check", Some(texts(&self.check))),
                ("skip", Some(Node::Array(skip))),
                ("requires", Some(Node::Object(requires))),
                ("categories", Some(texts(&self.categories))),
            ],
            &self.extra,
        );
        node.to_json_breaking(&|path| {
            matches!(
                path,
                [] | ["skip"] | ["skip", "[]"] | ["skip", "[]", "conditions"]
            )
        })
    }
}

impl CategoryRules {
    /// The category file's text. With its checker's `catalog`, rule settings and their
    /// parameters are put in catalog order.
    pub fn to_json(&self, catalog: Option<&Catalog>) -> String {
        let order = RuleOrder::new(catalog, &self.category);
        let types = self
            .types
            .iter()
            .map(|kind| type_node(kind, &self.defaults, &order))
            .collect();
        let node = object(
            vec![
                ("version", Some(Node::Number(RULES_VERSION.into()))),
                ("category", Some(text(&self.category))),
                ("checker", Some(text(&self.checker))),
                ("formats", Some(texts(&self.formats))),
                ("set", self.set.as_deref().map(text)),
                ("mode", self.mode.map(|mode| text(mode.as_str()))),
                ("defaults", Some(settings(&self.defaults, &order))),
                ("types", Some(Node::Array(types))),
            ],
            &self.extra,
        );
        node.to_json_breaking(&|path| {
            matches!(
                path,
                [] | ["defaults"]
                    | ["types"]
                    | ["types", "[]"]
                    | ["types", "[]", "conditions"]
                    | ["types", "[]", "changes"]
            )
        })
    }

    /// The type changes that differ from the defaults, as [`CategoryRules::to_json`] writes them.
    pub fn real_changes(&self, kind: &Type) -> Settings {
        real_changes(&kind.changes, &self.defaults)
    }
}

impl RulesRepo {
    /// Writes `rules.json` and every category file, each replaced whole so a reader never sees
    /// half of one. `catalogs` order each category's settings by its checker's catalog.
    pub fn save(&self, catalogs: &[&Catalog]) -> io::Result<()> {
        let dir = self.dir();
        if !dir.as_os_str().is_empty() {
            std::fs::create_dir_all(dir)?;
        }
        write_replacing(&dir.join(RULES_FILE), self.project.to_json().as_bytes())?;
        for category in &self.categories {
            let catalog = catalogs
                .iter()
                .copied()
                .find(|catalog| catalog.tool == category.checker);
            let path = self.category_path(&category.category);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            write_replacing(&path, category.to_json(catalog).as_bytes())?;
        }
        Ok(())
    }
}

/// The order a catalog gives a category's rules (rule set by rule set) and their parameters.
struct RuleOrder<'a> {
    catalog: Option<&'a Catalog>,
    rules: Vec<&'a str>,
}

impl<'a> RuleOrder<'a> {
    fn new(catalog: Option<&'a Catalog>, category: &str) -> RuleOrder<'a> {
        let rules = catalog.map_or_else(Vec::new, |catalog| {
            catalog
                .rules_of(category)
                .into_iter()
                .map(|rule| rule.id.as_str())
                .collect()
        });
        RuleOrder { catalog, rules }
    }

    /// Where rule `id` comes; `None` for a rule the catalog doesn't have, or with no catalog.
    fn rule(&self, id: &str) -> Option<usize> {
        self.rules.iter().position(|rule| *rule == id)
    }

    /// Where parameter `key` of rule `id` comes.
    fn param(&self, id: &str, key: &str) -> Option<usize> {
        self.catalog?
            .rule(id)?
            .params
            .iter()
            .position(|param| param.key == key)
    }
}

/// `items` sorted by `place`: those with a place first, by place, then the rest as they were.
fn in_order<T>(items: &[T], place: impl Fn(&T) -> Option<usize>) -> Vec<&T> {
    let mut sorted: Vec<&T> = items.iter().collect();
    // A stable sort keeps the unplaced in their order.
    sorted.sort_by_key(|item| place(item).unwrap_or(usize::MAX));
    sorted
}

fn settings(settings: &Settings, order: &RuleOrder<'_>) -> Node {
    Node::Object(
        in_order(settings, |(id, _)| order.rule(id))
            .into_iter()
            .map(|(id, setting)| (id.clone(), setting_node(id, setting, order)))
            .collect(),
    )
}

fn setting_node(id: &str, setting: &Setting, order: &RuleOrder<'_>) -> Node {
    let params = in_order(&setting.params, |(key, _)| order.param(id, key))
        .into_iter()
        .map(|(key, value)| (key.clone(), Node::from(value.clone())))
        .collect::<Vec<_>>();
    object(
        vec![
            ("severity", setting.severity.map(|s| text(s.as_str()))),
            (
                "params",
                (!params.is_empty()).then_some(Node::Object(params)),
            ),
            ("note", setting.note.as_deref().map(text)),
        ],
        &setting.extra,
    )
}

fn skip_entry(entry: &SkipEntry) -> Node {
    object(
        vec![
            ("label", Some(text(&entry.label))),
            ("conditions", Some(conditions(&entry.conditions))),
        ],
        &entry.extra,
    )
}

fn type_node(kind: &Type, defaults: &Settings, order: &RuleOrder<'_>) -> Node {
    let changes = real_changes(&kind.changes, defaults);
    object(
        vec![
            ("name", Some(text(&kind.name))),
            ("mode", kind.mode.map(|mode| text(mode.as_str()))),
            ("conditions", Some(conditions(&kind.conditions))),
            ("changes", Some(settings(&changes, order))),
        ],
        &kind.extra,
    )
}

fn conditions(conditions: &[Condition]) -> Node {
    Node::Array(conditions.iter().map(condition).collect())
}

fn condition(condition: &Condition) -> Node {
    let values = condition
        .values
        .iter()
        .map(|value| Node::from(value.clone()))
        .collect();
    object(
        vec![
            ("attribute", Some(text(condition.attribute.as_str()))),
            ("property", condition.property.as_deref().map(text)),
            ("operator", Some(text(condition.operator.as_str()))),
            ("values", Some(Node::Array(values))),
            (
                "ignore_case",
                condition.ignore_case.then_some(Node::Bool(true)),
            ),
        ],
        &condition.extra,
    )
}

/// `changes` without what equals `defaults`: a severity, parameter or note the same as the
/// default's, and then any rule left with nothing changed. A rule the defaults lack keeps its
/// change whole.
fn real_changes(changes: &Settings, defaults: &Settings) -> Settings {
    changes
        .iter()
        .filter_map(|(id, change)| {
            let Some(default) = setting(defaults, id) else {
                return Some((id.clone(), change.clone()));
            };
            let mut change = change.clone();
            if change.severity.is_some() && change.severity == default.severity {
                change.severity = None;
            }
            change.params.retain(|(key, value)| {
                default
                    .param(key)
                    .is_none_or(|default| !same_value(value, default))
            });
            if let Some(note) = &change.note {
                let default_note = default.note.as_deref().unwrap_or("");
                if note == default_note {
                    change.note = None;
                }
            }
            let empty = change.is_empty() && change.extra.is_empty();
            (!empty).then(|| (id.clone(), change))
        })
        .collect()
}

/// Whether two values are the same, with numbers compared as numbers (`6` and `6.0`).
fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => match (x.as_f64(), y.as_f64()) {
            (Some(x), Some(y)) => x == y,
            _ => x == y,
        },
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same_value(x, y))
        }
        _ => a == b,
    }
}

/// An object of the `known` keys that have values, in the order given, with `extra`'s keys each
/// after the known key it followed when read, whether or not that key is written now.
fn object(known: Vec<(&str, Option<Node>)>, extra: &Extra) -> Node {
    let mut entries: Vec<(String, Node)> = Vec::new();
    let mut placed = vec![false; extra.0.len()];
    let mut place = |after: Option<&str>, entries: &mut Vec<(String, Node)>| {
        for (i, key) in extra.0.iter().enumerate() {
            if !placed[i] && key.after.as_deref() == after {
                placed[i] = true;
                entries.push((key.key.clone(), key.value.clone()));
            }
        }
    };
    place(None, &mut entries);
    for (key, value) in &known {
        if let Some(value) = value {
            entries.push(((*key).to_owned(), value.clone()));
        }
        place(Some(key), &mut entries);
    }
    // After a key this writer doesn't know of: at the end.
    for (i, key) in extra.0.iter().enumerate() {
        if !placed[i] {
            entries.push((key.key.clone(), key.value.clone()));
        }
    }
    Node::Object(entries)
}

fn text(value: &str) -> Node {
    Node::String(value.to_owned())
}

fn texts(values: &[String]) -> Node {
    Node::Array(values.iter().map(|value| text(value)).collect())
}
