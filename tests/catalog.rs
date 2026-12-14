//! Rule catalogs (format 2): reading, checking, defaults, settings and texts.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use asset_rules::catalog::{Catalog, CatalogError, fill, placeholders};
use asset_rules::rules::{EffectiveSetting, SettingSeverity};
use serde_json::{Value, json};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn load(name: &str) -> Catalog {
    let text = fs::read_to_string(fixture(&format!("catalogs/{name}.toml"))).expect("read");
    Catalog::from_toml(&text).expect("parse")
}

fn fire() -> Catalog {
    load("fire-cli")
}

fn review() -> Catalog {
    load("review3d-cli")
}

/// The messages of every problem, as `at: message`.
fn problems(catalog: &Catalog, app_version: Option<&str>) -> Vec<String> {
    catalog
        .check(app_version)
        .iter()
        .map(ToString::to_string)
        .collect()
}

#[track_caller]
fn assert_has(problems: &[String], expected: &str) {
    assert!(
        problems.iter().any(|p| p.contains(expected)),
        "no problem containing {expected:?} in:\n{}",
        problems.join("\n")
    );
}

/// An effective setting at Error with `params`.
fn effective(params: &[(&str, Value)]) -> EffectiveSetting {
    EffectiveSetting {
        severity: SettingSeverity::Error,
        params: params
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect(),
        note: None,
    }
}

/// A small catalog with every part, as TOML, for tests to change.
const SMALL: &str = r#"
catalog = 2
tool = "fire-cli"

[rules_format]
version = 3
since = "0.7.0"

[viewer]
name = "Fire"
program = "fire.exe"

[[categories]]
id = "textures"
name = "Textures"
formats = ["png", "jpg"]

[[categories.properties]]
id = "texture.has_alpha"
title = "Has alpha"
kind = "flag"
source = "asset"

[[rule_sets]]
id = "size"
title = "Size"

[[rule_sets]]
id = "format"
title = "Format"

[[rules]]
id = "texture.max_size"
category = "textures"
rule_set = "size"
since = "0.7.0"
title = "Too large"
description = "Either side is larger than the largest side allowed."
what = "This image is {width}×{height}. The most allowed is {max}×{max}."
why = "Big textures cost memory."
how = "Scale it down to {max} pixels."
measures = ["width", "height"]

[rules.default]
on = false
severity = "error"

[[rules.params]]
key = "max"
kind = "count"
unit = "px"
min = 1
max = 16384
default = 4096
label = "Largest side"

[[rules]]
id = "texture.format"
category = "textures"
rule_set = "format"
since = "0.7.0"
title = "Format not allowed"
description = "The file is in a format that isn't allowed."
what = "This is {a_label} file. Allowed: {allowed}."
why = "Agreed formats only."
how = "Save it as {target}."
measures = ["a_label", "target"]

[rules.default]
on = true
severity = "error"

[rules.cases.unity_cant_read]
why = "Unity can't read it."

[[rules.params]]
key = "allowed"
kind = "choices"
default = ["png", "jpg"]
label = "Allowed formats"
options = [
  { value = "png", label = "PNG" },
  { value = "jpg", label = "JPEG", aliases = ["jpeg", "jfif"] },
  { value = "tga", label = "TGA" },
]
"#;

fn small() -> Catalog {
    Catalog::from_toml(SMALL).expect("parse SMALL")
}

/// SMALL with `from` replaced by `to` (exactly once).
fn small_with(from: &str, to: &str) -> Catalog {
    assert_eq!(SMALL.matches(from).count(), 1, "{from}");
    Catalog::from_toml(&SMALL.replace(from, to)).expect("parse")
}

#[test]
fn both_drafts_have_no_problems() {
    assert_eq!(problems(&fire(), Some("0.10.0")), Vec::<String>::new());
    assert_eq!(problems(&review(), Some("0.11.0")), Vec::<String>::new());
    assert_eq!(fire().rules.len(), 14);
    assert_eq!(review().rules.len(), 43);
}

#[test]
fn json_round_trips_with_the_tools_version() {
    for catalog in [fire(), review()] {
        let json = catalog.to_json("1.2.3");
        let back = Catalog::from_json(&json).expect("read back");
        assert_eq!(back.version.as_deref(), Some("1.2.3"));
        let mut expected = catalog.clone();
        expected.version = Some("1.2.3".to_owned());
        assert_eq!(back, expected);
        assert_eq!(problems(&back, None), Vec::<String>::new());
    }
}

#[test]
fn another_format_is_refused() {
    let error = Catalog::from_toml("catalog = 1\ntool = \"x\"").unwrap_err();
    assert!(
        matches!(error, CatalogError::Version(Some(ref v)) if v == "1"),
        "{error}"
    );
    assert!(matches!(
        Catalog::from_toml("tool = \"x\"").unwrap_err(),
        CatalogError::Version(None)
    ));
    assert!(matches!(
        Catalog::from_toml("catalog = 2\n[[rules]]\nid = 3").unwrap_err(),
        CatalogError::Shape(_)
    ));
    assert!(matches!(
        Catalog::from_toml("catalog = = 1").unwrap_err(),
        CatalogError::Toml(_)
    ));
}

#[test]
fn defaults_differ_per_set_where_the_catalog_says() {
    let review = review();
    let unit = review.rule("scene.unit").expect("scene.unit");
    let unity = unit.defaults(Some("unity"));
    let unreal = unit.defaults(Some("unreal"));
    let generic = unit.defaults(Some("generic"));
    assert_eq!(unity.severity, SettingSeverity::Info);
    assert_eq!(unity.params["target"], json!(1.0));
    assert_eq!(unreal.severity, SettingSeverity::Warning);
    assert_eq!(unreal.params["target"], json!(0.01));
    assert!(!generic.is_on());
    // A set the category doesn't offer, or none, gives the shared defaults.
    assert_eq!(unit.defaults(None), unit.defaults(Some("godot")));
}

#[test]
fn texts_come_from_the_rule_then_its_set_then_the_case() {
    let review = review();
    let unit = review.rule("scene.unit").unwrap();
    assert!(
        unit.texts(Some("unity"), None)
            .why
            .starts_with("Unity works in meters.")
    );
    assert!(
        unit.texts(Some("unreal"), None)
            .why
            .starts_with("Unreal works in centimeters.")
    );
    assert_eq!(unit.texts(Some("generic"), None).why, unit.why);

    let small = small();
    let format = small.rule("texture.format").unwrap();
    let texts = format.texts(None, Some("unity_cant_read"));
    assert_eq!(texts.why, "Unity can't read it.");
    assert_eq!(texts.what, format.what);
    assert_eq!(format.texts(None, Some("no_such_case")).why, format.why);
}

#[test]
fn texts_are_filled_from_parameters_and_measures() {
    let small = small();
    let rule = small.rule("texture.max_size").unwrap();
    let settings = rule.settings(Some(&effective(&[("max", json!(2048))])));
    let measures = BTreeMap::from([("width", "4096".to_owned()), ("height", "4096".to_owned())]);
    let texts = rule.fill_texts(&rule.texts(None, None), &settings, &measures);
    assert_eq!(
        texts.what,
        "This image is 4096×4096. The most allowed is 2048×2048."
    );
    assert_eq!(texts.how, "Scale it down to 2048 pixels.");

    let format = small.rule("texture.format").unwrap();
    let settings = format.settings(Some(&effective(&[("allowed", json!(["PNG", "jpeg"]))])));
    assert_eq!(settings.params["allowed"], json!(["png", "jpg"]));
    let texts = format.fill_texts(&format.texts(None, None), &settings, &BTreeMap::new());
    assert_eq!(texts.what, "This is {a_label} file. Allowed: PNG, JPEG.");
}

#[test]
fn placeholders_and_fill_handle_braces() {
    assert_eq!(
        placeholders("Size {width}×{height}, {{literal}}").unwrap(),
        ["width", "height"]
    );
    assert!(placeholders("open {width").is_err());
    assert!(placeholders("stray } brace").is_err());
    assert!(placeholders("{Width}").is_err());
    let filled = fill("{a} and {b} and {{c}}", |name| {
        (name == "a").then(|| "A".to_owned())
    });
    assert_eq!(filled, "A and {b} and {c}");
}

#[test]
fn settings_are_read_leniently() {
    let small = small();
    let rule = small.rule("texture.max_size").unwrap();
    let mut setting = effective(&[("max", json!("big")), ("unknown", json!(3))]);
    setting.severity = SettingSeverity::Warning;
    setting.note = Some("Quest budget.".to_owned());
    let settings = rule.settings(Some(&setting));
    assert!(settings.is_on());
    assert_eq!(settings.severity, SettingSeverity::Warning);
    // The value of the wrong kind keeps the default; the unknown parameter is passed over.
    assert_eq!(
        settings.params,
        BTreeMap::from([("max".to_owned(), json!(4096))])
    );
    assert_eq!(settings.note.as_deref(), Some("Quest budget."));
    // A rule the rules don't mention is off, with the catalog's parameters.
    let off = rule.settings(None);
    assert_eq!(off.severity, SettingSeverity::Off);
    assert_eq!(off.params, rule.defaults(None).params);
    // A parameter the rules leave out takes the catalog's default; "" is no note.
    let mut setting = effective(&[]);
    setting.note = Some(String::new());
    let settings = rule.settings(Some(&setting));
    assert_eq!(settings.params["max"], json!(4096));
    assert_eq!(settings.note, None);
}

#[test]
fn every_kind_of_catalog_problem_is_reported() {
    let cases: &[(&str, &str, &str)] = &[
        ("tool = \"fire-cli\"", "tool = \"\"", "tool: is empty"),
        (
            "since = \"0.7.0\"\ntitle = \"Too large\"",
            "since = \"0.8.0\"\ntitle = \"Too large\"",
            "is newer than the app's own version",
        ),
        (
            "since = \"0.7.0\"\ntitle = \"Too large\"",
            "since = \"soon\"\ntitle = \"Too large\"",
            "isn't a version",
        ),
        (
            "id = \"texture.max_size\"",
            "id = \"texture.format\"",
            "the id is used more than once",
        ),
        (
            "id = \"texture.max_size\"",
            "id = \"MaxSize\"",
            "isn't lowercase words joined by",
        ),
        (
            "rule_set = \"size\"\nsince = \"0.7.0\"\ntitle = \"Too large\"",
            "rule_set = \"bulk\"\nsince = \"0.7.0\"\ntitle = \"Too large\"",
            "rule set \"bulk\" isn't one of the rule sets",
        ),
        (
            "category = \"textures\"\nrule_set = \"size\"",
            "category = \"sprites\"\nrule_set = \"size\"",
            "category \"sprites\" isn't one of the categories",
        ),
        (
            "description = \"Either side is larger than the largest side allowed.\"",
            "description = \"\"",
            "has no description",
        ),
        (
            "description = \"Either side is larger than the largest side allowed.\"",
            "description = \"Larger than {max}.\"",
            "the description can't have placeholders",
        ),
        (
            "[rules_format]\nversion = 3",
            "[rules_format]\nversion = 2",
            "isn't the rules format this crate reads, 3",
        ),
        (
            "[rules_format]\nversion = 3\nsince = \"0.7.0\"",
            "[rules_format]\nversion = 3\nsince = \"0.8.0\"",
            "rules_format: since \"0.8.0\" is newer than the app's own version",
        ),
        (
            "formats = [\"png\", \"jpg\"]",
            "formats = [\"png\", \".jpg\", \"png\"]",
            "format \".jpg\" isn't an extension",
        ),
        (
            "formats = [\"png\", \"jpg\"]",
            "formats = [\"png\", \"jpg\", \"png\"]",
            "format \"png\" is listed more than once",
        ),
        (
            "name = \"Textures\"",
            "name = \"\"",
            "category \"textures\": has no name",
        ),
        (
            "kind = \"flag\"\nsource = \"asset\"",
            "kind = \"choice\"\nsource = \"meta\"",
            "a choice needs \"options\"",
        ),
        (
            "id = \"texture.has_alpha\"",
            "id = \"alpha\"",
            "isn't lowercase words joined by",
        ),
        (
            "[[rule_sets]]\nid = \"format\"\ntitle = \"Format\"",
            "[[rule_sets]]\nid = \"format\"\ntitle = \"\"",
            "rule set \"format\": has no title",
        ),
        (
            "program = \"fire.exe\"",
            "program = \"\"",
            "viewer: has no program",
        ),
        (
            "title = \"Too large\"",
            "title = \"Too {max}\"",
            "\"title\" can't have placeholders",
        ),
        (
            "why = \"Big textures cost memory.\"",
            "why = \"Big {depth} textures.\"",
            "uses {depth}, which is neither a parameter",
        ),
        (
            "measures = [\"width\", \"height\"]",
            "measures = [\"width\", \"height\", \"max\"]",
            "measure \"max\" has the same name as a parameter",
        ),
        (
            "why = \"Unity can't read it.\"",
            "",
            "case \"unity_cant_read\": gives no text",
        ),
        (
            "default = 4096",
            "default = 0",
            "default: 0 is less than the least allowed",
        ),
        ("default = 4096", "", "has no default"),
        (
            "unit = \"px\"\nmin = 1",
            "unit = \"px\"\nmin = 20000",
            "min 20000 is more than max 16384",
        ),
        (
            "default = [\"png\", \"jpg\"]",
            "default = [\"png\", \"jpeg\"]",
            "default: \"jpeg\" isn't one of",
        ),
        (
            "aliases = [\"jpeg\", \"jfif\"]",
            "aliases = [\"jpeg\", \"PNG\"]",
            "\"PNG\" is listed more than once",
        ),
        (
            "[rules.cases.unity_cant_read]",
            "[rules.default_sets.unity]",
            "category \"textures\" has no default sets",
        ),
        (
            "[rules.default]\non = false",
            "[rules.default]\non = false\ncolour = 1",
            "unknown field \"colour\"",
        ),
    ];
    for (from, to, expected) in cases {
        let found = problems(&small_with(from, to), Some("0.7.0"));
        assert_has(&found, expected);
    }
    // And SMALL itself has none.
    assert_eq!(problems(&small(), Some("0.7.0")), Vec::<String>::new());
}

#[test]
fn default_sets_must_be_the_categorys_and_give_every_parameter_a_value() {
    let catalog = Catalog::from_toml(
        &SMALL
            .replace(
                "formats = [\"png\", \"jpg\"]",
                "formats = [\"png\", \"jpg\"]\ndefault_sets = [\"unity\", \"unreal\"]",
            )
            .replace("default = 4096\n", "")
            .replace(
                "[[rules.params]]\nkey = \"max\"",
                "[rules.default_sets.unity]\nparams = { max = 2048 }\n[rules.default_sets.godot]\nseverity = \"info\"\n\n[[rules.params]]\nkey = \"max\"",
            ),
    )
    .expect("parse");
    let found = problems(&catalog, None);
    assert_has(
        &found,
        "default set \"godot\": \"godot\" isn't one of its category's sets (unity, unreal)",
    );
    assert_has(
        &found,
        "has no default, and these sets give it none: unreal",
    );
}

#[test]
fn code_names_come_from_the_id_unless_named() {
    let review = review();
    let names: BTreeMap<&str, String> = review
        .rules
        .iter()
        .map(|rule| (rule.id.as_str(), rule.code_name()))
        .collect();
    assert_eq!(
        names["geometry.degenerate_triangles"],
        "DegenerateTriangles"
    );
    assert_eq!(names["uv.missing"], "UvMissing");
    assert_eq!(small().rules[0].code_name(), "MaxSize");

    let clash = small_with("id = \"texture.format\"", "id = \"model.max_size\"");
    assert_has(
        &problems(&clash, None),
        "its code name \"MaxSize\" is also rule",
    );
}

/// JSON doesn't tell `6` from `6.0`, and some writers (3D Review's own) write the second.
#[test]
fn a_whole_number_written_with_a_point_is_a_count() {
    let small = small();
    let rule = small.rule("texture.max_size").unwrap();
    let max = rule.param("max").unwrap();
    assert!(max.check_value(&json!(2048.0), true).is_ok());
    assert!(max.check_value(&json!(2048.5), false).is_err());
    let settings = rule.settings(Some(&effective(&[("max", json!(2048.0))])));
    assert_eq!(settings.params["max"], json!(2048));
    assert!(settings.params["max"].is_u64());
}

#[test]
fn a_categorys_rules_come_rule_set_by_rule_set() {
    // SMALL lists max_size (size) before format (format), and its sets are size then format.
    let small = small();
    let ids: Vec<&str> = small
        .rules_of("textures")
        .iter()
        .map(|r| r.id.as_str())
        .collect();
    assert_eq!(ids, ["texture.max_size", "texture.format"]);
    let swapped = Catalog::from_toml(&SMALL.replace(
        "[[rule_sets]]\nid = \"size\"\ntitle = \"Size\"\n\n[[rule_sets]]\nid = \"format\"\ntitle = \"Format\"",
        "[[rule_sets]]\nid = \"format\"\ntitle = \"Format\"\n\n[[rule_sets]]\nid = \"size\"\ntitle = \"Size\"",
    ))
    .expect("parse");
    let ids: Vec<&str> = swapped
        .rules_of("textures")
        .iter()
        .map(|r| r.id.as_str())
        .collect();
    assert_eq!(ids, ["texture.format", "texture.max_size"]);
    assert!(small.rules_of("models").is_empty());
}

#[test]
fn a_new_categorys_defaults_come_from_a_set() {
    let small = small();
    let defaults = small.starting_defaults("textures", None);
    let ids: Vec<&str> = defaults.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, ["texture.max_size", "texture.format"]);
    // Off when the catalog starts it off; every parameter given.
    assert_eq!(defaults[0].1.severity, Some(SettingSeverity::Off));
    assert_eq!(defaults[0].1.params, [("max".to_owned(), json!(4096))]);
    assert_eq!(defaults[1].1.severity, Some(SettingSeverity::Error));

    let review = review();
    let unreal = review.starting_defaults("models", Some("unreal"));
    let unit = unreal
        .iter()
        .find(|(id, _)| id == "scene.unit")
        .map(|(_, s)| s)
        .expect("scene.unit");
    assert_eq!(unit.severity, Some(SettingSeverity::Warning));
    assert_eq!(unit.param("target"), Some(&json!(0.01)));
    assert_eq!(unreal.len(), review.rules.len());
}

#[test]
fn the_catalog_names_its_categories_formats_and_viewer() {
    let fire = fire();
    assert_eq!(fire.rules_format.since, "0.10.0");
    let textures = fire.category("textures").expect("textures");
    assert_eq!(textures.name, "Textures");
    assert!(textures.formats.iter().any(|f| f == "png"));
    let viewer = fire.viewer.as_ref().expect("a viewer");
    assert_eq!(
        (viewer.name.as_str(), viewer.program.as_str()),
        ("Fire", "fire.exe")
    );
    // The JSON has the shape CHECKERS.md shows.
    let json: Value = serde_json::from_str(&fire.to_json("0.10.0")).expect("JSON");
    assert_eq!(json["catalog"], json!(2));
    assert_eq!(
        json["rules_format"],
        json!({"version": 3, "since": "0.10.0"})
    );
    assert_eq!(json["categories"][0]["default_sets"], json!([]));
    assert_eq!(json["rules"][0]["default"]["on"], json!(true));
    assert!(json["rules"][0]["description"].is_string());
}
