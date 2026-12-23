//! The declaration-order checker and fixer, and the command's modes.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::Command;

use conga::languages::go::extract_go;
use conga::languages::javascript::extract_typescript;
use conga::languages::python::extract_python;
use conga::model::{Extractor, Rule, Rules};

use crate::support::{assert_in_order, conga, fix, fix_with, is_installed, messages, refusal};

const GO_KIND_DISORDER: &str = concat!(
    "package p\n\n",
    "func A() {}\n\n",
    "// Limit caps work.\n",
    "const Limit = 1\n\n",
    "type T struct{}\n\n",
    "func (T) Run() {}\n\n",
    "var registry = map[string]int{}\n\n",
    "func helper() {}\n",
);

const GO_CONSTRUCTOR_DISORDER: &str = concat!(
    "package p\n\n",
    "type Client struct{}\n\n",
    "func (c *Client) Get() {}\n\n",
    "func helper() {}\n\n",
    "// NewClient builds a Client.\n",
    "func NewClient() *Client { return &Client{} }\n\n",
    "func MustClient() (*Client, error) { return NewClient(), nil }\n\n",
    "func (c *Client) do() {}\n",
);

const GO_DISORDER: &str = "package p\n\nfunc helper() {}\n\nfunc A() {}\n";

#[test]
fn go_cascade_is_reported_once_with_the_move_to_make() {
    let source = "package p\n\nfunc helper() {}\n\nfunc A() {}\n\nfunc B() {}\n\nfunc C() {}\n";

    assert_eq!(
        messages(extract_go, source),
        ["private helper helper precedes 3 public definitions (lines 5-9); move it below them"]
    );
}

#[test]
fn go_type_after_function_and_after_helper_is_one_finding() {
    let found = messages(extract_go, "package p\n\nfunc helper() {}\n\ntype T struct{}\n");

    assert_eq!(found.len(), 1);
    assert!(found[0].contains("type"));
}

#[test]
fn go_fix_moves_helper_with_its_doc_comment_and_is_idempotent() {
    let source = "package p\n\n// helper does work.\nfunc helper() {}\n\n// A is public.\nfunc A() {}\n";

    let fixed = fix(extract_go, source);

    assert_eq!(
        fixed,
        "package p\n\n// A is public.\nfunc A() {}\n\n// helper does work.\nfunc helper() {}\n"
    );
    assert_eq!(fix(extract_go, &fixed), fixed);
}

#[test]
fn go_section_banner_moves_with_its_declaration() {
    let source = "package p\n\n// ---- helper ----\n\nfunc helper() {}\n\n// ---- A ----\n\nfunc A() {}\n";

    assert_in_order(
        &fix(extract_go, source),
        &["---- A ----", "func A", "---- helper ----", "func helper"],
    );
}

#[test]
fn go_declarations_move_with_the_comment_at_the_end_of_their_line() {
    let functions = "package p\n\nfunc helper() {} // helps\n\nfunc Run() { helper() } // runs\n";
    let kinds = "package p\n\nfunc A() {}\n\nvar x = 1; // note\n\ntype T struct{} /* t */ // more\n";

    assert_eq!(
        fix(extract_go, functions),
        "package p\n\nfunc Run() { helper() } // runs\n\nfunc helper() {} // helps\n"
    );
    assert_eq!(
        fix(extract_go, kinds),
        "package p\n\ntype T struct{} /* t */ // more\n\nvar x = 1; // note\n\nfunc A() {}\n"
    );
}

#[test]
fn python_setup_moves_with_the_comment_at_the_end_of_its_line() {
    let source = "def _h():\n    pass\n\n\nX = 1  # note\n\n\ndef run():\n    _h()\n";

    assert_eq!(
        fix(extract_python, source),
        "def run():\n    _h()\n\n\ndef _h():\n    pass\n\n\nX = 1  # note\n"
    );
}

#[test]
fn python_statements_that_share_a_line_move_together() {
    let source = "def _h():\n    pass\n\n\nX = 1; Y = 2;  # note\n\n\ndef run():\n    _h()\n";

    assert_eq!(
        fix(extract_python, source),
        "def run():\n    _h()\n\n\ndef _h():\n    pass\n\n\nX = 1; Y = 2;  # note\n"
    );
}

#[test]
fn python_statements_that_share_a_line_can_get_a_new_neighbor() {
    let source = concat!(
        "def _a():\n    pass\n\n\nX = 1; Y = 2\n\n\ndef _b():\n    pass\n\n\n",
        "def run():\n    _b()\n    _a()\n",
    );

    assert_eq!(
        fix(extract_python, source),
        concat!(
            "def run():\n    _b()\n    _a()\n\n\ndef _b():\n    pass\n\n\n",
            "def _a():\n    pass\n\n\nX = 1; Y = 2\n",
        )
    );
}

#[test]
fn python_comment_below_a_trailing_backslash_belongs_to_the_next_definition() {
    let source = "def _h():\n    pass\n\n\nX = 1 \\\n# about run\ndef run():\n    _h()\n";

    assert_eq!(
        fix(extract_python, source),
        "# about run\ndef run():\n    _h()\n\n\ndef _h():\n    pass\n\n\nX = 1 \\\n\n"
    );
}

#[test]
fn a_trailing_backslash_after_a_python_import_is_not_code() {
    assert!(messages(extract_python, "import os \\\n\nimport sys\n").is_empty());
}

#[test]
fn a_move_that_would_leave_invalid_python_is_refused() {
    // Without a final newline, a trailing backslash is only valid above another line.
    let source = "def _h():\n    pass\n\n\nX = 1 \\\n# about run\ndef run():\n    _h()";

    assert!(refusal(extract_python, source).contains("syntax error"));
}

#[test]
fn python_class_statements_that_share_a_line_stay_in_place() {
    let source = "class C:\n    x = 1; y = 2;\n\n    def _h(self): pass;\n\n    def run(self): pass;\n";

    assert_eq!(
        fix(extract_python, source),
        "class C:\n    x = 1; y = 2;\n\n    def run(self): pass;\n\n    def _h(self): pass;\n"
    );
}

#[test]
fn python_imports_that_share_a_line_are_not_a_finding() {
    assert!(messages(extract_python, "import os; import sys\n").is_empty());
}

#[test]
fn go_init_must_come_last_and_private_helpers_precede_it() {
    let source = "package p\n\nfunc init() {}\n\nfunc A() {}\n\nfunc helper() {}\n";

    assert_in_order(&fix(extract_go, source), &["func A", "func helper", "func init"]);
}

#[test]
fn go_methods_are_ordered_per_receiver() {
    let source = "package p\n\ntype T struct{}\n\nfunc (T) helper() {}\n\nfunc (T) Run() {}\n";

    assert_in_order(&fix(extract_go, source), &["Run", "helper"]);
}

#[test]
fn go_fix_orders_declaration_kinds_and_keeps_function_order() {
    let fixed = fix(extract_go, GO_KIND_DISORDER);

    assert_in_order(
        &fixed,
        &[
            "type T",
            "// Limit",
            "const Limit",
            "var registry",
            "func A",
            "func (T) Run",
            "func helper",
        ],
    );
    assert_eq!(fix(extract_go, &fixed), fixed);
}

#[test]
fn go_kind_order_is_fix_only_and_not_reported() {
    let directory = tempfile::tempdir().unwrap();
    let target = directory.path().join("kinds.go");
    fs::write(&target, "package p\n\nfunc A() {}\n\nconst Limit = 1\n").unwrap();

    assert_eq!(conga(&[], &target).code, Some(0));

    assert_eq!(conga(&["--fix"], &target).code, Some(0));
    assert_eq!(
        fs::read_to_string(&target).unwrap(),
        "package p\n\nconst Limit = 1\n\nfunc A() {}\n"
    );
}

#[test]
fn go_fix_output_satisfies_decorder() {
    let config = concat!(
        "version: \"2\"\nlinters:\n  default: none\n  enable: [decorder]\n  settings:\n    decorder:\n",
        "      dec-order: [type, const, var, func]\n      disable-dec-order-check: false\n",
        "      disable-init-func-first-check: true\n      disable-dec-num-check: true\n",
    );

    assert_golangci_lint_accepts(&fix(extract_go, GO_KIND_DISORDER), config);
}

#[test]
fn go_fix_moves_constructors_above_their_type_methods() {
    let fixed = fix(extract_go, GO_CONSTRUCTOR_DISORDER);

    assert_eq!(
        fixed,
        concat!(
            "package p\n\n",
            "type Client struct{}\n\n",
            "// NewClient builds a Client.\n",
            "func NewClient() *Client { return &Client{} }\n\n",
            "func MustClient() (*Client, error) { return NewClient(), nil }\n\n",
            "func (c *Client) Get() {}\n\n",
            "func helper() {}\n\n",
            "func (c *Client) do() {}\n",
        )
    );
    assert_eq!(fix(extract_go, &fixed), fixed);
}

#[test]
fn go_constructor_order_is_fix_only_and_can_be_turned_off() {
    let source = "package p\n\ntype T struct{}\n\nfunc (t T) M() {}\n\nfunc NewT() T { return T{} }\n";
    let rules = Rules::from([Rule::Kind, Rule::Visibility, Rule::Setup]);

    assert!(messages(extract_go, source).is_empty());
    assert_eq!(fix_with(extract_go, source, &rules), source);
}

#[test]
fn go_fix_output_satisfies_funcorder() {
    let config = concat!(
        "version: \"2\"\nlinters:\n  default: none\n  enable: [funcorder, decorder]\n  settings:\n",
        "    funcorder:\n      constructor: true\n      struct-method: true\n",
        "    decorder:\n      dec-order: [type, const, var, func]\n      disable-dec-order-check: false\n",
        "      disable-init-func-first-check: true\n      disable-dec-num-check: true\n",
    );

    assert_golangci_lint_accepts(&fix(extract_go, GO_CONSTRUCTOR_DISORDER), config);
}

#[test]
fn clean_go_file_has_no_findings() {
    let source = "package p\n\ntype T struct{}\n\nfunc A() {}\n\nfunc helper() {}\n";

    assert!(messages(extract_go, source).is_empty());
}

#[test]
fn python_class_after_function_is_reported() {
    let source = "def run():\n    pass\n\n\nclass C:\n    pass\n";

    assert_eq!(messages(extract_python, source).len(), 1);
}

#[test]
fn python_public_method_after_private_is_fixed_inside_the_class() {
    let source = "class C:\n    def _h(self):\n        pass\n\n    def run(self):\n        pass\n";

    assert_eq!(
        fix(extract_python, source),
        "class C:\n    def run(self):\n        pass\n\n    def _h(self):\n        pass\n"
    );
}

#[test]
fn python_late_setup_after_private_helper_is_a_finding() {
    let source = "def _h():\n    pass\n\n\nX = 1\n\n\ndef run():\n    pass\n";

    assert_eq!(
        messages(extract_python, source),
        ["private helper _h precedes 1 public definition (line 8); move it below them"]
    );
}

#[test]
fn python_module_docstring_and_early_setup_are_not_findings() {
    let source = concat!(
        "\"\"\"Doc.\"\"\"\n\nimport os\n\nX = os.sep\n\n\n",
        "def run():\n    pass\n\n\ndef _h():\n    pass\n",
    );

    assert!(messages(extract_python, source).is_empty());
}

#[test]
fn python_import_below_code_is_reported_and_not_fixable() {
    let source = "def run():\n    pass\n\n\nimport os\n";

    assert_eq!(
        messages(extract_python, source),
        ["import appears after module code at line 1; move it up"]
    );
    refusal(extract_python, source);
}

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
fn cli_skips_generated_go_files() {
    let directory = tempfile::tempdir().unwrap();
    let source = "// Code generated by x. DO NOT EDIT.\npackage p\n\nfunc h() {}\n\nfunc A() {}\n";
    fs::write(directory.path().join("gen.go"), source).unwrap();

    assert_eq!(conga(&[], directory.path()).code, Some(0));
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

#[track_caller]
fn assert_golangci_lint_accepts(source: &str, config: &str) {
    if !is_installed("golangci-lint") {
        return;
    }
    let directory = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| fs::write(Path::join(directory.path(), name), text).unwrap();
    write("go.mod", "module example.com/p\n\ngo 1.24\n");
    write("p.go", source);
    write(".golangci.yml", config);

    let done = Command::new("golangci-lint")
        // Tests run at the same time, and golangci-lint allows one run by default.
        .args(["run", "--allow-parallel-runners", "./..."])
        .current_dir(directory.path())
        .output()
        .unwrap();

    assert!(done.status.success(), "{done:?}");
}
