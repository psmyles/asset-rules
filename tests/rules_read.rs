//! Rules format 3: reading `rules.json` and the category files, and the problems that need no
//! catalog.

mod common;

use std::path::Path;

use asset_rules::json::Node;
use asset_rules::results::{Severity, ToolInfo};
use asset_rules::rules::{
    Attribute, CategoryRules, FileError, Level, Mode, Operator, Problem, ProblemKind, Project,
    RulesRepo, SettingSeverity, setting,
};
use common::{TempDir, temp_dir};
use serde_json::json;

fn fixtures() -> &'static Path {
    Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/format3"
    ))
}

/// A rules repository with `rules` as its `rules.json` and `categories` as its category files.
fn repo(
    rules: &serde_json::Value,
    categories: &[(&str, serde_json::Value)],
) -> (TempDir, RulesRepo) {
    let dir = temp_dir();
    for (id, file) in categories {
        dir.write(&format!("categories/{id}.json"), &file.to_string());
    }
    let path = dir.write("rules.json", &rules.to_string());
    let repo = RulesRepo::load(&path).expect("rules.json loads");
    (dir, repo)
}

fn project() -> serde_json::Value {
    json!({"version": 3, "mode": "advise", "check": ["Assets/**"], "categories": ["textures"]})
}

fn textures() -> serde_json::Value {
    json!({
        "version": 3,
        "category": "textures",
        "checker": "fire-cli",
        "formats": ["png"],
        "defaults": {"texture.max_size": {"severity": "warning", "params": {"max": 4096}}},
        "types": [
            {"name": "Normal map", "conditions": [
                {"attribute": "name", "operator": "ends_with", "values": ["_N"]}
            ]}
        ]
    })
}

/// The problems of a repository whose textures file is `textures` with `change` applied.
fn problems_with(change: impl FnOnce(&mut serde_json::Value)) -> Vec<Problem> {
    let mut file = textures();
    change(&mut file);
    let (_dir, repo) = repo(&project(), &[("textures", file)]);
    repo.problems(&[])
}

fn kinds(problems: &[Problem]) -> Vec<ProblemKind> {
    problems.iter().map(|p| p.kind).collect()
}

#[test]
fn the_format_examples_load_without_problems() {
    let repo = RulesRepo::load(&fixtures().join("rules.json")).expect("loads");
    assert_eq!(repo.problems(&[]), Vec::<Problem>::new());
    assert_eq!(repo.project.mode, Mode::Advise);
    assert_eq!(repo.project.check, ["Assets/**"]);
    assert_eq!(repo.project.skip.len(), 3);
    assert_eq!(repo.project.skip[2].label, "Baked lighting");
    assert_eq!(repo.project.requires["review3d-cli"], "0.11.0");
    assert_eq!(repo.project.categories, ["textures", "models"]);

    let textures = repo.category("textures").expect("textures");
    assert_eq!(textures.checker, "fire-cli");
    assert_eq!(textures.defaults.len(), 14);
    let power = setting(&textures.defaults, "texture.power_of_two").expect("in defaults");
    assert_eq!(power.severity, Some(SettingSeverity::Warning));
    assert!(
        power
            .note
            .as_deref()
            .is_some_and(|n| n.starts_with("Unity can't"))
    );
    let normal = textures.type_named("Normal map").expect("Normal map");
    assert_eq!(normal.conditions[0].attribute, Attribute::Name);
    assert_eq!(normal.conditions[0].operator, Operator::EndsWith);
    assert_eq!(
        normal.conditions[0].texts().collect::<Vec<_>>(),
        ["_N", "_Normal"]
    );
    assert_eq!(normal.conditions[1].operator, Operator::NotIn);
    let max = setting(&normal.changes, "texture.max_size").expect("changed");
    assert_eq!(max.severity, None);
    assert_eq!(max.param("max"), Some(&json!(2048)));

    let models = repo.category("models").expect("models");
    assert_eq!(models.types[0].mode, Some(Mode::Enforce));
    assert!(repo.digest().starts_with("sha256:"));
}

#[test]
fn the_digest_covers_every_file() {
    let (dir, first) = repo(&project(), &[("textures", textures())]);
    let mut changed = textures();
    changed["formats"] = json!(["png", "tga"]);
    dir.write("categories/textures.json", &changed.to_string());
    let second = RulesRepo::load(first.path()).expect("loads");
    assert_ne!(first.digest(), second.digest());
}

#[test]
fn another_version_is_refused_and_requires_still_says_what_to_update() {
    let dir = temp_dir();
    let path = dir.write(
        "rules.json",
        &json!({"version": 4, "requires": {"fire-cli": "0.12.0"}}).to_string(),
    );
    let error = RulesRepo::load(&path).expect_err("version 4");
    assert!(matches!(error.error, FileError::Version(Some(ref v)) if v == "4"));
    assert!(
        error.to_string().contains(
            "is rules version 4, newer than this tool reads (version 3); the tool may need updating"
        ),
        "{error}"
    );
    let tool = ToolInfo {
        name: "fire-cli".to_owned(),
        version: "0.10.0".to_owned(),
    };
    let finding = error.too_old(&tool).expect("too old");
    assert_eq!(finding.severity, Severity::Error);

    // Today's rules (version 2) are refused the same way, and said to be the older format.
    let path = dir.write("rules.json", &json!({"version": 2}).to_string());
    let error = RulesRepo::load(&path).expect_err("version 2");
    assert!(matches!(error.error, FileError::Version(Some(_))));
    assert!(
        error
            .to_string()
            .contains("is rules version 2, an older format this tool doesn't read"),
        "{error}"
    );
    let path = dir.write("rules.json", "{}");
    assert!(matches!(
        RulesRepo::load(&path).expect_err("no version").error,
        FileError::Version(None)
    ));
}

#[test]
fn a_file_of_the_wrong_shape_says_where() {
    let shape = |text: &str| match Project::parse(text) {
        Err(FileError::Shape { at, message }) => format!("{at}: {message}"),
        other => panic!("expected a shape error, got {other:?}"),
    };
    assert_eq!(
        shape(r#"{"version": 3, "categories": []}"#),
        ": \"mode\" is missing"
    );
    assert_eq!(
        shape(r#"{"version": 3, "mode": "strict", "categories": []}"#),
        "mode: \"strict\" isn't a mode: advise or enforce"
    );
    assert_eq!(
        shape(
            r#"{"version": 3, "mode": "advise", "categories": [], "skip": [{"conditions": [{"attribute": "path", "operator": "in", "values": []}]}]}"#
        ),
        "skip[0].conditions[0].attribute: \"path\" isn't an attribute: name, folder, extension or property"
    );
    assert_eq!(
        shape(
            r#"{"version": 3, "mode": "advise", "categories": [], "skip": [{"conditions": [{"attribute": "name", "operator": "begins", "values": []}]}]}"#
        ),
        "skip[0].conditions[0].operator: \"begins\" isn't an operator"
    );
    let category = |text: &str| match CategoryRules::parse(text) {
        Err(FileError::Shape { at, message }) => format!("{at}: {message}"),
        other => panic!("expected a shape error, got {other:?}"),
    };
    let base = r#""version": 3, "category": "textures", "checker": "fire-cli", "formats": ["png"]"#;
    assert_eq!(
        category(&format!(
            r#"{{{base}, "types": [{{"name": "A", "conditions": [{{"attribute": "name", "operator": "is", "values": "A"}}]}}]}}"#
        )),
        "types[0].conditions[0].values: isn't a list"
    );
    assert_eq!(
        category(&format!(
            r#"{{{base}, "defaults": {{"texture.max_size": {{"severity": "fatal"}}}}}}"#
        )),
        "defaults.texture.max_size.severity: \"fatal\" isn't a severity: off, info, warning or error"
    );
    assert!(matches!(
        Project::parse("not json"),
        Err(FileError::Json(_))
    ));
}

#[test]
fn unknown_keys_are_kept_with_the_key_they_followed() {
    let text = r#"{"note": 1, "version": 3, "mode": "advise", "future": {"b": 1, "a": 2}, "check": ["Assets/**"], "categories": []}"#;
    let project = Project::parse(text).expect("parses");
    let extra = &project.extra.0;
    assert_eq!(extra.len(), 2);
    assert_eq!(extra[0].after, None);
    assert_eq!(extra[0].key, "note");
    assert_eq!(extra[1].after.as_deref(), Some("mode"));
    assert_eq!(extra[1].key, "future");
    // Its own keys keep their order too.
    assert_eq!(
        extra[1].value,
        Node::parse(r#"{"b": 1, "a": 2}"#).expect("parses")
    );
}

#[test]
fn category_files_missing_unreadable_misnamed_or_unlisted() {
    let rules = json!({"version": 3, "mode": "advise", "check": ["Assets/**"],
                       "categories": ["textures", "models", "materials", "sounds"]});
    let mut misnamed = textures();
    misnamed["category"] = json!("images");
    let dir = temp_dir();
    dir.write("categories/textures.json", &misnamed.to_string());
    dir.write("categories/models.json", "{ not json");
    dir.write(
        "categories/materials.json",
        &json!({"version": 2}).to_string(),
    );
    dir.write("categories/prefabs.json", &textures().to_string());
    let path = dir.write("rules.json", &rules.to_string());
    let repo = RulesRepo::load(&path).expect("rules.json loads");
    let problems = repo.problems(&[]);
    let found: Vec<(ProblemKind, &str)> =
        problems.iter().map(|p| (p.kind, p.file.as_str())).collect();
    assert_eq!(
        found,
        [
            (ProblemKind::BadCategoryFile, "categories/textures.json"),
            (ProblemKind::UnreadableFile, "categories/models.json"),
            (ProblemKind::Version, "categories/materials.json"),
            (ProblemKind::MissingCategoryFile, "rules.json"),
            (ProblemKind::UnlistedCategoryFile, "categories/prefabs.json"),
        ]
    );
    assert_eq!(problems[4].level(), Level::Warning);
    assert_eq!(
        problems[3].to_string(),
        "error: rules.json: categories[3]: \"sounds\" is listed, but categories/sounds.json doesn't exist"
    );
    // The misnamed file still loads; the others are left out.
    assert_eq!(repo.categories.len(), 1);
}

#[test]
fn the_category_list_needs_ids_that_name_files_once() {
    let rules = json!({"version": 3, "mode": "advise", "check": ["Assets/**"],
                       "categories": ["textures", "../secrets", "textures"]});
    let (_dir, repo) = repo(&rules, &[("textures", textures())]);
    assert_eq!(
        kinds(&repo.problems(&[])),
        [ProblemKind::BadCategoryList, ProblemKind::BadCategoryList]
    );
    assert_eq!(repo.categories.len(), 1);
}

#[test]
fn check_needs_a_path_and_readable_patterns() {
    let mut rules = project();
    rules["check"] = json!([]);
    let (_dir, empty) = repo(&rules, &[("textures", textures())]);
    assert_eq!(kinds(&empty.problems(&[])), [ProblemKind::BadCheck]);
    rules["check"] = json!(["Assets\\Art/**", "/Assets/**", "Assets/", "Assets/[*"]);
    let (_dir, bad) = repo(&rules, &[("textures", textures())]);
    let problems = bad.problems(&[]);
    assert_eq!(kinds(&problems), [ProblemKind::BadCheck; 4]);
    assert_eq!(problems[0].at, "check[0]");
}

#[test]
fn skip_entries_need_a_label_and_path_conditions() {
    let mut rules = project();
    rules["skip"] = json!([
        {"label": "", "conditions": [{"attribute": "name", "operator": "is", "values": ["A"]}]},
        {"label": "Nothing", "conditions": []},
        {"label": "Alpha", "conditions": [{"attribute": "property", "property": "texture.has_alpha", "operator": "is", "values": [true]}]},
        {"label": "Bad", "conditions": [{"attribute": "folder", "operator": "starts_with", "values": ["Assets"]}]}
    ]);
    let (_dir, repo) = repo(&rules, &[("textures", textures())]);
    let problems = repo.problems(&[]);
    assert_eq!(
        kinds(&problems),
        [
            ProblemKind::BadSkip,
            ProblemKind::BadSkip,
            ProblemKind::BadSkip,
            ProblemKind::BadCondition
        ]
    );
    assert_eq!(problems[3].at, "skip[3].conditions[0]");
}

#[test]
fn requires_holds_versions() {
    let mut rules = project();
    rules["requires"] = json!({"fire-cli": "0.10.0", "review3d-cli": "latest"});
    let (_dir, repo) = repo(&rules, &[("textures", textures())]);
    let problems = repo.problems(&[]);
    assert_eq!(kinds(&problems), [ProblemKind::BadRequires]);
    assert_eq!(problems[0].at, "requires.review3d-cli");
}

#[test]
fn a_category_file_needs_a_checker_and_plain_formats() {
    let problems = problems_with(|file| {
        file["checker"] = json!("");
        file["formats"] = json!(["png", ".tga", "PSD", "png"]);
    });
    assert_eq!(kinds(&problems), [ProblemKind::BadCategoryFile; 4]);
    let problems = problems_with(|file| file["formats"] = json!([]));
    assert_eq!(kinds(&problems), [ProblemKind::BadCategoryFile]);
}

#[test]
fn error_3_a_format_belongs_to_one_category() {
    let rules = json!({"version": 3, "mode": "advise", "check": ["Assets/**"],
                       "categories": ["textures", "sprites"]});
    let mut sprites = textures();
    sprites["category"] = json!("sprites");
    sprites["formats"] = json!(["psd", "png"]);
    let (_dir, repo) = repo(&rules, &[("textures", textures()), ("sprites", sprites)]);
    let problems = repo.problems(&[]);
    assert_eq!(kinds(&problems), [ProblemKind::FormatInTwoCategories]);
    assert_eq!(problems[0].file, "categories/sprites.json");
    assert_eq!(problems[0].at, "formats[1]");
}

#[test]
fn error_4_a_type_name_is_given_once() {
    let problems = problems_with(|file| {
        let normal = file["types"][0].clone();
        let mut nameless = normal.clone();
        nameless.as_object_mut().expect("object").remove("name");
        file["types"] = json!([normal.clone(), nameless, normal]);
    });
    assert_eq!(
        kinds(&problems),
        [ProblemKind::TypeName, ProblemKind::TypeName]
    );
    assert_eq!(
        problems[1].message,
        "\"Normal map\" is also the name of types[0]"
    );
}

#[test]
fn error_5_a_type_has_conditions() {
    let problems = problems_with(|file| file["types"][0]["conditions"] = json!([]));
    assert_eq!(kinds(&problems), [ProblemKind::NoConditions]);
}

#[test]
fn error_6_conditions_that_cant_be_used() {
    let condition =
        |c: serde_json::Value| problems_with(|file| file["types"][0]["conditions"] = json!([c]));
    let bad = |c: serde_json::Value| {
        let problems = condition(c);
        assert_eq!(
            kinds(&problems),
            [ProblemKind::BadCondition],
            "{problems:?}"
        );
        problems[0].message.clone()
    };
    assert_eq!(
        bad(json!({"attribute": "name", "operator": "ends_with", "values": []})),
        "has no values"
    );
    assert!(
        bad(json!({"attribute": "folder", "operator": "starts_with", "values": ["Assets"]}))
            .starts_with("\"starts_with\" isn't an operator for folder")
    );
    assert_eq!(
        bad(json!({"attribute": "property", "operator": "is", "values": [true]})),
        "names no property"
    );
    assert!(bad(json!({"attribute": "name", "property": "texture.has_alpha", "operator": "is", "values": ["A"]}))
        .starts_with("has a property"));
    assert!(
        bad(json!({"attribute": "name", "operator": "matches", "values": ["T_[N"]}))
            .contains("can't be read as a pattern")
    );
    assert!(
        bad(json!({"attribute": "folder", "operator": "in", "values": ["Assets\\Art"]}))
            .contains("folders are separated by /")
    );
    assert!(
        bad(json!({"attribute": "extension", "operator": "in", "values": [".png"]}))
            .contains("without the dot")
    );
    assert!(bad(json!({"attribute": "extension", "operator": "in", "values": ["png"], "ignore_case": true}))
        .contains("always ignores case"));
    assert_eq!(
        bad(json!({"attribute": "name", "operator": "is", "values": [3]})),
        "values[0] is 3, not text"
    );
    assert_eq!(
        bad(
            json!({"attribute": "property", "property": "texture.width", "operator": "gt", "values": [1, 2]})
        ),
        "a comparison takes one value, a number"
    );
    // Conditions that are fine.
    for fine in [
        json!({"attribute": "name", "operator": "matches", "values": ["T_*_N", "T_*_[0-9]"], "ignore_case": true}),
        json!({"attribute": "folder", "operator": "matches", "values": ["Assets/**/Editor/**"]}),
        json!({"attribute": "extension", "operator": "not_in", "values": ["psd"]}),
        json!({"attribute": "property", "property": "texture.has_alpha", "operator": "is", "values": [false]}),
        json!({"attribute": "property", "property": "meta.texture_type", "operator": "in", "values": ["normal_map"]}),
    ] {
        assert_eq!(condition(fine.clone()), Vec::<Problem>::new(), "{fine}");
    }
}

#[test]
fn error_7_a_default_needs_a_severity() {
    let problems = problems_with(|file| {
        file["defaults"]["texture.max_size"] = json!({"params": {"max": 2048}});
    });
    assert_eq!(kinds(&problems), [ProblemKind::BadSetting]);
    assert_eq!(problems[0].at, "defaults.texture.max_size");
    // A change needn't have one.
    let problems = problems_with(|file| {
        file["types"][0]["changes"] = json!({"texture.max_size": {"params": {"max": 2048}}});
    });
    assert_eq!(problems, Vec::<Problem>::new());
}
