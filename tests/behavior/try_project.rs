//! examples/try_project.rs reports what a fix breaks and never changes the project.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::{Command, Output};

const DISORDER: &str = "def _helper():\n    return 1\n\n\ndef run():\n    return _helper()\n";

#[test]
fn exit_code_says_whether_the_fix_broke_a_check() {
    let cases = [
        ("python3 -c 'import mod; assert mod.run() == 1'", 0),
        // Passes only while the helper comes first, so the fix breaks it.
        ("head -1 mod.py | grep -q _helper", 1),
        ("false", 2),
    ];
    for (check, code) in cases {
        let project = tempfile::tempdir().unwrap();
        fs::write(project.path().join("mod.py"), DISORDER).unwrap();

        let done = try_project(project.path(), check, &[]);

        assert_eq!(done.status.code(), Some(code), "{done:?}");
        assert_eq!(fs::read_to_string(project.path().join("mod.py")).unwrap(), DISORDER);
        assert_eq!(fs::read_dir(project.path()).unwrap().count(), 1);
    }
}

#[test]
fn files_that_an_ignore_rule_matches_are_fixed_too() {
    // The copy cannot tell which of them the project tracks.
    let project = tempfile::tempdir().unwrap();
    fs::write(project.path().join(".gitignore"), "build/\n").unwrap();
    fs::create_dir(project.path().join("build")).unwrap();
    fs::write(project.path().join("build/mod.py"), DISORDER).unwrap();

    let done = try_project(project.path(), "head -1 build/mod.py | grep -q _helper", &[]);

    assert_eq!(done.status.code(), Some(1), "{done:?}");
}

#[test]
fn a_path_or_link_out_of_the_copy_is_refused() {
    let directory = tempfile::tempdir().unwrap();
    let project = directory.path().join("project");
    fs::create_dir(&project).unwrap();
    let module = project.join("mod.py");
    fs::write(&module, DISORDER).unwrap();
    let assert_refused = |path: &str| {
        let done = try_project(&project, "true", &[path]);

        assert_eq!(done.status.code(), Some(2), "{done:?}");
        assert!(String::from_utf8_lossy(&done.stderr).contains("outside the copy"));
        assert_eq!(fs::read_to_string(&module).unwrap(), DISORDER);
    };

    assert_refused(module.to_str().unwrap());
    assert_refused("../elsewhere");
    symlink(&module, project.join("linked.py")).unwrap();
    assert_refused("mod.py");
}

#[test]
fn a_link_within_the_project_is_followed_in_the_copy() {
    let project = tempfile::tempdir().unwrap();
    fs::write(project.path().join("mod.py"), DISORDER).unwrap();
    symlink("mod.py", project.path().join("linked.py")).unwrap();

    let done = try_project(project.path(), "true", &[]);

    assert_eq!(done.status.code(), Some(0), "{done:?}");
    assert_eq!(fs::read_to_string(project.path().join("mod.py")).unwrap(), DISORDER);
}

fn try_project(project: &Path, check: &str, paths: &[&str]) -> Output {
    Command::new(env!("CARGO"))
        .args(["run", "--quiet", "--example", "try_project", "--"])
        .args(["--run", check])
        .arg("--")
        .arg(project)
        .args(paths)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap()
}
