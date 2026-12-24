//! Check that `conga --fix` keeps a real project working.
//!
//! Copies the project to a scratch directory, runs its checks, fixes the copy, and runs the checks again. The project
//! itself is never changed: a path or symlink that leads out of the copy is refused. Exits 1 when the fix breaks a
//! check, and 2 when the project is refused or a check already fails before the fix.

use std::error::Error;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::{env, fs, io};

use clap::Parser;
use conga::git::command_in;

/// conga skips these, and package managers link out of them.
const DEPENDENCIES: [&str; 2] = ["node_modules", ".venv"];

/// Check that `conga --fix` keeps a real project working, on a scratch copy.
#[derive(Parser)]
struct Arguments {
    project: PathBuf,
    /// What to fix, relative to the project
    #[arg(default_value = ".")]
    paths: Vec<PathBuf>,
    /// A check to run; repeatable
    #[arg(long, required = true, value_name = "COMMAND")]
    run: Vec<String>,
    /// Keep the scratch copy
    #[arg(long)]
    keep: bool,
}

fn main() -> Result<ExitCode, Box<dyn Error>> {
    let arguments = Arguments::parse();
    let project = arguments.project.canonicalize()?;
    let mut scratch = tempfile::Builder::new().prefix("conga-try-").tempdir()?;
    scratch.disable_cleanup(arguments.keep);
    let copy = scratch
        .path()
        .canonicalize()?
        .join(project.file_name().ok_or("the project has no name")?);
    copy_directory(&project, &copy)?;

    let outside = leading_outside(&copy, &arguments.paths)?;
    if !outside.is_empty() {
        eprintln!(
            "refused, these are missing or lead outside the copy: {}",
            outside.join(", ")
        );
        return Ok(ExitCode::from(2));
    }
    env::set_current_dir(&copy)?;
    // conga skips untracked files that git ignores, and the copy cannot tell which files the project tracks.
    for arguments in [&["init", "--quiet"][..], &["add", "--force", "--intent-to-add", "."]] {
        if !command_in(&copy).args(arguments).status()?.success() {
            return Err(format!("git {} failed", arguments[0]).into());
        }
    }
    if arguments.keep {
        println!("copy: {}", copy.display());
    }

    if !checks_pass("before", &arguments.run)? {
        return Ok(ExitCode::from(2));
    }
    // Exit code 1 only means that some files cannot be fixed.
    if conga(&["--fix"], &arguments.paths) == ExitCode::from(2) {
        return Err("conga --fix failed".into());
    }
    let is_clean = conga(&[], &arguments.paths) == ExitCode::SUCCESS;
    println!(
        "findings left after the fix: {}",
        if is_clean { "none" } else { "some" }
    );
    let passed = checks_pass("after", &arguments.run)?;
    Ok(ExitCode::from(u8::from(!passed)))
}

/// Copy a directory with its symlinks as they are, without .git: a worktree's .git file would lead back to the real
/// repository.
fn copy_directory(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        if entry.file_name() == ".git" {
            continue;
        }
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            std::os::unix::fs::symlink(fs::read_link(source)?, target)?;
        } else if file_type.is_dir() {
            copy_directory(&source, &target)?;
        } else if file_type.is_file() {
            fs::copy(source, target)?;
        }
    }
    Ok(())
}

/// The paths to fix, and the symlinks anywhere in the copy, through which a write would leave the copy.
fn leading_outside(copy: &Path, paths: &[PathBuf]) -> io::Result<Vec<String>> {
    let mut found: Vec<PathBuf> = paths.iter().map(|path| copy.join(path)).collect();
    add_links(copy, &mut found)?;
    found.retain(|path| !path.canonicalize().is_ok_and(|resolved| resolved.starts_with(copy)));
    let shown = found.iter().map(|path| path.strip_prefix(copy).unwrap_or(path));
    Ok(shown.map(|path| path.display().to_string()).collect())
}

fn add_links(directory: &Path, links: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if DEPENDENCIES.iter().any(|name| entry.file_name() == *name) {
            continue;
        }
        if file_type.is_symlink() {
            links.push(entry.path());
        } else if file_type.is_dir() {
            add_links(&entry.path(), links)?;
        }
    }
    Ok(())
}

fn checks_pass(stage: &str, commands: &[String]) -> io::Result<bool> {
    let mut passed = true;
    for command in commands {
        let done = Command::new("bash").args(["-c", command]).output()?;
        if done.status.success() {
            println!("{stage}: {command}: passed");
        } else {
            println!("{stage}: {command}: FAILED ({})", done.status);
            println!("{}", String::from_utf8_lossy(&done.stdout));
            println!("{}", String::from_utf8_lossy(&done.stderr));
            passed = false;
        }
    }
    Ok(passed)
}

/// Run this checkout's conga in the copy, which is the current directory.
fn conga(options: &[&str], paths: &[PathBuf]) -> ExitCode {
    let options = options.iter().map(OsString::from);
    let paths = paths.iter().map(OsString::from);
    conga::cli::main(
        [OsString::from("conga")]
            .into_iter()
            .chain(options)
            .chain([OsString::from("--")])
            .chain(paths),
    )
}
