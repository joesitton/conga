//! Helpers the behavior tests share.

use std::io::{self, Write};
use std::path::Path;
use std::process::Command;

use conga::findings::layout_findings;
use conga::fix::fixed_source;
use conga::model::{Extractor, RULES, Rules};

/// What one run of the command did.
pub struct Run {
    pub code: Option<i32>,
    pub out: String,
    pub err: String,
}

pub fn fix(extract: Extractor, source: &str) -> String {
    fix_with(extract, source, &Rules::from(RULES))
}

pub fn fix_with(extract: Extractor, source: &str, rules: &Rules) -> String {
    match fixed_source(source, &extract(source), extract, rules) {
        Ok(fixed) => fixed,
        Err(reason) => panic!("not fixable: {reason}"),
    }
}

/// Why a source cannot be fixed.
pub fn refusal(extract: Extractor, source: &str) -> String {
    match fixed_source(source, &extract(source), extract, &Rules::from(RULES)) {
        Ok(fixed) => panic!("fixed instead of refused:\n{fixed}"),
        Err(reason) => reason.to_string(),
    }
}

pub fn messages(extract: Extractor, source: &str) -> Vec<String> {
    messages_with(extract, source, &Rules::from(RULES))
}

pub fn messages_with(extract: Extractor, source: &str, rules: &Rules) -> Vec<String> {
    let findings = layout_findings(&extract(source), rules);
    findings.into_iter().map(|finding| finding.message).collect()
}

#[track_caller]
pub fn assert_in_order(text: &str, markers: &[&str]) {
    let positions: Vec<usize> = markers
        .iter()
        .map(|marker| text.find(marker).unwrap_or_else(|| panic!("no {marker:?} in:\n{text}")))
        .collect();
    assert!(positions.is_sorted(), "expected the order {markers:?} in:\n{text}");
}

/// Whether a program some tests need is there; those tests say so and check less without it.
pub fn is_installed(program: &str) -> bool {
    let found = Command::new(program).arg("--version").output().is_ok();
    if !found {
        // Unlike `eprintln!`, this also shows when the test passes.
        writeln!(io::stderr(), "skipped: {program} is not installed").unwrap();
    }
    found
}

/// Run the command with some options on a path.
pub fn conga(options: &[&str], path: &Path) -> Run {
    let done = Command::new(env!("CARGO_BIN_EXE_conga"))
        .args(options)
        .arg(path)
        .output()
        .expect("conga starts");
    Run {
        code: done.status.code(),
        out: String::from_utf8(done.stdout).expect("the output is UTF-8"),
        err: String::from_utf8(done.stderr).expect("the errors are UTF-8"),
    }
}
