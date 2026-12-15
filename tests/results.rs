//! Results version 2: the format, writing and reading it, the exit code, and results made from
//! matching.

mod common;

use std::fs;
use std::path::Path;

use asset_rules::results::{
    ContextInfo, FileResult, Finding, MatchedEntry, Results, ResultsError, RulesInfo, Severity,
    Status, ToolInfo,
};
use asset_rules::rules::{AssetPath, FileMatch, Mode, NoProperties, RulesRepo};
use common::temp_dir;
use serde_json::{Map, Value, json};

fn object(value: Value) -> Option<Map<String, Value>> {
    match value {
        Value::Object(map) => Some(map),
        _ => panic!("not an object: {value}"),
    }
}

/// The results in CHECKERS.md's example, built through the API.
fn example_results() -> Results {
    let mut finding = Finding::new(
        "texture.alpha_required",
        Severity::Error,
        "Alpha channel needed",
        "It has no alpha channel, but this type of texture needs one.",
        "…",
        "…",
    );
    finding.measured = object(json!({ "channels": 3 }));
    Results {
        tool: ToolInfo {
            name: "fire-cli".to_owned(),
            version: "0.10.0".to_owned(),
        },
        rules: RulesInfo {
            commit: Some("aee1670".to_owned()),
            digest: "sha256:1ec75052…".to_owned(),
        },
        context: ContextInfo {
            branch: Some("feature/asset-check".to_owned()),
        },
        findings: vec![],
        files: vec![FileResult {
            path: "Assets/Content/Prefabs/Road_Kit/Decals/Textures/T_Decal_Road_Manhole_N.png"
                .to_owned(),
            category: Some("textures".to_owned()),
            kind: Some("Mask".to_owned()),
            matched: vec![MatchedEntry {
                attribute: "name".to_owned(),
                property: None,
                operator: "matches".to_owned(),
                values: vec![json!("T_*_M*")],
                ignore_case: false,
                tested: Some(json!("T_Decal_Road_Manhole_N")),
                left_out: false,
            }],
            also_matches: vec!["Normal map".to_owned()],
            mode: Some(Mode::Advise),
            status: Status::Checked,
            problem: None,
            findings: vec![finding],
        }],
    }
}

/// CHECKERS.md's example, verbatim.
fn example_json() -> Value {
    json!({
      "schema": "asset-check.results",
      "version": 2,
      "tool": {"name": "fire-cli", "version": "0.10.0"},
      "rules": {"commit": "aee1670", "digest": "sha256:1ec75052…"},
      "context": {"branch": "feature/asset-check"},
      "findings": [],
      "files": [
        {
          "path": "Assets/Content/Prefabs/Road_Kit/Decals/Textures/T_Decal_Road_Manhole_N.png",
          "category": "textures",
          "type": "Mask",
          "matched": [
            {"attribute": "name", "operator": "matches", "values": ["T_*_M*"], "tested": "T_Decal_Road_Manhole_N"}
          ],
          "also_matches": ["Normal map"],
          "mode": "advise",
          "status": "checked",
          "problem": null,
          "findings": [
            {"rule": "texture.alpha_required", "severity": "error", "title": "Alpha channel needed", "what": "It has no alpha channel, but this type of texture needs one.", "why": "…", "how": "…", "note": null, "measured": {"channels": 3}, "limit": null, "objects": [], "fix": null}
          ]
        }
      ]
    })
}

/// The keys in pretty-printed JSON, in the order they're written.
fn keys_in_order(json: &str) -> Vec<&str> {
    json.lines()
        .filter_map(|line| line.trim_start().strip_prefix('"'))
        .filter_map(|rest| rest.split_once("\": ").map(|(key, _)| key))
        .collect()
}

/// A finding of `severity` and nothing else.
fn finding(severity: Severity) -> Finding {
    Finding::new("test.rule", severity, "Title", "What.", "Why.", "How.")
}

/// A checked file with findings of these severities.
fn checked(severities: &[Severity]) -> FileResult {
    FileResult {
        path: "Assets/T_Crate_D.png".to_owned(),
        category: Some("textures".to_owned()),
        kind: None,
        matched: Vec::new(),
        also_matches: Vec::new(),
        mode: Some(Mode::Advise),
        status: Status::Checked,
        problem: None,
        findings: severities.iter().copied().map(finding).collect(),
    }
}

// --- The format ------------------------------------------------------------------------------

#[test]
fn the_json_matches_the_example() {
    let written: Value = serde_json::from_str(&example_results().to_json()).unwrap();
    assert_eq!(written, example_json());
}

#[test]
fn keys_are_written_in_the_examples_order() {
    // Except inside `measured` and `limit`, which are JSON objects the checker fills.
    let json = example_results().to_json();
    assert_eq!(
        keys_in_order(&json),
        [
            "schema",
            "version",
            "tool",
            "name",
            "version",
            "rules",
            "commit",
            "digest",
            "context",
            "branch",
            "findings",
            "files",
            "path",
            "category",
            "type",
            "matched",
            "attribute",
            "operator",
            "values",
            "tested",
            "also_matches",
            "mode",
            "status",
            "problem",
            "findings",
            "rule",
            "severity",
            "title",
            "what",
            "why",
            "how",
            "note",
            "measured",
            "channels",
            "limit",
            "objects",
            "fix",
        ]
    );
}

#[test]
fn empty_values_are_written_as_null_not_left_out() {
    let mut results = example_results();
    results.rules.commit = None;
    results.context.branch = None;
    results.files.push(FileResult::skipped(
        "Assets/Plugins/T_Vendor.png",
        "textures",
        "Third-party",
    ));
    results.files.push(FileResult {
        status: Status::Unreadable,
        problem: Some("The file is a Git LFS pointer. Run git lfs pull.".to_owned()),
        ..checked(&[Severity::Info])
    });
    let written: Value = serde_json::from_str(&results.to_json()).unwrap();
    assert_eq!(written["rules"]["commit"], Value::Null);
    assert_eq!(written["context"]["branch"], Value::Null);
    let skipped = &written["files"][1];
    assert_eq!(skipped["type"], Value::Null);
    assert_eq!(skipped["mode"], Value::Null);
    assert_eq!(skipped["matched"], json!([]));
    assert_eq!(skipped["also_matches"], json!([]));
    assert_eq!(skipped["status"], "skipped");
    assert_eq!(skipped["problem"], "Third-party");
    let unreadable = &written["files"][2];
    assert_eq!(unreadable["status"], "unreadable");
    let finding = &unreadable["findings"][0];
    for key in ["note", "measured", "limit", "fix"] {
        assert_eq!(finding.get(key), Some(&Value::Null), "{key}");
    }
    assert_eq!(finding["objects"], json!([]));
    assert_eq!(finding["severity"], "info");
}

#[test]
fn a_matched_entry_in_words() {
    let entry = &example_results().files[0].matched[0];
    assert_eq!(entry.describe(), "name matches \"T_*_M*\"");
    let newer = MatchedEntry {
        attribute: "colour".to_owned(),
        operator: "near".to_owned(),
        ..entry.clone()
    };
    assert_eq!(newer.describe(), "colour near \"T_*_M*\"");
}

#[test]
fn a_property_condition_and_a_left_out_one_are_written_as_such() {
    let entry = MatchedEntry {
        attribute: "property".to_owned(),
        property: Some("meta.texture_type".to_owned()),
        operator: "in".to_owned(),
        values: vec![json!("normal_map")],
        ignore_case: false,
        tested: None,
        left_out: true,
    };
    assert_eq!(
        serde_json::to_value(&entry).unwrap(),
        json!({"attribute": "property", "property": "meta.texture_type", "operator": "in",
               "values": ["normal_map"], "tested": null, "left_out": true})
    );
}

// --- Writing and reading ---------------------------------------------------------------------

#[test]
fn results_round_trip_through_a_file() {
    let mut results = example_results();
    results.context.branch = None;
    let mut with_objects = finding(Severity::Warning);
    with_objects.objects = vec!["Body".to_owned(), "Head_LOD0".to_owned()];
    results.files.push(FileResult {
        findings: vec![with_objects, finding(Severity::Info)],
        mode: Some(Mode::Enforce),
        ..checked(&[])
    });
    results.files.push(FileResult::skipped(
        "Packages/T_A.png",
        "textures",
        "outside Check",
    ));

    let dir = temp_dir();
    let path = dir.path().join("results.json");
    results.write(&path).unwrap();
    assert_eq!(Results::read(&path).unwrap(), results);
}

#[test]
fn writing_creates_the_folder_and_replaces_an_earlier_file() {
    let dir = temp_dir();
    let path = dir.path().join("out/asset-check/results.json");
    let mut results = example_results();
    results.write(&path).unwrap();
    results.files.clear();
    results.write(&path).unwrap();
    assert_eq!(Results::read(&path).unwrap().files, []);
    let names: Vec<String> = fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["results.json"], "no temporary file is left behind");
}

#[test]
fn a_failed_write_leaves_no_temporary_file() {
    // A folder where the file should go: the rename over it fails.
    let dir = temp_dir();
    let path = dir.path().join("results.json");
    fs::create_dir(&path).unwrap();
    assert!(example_results().write(&path).is_err());
    let names: Vec<String> = fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["results.json"]);
    assert!(path.is_dir());
}

#[test]
fn reading_ignores_fields_it_doesnt_know_and_whatever_fix_holds() {
    let mut json = example_json();
    json["generator"] = json!("fire-cli 0.11.0");
    json["files"][0]["findings"][0]["fix"] = json!({ "action": "resize", "to": 2048 });
    json["files"][0]["findings"][0]["confidence"] = json!(0.9);
    let dir = temp_dir();
    let path = dir.write("results.json", &json.to_string());
    assert_eq!(Results::read(&path).unwrap(), example_results());
}

#[test]
fn reading_refuses_another_schema_or_version() {
    let dir = temp_dir();
    let old = dir.write(
        "v1.json",
        &json!({ "schema": "asset-check.results", "version": 1 }).to_string(),
    );
    let error = Results::read(&old).unwrap_err();
    assert!(
        matches!(
            &error,
            ResultsError::Schema {
                version: Some(1),
                ..
            }
        ),
        "{error}"
    );
    let report = dir.write(
        "report.json",
        &json!({ "schema": "3d-review.cli-report", "version": 1 }).to_string(),
    );
    let error = Results::read(&report).unwrap_err();
    assert!(matches!(&error, ResultsError::Schema { .. }), "{error}");
    assert!(
        error.to_string().contains("3d-review.cli-report"),
        "{error}"
    );
}

// --- Exit code -------------------------------------------------------------------------------

#[test]
fn exit_code_is_0_with_nothing_at_warning_or_worse() {
    let mut results = example_results();
    results.files = vec![];
    assert_eq!(results.exit_code(), 0);
    results.files = vec![checked(&[]), checked(&[Severity::Info, Severity::Info])];
    assert_eq!(results.exit_code(), 0);
    results.files.push(FileResult::skipped(
        "Packages/T_A.png",
        "textures",
        "outside Check",
    ));
    assert_eq!(results.exit_code(), 0);
}

#[test]
fn exit_code_is_1_for_a_warning_an_error_or_an_unreadable_file() {
    let mut results = example_results();
    results.files = vec![checked(&[Severity::Info, Severity::Warning])];
    assert_eq!(results.exit_code(), 1);
    results.files = vec![checked(&[]), checked(&[Severity::Error])];
    assert_eq!(results.exit_code(), 1);
    results.files = vec![FileResult {
        status: Status::Unreadable,
        problem: Some("Not an image.".to_owned()),
        ..checked(&[])
    }];
    assert_eq!(results.exit_code(), 1);
}

// --- From matching ---------------------------------------------------------------------------

fn fixture() -> RulesRepo {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/format3/rules.json");
    RulesRepo::load(&path).unwrap()
}

#[test]
fn new_results_record_the_rules_and_branch() {
    let rules = fixture();
    let tool = ToolInfo {
        name: "fire-cli".to_owned(),
        version: "0.10.0".to_owned(),
    };
    let results = Results::new(
        tool.clone(),
        &rules,
        Some("1a2b3c4".to_owned()),
        Some("main".to_owned()),
    );
    assert_eq!(results.tool, tool);
    assert_eq!(results.rules.digest, rules.digest());
    assert_eq!(results.rules.commit.as_deref(), Some("1a2b3c4"));
    assert_eq!(results.context.branch.as_deref(), Some("main"));
    assert_eq!(results.files, []);
}

#[test]
fn a_checked_file_records_its_category_type_why_and_mode() {
    let rules = fixture();
    let matcher = rules.matcher();
    let path = "Assets/Content/Rocks/T_Rock_N.png";
    let FileMatch::Checked(matched) =
        matcher.match_file(&AssetPath::from_relative(path), &mut NoProperties)
    else {
        panic!("not checked");
    };
    let file = FileResult::checked(path, &matched);
    assert_eq!(file.category.as_deref(), Some("textures"));
    assert_eq!(file.kind.as_deref(), Some("Normal map"));
    assert_eq!(file.mode, Some(Mode::Advise));
    assert_eq!(file.status, Status::Checked);
    let tested: Vec<_> = file.matched.iter().map(|m| m.tested.clone()).collect();
    assert_eq!(
        tested,
        [Some(json!("T_Rock_N")), Some(json!("Assets/Content/Rocks"))]
    );
    assert_eq!(file.matched[1].operator, "not_in");

    // A file no type takes has no type, and gets the defaults.
    let path = "Assets/Content/Rocks/T_Rock_D.png";
    let FileMatch::Checked(matched) =
        matcher.match_file(&AssetPath::from_relative(path), &mut NoProperties)
    else {
        panic!("not checked");
    };
    let file = FileResult::checked(path, &matched);
    assert_eq!((file.kind, file.matched.len()), (None, 0));

    // A skipped file names what skipped it.
    let path = "Assets/Plugins/T_Vendor.png";
    let FileMatch::Skipped { category, by } =
        matcher.match_file(&AssetPath::from_relative(path), &mut NoProperties)
    else {
        panic!("not skipped");
    };
    let file = FileResult::skipped(path, &category.category, by.describe(&rules.project));
    assert_eq!(file.problem.as_deref(), Some("Third-party or editor-only"));
}
