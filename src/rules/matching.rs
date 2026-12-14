//! How a file gets its rules (DESIGN.md): its scope, its category by extension, its type by the
//! first whose conditions all hold, its settings (the defaults with the type's changes) and its
//! mode (the nearest).

use serde_json::Value;

use super::{
    CategoryRules, CompiledCondition, Condition, Mode, Outcome, Project, Properties, PropertyValue,
    RulesRepo, SettingSeverity, Type,
};
use crate::Pattern;
use crate::rules::AssetPath;

/// A rules repository made ready to match many files: its patterns compiled once.
#[derive(Debug)]
pub struct Matcher<'a> {
    repo: &'a RulesRepo,
    check: Vec<Pattern>,
    skip: Vec<Vec<CompiledCondition<'a>>>,
    /// Per category, per type, its conditions.
    types: Vec<Vec<Vec<CompiledCondition<'a>>>>,
}

/// What a file's match comes to.
#[derive(Clone, Debug, PartialEq)]
pub enum FileMatch<'a> {
    /// No category takes its extension: it isn't checked or reported.
    NoCategory,
    /// It has a category, but the project's scope leaves it out.
    Skipped {
        category: &'a CategoryRules,
        by: SkippedBy,
    },
    /// It's checked.
    Checked(Matched<'a>),
}

/// Why a file in a category isn't checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkippedBy {
    /// Its path matches none of `check`.
    Check,
    /// `skip[i]`'s conditions hold.
    Skip(usize),
}

impl SkippedBy {
    /// What results and the editor say skipped it: "outside Check", or the Skip entry's label.
    pub fn describe(self, project: &Project) -> String {
        match self {
            SkippedBy::Check => "outside Check".to_owned(),
            SkippedBy::Skip(i) => project
                .skip
                .get(i)
                .map_or_else(|| format!("skip[{i}]"), |entry| entry.label.clone()),
        }
    }
}

/// A checked file's category, type, and why.
#[derive(Clone, Debug, PartialEq)]
pub struct Matched<'a> {
    pub category: &'a CategoryRules,
    /// The first type whose conditions all hold; `None` when none does, and the file gets the
    /// defaults, or when it can't be told ([`Matched::decided`]).
    pub kind: Option<&'a Type>,
    /// `false` when a property that isn't known here ([`PropertyValue::Unknown`]) decides the
    /// type, so `kind` isn't the answer.
    pub decided: bool,
    /// The type's conditions, each with the value it was tested on. Empty without a type.
    pub matched: Vec<MatchedCondition>,
    /// The later types whose conditions also hold: how a wrongly sorted file shows itself.
    pub also_matches: Vec<&'a str>,
    /// The nearest mode: the type's, else the category's, else the project's.
    pub mode: Mode,
}

/// One of a type's conditions as it held for a file.
#[derive(Clone, Debug, PartialEq)]
pub struct MatchedCondition {
    pub condition: Condition,
    /// [`Outcome::Holds`], or [`Outcome::LeftOut`] for a `.meta` condition without a `.meta`
    /// file.
    pub outcome: Outcome,
    /// The file's name, folder, extension or property value.
    pub tested: Option<Value>,
}

/// A rule's setting for a file: the category's default with the type's changes.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectiveSetting {
    /// Off when neither the default nor a change gives one.
    pub severity: SettingSeverity,
    /// The default's parameters, with the changed ones replaced; the rest come from the catalog.
    pub params: Vec<(String, Value)>,
    pub note: Option<String>,
}

impl RulesRepo {
    /// The rules made ready to match files.
    pub fn matcher(&self) -> Matcher<'_> {
        Matcher::new(self)
    }
}

impl<'a> Matcher<'a> {
    pub fn new(repo: &'a RulesRepo) -> Matcher<'a> {
        let compile =
            |conditions: &'a [Condition]| conditions.iter().map(Condition::compile).collect();
        Matcher {
            repo,
            check: repo
                .project
                .check
                .iter()
                .map(|text| Pattern::new(text.as_str(), false))
                .collect(),
            skip: repo
                .project
                .skip
                .iter()
                .map(|entry| compile(&entry.conditions))
                .collect(),
            types: repo
                .categories
                .iter()
                .map(|category| {
                    category
                        .types
                        .iter()
                        .map(|kind| compile(&kind.conditions))
                        .collect()
                })
                .collect(),
        }
    }

    pub fn repo(&self) -> &'a RulesRepo {
        self.repo
    }

    /// The category that takes the file's extension: the first, in `rules.json`'s order.
    pub fn category_of(&self, file: &AssetPath) -> Option<&'a CategoryRules> {
        self.category_index(file).map(|i| &self.repo.categories[i])
    }

    fn category_index(&self, file: &AssetPath) -> Option<usize> {
        let extension = file.extension();
        if extension.is_empty() {
            return None;
        }
        self.repo
            .categories
            .iter()
            .position(|category| category.takes(extension))
    }

    /// Why the project's scope leaves the file out, if it does: its path matches none of
    /// `check`, or a `skip` entry's conditions hold. A file outside the project has no path, so
    /// `check` can't leave it out.
    pub fn skipped_by(&self, file: &AssetPath) -> Option<SkippedBy> {
        if let Some(path) = file.path()
            && !self.check.iter().any(|pattern| pattern.is_match(path))
        {
            return Some(SkippedBy::Check);
        }
        self.skip
            .iter()
            .position(|conditions| {
                let mut none = super::NoProperties;
                all_hold(conditions, file, &mut none).0 == Some(true)
            })
            .map(SkippedBy::Skip)
    }

    /// Everything about how the file is checked. `properties` is asked only for the properties a
    /// condition uses, each at most once.
    pub fn match_file(&self, file: &AssetPath, properties: &mut dyn Properties) -> FileMatch<'a> {
        let Some(index) = self.category_index(file) else {
            return FileMatch::NoCategory;
        };
        let category = &self.repo.categories[index];
        if let Some(by) = self.skipped_by(file) {
            return FileMatch::Skipped { category, by };
        }
        let mut properties = Remembered {
            inner: properties,
            seen: Vec::new(),
        };
        let mut kind = None;
        let mut decided = true;
        let mut matched = Vec::new();
        let mut also_matches = Vec::new();
        for (i, conditions) in self.types[index].iter().enumerate() {
            let (holds, tested) = all_hold(conditions, file, &mut properties);
            match (holds, kind.is_some()) {
                (Some(true), false) if decided => {
                    kind = Some(&category.types[i]);
                    matched = tested;
                }
                (Some(true), _) => also_matches.push(category.types[i].name.as_str()),
                // A property not known here decides whether this type takes the file, so its
                // type can't be told.
                (None, false) => decided = false,
                _ => {}
            }
        }
        if !decided {
            kind = None;
            matched = Vec::new();
            also_matches.clear();
        }
        let mode = kind
            .and_then(|kind| kind.mode)
            .or(category.mode)
            .unwrap_or(self.repo.project.mode);
        FileMatch::Checked(Matched {
            category,
            kind,
            decided,
            matched,
            also_matches,
            mode,
        })
    }
}

impl Matched<'_> {
    /// Every rule's setting for the file, in the defaults' order, then any rule only a change
    /// names.
    pub fn settings(&self) -> Vec<(String, EffectiveSetting)> {
        effective_settings(self.category, self.kind)
    }
}

/// The settings a file of `kind` (or of no type) gets in `category`: each default, with the
/// type's changes applied part by part. A rule only a change names starts from Off with no
/// parameters.
pub fn effective_settings(
    category: &CategoryRules,
    kind: Option<&Type>,
) -> Vec<(String, EffectiveSetting)> {
    let mut out: Vec<(String, EffectiveSetting)> = category
        .defaults
        .iter()
        .map(|(id, default)| {
            (
                id.clone(),
                EffectiveSetting {
                    severity: default.severity.unwrap_or(SettingSeverity::Off),
                    params: default.params.clone(),
                    note: default.note.clone().filter(|note| !note.is_empty()),
                },
            )
        })
        .collect();
    for (id, change) in kind.map(|kind| kind.changes.as_slice()).unwrap_or_default() {
        let index = match out.iter().position(|(rule, _)| rule == id) {
            Some(index) => index,
            None => {
                out.push((
                    id.clone(),
                    EffectiveSetting {
                        severity: SettingSeverity::Off,
                        params: Vec::new(),
                        note: None,
                    },
                ));
                out.len() - 1
            }
        };
        let setting = &mut out[index].1;
        if let Some(severity) = change.severity {
            setting.severity = severity;
        }
        for (key, value) in &change.params {
            match setting.params.iter_mut().find(|(k, _)| k == key) {
                Some((_, old)) => *old = value.clone(),
                None => setting.params.push((key.clone(), value.clone())),
            }
        }
        if let Some(note) = &change.note {
            setting.note = (!note.is_empty()).then(|| note.clone());
        }
    }
    out
}

/// Whether all of a type's conditions hold: `Some(true)` when each holds or is left out (and at
/// least one holds), `Some(false)` when one fails, `None` when one can't be told. Stops at the
/// first that fails, so no further property is read. With the conditions as tested.
fn all_hold(
    conditions: &[CompiledCondition<'_>],
    file: &AssetPath,
    properties: &mut dyn Properties,
) -> (Option<bool>, Vec<MatchedCondition>) {
    let mut tested = Vec::with_capacity(conditions.len());
    let mut unknown = false;
    let mut any_held = false;
    for condition in conditions {
        let result = condition.test(file, properties);
        match result.outcome {
            Outcome::Fails => return (Some(false), Vec::new()),
            Outcome::Unknown => unknown = true,
            Outcome::Holds => any_held = true,
            Outcome::LeftOut => {}
        }
        tested.push(MatchedCondition {
            condition: condition.condition().clone(),
            outcome: result.outcome,
            tested: result.tested,
        });
    }
    if unknown {
        (None, Vec::new())
    } else {
        // A type whose conditions were all left out (only `.meta` ones, which `rules check`
        // reports) or that has none would take every file left, so it takes none.
        (Some(any_held), tested)
    }
}

/// A file's properties, each read once.
struct Remembered<'p> {
    inner: &'p mut dyn Properties,
    seen: Vec<(String, PropertyValue)>,
}

impl Properties for Remembered<'_> {
    fn property(&mut self, id: &str) -> PropertyValue {
        if let Some((_, value)) = self.seen.iter().find(|(k, _)| k == id) {
            return value.clone();
        }
        let value = self.inner.property(id);
        self.seen.push((id.to_owned(), value.clone()));
        value
    }
}
