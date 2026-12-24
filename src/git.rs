//! Ask git which files it ignores.

use std::borrow::Cow;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use unicode_normalization::UnicodeNormalization;

/// Variables git sets for its hooks. They lead every git command to the hook's repository, whatever its directory.
const REPOSITORY_VARIABLES: [&str; 5] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_INDEX_FILE",
    "GIT_PREFIX",
];

/// Untracked files and directories that git ignores, as absolute paths. A directory stands for everything in it.
#[derive(Default)]
pub struct Ignored(HashSet<PathBuf>);

impl Ignored {
    pub fn contains(&self, path: &Path) -> bool {
        self.0.contains(comparable(path).as_ref())
    }
}

/// What git ignores under a directory; nothing when the directory is itself ignored, because then it was named on
/// purpose.
///
/// Without an answer from git nothing counts as ignored, so files are checked rather than silently skipped.
pub fn ignored_under(directory: &Path) -> Ignored {
    let Some(root) = directory.ancestors().find(|&ancestor| is_repository(ancestor)) else {
        return Ignored::default();
    };
    let below_root = directory.strip_prefix(root).unwrap_or(directory);
    ignored_below(root, below_root).unwrap_or_else(|problem| {
        eprintln!(
            "conga: {}: cannot tell which files git ignores, so all are checked: {problem}",
            root.display()
        );
        Ignored::default()
    })
}

/// Whether a directory is the top of a repository; a worktree or submodule has a `.git` file instead of a directory.
pub fn is_repository(directory: &Path) -> bool {
    directory.join(".git").exists()
}

/// A git command for the repository a directory is in, also when a git hook runs conga.
pub fn command_in(directory: &Path) -> Command {
    let mut command = Command::new("git");
    command.current_dir(directory);
    for name in REPOSITORY_VARIABLES {
        command.env_remove(name);
    }
    command
}

/// A path in the form that paths are compared in.
///
/// macOS treats an accented letter and a letter followed by its accent as the same name. Git prints the first form,
/// and a directory listing has whichever form the file was created with.
fn comparable(path: &Path) -> Cow<'_, Path> {
    match path.to_str() {
        Some(text) if cfg!(target_os = "macos") && !text.is_ascii() => {
            Cow::Owned(PathBuf::from(text.nfc().collect::<String>()))
        }
        _ => Cow::Borrowed(path),
    }
}

fn ignored_below(root: &Path, directory: &Path) -> Result<Ignored, String> {
    if directory.as_os_str().is_empty() {
        return list_ignored(root, Path::new("."));
    }
    let ignored = list_ignored(root, directory)?;
    // Git lists a directory when it ignores everything in it, even if no rule matches the directory (`out/*`). It
    // does not list one that a rule matches when a file in it is tracked.
    let mut parents = directory.ancestors().filter(|parent| !parent.as_os_str().is_empty());
    if parents.any(|parent| ignored.contains(&root.join(parent))) || matches_rule(root, directory)? {
        return Ok(Ignored::default());
    }
    Ok(ignored)
}

/// Git's list for a directory given relative to the root.
fn list_ignored(root: &Path, directory: &Path) -> Result<Ignored, String> {
    let arguments = [
        "--literal-pathspecs",
        "ls-files",
        "--others",
        "--ignored",
        "--exclude-standard",
        "--directory",
        "-z",
    ];
    let done = ask(root, &arguments, directory)?;
    if !done.status.success() {
        return Err(problem(&done));
    }
    let names = done.stdout.split(|&byte| byte == 0).filter(|name| !name.is_empty());
    let paths = names.map(|name| comparable(&root.join(OsStr::from_bytes(name))).into_owned());
    Ok(Ignored(paths.collect()))
}

/// Run git at the root, because it fails when it is asked from inside an ignored directory.
fn ask(root: &Path, arguments: &[&str], directory: &Path) -> Result<Output, String> {
    command_in(root)
        .args(arguments)
        .arg("--")
        // Without the dot, git gives a name that starts with a colon a special meaning.
        .arg(Path::new(".").join(directory))
        .output()
        .map_err(|error| format!("git did not start: {error}"))
}

fn problem(done: &Output) -> String {
    String::from_utf8_lossy(&done.stderr).trim_end().to_owned()
}

/// Whether an ignore rule matches a directory given relative to the root, or one of its parents.
fn matches_rule(root: &Path, directory: &Path) -> Result<bool, String> {
    let done = ask(root, &["check-ignore", "--no-index", "--quiet"], directory)?;
    match done.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(problem(&done)),
    }
}
