//! The command: its modes, the files it finds, its output, and fixes that treat every language alike.

use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::process::Command;

use conga::languages::go::extract_go;
use conga::languages::javascript::extract_typescript;
use conga::languages::python::extract_python;
use conga::model::Extractor;

use crate::go::GO_CONSTRUCTOR_DISORDER;
use crate::support::{assert_in_order, conga, fix};

const GO_DISORDER: &str = "package p\n\nfunc helper() {}\n\nfunc A() {}\n";

#[test]
fn a_fix_keeps_windows_line_endings() {
    let python = concat!(
        "X = 1\ndef _h():\n    return 1  # one\nY = 2\n\nclass C:\n    def _p(self):\n        pass\n",
        "    def run(self):\n        self._p()\n\ndef run():\n    return _h()\n",
    );
    let go = format!("{GO_CONSTRUCTOR_DISORDER}\nconst Limit = 1\n\nfunc Run() {{ helper() }}\n");
    let typescript = concat!(
        "const x = 1\nfunction helper() {} // helps\nclass A {\n  #p() {}\n  run() {}\n}\n\n",
        "export function run() {\n  helper()\n}\n",
    );
    let cases: [(Extractor, &str); 3] = [
        (extract_python, python),
        (extract_go, &go),
        (extract_typescript, typescript),
    ];

    for (extract, source) in cases {
        let fixed = fix(extract, source);
        assert_ne!(fixed, source);

        assert_eq!(fix(extract, &source.replace('\n', "\r\n")), fixed.replace('\n', "\r\n"));
    }
}

#[test]
fn cli_check_diff_and_fix_modes() {
    let directory = tempfile::tempdir().unwrap();
    let target = directory.path().join("sample.go");
    fs::write(&target, GO_DISORDER).unwrap();

    let check = conga(&[], &target);
    assert_eq!(check.code, Some(1));
    assert!(check.out.contains("private helper helper precedes"));

    let diff = conga(&["--diff"], &target);
    assert_eq!(diff.code, Some(1));
    assert!(diff.out.contains("+func A() {}"));
    assert!(!diff.err.contains("passed"));
    assert_eq!(fs::read_to_string(&target).unwrap(), GO_DISORDER);

    assert_eq!(conga(&["--fix"], &target).code, Some(0));
    assert_eq!(
        fs::read_to_string(&target).unwrap(),
        "package p\n\nfunc A() {}\n\nfunc helper() {}\n"
    );
}

#[test]
fn cli_diff_applies_to_the_fixed_file() {
    let directory = tempfile::tempdir().unwrap();
    let target = directory.path().join("sample.go");
    // No newline at the end, which a patch has to mark.
    let source = GO_CONSTRUCTOR_DISORDER.trim_end();
    fs::write(&target, source).unwrap();
    let patch = directory.path().join("fix.patch");
    fs::write(&patch, conga(&["--diff"], &target).out).unwrap();

    let applied = Command::new("patch")
        .arg(&target)
        .arg(&patch)
        .output()
        .expect("patch starts");

    assert!(applied.status.success(), "{applied:?}");
    assert_eq!(fs::read_to_string(&target).unwrap(), fix(extract_go, source));
}

#[test]
fn cli_json_format() {
    let directory = tempfile::tempdir().unwrap();
    let target = directory.path().join("sample.go");
    fs::write(&target, GO_DISORDER).unwrap();

    let found: serde_json::Value = serde_json::from_str(&conga(&["--format", "json"], &target).out).unwrap();

    assert_eq!(
        found,
        serde_json::json!([{
            "path": target.to_str().unwrap(),
            "line": 3,
            "message": "private helper helper precedes 1 public definition (line 5); move it below them",
            "fixable": true,
            "reason": null,
        }])
    );
}

#[test]
fn cli_json_says_why_a_file_cannot_be_fixed() {
    let directory = tempfile::tempdir().unwrap();
    let target = directory.path().join("late.py");
    fs::write(&target, "def run():\n    pass\n\n\nimport os\n").unwrap();

    let found: serde_json::Value = serde_json::from_str(&conga(&["--format", "json"], &target).out).unwrap();

    assert_eq!(found[0]["fixable"], false);
    assert!(found[0]["reason"].as_str().unwrap().contains("violations remain"));
}

#[test]
fn cli_json_lists_a_file_that_cannot_be_fixed_and_has_no_findings() {
    let directory = tempfile::tempdir().unwrap();
    let target = directory.path().join("kinds.go");
    // Kind order is fix-only in Go, so it has no finding.
    fs::write(&target, b"package p\n\n// caf\xe9\nfunc A() {}\n\nconst Limit = 1\n").unwrap();

    let run = conga(&["--fix", "--format", "json"], &target);

    assert_eq!(run.code, Some(1));
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&run.out).unwrap(),
        serde_json::json!([{
            "path": target.to_str().unwrap(),
            "line": null,
            "message": "not auto-fixable",
            "fixable": false,
            "reason": "the file is not UTF-8",
        }])
    );
}

#[test]
fn cli_stops_on_a_path_that_does_not_exist() {
    let directory = tempfile::tempdir().unwrap();
    let present = directory.path().join("sample.go");
    fs::write(&present, GO_DISORDER).unwrap();

    let run = conga(&["--fix", present.to_str().unwrap()], &directory.path().join("missing"));

    assert_eq!(run.code, Some(2));
    assert!(run.err.contains("missing: No such file or directory"));
    assert_eq!(fs::read_to_string(&present).unwrap(), GO_DISORDER);
}

#[test]
fn cli_names_the_first_unreadable_file_and_fixes_nothing() {
    let directory = tempfile::tempdir().unwrap();
    let path = |name: &str| directory.path().join(name);
    for name in ["a.go", "b.go", "c.go", "d.go"] {
        fs::write(path(name), GO_DISORDER).unwrap();
    }
    for name in ["b.go", "c.go"] {
        fs::set_permissions(path(name), fs::Permissions::from_mode(0o000)).unwrap();
    }
    if fs::read(path("b.go")).is_ok() {
        // Root can read every file.
        writeln!(io::stderr(), "skipped: file permissions do not apply to this user").unwrap();
        return;
    }

    let run = conga(&["--fix"], directory.path());

    assert_eq!(run.code, Some(2));
    assert!(run.err.contains("b.go: Permission denied"), "{}", run.err);
    assert!(!run.err.contains("c.go"), "{}", run.err);
    for name in ["a.go", "d.go"] {
        assert_eq!(fs::read_to_string(path(name)).unwrap(), GO_DISORDER, "{name}");
    }
}

#[test]
fn cli_stops_on_a_directory_it_cannot_read() {
    let directory = tempfile::tempdir().unwrap();
    let present = directory.path().join("sample.go");
    fs::write(&present, GO_DISORDER).unwrap();
    let locked = directory.path().join("sub/locked");
    fs::create_dir_all(&locked).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let is_readable = fs::read_dir(&locked).is_ok();

    let run = conga(&["--fix"], directory.path());

    // The temporary directory can only be removed when it is readable again.
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
    if is_readable {
        // Root can read every directory.
        writeln!(io::stderr(), "skipped: file permissions do not apply to this user").unwrap();
        return;
    }
    assert_eq!(run.code, Some(2));
    assert!(run.err.contains("sub/locked: Permission denied"), "{}", run.err);
    assert_eq!(fs::read_to_string(&present).unwrap(), GO_DISORDER);
}

#[test]
fn cli_accepts_a_file_that_is_not_utf8_when_it_needs_no_fix() {
    let directory = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &[u8]| fs::write(directory.path().join(name), text).unwrap();
    write("clean.py", b"# caf\xe9\ndef run():\n    pass\n");
    write(
        "gen.go",
        b"// Code generated by caf\xe9. DO NOT EDIT.\npackage p\n\nfunc h() {}\n\nfunc A() {}\n",
    );

    assert_eq!(conga(&[], directory.path()).code, Some(0));
    assert_eq!(conga(&["--fix"], directory.path()).code, Some(0));
}

#[test]
fn cli_reports_but_does_not_fix_a_file_that_is_not_utf8() {
    let directory = tempfile::tempdir().unwrap();
    let target = directory.path().join("latin.go");
    let source = b"package p\n\n// caf\xe9\nfunc helper() {}\n\nfunc A() {}\n";
    fs::write(&target, source).unwrap();

    for options in [&[][..], &["--fix"]] {
        let run = conga(options, &target);

        assert_eq!(run.code, Some(1));
        assert!(run.out.contains("private helper helper precedes"));
        assert!(run.out.contains("not auto-fixable: the file is not UTF-8"));
    }
    assert_eq!(fs::read(&target).unwrap(), source);
}

#[test]
fn cli_uses_the_last_of_a_repeated_option() {
    let directory = tempfile::tempdir().unwrap();
    let target = directory.path().join("sample.go");
    fs::write(&target, GO_DISORDER).unwrap();

    let check = conga(&["--format", "text", "--format", "json"], &target);
    assert_eq!(check.code, Some(1));
    assert!(check.out.starts_with('['));

    assert_eq!(conga(&["--fix", "--fix"], &target).code, Some(0));
}

#[test]
fn cli_checks_every_path_it_is_given() {
    let directory = tempfile::tempdir().unwrap();
    let (first, second) = (directory.path().join("a.go"), directory.path().join("b.go"));
    fs::write(&first, GO_DISORDER).unwrap();
    fs::write(&second, GO_DISORDER).unwrap();

    let check = conga(&[first.to_str().unwrap()], &second);

    assert_in_order(&check.out, &["a.go:3:", "b.go:3:"]);
}

#[test]
fn cli_reports_many_files_in_order() {
    let directory = tempfile::tempdir().unwrap();
    let names: Vec<String> = (100..200).map(|number| format!("{number}.go")).collect();
    for (index, name) in names.iter().enumerate() {
        // The first files take the longest, so they finish out of order.
        let source = format!("{GO_DISORDER}{}", "\nfunc B() {}\n".repeat(200 - 2 * index));
        fs::write(directory.path().join(name), source).unwrap();
    }

    let check = conga(&[], directory.path());

    assert_eq!(check.out.lines().count(), names.len());
    let markers: Vec<&str> = names.iter().map(String::as_str).collect();
    assert_in_order(&check.out, &markers);
}

#[test]
fn cli_checks_deeply_nested_code() {
    let directory = tempfile::tempdir().unwrap();
    let target = directory.path().join("deep.js");
    let depth = 4000;
    fs::write(
        &target,
        format!("const {}a{} = b\n", "[".repeat(depth), "]".repeat(depth)),
    )
    .unwrap();

    assert_eq!(conga(&[], &target).code, Some(0));
}

#[test]
fn cli_walks_a_directory_in_order_without_skipped_or_linked_directories() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    for name in ["b/m.go", "b.go", ".hidden/h.go", "vendor/v.go", "b/node_modules/n.go"] {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, GO_DISORDER).unwrap();
    }
    symlink("b", root.join("linked")).unwrap();
    symlink("b.go", root.join("linked.go")).unwrap();
    symlink("missing.go", root.join("dead.go")).unwrap();

    let found: serde_json::Value = serde_json::from_str(&conga(&["--format", "json"], root).out).unwrap();

    let paths: Vec<&str> = found
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| finding["path"].as_str().unwrap())
        .collect();
    let expected = [".hidden/h.go", "b/m.go", "b.go", "linked.go"].map(|name| root.join(name).display().to_string());
    assert_eq!(paths, expected);
}
