//! Command line entry point: check, preview, or fix declaration order.

use std::borrow::Cow;
use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::iter;
use std::num::NonZero;
use std::panic::resume_unwind;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Mutex, mpsc};
use std::thread;

use clap::{Parser, ValueEnum};
use serde::Serialize;
use similar::TextDiff;

use crate::files::{Target, find_targets, in_file};
use crate::findings::{Finding, layout_findings};
use crate::fix::fixed_source;

/// The usual size of a main thread's stack. Deeply nested code needs more than the 2 MiB a thread gets by default.
const STACK_SIZE: usize = 8 * 1024 * 1024;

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

impl Report {
    /// Whether there is nothing to say about the file.
    fn is_clean(&self) -> bool {
        self.findings.is_empty() && self.fixed.is_none() && self.reason.is_none()
    }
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
    let mut reports = check_all(&arguments.paths, rewriting)?;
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

/// Check the files under paths on every core, and return the reports that are not clean. The reports, and the error
/// when there are several, follow the order of the files; an error in the search comes first.
fn check_all(paths: &[PathBuf], rewriting: bool) -> Result<Vec<Report>, Box<dyn Error>> {
    let workers = thread::available_parallelism().map_or(1, NonZero::get);
    let (sender, receiver) = mpsc::channel();
    let queue = Mutex::new(receiver);
    let next = || queue.lock().expect("taking a file does not panic").recv().ok();
    let work = || -> Vec<_> {
        iter::from_fn(next)
            .map(|(index, target)| (index, check(target, rewriting)))
            // Dropped here, because each report holds its file's source.
            .filter(|(_, report)| !report.as_ref().is_ok_and(Report::is_clean))
            .collect()
    };
    let mut checked = thread::scope(|scope| -> Result<Vec<_>, Box<dyn Error>> {
        // Owned here, so that it is dropped on every way out: the workers wait for files until then.
        let sender = sender;
        let threads = (0..workers)
            .map(|_| thread::Builder::new().stack_size(STACK_SIZE).spawn_scoped(scope, work))
            .collect::<io::Result<Vec<_>>>()?;
        let mut indices = 0_usize..;
        let searched = find_targets(paths, &mut |target| {
            let index = indices.next().expect("the range has no end");
            sender.send((index, target)).expect("the queue outlives the search");
        });
        // An idle worker holds the queue until the sender is gone.
        drop(sender);
        if searched.is_err() {
            // Only the error is reported, so the files still waiting need no check.
            let waiting = queue.lock().expect("taking a file does not panic");
            waiting.try_iter().for_each(drop);
        }
        searched?;
        let joined = threads.into_iter().map(|thread| thread.join());
        Ok(joined
            .flat_map(|results| results.unwrap_or_else(|panic| resume_unwind(panic)))
            .collect())
    })?;
    checked.sort_by_key(|&(index, _)| index);
    let reports: Result<_, String> = checked.into_iter().map(|(_, report)| report).collect();
    Ok(reports?)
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
    let layout = (language.extract)(&report.source);
    report.findings = layout_findings(&layout, &rules);
    if !report.findings.is_empty() || rewriting {
        match fixed_source(&report.source, &layout, language.extract, &rules) {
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
