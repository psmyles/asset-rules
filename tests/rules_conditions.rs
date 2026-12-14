//! Rules format 3: testing conditions on files.

use std::path::Path;

use asset_rules::rules::{
    AssetPath, Attribute, Condition, NoProperties, Operator, Outcome, Properties, PropertyValue,
};
use serde_json::{Value, json};

fn file(path: &str) -> AssetPath {
    AssetPath::from_relative(path)
}

/// How `attribute operator values` comes out for the file at `path`.
fn outcome(path: &str, attribute: Attribute, operator: Operator, values: &[&str]) -> Outcome {
    Condition::new(attribute, operator, values.iter().copied())
        .test(&file(path), &mut NoProperties)
        .outcome
}

fn holds(path: &str, attribute: Attribute, operator: Operator, values: &[&str]) -> bool {
    match outcome(path, attribute, operator, values) {
        Outcome::Holds => true,
        Outcome::Fails => false,
        other => panic!("{other:?}"),
    }
}

fn holds_ignoring_case(
    path: &str,
    attribute: Attribute,
    operator: Operator,
    values: &[&str],
) -> bool {
    let mut condition = Condition::new(attribute, operator, values.iter().copied());
    condition.ignore_case = true;
    condition.test(&file(path), &mut NoProperties).outcome == Outcome::Holds
}

#[test]
fn a_path_gives_its_name_folder_and_extension() {
    let asset = file("Assets/Content/Rocks/T_Rock_N.PNG");
    assert_eq!(asset.path(), Some("Assets/Content/Rocks/T_Rock_N.PNG"));
    assert_eq!(asset.folder(), Some("Assets/Content/Rocks"));
    assert_eq!(asset.name(), "T_Rock_N");
    assert_eq!(asset.extension(), "png");

    let top = file("T_Rock.normal.png");
    assert_eq!(top.folder(), Some(""));
    assert_eq!(top.name(), "T_Rock.normal");
    assert_eq!(file("Assets/README").extension(), "");

    let root = std::env::temp_dir().join("project");
    let inside = AssetPath::new(&root, &root.join("Assets").join("T_A.png"));
    assert_eq!(inside.path(), Some("Assets/T_A.png"));
    let relative = AssetPath::new(&root, Path::new("Assets/./Art/../T_A.png"));
    assert_eq!(relative.path(), Some("Assets/T_A.png"));
    let outside = AssetPath::new(
        &root,
        &std::env::temp_dir().join("elsewhere").join("T_A.png"),
    );
    assert_eq!((outside.path(), outside.folder()), (None, None));
    assert_eq!(outside.name(), "T_A");
}

#[test]
fn name_operators() {
    use Attribute::Name;
    let path = "Assets/T_Rock_N.png";
    assert!(holds(path, Name, Operator::Is, &["T_Rock_N"]));
    assert!(!holds(path, Name, Operator::Is, &["T_Rock"]));
    assert!(holds(path, Name, Operator::IsNot, &["T_Rock", "T_Stone_N"]));
    assert!(holds(path, Name, Operator::StartsWith, &["SM_", "T_"]));
    assert!(holds(path, Name, Operator::NotStartsWith, &["SM_", "SK_"]));
    assert!(holds(path, Name, Operator::EndsWith, &["_N", "_Normal"]));
    assert!(!holds(path, Name, Operator::NotEndsWith, &["_D", "_N"]));
    assert!(holds(path, Name, Operator::Contains, &["Rock"]));
    // A negative operator holds only if no value matches.
    assert!(holds(
        path,
        Name,
        Operator::NotContains,
        &["_LOD", "_Collision"]
    ));
    assert!(!holds(path, Name, Operator::NotContains, &["_LOD", "Rock"]));
    assert!(holds(path, Name, Operator::Matches, &["T_*_N"]));
    assert!(holds(path, Name, Operator::Matches, &["T_Roc?_N"]));
    assert!(holds(
        "Assets/SM_Crate_02.fbx",
        Name,
        Operator::Matches,
        &["SM_*_[0-9][0-9]"]
    ));
    assert!(holds(path, Name, Operator::NotMatches, &["SM_*", "T_*_D"]));
}

#[test]
fn name_is_case_sensitive_unless_set_to_ignore_case() {
    use Attribute::Name;
    let path = "Assets/T_Rock_Normal.png";
    assert!(!holds(path, Name, Operator::EndsWith, &["_normal"]));
    assert!(holds_ignoring_case(
        path,
        Name,
        Operator::EndsWith,
        &["_normal"]
    ));
    assert!(holds_ignoring_case(
        path,
        Name,
        Operator::Is,
        &["t_rock_normal"]
    ));
    assert!(holds_ignoring_case(
        path,
        Name,
        Operator::StartsWith,
        &["t_"]
    ));
    assert!(holds_ignoring_case(
        path,
        Name,
        Operator::Contains,
        &["ROCK"]
    ));
    assert!(!holds(path, Name, Operator::Matches, &["t_*"]));
    assert!(holds_ignoring_case(
        path,
        Name,
        Operator::Matches,
        &["t_*_NORMAL"]
    ));
    assert!(!holds_ignoring_case(
        path,
        Name,
        Operator::NotContains,
        &["rock"]
    ));
}

#[test]
fn folder_operators_include_subfolders() {
    use Attribute::Folder;
    let path = "Assets/Content/UICanvas/Icons/T_Icon.png";
    assert!(holds(
        path,
        Folder,
        Operator::In,
        &["Assets/Content/UICanvas"]
    ));
    assert!(holds(
        path,
        Folder,
        Operator::In,
        &["Assets/Content/UICanvas/Icons"]
    ));
    // A folder whose name only starts the same isn't inside.
    assert!(!holds(
        "Assets/Artwork/T.png",
        Folder,
        Operator::In,
        &["Assets/Art"]
    ));
    assert!(holds(
        "Assets/Artwork/T.png",
        Folder,
        Operator::NotIn,
        &["Assets/Art"]
    ));
    assert!(!holds(
        path,
        Folder,
        Operator::NotIn,
        &["Assets/Plugins", "Assets/Content"]
    ));
    assert!(!holds(path, Folder, Operator::In, &["assets/content"]));
    assert!(holds_ignoring_case(
        path,
        Folder,
        Operator::In,
        &["assets/content"]
    ));
}

#[test]
fn folder_patterns_star_stays_in_one_folder_and_double_star_takes_any_number() {
    use Attribute::Folder;
    let editor = ["Assets/**/Editor/**"];
    assert!(holds(
        "Assets/Tools/Editor/T.png",
        Folder,
        Operator::Matches,
        &editor
    ));
    assert!(holds(
        "Assets/Tools/Editor/Icons/T.png",
        Folder,
        Operator::Matches,
        &editor
    ));
    assert!(holds(
        "Assets/Editor/T.png",
        Folder,
        Operator::Matches,
        &editor
    ));
    assert!(!holds(
        "Assets/Tools/Editorial/T.png",
        Folder,
        Operator::Matches,
        &editor
    ));
    assert!(holds(
        "Assets/Content/T.png",
        Folder,
        Operator::Matches,
        &["Assets/*"]
    ));
    assert!(!holds(
        "Assets/Content/Rocks/T.png",
        Folder,
        Operator::Matches,
        &["Assets/*"]
    ));
    assert!(holds(
        "Assets/Content/Rocks/T.png",
        Folder,
        Operator::Matches,
        &["Assets/**"]
    ));
    assert!(holds(
        "Assets/Content/Rocks/T.png",
        Folder,
        Operator::NotMatches,
        &["Assets/*"]
    ));
    assert!(holds_ignoring_case(
        "Assets/Tools/EDITOR/T.png",
        Folder,
        Operator::Matches,
        &editor
    ));
}

#[test]
fn a_file_outside_the_project_has_no_folder_to_test() {
    let root = std::env::temp_dir().join("project");
    let outside = AssetPath::new(
        &root,
        &std::env::temp_dir().join("elsewhere").join("T_A.png"),
    );
    for operator in [
        Operator::In,
        Operator::NotIn,
        Operator::Matches,
        Operator::NotMatches,
    ] {
        let tested = Condition::new(Attribute::Folder, operator, ["Assets"])
            .test(&outside, &mut NoProperties);
        assert_eq!(tested.outcome, Outcome::Fails, "{operator:?}");
        assert_eq!(tested.tested, None);
    }
}

#[test]
fn extensions_always_ignore_case() {
    use Attribute::Extension;
    assert!(holds(
        "Assets/T.PNG",
        Extension,
        Operator::In,
        &["png", "tga"]
    ));
    assert!(holds("Assets/T.png", Extension, Operator::In, &["PNG"]));
    assert!(holds(
        "Assets/T.psd",
        Extension,
        Operator::NotIn,
        &["png", "tga"]
    ));
    assert!(!holds("Assets/T.Png", Extension, Operator::NotIn, &["png"]));
}

#[test]
fn the_tested_value_is_reported() {
    let tested = Condition::new(Attribute::Name, Operator::Matches, ["T_*_M*"]).test(
        &file("Assets/T_Decal_Road_Manhole_N.png"),
        &mut NoProperties,
    );
    assert_eq!(tested.outcome, Outcome::Holds);
    assert_eq!(tested.tested, Some(json!("T_Decal_Road_Manhole_N")));
    let tested = Condition::new(Attribute::Folder, Operator::In, ["Assets"])
        .test(&file("Assets/UI/T.png"), &mut NoProperties);
    assert_eq!(tested.tested, Some(json!("Assets/UI")));
}

#[test]
fn an_operator_of_another_attribute_never_holds() {
    assert_eq!(
        outcome(
            "Assets/T.png",
            Attribute::Folder,
            Operator::StartsWith,
            &["Assets"]
        ),
        Outcome::Fails
    );
}

/// Properties from a list, counting what's asked.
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

fn property(id: &str, operator: Operator, values: Vec<Value>) -> Condition {
    let mut condition = Condition::new(Attribute::Property, operator, Vec::<String>::new());
    condition.property = Some(id.to_owned());
    condition.values = values;
    condition
}

#[test]
fn properties_by_kind() {
    let mut facts = Facts {
        values: vec![
            ("texture.has_alpha", PropertyValue::Value(json!(true))),
            ("texture.width", PropertyValue::Value(json!(2048))),
            (
                "meta.texture_type",
                PropertyValue::Value(json!("normal_map")),
            ),
        ],
        asked: Vec::new(),
    };
    let asset = file("Assets/T_Rock_N.png");
    let mut check = |condition: Condition| condition.test(&asset, &mut facts).outcome;
    assert_eq!(
        check(property(
            "texture.has_alpha",
            Operator::Is,
            vec![json!(true)]
        )),
        Outcome::Holds
    );
    assert_eq!(
        check(property(
            "texture.has_alpha",
            Operator::Is,
            vec![json!(false)]
        )),
        Outcome::Fails
    );
    assert_eq!(
        check(property("texture.width", Operator::Gt, vec![json!(1024)])),
        Outcome::Holds
    );
    assert_eq!(
        check(property("texture.width", Operator::Le, vec![json!(2048.0)])),
        Outcome::Holds
    );
    assert_eq!(
        check(property("texture.width", Operator::Lt, vec![json!(2048)])),
        Outcome::Fails
    );
    assert_eq!(
        check(property("texture.width", Operator::Eq, vec![json!(2048)])),
        Outcome::Holds
    );
    assert_eq!(
        check(property("texture.width", Operator::Ne, vec![json!(2048)])),
        Outcome::Fails
    );
    assert_eq!(
        check(property("texture.width", Operator::Ge, vec![json!(4096)])),
        Outcome::Fails
    );
    assert_eq!(
        check(property(
            "meta.texture_type",
            Operator::In,
            vec![json!("normal_map"), json!("sprite")]
        )),
        Outcome::Holds
    );
    assert_eq!(
        check(property(
            "meta.texture_type",
            Operator::NotIn,
            vec![json!("sprite")]
        )),
        Outcome::Holds
    );
    assert_eq!(facts.asked.len(), 10);
}

#[test]
fn a_missing_meta_file_leaves_the_condition_out_and_an_unreadable_file_fails_it() {
    let mut facts = Facts {
        values: vec![
            ("meta.texture_type", PropertyValue::NoMeta),
            ("texture.has_alpha", PropertyValue::Unreadable),
        ],
        asked: Vec::new(),
    };
    let asset = file("Assets/T.png");
    let tested =
        property("meta.texture_type", Operator::In, vec![json!("sprite")]).test(&asset, &mut facts);
    assert_eq!((tested.outcome, tested.tested), (Outcome::LeftOut, None));
    let tested =
        property("texture.has_alpha", Operator::Is, vec![json!(true)]).test(&asset, &mut facts);
    assert_eq!(tested.outcome, Outcome::Fails);
    let tested =
        property("texture.width", Operator::Gt, vec![json!(1)]).test(&asset, &mut NoProperties);
    assert_eq!(tested.outcome, Outcome::Unknown);
}

#[test]
fn a_property_is_read_only_when_a_condition_uses_it() {
    let mut facts = Facts {
        values: Vec::new(),
        asked: Vec::new(),
    };
    let condition = Condition::new(Attribute::Name, Operator::StartsWith, ["T_"]);
    let compiled = condition.compile();
    for _ in 0..3 {
        compiled.test(&file("Assets/T_A.png"), &mut facts);
    }
    assert!(facts.asked.is_empty());
}
