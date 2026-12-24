//! Rust: item order, macro scope, impl blocks and test modules.

use std::fs;

use conga::languages::rust::extract_rust;

use crate::support::{self, assert_in_order, conga, refusal};

const DISORDER: &str = "fn helper() {}\n\npub fn run() {\n    helper();\n}\n";

#[test]
fn public_functions_move_above_private_helpers_in_call_order() {
    let source = concat!(
        "use std::fs;\n\n",
        "fn third() {}\n\nfn second() {\n    third();\n}\n\nfn first() {}\n\n",
        "pub fn run() {\n    first();\n    second();\n}\n",
    );

    assert_in_order(
        &fix(source),
        &["use std", "pub fn run", "fn first", "fn second", "fn third"],
    );
    assert_eq!(
        messages(source),
        [
            "private helper third precedes 1 public definition (line 11); move it below them",
            "2 private helpers (third, second) are out of call order; move each below its first caller",
        ]
    );
}

#[test]
fn restricted_visibility_counts_as_public_except_self() {
    let source = "pub(self) fn parse() {}\n\npub(crate) fn load() {\n    parse();\n}\n\npub(super) fn run() {}\n";

    assert_in_order(&fix(source), &["fn load", "fn run", "fn parse"]);
}

#[test]
fn types_and_impl_blocks_move_above_functions_in_source_order() {
    let source = concat!(
        "pub fn run() {}\n\n",
        "struct A;\n\nenum B {}\n\nimpl A {}\n\nimpl<T> From<T> for B {}\n\ntrait C {}\n\ntype D = A;\n",
    );

    assert_in_order(
        &fix(source),
        &[
            "struct A",
            "enum B",
            "impl A",
            "impl<T> From<T> for B",
            "trait C",
            "type D",
            "pub fn run",
        ],
    );
    assert_eq!(
        messages(source),
        ["6 types (A, B, impl A, ...) appear after top-level function run (line 1); move them above the functions"]
    );
}

#[test]
fn attributes_and_comments_move_with_their_item() {
    let source = concat!(
        "//! About this file.\n\n#![allow(dead_code)]\n\n",
        "/// Helps.\n\n#[inline] // hot\n// Plain.\nfn helper() {} // tail\n\n",
        "/** Runs. */\n#[must_use]\npub fn run() -> u8 {\n    helper();\n    1\n}\n",
    );

    assert_eq!(
        fix(source),
        concat!(
            "//! About this file.\n\n#![allow(dead_code)]\n\n",
            "/** Runs. */\n#[must_use]\npub fn run() -> u8 {\n    helper();\n    1\n}\n\n",
            "/// Helps.\n\n#[inline] // hot\n// Plain.\nfn helper() {} // tail\n",
        )
    );
}

#[test]
fn a_comment_set_apart_at_the_top_stays_there() {
    let source = format!("// License.\n\n{DISORDER}");

    assert_in_order(&fix(&source), &["// License.", "pub fn run", "fn helper"]);
}

#[test]
fn a_doc_comment_beside_an_item_belongs_to_the_next_one() {
    let source = "fn helper() {} /// Runs.\npub fn run() {}\n";

    assert!(refusal(extract_rust, source).contains("more than declaration order"));
}

#[test]
fn methods_of_an_inherent_impl_are_ordered_within_their_block() {
    let source = concat!(
        "pub struct A;\n\nimpl<T> A<T> {\n    fn second(&self) {}\n\n    const N: u8 = 1;\n\n    fn first(&self) {}\n\n",
        "    /// Runs.\n    pub fn run(&self) {\n        self.first();\n        Self::second(self);\n    }\n}\n",
    );

    assert_in_order(
        &fix(source),
        &["/// Runs.", "pub fn run", "const N", "fn first", "fn second"],
    );
    assert_eq!(
        messages(source),
        [
            "private method A.second precedes 1 public method (line 11); move it below them",
            "1 private method of A (second) is out of call order; move it below its first caller",
        ]
    );
}

#[test]
fn an_inner_doc_comment_stays_at_the_top_of_its_impl_block() {
    for gap in ["", "\n"] {
        let source = format!(
            "impl A {{\n    //! About A.\n{gap}    // Helps.\n    fn helper(&self) {{}}\n\n    pub fn run(&self) {{}}\n}}\n"
        );

        assert_in_order(&fix(&source), &["//! About A.", "pub fn run", "// Helps.", "fn helper"]);
    }
}

#[test]
fn a_private_method_named_main_is_private() {
    let source = "impl A {\n    fn main(&self) {}\n\n    pub fn run(&self) {}\n}\n";

    assert_in_order(&fix(source), &["pub fn run", "fn main"]);
}

#[test]
fn trait_impls_traits_fields_and_nested_modules_are_left_alone() {
    let source = concat!(
        // Call order would put c right below a.
        "pub trait T {\n    fn a(&self) {\n        self.c();\n    }\n\n    fn b(&self) {}\n\n    fn c(&self) {}\n}\n\n",
        "impl T for A {\n    fn a(&self) {\n        self.c();\n    }\n\n    fn b(&self) {}\n\n    fn c(&self) {}\n}\n\n",
        "mod inner {\n    fn helper() {}\n\n    pub fn run() {}\n}\n",
    );

    assert_eq!(fix(source), source);
    assert!(messages(source).is_empty());
}

#[test]
fn main_and_tests_count_as_public() {
    let main = "fn helper() {}\n\nfn main() {\n    helper();\n}\n";
    let tests = "fn helper() {}\n\n#[tokio::test]\nasync fn works() {\n    helper();\n}\n\n#[test]\nfn fails() {}\n";

    assert_in_order(&fix(main), &["fn main", "fn helper"]);
    assert_in_order(&fix(tests), &["fn works", "fn fails", "fn helper"]);
}

#[test]
fn a_file_with_nothing_public_only_gets_call_order() {
    let source = concat!(
        "struct A;\n\nimpl Drop for A {\n    fn drop(&mut self) {\n        start();\n    }\n}\n\n",
        "fn helper() {}\n\nfn start() {\n    helper();\n}\n",
    );

    assert_in_order(&fix(source), &["impl Drop for A", "fn start", "fn helper"]);
    assert_eq!(
        messages(source),
        ["1 function (helper) is out of call order; move it below its first caller"]
    );
}

#[test]
fn the_test_module_moves_to_the_end() {
    let source = concat!(
        "#[cfg(test)]\nmod tests {\n    use super::*;\n}\n\n",
        "pub fn run() {\n    helper();\n}\n\nfn helper() {}\n",
    );

    assert_in_order(&fix(source), &["pub fn run", "fn helper", "#[cfg(test)]\nmod tests"]);
    assert_eq!(
        messages(source),
        ["test module tests precedes 2 definitions (lines 6-10); move it to the end of the file"]
    );
}

#[test]
fn a_public_constant_moves_above_the_test_module() {
    let source = "#[cfg(test)]\nmod tests {}\n\npub const A: u8 = 1;\n\nfn helper() {}\n";

    assert_in_order(&fix(source), &["pub const A", "fn helper", "mod tests"]);
}

#[test]
fn other_modules_and_imports_stay_in_place_and_are_not_reported() {
    let source = "#[cfg(test)]\nmod tests;\n\npub fn run() {}\n\nmod a;\n\nuse a::b;\n\nextern crate c;\n\nmod d {}\n";

    assert_eq!(fix(source), source);
    assert!(messages(source).is_empty());
}

#[test]
fn constants_stay_unless_a_public_one_is_below_a_private_function() {
    let private = "pub fn run() {}\n\nfn helper() {}\n\nconst A: u8 = 1;\n";
    let public = "fn helper() {}\n\npub const A: u8 = 1;\n";

    assert_eq!(fix(private), private);
    assert_in_order(&fix(public), &["pub const A", "fn helper"]);
}

#[test]
fn items_stay_below_the_macros_they_use() {
    let direct =
        "macro_rules! sql { () => {}; }\n\nfn helper() {\n    sql!();\n}\n\npub fn run() {\n    helper();\n}\n";
    let above = concat!(
        "fn helper() {}\n\nmacro_rules! sql { () => {}; }\n\n",
        "pub fn run() {\n    helper();\n    vec![sql!()];\n}\n",
    );
    let through_another = concat!(
        "macro_rules! outer { () => { inner!() }; }\n\nfn helper() {}\n\nmacro_rules! inner { () => {}; }\n\n",
        "pub fn run() {\n    outer!();\n}\n",
    );

    assert_in_order(&fix(direct), &["macro_rules! sql", "pub fn run", "fn helper"]);
    assert_in_order(&fix(above), &["macro_rules! sql", "pub fn run"]);
    assert_in_order(
        &fix(through_another),
        &["macro_rules! outer", "macro_rules! inner", "pub fn run"],
    );
}

#[test]
fn every_way_to_name_a_macro_keeps_an_item_below_it() {
    let cases = [
        ("one", "call!(one);"),
        ("one", "call!(r#one);"),
        ("one", "r#one!();"),
        ("r#try", "r#try!();"),
        ("one", "vec![one /* now */ !()];"),
        ("u8", "vec![u8!()];"),
        ("default", "vec![default!()];"),
        ("one", "each!(1, 2);"),
        ("one", "#[apply(one)]\n    let x = 1;"),
    ];
    for (name, usage) in cases {
        let definition = format!("macro_rules! {name} {{ () => {{ 1 }}; }}");
        let source = format!(
            "{}{}fn helper() {{}}\n\n{definition}\n\npub fn run() {{\n    helper();\n    {usage}\n}}\n",
            "macro_rules! call { ($m:ident) => { $m!() }; }\n\n",
            "macro_rules! each { ($($x:expr),*) => { $(one!($x);)* }; }\n\n",
        );

        assert_in_order(&fix(&source), &[&definition, "pub fn run"]);
    }
}

#[test]
fn items_that_use_macros_do_not_cross_an_unknown_macro_call() {
    let barriers = [
        "make_macros!();",
        "make_macros! {}",
        "#[macro_use]\nmod macros;",
        "#[cfg_attr(all(), macro_use)]\nmod macros;",
        "mod macros {\n    #![macro_use]\n}",
    ];
    for barrier in barriers {
        let source =
            format!("fn helper() {{}}\n\n{barrier}\n\npub fn uses() {{\n    log!();\n}}\n\npub fn free() {{}}\n");

        assert_in_order(&fix(&source), &["pub fn free", barrier, "pub fn uses"]);
    }
}

#[test]
fn cfg_variants_of_a_function_move_together() {
    let source = concat!(
        "#[cfg(unix)]\nfn open() {}\n\n#[cfg(windows)]\nfn open() {}\n\nfn first() {}\n\n",
        "pub fn run() {\n    first();\n    open();\n}\n",
    );

    assert_in_order(
        &fix(source),
        &[
            "pub fn run",
            "fn first",
            "#[cfg(unix)]\nfn open",
            "#[cfg(windows)]\nfn open",
        ],
    );
}

#[test]
fn a_file_with_a_syntax_error_is_not_fixed() {
    let source = format!("{DISORDER}\nfn = 1;\n");

    assert!(refusal(extract_rust, &source).contains("syntax error"));
}

#[test]
fn cli_skips_generated_files_and_cargos_build_directory() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let write = |name: &str, text: &str| {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write("target/CACHEDIR.TAG", "");
    write("target/debug/out.rs", DISORDER);
    write("bindings.rs", &format!("// @generated\n{DISORDER}"));
    assert_eq!(conga(&[], root).code, Some(0));

    write("src/target/mod.rs", DISORDER);
    let check = conga(&[], root);
    assert_eq!(check.code, Some(1));
    assert!(check.out.contains("src/target/mod.rs:1:"));
}

#[test]
fn cli_reads_the_rust_configuration_table() {
    let directory = tempfile::tempdir().unwrap();
    fs::create_dir(directory.path().join(".git")).unwrap();
    fs::write(directory.path().join("conga.toml"), "[rust]\nrules = [\"kind\"]\n").unwrap();
    fs::write(directory.path().join("lib.rs"), DISORDER).unwrap();

    assert_eq!(conga(&[], directory.path()).code, Some(0));
}

/// The fixed source, which a second fix must leave alone.
#[track_caller]
fn fix(source: &str) -> String {
    let fixed = support::fix(extract_rust, source);
    assert_eq!(support::fix(extract_rust, &fixed), fixed);
    fixed
}

fn messages(source: &str) -> Vec<String> {
    support::messages(extract_rust, source)
}
