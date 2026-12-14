//! Tool versions: `requires` against a checker's own version.

mod common;

use asset_rules::results::{FileResult, Results, Severity, TOO_OLD_RULE, ToolInfo};
use asset_rules::rules::{FileError, ProblemKind, RulesRepo};
use common::{TempDir, temp_dir};
use serde_json::{Value, json};

/// A rules repository whose `rules.json` is `rules`, with no categories.
fn load(rules: &Value) -> (TempDir, RulesRepo) {
    let dir = temp_dir();
    let path = dir.write("rules.json", &rules.to_string());
    let repo = RulesRepo::load(&path).unwrap();
    (dir, repo)
}

/// Requires fire-cli 0.10.0 and review3d-cli 0.11.0.
fn project() -> Value {
    json!({
        "version": 3, "mode": "advise", "check": ["Assets/**"],
        "requires": {"fire-cli": "0.10.0", "review3d-cli": "0.11.0"},
        "categories": []
    })
}

fn review(version: &str) -> ToolInfo {
    ToolInfo {
        name: "review3d-cli".to_owned(),
        version: version.to_owned(),
    }
}

#[test]
fn a_tool_at_or_above_the_required_version_is_fine() {
    let (_dir, rules) = load(&project());
    for version in ["0.11.0", "0.11.1", "0.12.0", "1.0.0", "0.11.0+build.7"] {
        assert_eq!(rules.too_old(&review(version)), None, "{version}");
    }
}

#[test]
fn a_tool_that_is_too_old_gets_one_finding_saying_what_to_update() {
    let (_dir, rules) = load(&project());
    let finding = rules.too_old(&review("0.10.2")).expect("too old");
    assert_eq!(finding.rule, TOO_OLD_RULE);
    assert_eq!(finding.severity, Severity::Warning);
    assert_eq!(finding.title, "3D Review is too old");
    assert_eq!(
        finding.what,
        "This is review3d-cli 0.10.2, but the rules need 0.11.0 or later."
    );
    assert_eq!(
        finding.how,
        "Update 3D Review to version 0.11.0 or later, then check again."
    );
    assert_eq!(
        Value::Object(finding.measured.clone().unwrap()),
        json!({ "version": "0.10.2" })
    );
    assert_eq!(
        Value::Object(finding.limit.clone().unwrap()),
        json!({ "min_version": "0.11.0" })
    );

    let fire = ToolInfo {
        name: "fire-cli".to_owned(),
        version: "0.9.0".to_owned(),
    };
    assert_eq!(
        rules.too_old(&fire).unwrap().how,
        "Update Fire to version 0.10.0 or later, then check again."
    );
}

#[test]
fn a_pre_release_of_the_required_version_is_too_old() {
    let (_dir, rules) = load(&project());
    assert!(rules.too_old(&review("0.11.0-beta.3")).is_some());
}

#[test]
fn versions_compare_as_numbers_not_text() {
    let mut project = project();
    project["requires"]["review3d-cli"] = json!("0.10.0");
    let (_dir, rules) = load(&project);
    assert!(rules.too_old(&review("0.9.0")).is_some());
    assert!(rules.too_old(&review("0.10.0")).is_none());
}

#[test]
fn a_short_version_means_zeros() {
    let mut project = project();
    project["requires"]["review3d-cli"] = json!("0.11");
    let (_dir, rules) = load(&project);
    assert!(rules.too_old(&review("0.11.0")).is_none());
    assert!(rules.too_old(&review("0.10.9")).is_some());
}

#[test]
fn a_tool_not_in_requires_is_never_too_old() {
    let mut project = project();
    project.as_object_mut().unwrap().remove("requires");
    let (_dir, rules) = load(&project);
    assert_eq!(rules.too_old(&review("0.0.1")), None);
}

#[test]
fn too_old_is_an_error_when_the_project_enforces() {
    let mut project = project();
    project["mode"] = json!("enforce");
    let (_dir, rules) = load(&project);
    let finding = rules.too_old(&review("0.8.0")).unwrap();
    assert_eq!(finding.severity, Severity::Error);
}

#[test]
fn rules_check_reports_a_requirement_that_isnt_a_version() {
    let mut project = project();
    project["requires"]["review3d-cli"] = json!("latest");
    let (_dir, rules) = load(&project);
    let problems = rules.problems(&[]);
    let found: Vec<(ProblemKind, &str)> =
        problems.iter().map(|p| (p.kind, p.at.as_str())).collect();
    assert_eq!(found, [(ProblemKind::BadRequires, "requires.review3d-cli")]);
    // And it never makes a tool "too old".
    assert_eq!(rules.too_old(&review("0.0.1")), None);
}

#[test]
fn newer_rules_still_say_what_to_update() {
    // The technical artist moved to a rules format this tool can't read, and raised `requires`.
    let dir = temp_dir();
    let path = dir.write(
        "rules.json",
        &json!({ "version": 4, "requires": { "review3d-cli": "1.2.0" }, "categories": "new shape" })
            .to_string(),
    );
    let error = RulesRepo::load(&path).unwrap_err();
    assert!(matches!(error.error, FileError::Version(_)), "{error}");
    let finding = error.too_old(&review("0.11.0")).expect("too old");
    assert_eq!(finding.severity, Severity::Error);
    assert_eq!(
        finding.how,
        "Update 3D Review to version 1.2.0 or later, then check again."
    );
    // A tool that is new enough by `requires` but still can't read the file gets no such finding:
    // the load error itself is what to report.
    assert_eq!(error.too_old(&review("1.2.0")), None);
}

#[test]
fn other_load_errors_have_no_too_old_finding() {
    let dir = temp_dir();
    let error = RulesRepo::load(&dir.path().join("rules.json")).unwrap_err();
    assert_eq!(error.too_old(&review("0.0.1")), None);
}

#[test]
fn a_too_old_finding_belongs_to_the_run_and_fails_it() {
    let (_dir, rules) = load(&project());
    let mut results = Results::new(review("0.10.0"), &rules, None, None);
    assert_eq!(results.exit_code(), 0);
    results.findings.extend(rules.too_old(&results.tool));
    assert_eq!(results.findings.len(), 1);
    assert_eq!(results.exit_code(), 1);

    let written: Value = serde_json::from_str(&results.to_json()).unwrap();
    assert_eq!(written["findings"][0]["rule"], TOO_OLD_RULE);

    let dir = temp_dir();
    let path = dir.path().join("results.json");
    results.files.push(FileResult::skipped(
        "Assets/Plugins/SM_Vendor.fbx",
        "models",
        "Third-party",
    ));
    results.write(&path).unwrap();
    assert_eq!(Results::read(&path).unwrap(), results);
}
