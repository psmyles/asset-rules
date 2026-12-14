//! Rules format 3: how a file gets its category, type, settings and mode.

use asset_rules::rules::{
    AssetPath, CategoryRules, FileMatch, Matched, Mode, NoProperties, Outcome, Project, Properties,
    PropertyValue, RulesRepo, SettingSeverity, SkippedBy,
};
use serde_json::{Value, json};

fn repo(project: Value, categories: &[Value]) -> RulesRepo {
    let project = Project::parse(&project.to_string()).expect("rules.json parses");
    let categories = categories
        .iter()
        .map(|c| CategoryRules::parse(&c.to_string()).expect("a category parses"))
        .collect();
    RulesRepo::from_parts(
        std::path::Path::new("rules/rules.json"),
        project,
        categories,
    )
}

fn project() -> Value {
    json!({
        "version": 3, "mode": "advise", "check": ["Assets/**"],
        "skip": [
            {"label": "Third-party", "conditions": [{"attribute": "folder", "operator": "in", "values": ["Assets/Plugins"]}]},
            {"label": "Baked lighting", "conditions": [{"attribute": "name", "operator": "matches", "values": ["Lightmap-*"]}]}
        ],
        "categories": ["textures", "models"]
    })
}

fn textures() -> Value {
    json!({
        "version": 3, "category": "textures", "checker": "fire-cli", "formats": ["png", "tga"],
        "defaults": {
            "texture.max_size": {"severity": "warning", "params": {"max": 4096, "strict": false}},
            "texture.power_of_two": {"severity": "warning", "note": "Unity needs it."},
            "texture.square": {"severity": "off"}
        },
        "types": [
            {"name": "UI texture", "mode": "enforce",
             "conditions": [{"attribute": "folder", "operator": "in", "values": ["Assets/UI"]}],
             "changes": {"texture.power_of_two": {"severity": "off", "note": ""}}},
            {"name": "Mask",
             "conditions": [{"attribute": "name", "operator": "matches", "values": ["T_*_M*"]}],
             "changes": {"texture.max_size": {"params": {"max": 1024}}}},
            {"name": "Normal map",
             "conditions": [{"attribute": "name", "operator": "ends_with", "values": ["_N", "_Normal"]}],
             "changes": {"texture.square": {"severity": "error"}, "texture.new_rule": {"severity": "info"}}}
        ]
    })
}

fn models() -> Value {
    json!({
        "version": 3, "category": "models", "checker": "review3d-cli", "formats": ["fbx"],
        "mode": "enforce",
        "defaults": {},
        "types": [
            {"name": "Static mesh", "mode": "advise",
             "conditions": [{"attribute": "name", "operator": "starts_with", "values": ["SM_"]}]}
        ]
    })
}

fn matched<'a>(result: FileMatch<'a>) -> Matched<'a> {
    match result {
        FileMatch::Checked(matched) => matched,
        other => panic!("not checked: {other:?}"),
    }
}

fn check<'a>(repo: &'a RulesRepo, path: &str) -> FileMatch<'a> {
    repo.matcher()
        .match_file(&AssetPath::from_relative(path), &mut NoProperties)
}

#[test]
fn the_extension_decides_the_category() {
    let repo = repo(project(), &[textures(), models()]);
    assert_eq!(
        matched(check(&repo, "Assets/T_A.PNG")).category.category,
        "textures"
    );
    assert_eq!(
        matched(check(&repo, "Assets/SM_A.fbx")).category.category,
        "models"
    );
    assert_eq!(check(&repo, "Assets/notes.txt"), FileMatch::NoCategory);
    assert_eq!(check(&repo, "Assets/README"), FileMatch::NoCategory);
}

#[test]
fn check_and_skip_leave_files_out() {
    let repo = repo(project(), &[textures(), models()]);
    let skipped = |path| match check(&repo, path) {
        FileMatch::Skipped { by, .. } => by,
        other => panic!("not skipped: {other:?}"),
    };
    assert_eq!(skipped("Packages/T_A.png"), SkippedBy::Check);
    assert_eq!(skipped("Assets/Plugins/Vendor/T_A.png"), SkippedBy::Skip(0));
    assert_eq!(
        skipped("Assets/Lightmap-0_comp_light.png"),
        SkippedBy::Skip(1)
    );
    assert_eq!(SkippedBy::Check.describe(&repo.project), "outside Check");
    assert_eq!(SkippedBy::Skip(1).describe(&repo.project), "Baked lighting");
    // A file outside the project has no path for Check to leave out.
    let root = std::env::temp_dir().join("project");
    let outside = AssetPath::new(&root, &std::env::temp_dir().join("T_A.png"));
    assert!(matches!(
        repo.matcher().match_file(&outside, &mut NoProperties),
        FileMatch::Checked(_)
    ));
}

#[test]
fn the_first_type_whose_conditions_hold_wins_and_later_ones_are_named() {
    let repo = repo(project(), &[textures(), models()]);
    let file = matched(check(&repo, "Assets/Road/T_Decal_Road_Manhole_N.png"));
    assert_eq!(file.kind.map(|t| t.name.as_str()), Some("Mask"));
    assert!(file.decided);
    assert_eq!(file.also_matches, ["Normal map"]);
    assert_eq!(file.matched.len(), 1);
    assert_eq!(file.matched[0].outcome, Outcome::Holds);
    assert_eq!(
        file.matched[0].tested,
        Some(json!("T_Decal_Road_Manhole_N"))
    );
    assert_eq!(
        file.matched[0].condition.texts().collect::<Vec<_>>(),
        ["T_*_M*"]
    );

    let normal = matched(check(&repo, "Assets/Rocks/T_Rock_N.png"));
    assert_eq!(normal.kind.map(|t| t.name.as_str()), Some("Normal map"));
    assert!(normal.also_matches.is_empty());

    let none = matched(check(&repo, "Assets/Rocks/T_Rock_D.png"));
    assert_eq!(none.kind, None);
    assert!(none.decided);
    assert!(none.matched.is_empty());
}

#[test]
fn the_nearest_mode_wins() {
    let repo = repo(project(), &[textures(), models()]);
    // The type's.
    assert_eq!(
        matched(check(&repo, "Assets/UI/T_A.png")).mode,
        Mode::Enforce
    );
    assert_eq!(matched(check(&repo, "Assets/SM_A.fbx")).mode, Mode::Advise);
    // The category's, for a type without one and for an unmatched file.
    assert_eq!(matched(check(&repo, "Assets/SK_A.fbx")).mode, Mode::Enforce);
    // The project's.
    assert_eq!(matched(check(&repo, "Assets/T_A_N.png")).mode, Mode::Advise);
}

#[test]
fn settings_are_the_defaults_with_the_types_changes_part_by_part() {
    let repo = repo(project(), &[textures(), models()]);
    let setting = |path: &str, id: &str| {
        let file = matched(check(&repo, path));
        file.settings()
            .into_iter()
            .find(|(rule, _)| rule == id)
            .map(|(_, setting)| setting)
            .expect("a setting")
    };
    // A parameter changes; the severity and the other parameter follow the defaults.
    let max = setting("Assets/T_A_M.png", "texture.max_size");
    assert_eq!(max.severity, SettingSeverity::Warning);
    assert_eq!(
        max.params,
        [
            ("max".to_owned(), json!(1024)),
            ("strict".to_owned(), json!(false))
        ]
    );
    // An unmatched file gets the defaults, note included.
    let power = setting("Assets/T_A_D.png", "texture.power_of_two");
    assert_eq!(power.note.as_deref(), Some("Unity needs it."));
    // "" removes the note for the type.
    let power = setting("Assets/UI/T_A.png", "texture.power_of_two");
    assert_eq!((power.severity, power.note), (SettingSeverity::Off, None));
    // A rule only a change names.
    let new = setting("Assets/T_A_N.png", "texture.new_rule");
    assert_eq!(new.severity, SettingSeverity::Info);
    assert_eq!(
        setting("Assets/T_A_N.png", "texture.square").severity,
        SettingSeverity::Error
    );
}

/// Properties from a list, recording what's asked.
struct Facts {
    values: Vec<(&'static str, PropertyValue)>,
    asked: Vec<String>,
}

impl Properties for Facts {
    fn property(&mut self, id: &str) -> PropertyValue {
        self.asked.push(id.to_owned());
        self.values
            .iter()
            .find(|(k, _)| *k == id)
            .map_or(PropertyValue::Unknown, |(_, v)| v.clone())
    }
}

fn with_properties() -> RulesRepo {
    repo(
        project(),
        &[json!({
            "version": 3, "category": "textures", "checker": "fire-cli", "formats": ["png"],
            "defaults": {},
            "types": [
                {"name": "Normal map", "conditions": [
                    {"attribute": "name", "operator": "ends_with", "values": ["_N"]},
                    {"attribute": "property", "property": "meta.texture_type", "operator": "in", "values": ["normal_map"]}
                ]},
                {"name": "Alpha", "conditions": [
                    {"attribute": "name", "operator": "starts_with", "values": ["T_"]},
                    {"attribute": "property", "property": "texture.has_alpha", "operator": "is", "values": [true]}
                ]},
                {"name": "Any normal", "conditions": [
                    {"attribute": "property", "property": "meta.texture_type", "operator": "in", "values": ["normal_map"]},
                    {"attribute": "name", "operator": "contains", "values": ["_"]}
                ]}
            ]
        })],
    )
}

#[test]
fn a_missing_meta_file_leaves_its_conditions_out() {
    let repo = with_properties();
    let mut facts = Facts {
        values: vec![
            ("meta.texture_type", PropertyValue::NoMeta),
            ("texture.has_alpha", PropertyValue::Value(json!(false))),
        ],
        asked: Vec::new(),
    };
    let file = matched(
        repo.matcher()
            .match_file(&AssetPath::from_relative("Assets/T_A_N.png"), &mut facts),
    );
    assert_eq!(file.kind.map(|t| t.name.as_str()), Some("Normal map"));
    assert_eq!(file.matched[1].outcome, Outcome::LeftOut);
    assert_eq!(file.also_matches, ["Any normal"]);
    // Each property is read once per file.
    assert_eq!(facts.asked, ["meta.texture_type", "texture.has_alpha"]);
}

#[test]
fn a_property_is_read_only_when_the_conditions_before_it_hold() {
    let repo = with_properties();
    let mut facts = Facts {
        values: vec![("meta.texture_type", PropertyValue::Value(json!("default")))],
        asked: Vec::new(),
    };
    let file = matched(
        repo.matcher()
            .match_file(&AssetPath::from_relative("Assets/Icon.png"), &mut facts),
    );
    assert_eq!(file.kind, None);
    // Normal map's and Alpha's names fail first; Any normal reads the type.
    assert_eq!(facts.asked, ["meta.texture_type"]);
}

#[test]
fn a_property_not_known_here_leaves_the_type_undecided() {
    let repo = with_properties();
    let file = matched(check(&repo, "Assets/T_A_N.png"));
    assert!(!file.decided);
    assert_eq!(file.kind, None);
    // A name no type's conditions can hold is decided without properties.
    let file = matched(check(&repo, "Assets/Icon.png"));
    assert_eq!((file.kind, file.decided), (None, true));
    // Only Any normal's name holds, and its property decides it.
    let file = matched(check(&repo, "Assets/X_Y.png"));
    assert_eq!((file.kind, file.decided), (None, false));
}
