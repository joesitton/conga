//! Command line entry point: check, preview, or fix declaration order.

use std::borrow::Cow;
use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, ValueEnum};
use serde::Serialize;
use similar::TextDiff;

use crate::config::ConfigResolver;
use crate::findings::{Finding, layout_findings};
use crate::fix::fixed_source;
use crate::languages::{Language, language_of};
use crate::model::Rules;

const SKIPPED_PARTS: [&str; 6] = [".git", ".venv", "__pycache__", "node_modules", "pb", "vendor"];

/// Check, preview, or fix declaration order for Python, Go, JavaScript, TypeScript and Rust files.
#[derive(Parser)]
#[command(name = "conga", version, args_override_self = true)]
struct Arguments {
    /// Files or directories to check
    #[arg(required = true)]
    paths: Vec<PathBuf>,
    #[arg(long, value_enum, default_value_t = Format::Text)]
    format: Format,
    /// Reorder files in place
    #[arg(long, conflicts_with = "diff")]
    fix: bool,
    /// Print the fix as a diff without writing
    #[arg(long)]
    diff: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum Format {
    Text,
    Json,
}

struct Target {
    path: PathBuf,
    language: &'static Language,
    rules: Rules,
}

/// A file with findings, a fix, or a reason it cannot be fixed.
struct Report {
    path: PathBuf,
    source: String,
    findings: Vec<Finding>,
    fixed: Option<String>,
    reason: Option<String>,
}

#[derive(Serialize)]
struct JsonFinding<'a> {
    path: String,
    /// Missing when the row is about the whole file.
    line: Option<usize>,
    message: &'a str,
    fixable: bool,
    /// Why the file cannot be fixed.
    reason: Option<&'a str>,
}

/// Run the command with its arguments, which start with the program's name.
pub fn main(arguments: impl IntoIterator<Item = OsString>) -> ExitCode {
    match run(&Arguments::parse_from(arguments)) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("conga: {error}");
            ExitCode::from(2)
        }
    }
}

fn run(arguments: &Arguments) -> Result<ExitCode, Box<dyn Error>> {
    let rewriting = arguments.fix || arguments.diff;
    let mut reports = Vec::new();
    for target in targets(&arguments.paths)? {
        let report = check(target, rewriting)?;
        if !report.findings.is_empty() || report.fixed.is_some() || report.reason.is_some() {
            reports.push(report);
        }
    }
    let mut out = io::stdout().lock();
    if arguments.diff {
        print_diffs(&mut out, &reports)?;
    }
    if arguments.fix {
        write_fixes(&reports)?;
    }

    let is_clean = reports.is_empty();
    let changed = reports.iter().any(|report| report.fixed.is_some());
    reports.retain(|report| report.reason.is_some() || (!report.findings.is_empty() && !rewriting));
    if is_clean || !reports.is_empty() {
        match arguments.format {
            Format::Text => print_text(&mut out, &reports)?,
            Format::Json => print_json(&mut out, &reports)?,
        }
    }
    let failed = !reports.is_empty() || (arguments.diff && changed);
    Ok(ExitCode::from(u8::from(failed)))
}

/// Source files under paths with the rules their nearest configuration assigns; excluded files are dropped.
fn targets(paths: &[PathBuf]) -> Result<Vec<Target>, Box<dyn Error>> {
    for path in paths {
        in_file(path, fs::metadata(path))?;
    }
    let mut resolver = ConfigResolver::default();
    let mut targets = Vec::new();
    for path in paths.iter().flat_map(|path| source_files(path)) {
        let Some(language) = language_of(&path) else {
            continue;
        };
        let resolved = in_file(&path, path.canonicalize())?;
        let directory = resolved.parent().unwrap_or(Path::new("/"));
        let config = resolver.config_for(directory)?;
        if let Some(rules) = in_file(&path, config.rules_for(&path, language.name))? {
            targets.push(Target { path, language, rules });
        }
    }
    Ok(targets)
}

/// Name the file an operation failed on.
fn in_file<T>(path: &Path, result: io::Result<T>) -> Result<T, String> {
    result.map_err(|error| format!("{}: {error}", path.display()))
}

/// The path itself when it is a file, or the files under it in sorted order.
fn source_files(path: &Path) -> Vec<PathBuf> {
    let root: PathBuf = path.components().filter(|part| *part != Component::CurDir).collect();
    let mut files = Vec::new();
    if root.is_file() {
        files.push(root);
    } else {
        collect_files(&root, &mut files);
        files.sort();
    }
    files.retain(|file| {
        let skipped = |part: Component| SKIPPED_PARTS.iter().any(|name| part.as_os_str() == *name);
        language_of(file).is_some() && !file.components().any(skipped)
    });
    files
}

/// Add every file under a directory; symlinks to directories are not followed.
fn collect_files(directory: &Path, files: &mut Vec<PathBuf>) {
    let is_current = directory.as_os_str().is_empty();
    let entries = fs::read_dir(if is_current { Path::new(".") } else { directory });
    for entry in entries.into_iter().flatten().flatten() {
        let path = directory.join(entry.file_name());
        if entry.file_type().is_ok_and(|file_type| file_type.is_dir()) {
            if !SKIPPED_PARTS.iter().any(|name| entry.file_name() == *name) {
                collect_files(&path, files);
            }
        } else if path.is_file() {
            files.push(path);
        }
    }
}

/// Report findings; compute a fix when there are findings or when rewriting.
///
/// Fix-only rules (Go declaration-kind order, reported by decorder) can require a reorder without any finding here.
fn check(target: Target, rewriting: bool) -> Result<Report, String> {
    let Target { path, language, rules } = target;
    let bytes = in_file(&path, fs::read(&path))?;
    // A lossy copy is enough to check a file, but writing it back would change the file's other bytes.
    let source = String::from_utf8_lossy(&bytes);
    let is_utf8 = matches!(source, Cow::Borrowed(_));
    let mut report = Report {
        path,
        source: source.into_owned(),
        findings: Vec::new(),
        fixed: None,
        reason: None,
    };
    if (language.is_skipped)(&report.path, &report.source) {
        return Ok(report);
    }
    report.findings = layout_findings(&(language.extract)(&report.source), &rules);
    if !report.findings.is_empty() || rewriting {
        match fixed_source(&report.source, language.extract, &rules) {
            Ok(fixed) if fixed == report.source => {}
            Ok(fixed) if is_utf8 => report.fixed = Some(fixed),
            Ok(_) => report.reason = Some("the file is not UTF-8".to_owned()),
            Err(error) => report.reason = Some(error.to_string()),
        }
    }
    Ok(report)
}

fn print_diffs(out: &mut impl Write, reports: &[Report]) -> io::Result<()> {
    for report in reports {
        if let Some(fixed) = &report.fixed {
            let path = report.path.display();
            let diff = TextDiff::from_lines(&report.source, fixed);
            let (before, after) = (format!("a/{path}"), format!("b/{path}"));
            write!(out, "{}", diff.unified_diff().header(&before, &after))?;
        }
    }
    Ok(())
}

fn write_fixes(reports: &[Report]) -> Result<(), String> {
    for report in reports {
        if let Some(fixed) = &report.fixed {
            in_file(&report.path, fs::write(&report.path, fixed))?;
            eprintln!("fixed {}", report.path.display());
        }
    }
    Ok(())
}

fn print_text(out: &mut impl Write, reports: &[Report]) -> io::Result<()> {
    if reports.is_empty() {
        eprintln!("Declaration order check passed.");
        return Ok(());
    }
    for report in reports {
        let path = report.path.display();
        for finding in &report.findings {
            writeln!(out, "{path}:{}: {}", finding.line, finding.message)?;
        }
        if let Some(reason) = &report.reason {
            writeln!(out, "{path}: not auto-fixable: {reason}")?;
        }
    }
    let total: usize = reports.iter().map(|report| report.findings.len()).sum();
    let fixable = reports.iter().filter(|report| report.fixed.is_some()).count();
    let files = reports.len();
    eprintln!("{total} findings in {files} files, {fixable} files auto-fixable (--fix)");
    Ok(())
}

fn print_json(out: &mut impl Write, reports: &[Report]) -> io::Result<()> {
    let mut rows = Vec::new();
    for report in reports {
        let row = |line, message| JsonFinding {
            path: report.path.display().to_string(),
            line,
            message,
            fixable: report.fixed.is_some(),
            reason: report.reason.as_deref(),
        };
        rows.extend(
            report
                .findings
                .iter()
                .map(|found| row(Some(found.line), &found.message)),
        );
        if report.findings.is_empty() {
            rows.push(row(None, "not auto-fixable"));
        }
    }
    serde_json::to_writer_pretty(&mut *out, &rows)?;
    writeln!(out)
}
