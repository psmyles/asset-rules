//! `rules explain` and `rules check`, as every checker prints them.

use std::path::{Path, PathBuf};

use asset_rules::Context;
use asset_rules::rules::{
    Attribute, CategoryRules, Condition, NoProperties, Operator, Problem, ProblemKind, Project,
    RulesRepo, check_exit_code, check_report, explain,
};
use serde_json::json;

fn repo() -> RulesRepo {
    let project = Project::parse(
        &json!({
            "version": 3, "mode": "advise", "check": ["Assets/**"],
            "skip": [{"label": "Baked lighting", "conditions": [
                {"attribute": "name", "operator": "matches", "values": ["Lightmap-*"]}
            ]}],
            "categories": ["textures"]
        })
        .to_string(),
    )
    .expect("rules.json");
    let textures = CategoryRules::parse(
        &json!({
            "version": 3, "category": "textures", "checker": "fire-cli", "formats": ["png", "tga"],
            "defaults": {},
            "types": [
                {"name": "UI texture", "mode": "enforce", "conditions": [
                    {"attribute": "folder", "operator": "in", "values": ["Assets/UI"]}
                ]},
                {"name": "Mask", "conditions": [
                    {"attribute": "name", "operator": "matches", "values": ["T_*_M*"]}
                ]},
                {"name": "Normal map", "conditions": [
                    {"attribute": "name", "operator": "ends_with", "values": ["_N", "_Normal"]},
                    {"attribute": "folder", "operator": "not_in", "values": ["Assets/Plugins"]}
                ]}
            ]
        })
        .to_string(),
    )
    .expect("a category");
    RulesRepo::from_parts(Path::new("rules/rules.json"), project, vec![textures])
}

fn context() -> Context {
    Context {
        repo_root: PathBuf::from("project"),
        branch: Some("main".to_owned()),
    }
}

fn explained(path: &str) -> String {
    explain(&repo(), &context(), Path::new(path), &mut NoProperties)
}

#[test]
fn a_typed_file_says_why_and_what_else_it_meets() {
    assert_eq!(
        explained("Assets/Road/T_Decal_Road_Manhole_N.png"),
        r#"Assets/Road/T_Decal_Road_Manhole_N.png

Category: textures
    "png" files are in textures, which fire-cli checks.

Type: Mask
    The types are tried in order, and the file gets the first whose conditions all hold:
    - UI texture: doesn't. Not: folder is in "Assets/UI" (the folder is "Assets/Road").
    - Mask: takes it. Name matches "T_*_M*" (the name is "T_Decal_Road_Manhole_N").
    - Normal map: also meets it. Name ends with "_N" or "_Normal" (the name is "T_Decal_Road_Manhole_N"); folder isn't in "Assets/Plugins" (the folder is "Assets/Road").
    It also meets Normal map, but the first type wins. If it belongs there, change the conditions or the order.

Mode: Advise, the project's
    The artist can always commit.
"#
    );
}

#[test]
fn a_file_no_type_takes_gets_the_defaults() {
    let text = explained("Assets/Rocks/T_Rock_D.png");
    assert!(
        text.contains("Type: none, so it gets the category's defaults"),
        "{text}"
    );
    assert!(
        text.contains("- Normal map: doesn't. Not: name ends with \"_N\" or \"_Normal\" (the name is \"T_Rock_D\")."),
        "{text}"
    );
}

#[test]
fn a_types_own_mode_is_named() {
    let text = explained("Assets/UI/Icons/T_Icon.png");
    assert!(text.contains("Type: UI texture"), "{text}");
    assert!(text.contains("Mode: Enforce, the type's own"), "{text}");
    assert!(
        text.contains("An Error finding in this file stops the commit"),
        "{text}"
    );
}

#[test]
fn skipped_files_say_what_skipped_them() {
    assert_eq!(
        explained("Packages/T_A.png"),
        "Packages/T_A.png\n\nCategory: textures\n    \"png\" files are in textures, which fire-cli \
         checks.\n\nSkipped: it isn't checked.\n    Its path matches none of Check: Assets/**.\n"
    );
    let text = explained("Assets/Lightmap-0_comp_light.png");
    assert!(
        text.contains(
            "It meets Skip entry \"Baked lighting\": name matches \"Lightmap-*\" (the name is \
             \"Lightmap-0_comp_light\")."
        ),
        "{text}"
    );
}

#[test]
fn a_file_no_category_takes_isnt_checked() {
    let text = explained("Assets/notes.txt");
    assert!(
        text.contains(
            "No category takes \"txt\" files, so it isn't checked. The categories take: \
             textures (png, tga)."
        ),
        "{text}"
    );
    let text = explained("Assets/README");
    assert!(text.contains("It has no extension"), "{text}");
}

#[test]
fn conditions_in_words() {
    let words = |attribute, operator, values: &[&str]| {
        Condition::new(attribute, operator, values.iter().copied()).describe()
    };
    use Attribute::*;
    use Operator::*;
    assert_eq!(words(Name, IsNot, &["A"]), "name isn't \"A\"");
    assert_eq!(
        words(Name, NotContains, &["_LOD", "_Collision"]),
        "name doesn't contain \"_LOD\" or \"_Collision\""
    );
    assert_eq!(
        words(Folder, Matches, &["Assets/**/Editor/**"]),
        "folder matches \"Assets/**/Editor/**\""
    );
    assert_eq!(
        words(Extension, NotIn, &["psd", "psb"]),
        "extension isn't one of \"psd\" or \"psb\""
    );
    let mut ignoring = Condition::new(Name, StartsWith, ["t_"]);
    ignoring.ignore_case = true;
    assert_eq!(
        ignoring.describe(),
        "name starts with \"t_\", ignoring case"
    );
    let mut width = Condition::new(Property, Gt, Vec::<String>::new());
    width.property = Some("texture.width".to_owned());
    width.values = vec![json!(2048)];
    assert_eq!(width.describe(), "texture.width > 2048");
}

#[test]
fn rules_check_prints_each_problem_and_a_count() {
    let error = Problem {
        kind: ProblemKind::NoConditions,
        file: "categories/textures.json".to_owned(),
        at: "types[0]".to_owned(),
        message: "has no conditions, so it would take every file left".to_owned(),
    };
    let warning = Problem {
        kind: ProblemKind::UnlistedCategoryFile,
        file: "categories/sprites.json".to_owned(),
        at: String::new(),
        message: "\"sprites\" isn't in rules.json's categories, so this file is ignored".to_owned(),
    };
    assert_eq!(check_report(&[]), "No problems.\n");
    assert_eq!(check_exit_code(&[]), 0);
    assert_eq!(
        check_report(std::slice::from_ref(&warning)),
        "warning: categories/sprites.json: \"sprites\" isn't in rules.json's categories, so this \
         file is ignored\n1 warning. The rules still work.\n"
    );
    assert_eq!(check_exit_code(std::slice::from_ref(&warning)), 1);
    let both = [error, warning];
    assert!(check_report(&both).ends_with(
        "1 error and 1 warning. The checkers refuse these rules until the errors are fixed.\n"
    ));
    assert_eq!(check_exit_code(&both), 2);
    assert_eq!(repo().errors(&[]), []);
}
