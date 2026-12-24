//! Configuration: discovery, rule selection, overrides, globs and validation.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

use tempfile::TempDir;

use crate::support::conga;

const PRIVATE_FIRST_PY: &str = "def _helper():\n    pass\n\n\ndef run():\n    pass\n";
const PRIVATE_FIRST_GO: &str = "package p\n\nfunc helper() {}\n\nfunc A() {}\n";
const NO_VISIBILITY: &str = "[python]\nrules = [\"kind\", \"setup\"]\n";

#[test]
fn conga_toml_can_turn_off_the_visibility_rule() {
    let repo = repo(&[("conga.toml", NO_VISIBILITY), ("mod.py", PRIVATE_FIRST_PY)]);

    assert_eq!(conga(&[], &repo.path().join("mod.py")).code, Some(0));
}

#[test]
fn rules_are_per_language() {
    let repo = repo(&[("conga.toml", NO_VISIBILITY), ("main.go", PRIVATE_FIRST_GO)]);

    let check = conga(&[], &repo.path().join("main.go"));

    assert_eq!(check.code, Some(1));
    assert!(check.out.contains("private helper helper precedes"));
}

#[test]
fn pyproject_tool_section_is_discovered() {
    let pyproject = "[project]\nname = \"x\"\n\n[tool.conga.python]\nrules = [\"kind\", \"setup\"]\n";
    let repo = repo(&[("pyproject.toml", pyproject), ("mod.py", PRIVATE_FIRST_PY)]);

    assert_eq!(conga(&[], &repo.path().join("mod.py")).code, Some(0));
}

#[test]
fn pyproject_without_a_conga_section_does_not_stop_discovery() {
    let repo = repo(&[
        ("conga.toml", NO_VISIBILITY),
        ("pkg/pyproject.toml", "[project]\nname = \"pkg\"\n"),
        ("pkg/mod.py", PRIVATE_FIRST_PY),
    ]);

    assert_eq!(conga(&[], &repo.path().join("pkg/mod.py")).code, Some(0));
}

#[test]
fn nearest_config_wins() {
    let repo = repo(&[
        ("conga.toml", NO_VISIBILITY),
        ("pkg/conga.toml", ""),
        ("pkg/mod.py", PRIVATE_FIRST_PY),
    ]);

    assert_eq!(conga(&[], &repo.path().join("pkg/mod.py")).code, Some(1));
}

#[test]
fn a_linked_file_uses_the_config_nearest_to_the_file_it_leads_to() {
    let repo = repo(&[("pkg/conga.toml", NO_VISIBILITY), ("pkg/mod.py", PRIVATE_FIRST_PY)]);
    symlink("pkg/mod.py", repo.path().join("linked.py")).unwrap();

    let check = conga(&[], repo.path());

    assert_eq!(check.code, Some(0), "{}", check.out);
}

#[test]
fn discovery_stops_at_the_git_root() {
    let outer = tempfile::tempdir().unwrap();
    write(outer.path(), "conga.toml", NO_VISIBILITY);
    fs::create_dir_all(outer.path().join("repo/.git")).unwrap();
    write(outer.path(), "repo/mod.py", PRIVATE_FIRST_PY);

    assert_eq!(conga(&[], &outer.path().join("repo/mod.py")).code, Some(1));
}

#[test]
fn override_changes_rules_for_matching_paths() {
    let repo = repo(&[
        (
            "conga.toml",
            "[[override]]\npaths = [\"tests/**\"]\nrules = [\"kind\", \"setup\"]\n",
        ),
        ("tests/test_mod.py", PRIVATE_FIRST_PY),
        ("mod.py", PRIVATE_FIRST_PY),
    ]);

    assert_eq!(conga(&[], &repo.path().join("tests/test_mod.py")).code, Some(0));
    assert_eq!(conga(&[], &repo.path().join("mod.py")).code, Some(1));
}

#[test]
fn exclude_skips_matching_files() {
    let repo = repo(&[
        ("conga.toml", "exclude = [\"gen/**\"]\n"),
        ("gen/mod.py", PRIVATE_FIRST_PY),
    ]);

    assert_eq!(conga(&[], repo.path()).code, Some(0));
}

#[test]
fn globs_match_whole_paths_by_component() {
    // The results of Python's PurePath.full_match, which conga's globs follow.
    let cases = [
        ("a/b.py", "**", true),
        ("a/b.py", "a/**", true),
        ("a/.h/b.py", "a/**", true),
        (".h/b.py", "*/b.py", true),
        ("a/b.py", "*", false),
        ("a/x/b.py", "a/*/b.py", true),
        ("b.py", "**/b.py", true),
        ("a/b.py", "a/**b.py", true),
        ("a/x/b.py", "a/**b.py", false),
        ("a/b.py", "a/[!c].py", true),
        ("a/b.py", "a/[a-c].py", true),
        ("a/b.py", "a/?.py", true),
        ("a/b.py", "a/{b,c}.py", false),
        ("a/b.py", "./a/b.py", true),
        ("a/b.py", "a//b.py", true),
        ("a/b.py", "/a/**", false),
        ("a/b.py", "a/", false),
        ("a/B.py", "a/b.py", false),
        ("a/b.py", "", false),
        ("a/b.py", "a/[b.py", false),
        ("a/[b.py", "a/[b.py", true),
    ];
    for (path, glob, excluded) in cases {
        let config = format!("exclude = [\"{glob}\"]\n");
        let repo = repo(&[("conga.toml", &config), (path, PRIVATE_FIRST_PY)]);

        let code = conga(&[], &repo.path().join(path)).code;

        assert_eq!(code, Some(i32::from(!excluded)), "{path} against {glob:?}");
    }
}

#[test]
fn turning_off_kind_stops_go_kind_reordering() {
    let original = "package p\n\nfunc A() {}\n\nconst Limit = 1\n";
    let repo = repo(&[
        ("conga.toml", "[go]\nrules = [\"visibility\", \"setup\"]\n"),
        ("kinds.go", original),
    ]);
    let target = repo.path().join("kinds.go");

    assert_eq!(conga(&["--fix"], &target).code, Some(0));
    assert_eq!(fs::read_to_string(&target).unwrap(), original);
}

#[test]
fn invalid_config_is_rejected() {
    let cases = [
        ("[python]\nrules = [\"visibility\", \"nope\"]\n", "unknown rule 'nope'"),
        (
            "[python]\nrules = [\"setup\", \"setup\"]\n",
            "rule 'setup' is listed twice",
        ),
        ("colour = \"blue\"\n", "unknown key 'colour'"),
        ("[ruby]\nrules = []\n", "unknown key 'ruby'"),
        (
            "[[override]]\nrules = [\"setup\"]\n",
            "override needs a non-empty 'paths' list",
        ),
        ("[python\n", "invalid TOML"),
    ];
    for (config, error) in cases {
        let repo = repo(&[("conga.toml", config), ("mod.py", "def run():\n    pass\n")]);

        let check = conga(&[], &repo.path().join("mod.py"));

        assert_eq!(check.code, Some(2), "{config}");
        assert!(check.err.contains("conga.toml"), "{}", check.err);
        assert!(check.err.contains(error), "{}", check.err);
    }
}

/// A repository with these files.
fn repo(files: &[(&str, &str)]) -> TempDir {
    let directory = tempfile::tempdir().unwrap();
    fs::create_dir(directory.path().join(".git")).unwrap();
    for (name, text) in files {
        write(directory.path(), name, text);
    }
    directory
}

fn write(directory: &Path, name: &str, text: &str) {
    let path = directory.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}
