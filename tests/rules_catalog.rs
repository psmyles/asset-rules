//! Rules format 3 read against the checkers' catalogs: FORMAT.md's errors and warnings that need
//! one.

use std::fs;
use std::path::Path;

use asset_rules::catalog::Catalog;
use asset_rules::rules::{CategoryRules, Level, Problem, ProblemKind, Project, RulesRepo};
use serde_json::{Value, json};

/// A catalog with two rules, two rule sets and two properties.
const CATALOG: &str = r#"
catalog = 2
tool = "fire-cli"

[rules_format]
version = 3
since = "0.10.0"

[[categories]]
id = "textures"
name = "Textures"
formats = ["png", "tga"]

[[categories.properties]]
id = "texture.has_alpha"
title = "Has alpha"
kind = "flag"
source = "asset"
since = "0.11.0"

[[categories.properties]]
id = "meta.texture_type"
title = "Unity texture type"
kind = "choice"
source = "meta"
options = [{ value = "default", label = "Default" }, { value = "normal_map", label = "Normal map" }]

[[rule_sets]]
id = "size"
title = "Size"

[[rules]]
id = "texture.max_size"
category = "textures"
rule_set = "size"
since = "0.7.0"
title = "Too large"
description = "Either side is larger than the largest side allowed."
what = "Too large."
why = "Memory."
how = "Scale it down to {max}."

[rules.default]
on = true
severity = "warning"

[[rules.params]]
key = "max"
kind = "count"
min = 1
max = 16384
default = 4096
label = "Largest side"

[[rules]]
id = "texture.square"
category = "textures"
rule_set = "size"
since = "0.12.0"
title = "Not square"
description = "Width and height differ."
what = "Not square."
why = "Some formats need it."
how = "Make it square."

[rules.default]
on = false
severity = "warning"
"#;

fn catalog() -> Catalog {
    Catalog::from_toml(CATALOG).expect("the catalog")
}

fn textures() -> Value {
    json!({
        "version": 3, "category": "textures", "checker": "fire-cli", "formats": ["png"],
        "defaults": {
            "texture.max_size": {"severity": "warning", "params": {"max": 4096}},
            "texture.square": {"severity": "off"}
        },
        "types": [
            {"name": "Normal map", "conditions": [
                {"attribute": "name", "operator": "ends_with", "values": ["_N"]}
            ], "changes": {"texture.max_size": {"params": {"max": 2048}}}}
        ]
    })
}

fn repo(file: &Value, requires: Value) -> RulesRepo {
    let project = Project::parse(
        &json!({"version": 3, "mode": "advise", "check": ["Assets/**"],
                "requires": requires, "categories": ["textures"]})
        .to_string(),
    )
    .expect("rules.json");
    let category = CategoryRules::parse(&file.to_string()).expect("a category file");
    RulesRepo::from_parts(Path::new("rules/rules.json"), project, vec![category])
}

/// The problems of the textures file with `change` applied, against the catalog.
fn problems_with(change: impl FnOnce(&mut Value)) -> Vec<Problem> {
    let mut file = textures();
    change(&mut file);
    repo(&file, json!({"fire-cli": "0.10.0"})).problems(&[&catalog()])
}

fn kinds(problems: &[Problem]) -> Vec<ProblemKind> {
    problems.iter().map(|p| p.kind).collect()
}

#[test]
fn rules_that_fit_the_catalog_have_no_problems() {
    assert_eq!(problems_with(|_| {}), Vec::<Problem>::new());
    // Without the checker's catalog, nothing is read against it.
    let mut file = textures();
    file["defaults"]["texture.unknown"] = json!({"severity": "off"});
    assert_eq!(
        repo(&file, json!({"fire-cli": "0.10.0"})).problems(&[]),
        Vec::<Problem>::new()
    );
}

#[test]
fn the_format_examples_have_no_problems_against_fires_catalog() {
    let fixtures = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures"));
    let fire = Catalog::from_toml(
        &fs::read_to_string(fixtures.join("catalogs/fire-cli.toml")).expect("read"),
    )
    .expect("parse");
    let repo = RulesRepo::load(&fixtures.join("format3/rules.json")).expect("loads");
    assert_eq!(repo.problems(&[&fire]), Vec::<Problem>::new());
}

#[test]
fn error_2_a_category_the_checker_doesnt_provide() {
    let problems = problems_with(|file| file["category"] = json!("sprites"));
    assert_eq!(kinds(&problems), [ProblemKind::CategoryNotProvided]);
    assert_eq!(
        problems[0].message,
        "fire-cli doesn't provide \"sprites\"; it provides textures"
    );
}

#[test]
fn a_format_the_checker_cant_read() {
    let problems = problems_with(|file| file["formats"] = json!(["png", "dds"]));
    assert_eq!(kinds(&problems), [ProblemKind::BadCategoryFile]);
    assert_eq!(problems[0].at, "formats[1]");
}

#[test]
fn error_7_settings_the_catalog_doesnt_allow() {
    // `json!` sorts the keys: max_sise comes before max_size.
    let problems = problems_with(|file| {
        file["defaults"]["texture.max_sise"] = json!({"severity": "off"});
        file["defaults"]["texture.max_size"] =
            json!({"severity": "warning", "params": {"max": 0, "maximum": 2}});
        file["types"][0]["changes"] = json!({"texture.max_size": {"params": {"max": "big"}}});
    });
    let found: Vec<(ProblemKind, &str, &str)> = problems
        .iter()
        .map(|p| (p.kind, p.at.as_str(), p.message.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            (
                ProblemKind::BadSetting,
                "defaults.texture.max_sise",
                "fire-cli has no rule \"texture.max_sise\" for Textures"
            ),
            (
                ProblemKind::BadSetting,
                "defaults.texture.max_size.params.max",
                "0 is less than the least allowed, 1"
            ),
            (
                ProblemKind::BadSetting,
                "defaults.texture.max_size",
                "\"maximum\" isn't a parameter of texture.max_size"
            ),
            (
                ProblemKind::BadSetting,
                "types[0].changes.texture.max_size.params.max",
                "\"big\" isn't a number"
            ),
        ]
    );
}

#[test]
fn warning_1_a_rule_the_defaults_lack_is_off() {
    let problems = problems_with(|file| {
        file["defaults"]
            .as_object_mut()
            .expect("object")
            .remove("texture.square");
    });
    assert_eq!(kinds(&problems), [ProblemKind::RuleNotInDefaults]);
    assert_eq!(problems[0].level(), Level::Warning);
    assert!(
        problems[0].message.contains("texture.square"),
        "{}",
        problems[0].message
    );
}

#[test]
fn error_6_conditions_on_properties_the_catalog_doesnt_have() {
    let condition = |c: Value| {
        problems_with(|file| {
            file["types"][0]["conditions"] = json!([
                {"attribute": "name", "operator": "ends_with", "values": ["_N"]},
                c
            ]);
        })
    };
    let bad = |c: Value| {
        let problems = condition(c);
        assert_eq!(
            kinds(&problems),
            [ProblemKind::BadCondition],
            "{problems:?}"
        );
        problems[0].message.clone()
    };
    assert_eq!(
        bad(
            json!({"attribute": "property", "property": "texture.width", "operator": "gt", "values": [1]})
        ),
        "\"texture.width\" isn't a property of Textures"
    );
    assert_eq!(
        bad(
            json!({"attribute": "property", "property": "meta.texture_type", "operator": "is", "values": [true]})
        ),
        "\"is\" isn't an operator for meta.texture_type; it takes in or not_in"
    );
    assert!(bad(json!({"attribute": "property", "property": "meta.texture_type", "operator": "in", "values": ["sprite"]}))
        .starts_with("values[0] \"sprite\" isn't one of"));
    assert_eq!(
        condition(
            json!({"attribute": "property", "property": "meta.texture_type", "operator": "in", "values": ["normal_map"]})
        ),
        Vec::<Problem>::new()
    );
}

#[test]
fn error_5_a_type_with_only_meta_conditions() {
    let problems = problems_with(|file| {
        file["types"][0]["conditions"] = json!([
            {"attribute": "property", "property": "meta.texture_type", "operator": "in", "values": ["normal_map"]}
        ]);
    });
    assert_eq!(kinds(&problems), [ProblemKind::NoConditions]);
}

#[test]
fn warning_3_requires_lower_than_the_rules_need() {
    let catalog = catalog();
    // The rules format needs 0.10.0.
    let low = repo(&textures(), json!({"fire-cli": "0.9.0"}));
    let problems = low.problems(&[&catalog]);
    assert_eq!(kinds(&problems), [ProblemKind::RequiresTooLow]);
    assert_eq!(problems[0].at, "requires.fire-cli");
    assert_eq!(
        problems[0].message,
        "is 0.9.0, but these rules need 0.10.0 or later"
    );
    let missing = repo(&textures(), json!({}));
    assert_eq!(
        kinds(&missing.problems(&[&catalog])),
        [ProblemKind::RequiresTooLow]
    );

    // A rule switched on, and a property a condition uses, can need more.
    let mut file = textures();
    file["types"][0]["changes"]["texture.square"] = json!({"severity": "warning"});
    let square = repo(&file, json!({"fire-cli": "0.10.0"}));
    assert_eq!(square.required_versions(&[&catalog])["fire-cli"], "0.12.0");
    let mut file = textures();
    file["types"][0]["conditions"]
        .as_array_mut()
        .expect("list")
        .push(json!({"attribute": "property", "property": "texture.has_alpha", "operator": "is", "values": [true]}));
    let alpha = repo(&file, json!({"fire-cli": "0.10.0"}));
    assert_eq!(alpha.required_versions(&[&catalog])["fire-cli"], "0.11.0");
    assert_eq!(
        kinds(&alpha.problems(&[&catalog])),
        [ProblemKind::RequiresTooLow]
    );
}

#[test]
fn a_set_the_checker_doesnt_offer() {
    let problems = problems_with(|file| file["set"] = json!("unity"));
    assert_eq!(kinds(&problems), [ProblemKind::BadCategoryFile]);
    assert_eq!(problems[0].at, "set");
    assert_eq!(
        problems[0].message,
        "\"unity\" isn't one of the default sets fire-cli offers for Textures (none)"
    );
}
