//! Go: declaration kinds, constructors, receivers and `init`.

use std::fs;
use std::path::Path;
use std::process::Command;

use conga::languages::go::extract_go;
use conga::model::{Rule, Rules};

use crate::support::{assert_in_order, conga, fix, fix_with, is_installed, messages};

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

pub const GO_CONSTRUCTOR_DISORDER: &str = concat!(
    "package p\n\n",
    "type Client struct{}\n\n",
    "func (c *Client) Get() {}\n\n",
    "func helper() {}\n\n",
    "// NewClient builds a Client.\n",
    "func NewClient() *Client { return &Client{} }\n\n",
    "func MustClient() (*Client, error) { return NewClient(), nil }\n\n",
    "func (c *Client) do() {}\n",
);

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
fn go_init_must_come_last_and_private_helpers_precede_it() {
    let source = "package p\n\nfunc init() {}\n\nfunc A() {}\n\nfunc helper() {}\n";

    assert_in_order(&fix(extract_go, source), &["func A", "func helper", "func init"]);
}

#[test]
fn go_inits_and_vars_keep_their_relative_order() {
    let source = concat!(
        "package p\n\n",
        "func init() { a() }\n\n",
        "var second = b()\n\n",
        "func init() { c() }\n\n",
        "var first = d()\n\n",
        "func A() {}\n",
    );

    let fixed = fix(extract_go, source);

    assert_in_order(&fixed, &["var second", "var first"]);
    assert_in_order(&fixed, &["init() { a() }", "init() { c() }"]);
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
fn go_constructors_match_funcorder() {
    let constructors = [
        concat!(
            "package p\n\ntype Kind string\n\nfunc (k Kind) M() string { return string(k) }\n\n",
            "func NewKind() Kind { return \"\" }\n",
        ),
        concat!(
            "package p\n\ntype T struct{}\n\nfunc (t *T) M() {}\n\n",
            "func NewT() (*T, int, error) { return nil, 0, nil }\n",
        ),
    ];
    let others = [
        // Generic type.
        "package p\n\ntype T[K any] struct{}\n\nfunc (t *T[K]) M() {}\n\nfunc NewT[K any]() *T[K] { return nil }\n",
        // Bare New.
        "package p\n\ntype T struct{}\n\nfunc (t *T) M() {}\n\nfunc New() *T { return nil }\n",
    ];

    for source in constructors {
        assert_in_order(&fix(extract_go, source), &["func New", ") M("]);
    }
    for source in others {
        assert_eq!(fix(extract_go, source), source);
    }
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
fn cli_skips_generated_go_files() {
    let directory = tempfile::tempdir().unwrap();
    let source = "// Code generated by x. DO NOT EDIT.\npackage p\n\nfunc h() {}\n\nfunc A() {}\n";
    fs::write(directory.path().join("gen.go"), source).unwrap();

    assert_eq!(conga(&[], directory.path()).code, Some(0));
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
