//! `rules explain <file>`: how a file is checked, and why, in words for the technical artist.
//!
//! Built from the same conditions as [`Matcher`](super::Matcher), so it can never give another
//! answer.

use std::path::Path;

use serde_json::Value;

use super::{
    Attribute, Condition, FileMatch, Mode, Operator, Outcome, Properties, RulesRepo, SkippedBy,
    Tested,
};
use crate::Context;

impl Condition {
    /// The condition in words, as the editor and `rules explain` say it: `name ends with "_N" or
    /// "_Normal"`, `folder isn't in "Assets/UI"`, `texture.width > 2048`.
    pub fn describe(&self) -> String {
        let subject = match (self.attribute, &self.property) {
            (Attribute::Property, Some(property)) => property.clone(),
            _ => self.attribute.as_str().to_owned(),
        };
        let verb = match (self.attribute, self.operator) {
            (_, Operator::Is) => "is",
            (_, Operator::IsNot) => "isn't",
            (_, Operator::StartsWith) => "starts with",
            (_, Operator::NotStartsWith) => "doesn't start with",
            (_, Operator::EndsWith) => "ends with",
            (_, Operator::NotEndsWith) => "doesn't end with",
            (_, Operator::Contains) => "contains",
            (_, Operator::NotContains) => "doesn't contain",
            (_, Operator::Matches) => "matches",
            (_, Operator::NotMatches) => "doesn't match",
            (Attribute::Folder, Operator::In) => "is in",
            (Attribute::Folder, Operator::NotIn) => "isn't in",
            (_, Operator::In) => "is one of",
            (_, Operator::NotIn) => "isn't one of",
            (_, Operator::Eq) => "=",
            (_, Operator::Ne) => "≠",
            (_, Operator::Lt) => "<",
            (_, Operator::Le) => "≤",
            (_, Operator::Gt) => ">",
            (_, Operator::Ge) => "≥",
        };
        let values: Vec<String> = self.values.iter().map(shown).collect();
        let case = if self.ignore_case && self.attribute.takes_ignore_case() {
            ", ignoring case"
        } else {
            ""
        };
        format!("{subject} {verb} {}{case}", values.join(" or "))
    }
}

/// A plain-text account of how `path` is checked: its category, whether the project's scope
/// leaves it out, the types tried in order and why each does or doesn't take it, the types it
/// also meets, and its mode. `path` is relative to the project's root, or absolute.
pub fn explain(
    rules: &RulesRepo,
    ctx: &Context,
    path: &Path,
    properties: &mut dyn Properties,
) -> String {
    let file = ctx.asset(path);
    let mut out = Vec::new();
    out.push(match file.path() {
        Some(relative) => relative.to_owned(),
        None => format!("{} (outside the project)", path.display()),
    });
    out.push(String::new());

    let matcher = rules.matcher();
    let Some(category) = matcher.category_of(&file) else {
        let extension = file.extension();
        out.push("Category: none".to_owned());
        out.push(if extension.is_empty() {
            "    It has no extension, so no category takes it, and it isn't checked.".to_owned()
        } else {
            format!(
                "    No category takes \"{extension}\" files, so it isn't checked. The categories \
                 take: {}.",
                rules
                    .categories
                    .iter()
                    .map(|c| format!("{} ({})", c.category, c.formats.join(", ")))
                    .collect::<Vec<_>>()
                    .join("; ")
            )
        });
        return finish(out);
    };
    out.push(format!("Category: {}", category.category));
    out.push(format!(
        "    \"{}\" files are in {}, which {} checks.",
        file.extension(),
        category.category,
        category.checker
    ));
    out.push(String::new());

    if let Some(by) = matcher.skipped_by(&file) {
        out.push("Skipped: it isn't checked.".to_owned());
        match by {
            SkippedBy::Check => out.push(format!(
                "    Its path matches none of Check: {}.",
                rules.project.check.join(", ")
            )),
            SkippedBy::Skip(i) => {
                let entry = &rules.project.skip[i];
                out.push(format!(
                    "    It meets Skip entry \"{}\": {}.",
                    entry.label,
                    entry
                        .conditions
                        .iter()
                        .map(|c| held(c, &c.test(&file, properties)))
                        .collect::<Vec<_>>()
                        .join("; ")
                ));
            }
        }
        return finish(out);
    }

    let FileMatch::Checked(matched) = matcher.match_file(&file, properties) else {
        return finish(out);
    };
    match (matched.kind, matched.decided) {
        (Some(kind), _) => out.push(format!("Type: {}", kind.name)),
        (None, true) => out.push("Type: none, so it gets the category's defaults".to_owned()),
        (None, false) => out.push("Type: can't be told here".to_owned()),
    }
    if category.types.is_empty() {
        out.push("    The category has no types.".to_owned());
    } else {
        out.push(
            "    The types are tried in order, and the file gets the first whose conditions all \
             hold:"
                .to_owned(),
        );
    }
    let chosen = matched.kind.map(|kind| kind.name.as_str());
    let mut past = false;
    for kind in &category.types {
        let lines = type_lines(&kind.conditions, &file, properties);
        let mark = match (lines.verdict, chosen == Some(kind.name.as_str()), past) {
            (_, true, _) => "takes it",
            (Verdict::Holds, false, true) => "also meets it",
            (Verdict::Holds, false, false) => "would take it",
            (Verdict::Fails, _, _) => "doesn't",
            (Verdict::Unknown, _, _) => "can't be told here",
        };
        out.push(format!("    - {}: {mark}. {}", kind.name, lines.text));
        if chosen == Some(kind.name.as_str()) {
            past = true;
        }
    }
    if !matched.also_matches.is_empty() {
        out.push(format!(
            "    It also meets {}, but the first type wins. If it belongs there, change the \
             conditions or the order.",
            matched.also_matches.join(", ")
        ));
    }
    out.push(String::new());

    let from = if matched.kind.and_then(|kind| kind.mode).is_some() {
        "the type's own"
    } else if category.mode.is_some() {
        "the category's"
    } else {
        "the project's"
    };
    out.push(format!("Mode: {}, {from}", mode_word(matched.mode)));
    out.push(match matched.mode {
        Mode::Advise => "    The artist can always commit.".to_owned(),
        Mode::Enforce => {
            "    An Error finding in this file stops the commit until it's fixed.".to_owned()
        }
    });
    finish(out)
}

fn mode_word(mode: Mode) -> &'static str {
    match mode {
        Mode::Advise => "Advise",
        Mode::Enforce => "Enforce",
    }
}

enum Verdict {
    Holds,
    Fails,
    Unknown,
}

struct TypeLines {
    verdict: Verdict,
    text: String,
}

/// How a type's conditions come out for `file`: each tested until one fails.
fn type_lines(
    conditions: &[Condition],
    file: &super::AssetPath,
    properties: &mut dyn Properties,
) -> TypeLines {
    let mut parts = Vec::new();
    let mut unknown = false;
    for condition in conditions {
        let tested = condition.test(file, properties);
        match tested.outcome {
            Outcome::Fails => {
                return TypeLines {
                    verdict: Verdict::Fails,
                    text: format!("Not: {}.", held(condition, &tested)),
                };
            }
            Outcome::Unknown => unknown = true,
            Outcome::Holds | Outcome::LeftOut => {}
        }
        parts.push(held(condition, &tested));
    }
    TypeLines {
        verdict: if unknown {
            Verdict::Unknown
        } else {
            Verdict::Holds
        },
        text: format!("{}.", capitalise(&parts.join("; "))),
    }
}

/// The condition, and what it was tested on: `name ends with "_N" (the name is "T_Rock_N")`.
fn held(condition: &Condition, tested: &Tested) -> String {
    let what = match (condition.attribute, &condition.property) {
        (Attribute::Property, Some(property)) => property.clone(),
        _ => format!("the {}", condition.attribute.as_str()),
    };
    let found = match (tested.outcome, &tested.tested) {
        (Outcome::LeftOut, _) => " (left out: there's no .meta file)".to_owned(),
        (Outcome::Unknown, _) => " (not known here)".to_owned(),
        (_, Some(value)) => format!(" ({what} is {})", shown(value)),
        (_, None) if condition.attribute == Attribute::Folder => {
            " (the file is outside the project)".to_owned()
        }
        (_, None) => " (it couldn't be read)".to_owned(),
    };
    format!("{}{found}", condition.describe())
}

fn shown(value: &Value) -> String {
    match value {
        Value::String(text) => format!("\"{text}\""),
        Value::Bool(true) => "yes".to_owned(),
        Value::Bool(false) => "no".to_owned(),
        other => other.to_string(),
    }
}

fn capitalise(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn finish(mut out: Vec<String>) -> String {
    while out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    let mut text = out.join("\n");
    text.push('\n');
    text
}
