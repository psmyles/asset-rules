//! What each checker does with `check --staged --rules rules/rules.json`, end to end.
//!
//! A project repository with the fixture rules as a submodule, and a file staged for each case:
//! list the staged files, match each, read its staged content, write results, and use the cache.
//! The stand-in "check" records the bytes it read and the limit its settings gave it, so the tests
//! see which content was checked against which settings.
//!
//! | Case                                   | Where                                             |
//! | -------------------------------------- | ------------------------------------------------- |
//! | the first type whose conditions hold   | `T_Crate_N.png` is a Normal map                   |
//! | a folder condition                     | `SM_Rock` in Environment vs `SM_Crate` in Props   |
//! | a type's mode and changes              | Environment mesh: Enforce, and a higher limit     |
//! | no type: the defaults                  | `ComfyUI_00042_.png`                              |
//! | a later type that also matches         | `SM_Rock` also meets Static mesh                  |
//! | a Skip entry                           | `Assets/Plugins/T_Vendor_D.png`                   |
//! | a detached HEAD                        | `on_a_detached_head`                              |
//! | an LFS file                            | `SM_Rock.fbx` is a partially staged LFS file      |
//! | a partially staged file                | `SM_Crate.fbx`                                    |

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use asset_rules::cache::{Cache, CacheKey};
use asset_rules::git::Repo;
use asset_rules::results::{
    FileResult, Finding, Results, Severity, Status, TOO_OLD_RULE, ToolInfo,
};
use asset_rules::rules::{FileMatch, Matched, Mode, NoProperties, RulesRepo};
use common::repo::TestRepo;
use serde_json::json;

/// A file in the results: its path, type, mode, and what its check saw.
type Row = (String, Option<String>, Option<Mode>, String);

const OID: &str = "9f2b7e1c3a5d4f60718293a4b5c6d7e8f90123456789abcdef0123456789abcd";
const LFS_OBJECT: &str = "the rock's real FBX bytes";

/// The project: the fixture rules at `rules/`, a committed file, and the staged files.
struct Project {
    repo: TestRepo,
    /// Kept alive: the submodule was cloned from it.
    _rules_origin: TestRepo,
}

impl Project {
    fn new() -> Project {
        let rules_origin = TestRepo::new();
        copy_dir(&fixture_dir(), rules_origin.path());
        rules_origin.git(&["add", "."]);
        rules_origin.commit();

        let repo = TestRepo::new();
        repo.git(&[
            "submodule",
            "add",
            "-q",
            rules_origin.path().to_str().unwrap(),
            "rules",
        ]);
        repo.write("Assets/Art/T_Old_D.png", "committed before");
        repo.git(&["add", "."]);
        repo.commit();

        Project {
            repo,
            _rules_origin: rules_origin,
        }
    }

    /// Stages one file per case, as an artist would before committing.
    fn stage(&self) {
        let repo = &self.repo;
        repo.write("Assets/Art/T_Crate_N.png", "normal pixels");
        repo.write("Assets/Art/T_Crate_D.png", "diffuse pixels");
        repo.write("Assets/Art/ComfyUI_00042_.png", "generated pixels");
        repo.write("Assets/Plugins/T_Vendor_D.png", "vendor pixels");
        repo.write("Assets/Characters/SK_Hero.fbx", "hero");
        repo.write("Assets/Scenes/Main.unity", "scene");
        repo.write("Assets/Art/Props/SM_Crate.fbx", "staged crate");
        // An LFS file: the index holds a pointer, the object is where git-lfs keeps it.
        let pointer = format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{OID}\nsize {}\n",
            LFS_OBJECT.len()
        );
        repo.write("Assets/Art/Environment/SM_Rock.fbx", &pointer);
        repo.write(
            &format!(".git/lfs/objects/{}/{}/{OID}", &OID[0..2], &OID[2..4]),
            LFS_OBJECT,
        );
        repo.git(&["add", "Assets"]);
        // Both edited again after staging: the staged content is what must be checked.
        repo.write(
            "Assets/Art/Props/SM_Crate.fbx",
            "crate edited after staging",
        );
        repo.write(
            "Assets/Art/Environment/SM_Rock.fbx",
            "rock edited after staging",
        );
    }

    fn path(&self) -> &Path {
        self.repo.path()
    }
}

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/project3")
}

fn copy_dir(from: &Path, to: &Path) {
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            fs::create_dir_all(&target).unwrap();
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// One run of a checker, and how many files came from the cache.
struct Run {
    results: Results,
    cached: usize,
}

/// What `fire-cli` or `review3d-cli` does for `check --staged --rules rules/rules.json`.
fn run(dir: &Path, name: &str, version: &str) -> Run {
    let repo = Repo::discover(dir).unwrap();
    let rules = RulesRepo::load(&repo.root().join("rules/rules.json")).unwrap();
    assert_eq!(
        rules.problems(&[]),
        [],
        "the fixture rules have no problems"
    );
    let ctx = repo.context().unwrap();
    let rules_commit = Repo::discover(rules.dir()).unwrap().head().unwrap();
    let tool = ToolInfo {
        name: name.to_owned(),
        version: version.to_owned(),
    };
    let mut results = Results::new(tool.clone(), &rules, rules_commit, ctx.branch.clone());
    results.findings.extend(rules.too_old(&tool));
    let cache = Cache::open(&repo);
    let matcher = rules.matcher();
    let mut cached = 0;

    for file in repo.staged().unwrap() {
        match matcher.match_file(&ctx.asset(Path::new(&file.path)), &mut NoProperties) {
            FileMatch::Skipped { category, by } if category.checker == name => {
                results.files.push(FileResult::skipped(
                    &file.path,
                    &category.category,
                    by.describe(&rules.project),
                ));
            }
            FileMatch::Checked(matched) if matched.category.checker == name => {
                let key = CacheKey::new(&file.path, &file.blob, rules.digest(), &tool);
                if let Some(entry) = cache.get(&key) {
                    cached += 1;
                    results.files.push(entry);
                    continue;
                }
                let content = repo.content(&file).unwrap();
                let mut entry = FileResult::checked(&file.path, &matched);
                entry
                    .findings
                    .push(stand_in_check(content.path(), &matched));
                cache.put(&key, &entry).unwrap();
                results.files.push(entry);
            }
            // No category, or another checker's.
            _ => {}
        }
    }
    Run { results, cached }
}

/// Records what was read, and the `max` its settings gave.
fn stand_in_check(content: &Path, matched: &Matched<'_>) -> Finding {
    let read = fs::read_to_string(content).unwrap();
    let settings = matched.settings();
    let max = settings[0].1.params[0].1.clone();
    let mut finding = Finding::new(
        "test.read",
        Severity::Info,
        "Read",
        read.clone(),
        "So the tests see which content was checked.",
        "Nothing to do.",
    );
    finding.measured = match json!({ "content": read, "max": max }) {
        serde_json::Value::Object(map) => Some(map),
        _ => None,
    };
    finding
}

/// Each file's path, type, mode, and the content and limit its check saw, or what skipped it.
fn summary(results: &Results) -> Vec<Row> {
    results
        .files
        .iter()
        .map(|file| {
            let seen = match (file.findings.first(), &file.problem) {
                (Some(finding), _) => {
                    let measured = finding.measured.as_ref().unwrap();
                    format!(
                        "{} | {}",
                        measured["content"].as_str().unwrap(),
                        measured["max"]
                    )
                }
                (None, Some(problem)) => format!("skipped: {problem}"),
                (None, None) => String::new(),
            };
            (file.path.clone(), file.kind.clone(), file.mode, seen)
        })
        .collect()
}

fn row(path: &str, kind: Option<&str>, mode: Option<Mode>, seen: &str) -> Row {
    (
        path.to_owned(),
        kind.map(str::to_owned),
        mode,
        seen.to_owned(),
    )
}

#[test]
fn on_main() {
    let project = Project::new();
    project.stage();

    let fire = run(project.path(), "fire-cli", "0.10.0");
    assert_eq!(
        summary(&fire.results),
        [
            row(
                "Assets/Art/ComfyUI_00042_.png",
                None,
                Some(Mode::Advise),
                "generated pixels | 4096"
            ),
            row(
                "Assets/Art/T_Crate_D.png",
                Some("Base colour"),
                Some(Mode::Advise),
                "diffuse pixels | 4096"
            ),
            row(
                "Assets/Art/T_Crate_N.png",
                Some("Normal map"),
                Some(Mode::Advise),
                "normal pixels | 2048"
            ),
            row(
                "Assets/Plugins/T_Vendor_D.png",
                None,
                None,
                "skipped: Third-party"
            ),
        ]
    );
    // A file no type takes is checked against the defaults, not reported for its name.
    assert_eq!(fire.results.exit_code(), 0);

    let review = run(project.path(), "review3d-cli", "0.11.0");
    assert_eq!(
        summary(&review.results),
        [
            row(
                "Assets/Art/Environment/SM_Rock.fbx",
                Some("Environment mesh"),
                Some(Mode::Enforce),
                &format!("{LFS_OBJECT} | 100000")
            ),
            row(
                "Assets/Art/Props/SM_Crate.fbx",
                Some("Static mesh"),
                Some(Mode::Advise),
                "staged crate | 50000"
            ),
            row(
                "Assets/Characters/SK_Hero.fbx",
                Some("Skinned mesh"),
                Some(Mode::Advise),
                "hero | 50000"
            ),
        ]
    );
    assert_eq!(review.results.exit_code(), 0);
    assert!(review.results.findings.is_empty());

    // Why SM_Rock got its type, and the later type it also meets.
    let rock = &review.results.files[0];
    let tested: Vec<_> = rock.matched.iter().map(|m| m.tested.clone()).collect();
    assert_eq!(
        tested,
        [
            Some(json!("SM_Rock")),
            Some(json!("Assets/Art/Environment"))
        ]
    );
    assert_eq!(rock.also_matches, ["Static mesh"]);

    // The run records the rules repository's commit and digest, and the branch.
    let rules_head = project
        .repo
        .git(&["-C", "rules", "rev-parse", "--short", "HEAD"]);
    assert_eq!(
        review.results.rules.commit.as_deref(),
        Some(rules_head.trim())
    );
    let rules = RulesRepo::load(&project.path().join("rules/rules.json")).unwrap();
    assert_eq!(review.results.rules.digest, rules.digest());
    assert_eq!(review.results.context.branch.as_deref(), Some("main"));

    // Written and read back by whatever shows the results.
    let path = project
        .path()
        .join(".git/asset-check/results-review3d-cli.json");
    review.results.write(&path).unwrap();
    assert_eq!(Results::read(&path).unwrap(), review.results);
}

#[test]
fn a_second_run_reads_every_checked_file_from_the_cache() {
    let project = Project::new();
    project.stage();
    let first = run(project.path(), "review3d-cli", "0.11.0");
    assert_eq!(first.cached, 0);
    let second = run(project.path(), "review3d-cli", "0.11.0");
    assert_eq!(second.cached, 3);
    assert_eq!(second.results, first.results);
    // A new tool version checks everything again.
    let updated = run(project.path(), "review3d-cli", "0.11.1");
    assert_eq!(updated.cached, 0);
}

#[test]
fn on_a_detached_head() {
    let project = Project::new();
    project.repo.git(&["checkout", "-q", "--detach"]);
    project.stage();
    let review = run(project.path(), "review3d-cli", "0.11.0");
    assert_eq!(review.results.context.branch, None);
    // The branch decides nothing else.
    let kinds: Vec<Option<String>> = review
        .results
        .files
        .iter()
        .map(|file| file.kind.clone())
        .collect();
    assert_eq!(
        kinds,
        [
            Some("Environment mesh".to_owned()),
            Some("Static mesh".to_owned()),
            Some("Skinned mesh".to_owned())
        ]
    );
}

#[test]
fn only_added_and_changed_regular_files_are_checked() {
    let project = Project::new();
    project.stage();
    let staged: Vec<String> = Repo::discover(project.path())
        .unwrap()
        .staged()
        .unwrap()
        .into_iter()
        .map(|file| file.path)
        .collect();
    // Not the committed T_Old_D.png, nor the rules submodule.
    assert_eq!(
        staged,
        [
            "Assets/Art/ComfyUI_00042_.png",
            "Assets/Art/Environment/SM_Rock.fbx",
            "Assets/Art/Props/SM_Crate.fbx",
            "Assets/Art/T_Crate_D.png",
            "Assets/Art/T_Crate_N.png",
            "Assets/Characters/SK_Hero.fbx",
            "Assets/Plugins/T_Vendor_D.png",
            "Assets/Scenes/Main.unity",
        ]
    );
}

#[test]
fn a_tool_too_old_for_the_rules_says_so_once() {
    let project = Project::new();
    project.stage();
    let review = run(project.path(), "review3d-cli", "0.10.0");
    let rules: Vec<&str> = review
        .results
        .findings
        .iter()
        .map(|f| f.rule.as_str())
        .collect();
    assert_eq!(rules, [TOO_OLD_RULE]);
    assert_eq!(review.results.exit_code(), 1);
    assert!(
        review
            .results
            .files
            .iter()
            .all(|file| file.status == Status::Checked)
    );
}
