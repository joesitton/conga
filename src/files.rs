//! Find the source files to check, with the language and rules that apply to each.

use std::error::Error;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::config::ConfigResolver;
use crate::languages::{Language, language_of};
use crate::model::Rules;

const SKIPPED_PARTS: [&str; 6] = [".git", ".venv", "__pycache__", "node_modules", "pb", "vendor"];

pub struct Target {
    pub path: PathBuf,
    pub language: &'static Language,
    pub rules: Rules,
}

/// Source files under paths with the rules their nearest configuration assigns; excluded files are dropped.
pub fn targets(paths: &[PathBuf]) -> Result<Vec<Target>, Box<dyn Error>> {
    for path in paths {
        in_file(path, fs::metadata(path))?;
    }
    let mut files = Vec::new();
    for path in paths {
        files.extend(source_files(path)?);
    }
    let mut resolver = ConfigResolver::default();
    let mut targets = Vec::new();
    for path in files {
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
pub fn in_file<T>(path: &Path, result: io::Result<T>) -> Result<T, String> {
    result.map_err(|error| format!("{}: {error}", path.display()))
}

/// The path itself when it is a file, or the files under it in sorted order.
fn source_files(path: &Path) -> Result<Vec<PathBuf>, String> {
    let root: PathBuf = path.components().filter(|part| *part != Component::CurDir).collect();
    let mut files = Vec::new();
    if root.is_file() {
        files.push(root);
    } else {
        collect_files(&root, &mut files)?;
        files.sort();
    }
    files.retain(|file| {
        let skipped = |part: Component| SKIPPED_PARTS.iter().any(|name| part.as_os_str() == *name);
        language_of(file).is_some() && !file.components().any(skipped)
    });
    Ok(files)
}

/// Add every file under a directory; symlinks to directories are not followed.
fn collect_files(directory: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    let is_current = directory.as_os_str().is_empty();
    let listed = if is_current { Path::new(".") } else { directory };
    for entry in in_file(listed, fs::read_dir(listed))? {
        let entry = in_file(listed, entry)?;
        let path = directory.join(entry.file_name());
        if in_file(&path, entry.file_type())?.is_dir() {
            if !SKIPPED_PARTS.iter().any(|name| entry.file_name() == *name) {
                collect_files(&path, files)?;
            }
        } else if path.is_file() {
            files.push(path);
        }
    }
    Ok(())
}
