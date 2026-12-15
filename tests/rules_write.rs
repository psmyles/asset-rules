//! Rules format 3: writing the files in the house layout.

mod common;

use std::fs;
use std::path::Path;

use asset_rules::catalog::Catalog;
use asset_rules::rules::{CategoryRules, Project, RulesRepo, SettingSeverity, setting};
use common::temp_dir;
use serde_json::json;

fn fixture(relative: &str) -> String {
    let path = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/format3"
    ));
    fs::read_to_string(path.join(relative))
        .expect("read a fixture")
        .replace("\r\n", "\n")
}

fn fire_catalog() -> Catalog {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/catalogs/fire-cli.toml"
    );
    Catalog::from_toml(&fs::read_to_string(path).expect("read the catalog")).expect("a catalog")
}

#[test]
fn the_format_examples_write_back_byte_for_byte() {
    let rules = fixture("rules.json");
    assert_eq!(Project::parse(&rules).expect("parses").to_json(), rules);
    for file in ["categories/textures.json", "categories/models.json"] {
        let text = fixture(file);
        let category = CategoryRules::parse(&text).expect("parses");
        assert_eq!(category.to_json(None), text, "{file}");
    }
    // The catalog's order is the examples' order.
    let textures = fixture("categories/textures.json");
    let category = CategoryRules::parse(&textures).expect("parses");
    assert_eq!(category.to_json(Some(&fire_catalog())), textures);
}

#[test]
fn keys_go_in_order_and_empty_lists_are_written() {
    let project = Project::parse(
        r#"{"categories": [], "check": ["Assets/**"], "mode": "enforce", "version": 3}"#,
    )
    .expect("parses");
    assert_eq!(
        project.to_json(),
        "{\n  \"version\": 3,\n  \"mode\": \"enforce\",\n  \"check\": [\"Assets/**\"],\n  \
         \"skip\": [],\n  \"requires\": {},\n  \"categories\": []\n}\n"
    );
    let category = CategoryRules::parse(
        r#"{"types": [{"conditions": [{"values": ["A"], "operator": "is", "attribute": "name"}], "name": "A"}],
            "formats": ["png"], "checker": "fire-cli", "category": "textures", "version": 3}"#,
    )
    .expect("parses");
    assert_eq!(
        category.to_json(None),
        r#"{
  "version": 3,
  "category": "textures",
  "checker": "fire-cli",
  "formats": ["png"],
  "defaults": {},
  "types": [
    {
      "name": "A",
      "conditions": [
        {"attribute": "name", "operator": "is", "values": ["A"]}
      ],
      "changes": {}
    }
  ]
}
"#
    );
}

#[test]
fn unknown_keys_are_written_after_the_key_they_followed() {
    let text = r#"{"first": 1, "version": 3, "category": "textures", "checker": "fire-cli",
        "formats": ["png"], "mode": "advise", "between": {"z": 1, "a": 2},
        "defaults": {"texture.max_size": {"severity": "warning", "later": true}},
        "types": [], "last": [1]}"#;
    let mut category = CategoryRules::parse(text).expect("parses");
    // "between" followed "mode"; without a mode it follows "formats", where "mode" would be.
    category.mode = None;
    assert_eq!(
        category.to_json(None),
        r#"{
  "first": 1,
  "version": 3,
  "category": "textures",
  "checker": "fire-cli",
  "formats": ["png"],
  "between": {"z": 1, "a": 2},
  "defaults": {
    "texture.max_size": {"severity": "warning", "later": true}
  },
  "types": [],
  "last": [1]
}
"#
    );
}

#[test]
fn changes_equal_to_the_defaults_are_dropped() {
    let category = CategoryRules::parse(
        &json!({
            "version": 3, "category": "textures", "checker": "fire-cli", "formats": ["png"],
            "defaults": {
                "texture.max_size": {"severity": "warning", "params": {"max": 4096}},
                "texture.power_of_two": {"severity": "warning", "note": "Unity needs it."},
                "texture.square": {"severity": "off"}
            },
            "types": [{
                "name": "Normal map",
                "conditions": [{"attribute": "name", "operator": "ends_with", "values": ["_N"]}],
                "changes": {
                    "texture.max_size": {"severity": "warning", "params": {"max": 4096.0}},
                    "texture.power_of_two": {"note": "Unity needs it.", "severity": "error"},
                    "texture.square": {"note": ""},
                    "texture.unknown": {"severity": "off"}
                }
            }]
        })
        .to_string(),
    )
    .expect("parses");
    let changes = category.real_changes(&category.types[0]);
    let ids: Vec<&str> = changes.iter().map(|(id, _)| id.as_str()).collect();
    // max_size changes nothing; "" is no note, as the default has; a rule the defaults lack keeps
    // its change.
    assert_eq!(ids, ["texture.power_of_two", "texture.unknown"]);
    let power = setting(&changes, "texture.power_of_two").expect("kept");
    assert_eq!(power.severity, Some(SettingSeverity::Error));
    assert_eq!(power.note, None);
    assert!(category.to_json(None).contains(
        "      \"changes\": {\n        \"texture.power_of_two\": {\"severity\": \"error\"},\n"
    ));
}

#[test]
fn settings_go_in_catalog_order_and_the_rest_follow() {
    // Raw text, since `json!` would sort the keys.
    let category = CategoryRules::parse(
        r#"{"version": 3, "category": "textures", "checker": "fire-cli", "formats": ["png"],
            "defaults": {
                "texture.zzz": {"severity": "off"},
                "texture.bit_depth": {"severity": "warning", "params": {"palette": false, "extra": 1, "allowed": [8]}},
                "texture.max_size": {"severity": "warning", "params": {"max": 4096}},
                "texture.aaa": {"severity": "off"},
                "texture.psb": {"severity": "off"}
            },
            "types": []}"#,
    )
    .expect("parses");
    let text = category.to_json(Some(&fire_catalog()));
    let order: Vec<&str> = text
        .lines()
        .filter_map(|line| line.trim().strip_prefix('"')?.split('"').next())
        .filter(|key| key.starts_with("texture."))
        .collect();
    assert_eq!(
        order,
        [
            "texture.psb",
            "texture.max_size",
            "texture.bit_depth",
            "texture.zzz",
            "texture.aaa"
        ]
    );
    assert!(text.contains(r#"{"allowed": [8], "palette": false, "extra": 1}"#));
}

#[test]
fn save_writes_every_file_and_loads_back_the_same() {
    let dir = temp_dir();
    let source = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/format3"
    ));
    let repo = RulesRepo::load(&source.join("rules.json")).expect("loads");
    let saved = RulesRepo::from_parts(
        &dir.path().join("rules").join("rules.json"),
        repo.project.clone(),
        repo.categories.clone(),
    );
    saved.save(&[&fire_catalog()]).expect("saves");
    let again = RulesRepo::load(saved.path()).expect("loads again");
    assert_eq!(again.project, repo.project);
    assert_eq!(again.categories, repo.categories);
    assert_eq!(again.problems(&[]), repo.problems(&[]));
    for file in [
        "rules.json",
        "categories/textures.json",
        "categories/models.json",
    ] {
        let written = fs::read_to_string(dir.path().join("rules").join(file)).expect("written");
        assert_eq!(written, fixture(file), "{file}");
    }
}

#[test]
fn a_set_is_written_after_the_formats() {
    let category = CategoryRules::parse(
        r#"{"version": 3, "category": "models", "checker": "review3d-cli", "set": "unity",
            "formats": ["fbx"], "defaults": {}, "types": []}"#,
    )
    .expect("parses");
    assert_eq!(category.set.as_deref(), Some("unity"));
    assert!(
        category
            .to_json(None)
            .contains("  \"formats\": [\"fbx\"],\n  \"set\": \"unity\",\n  \"defaults\": {},\n")
    );
}
