//! Find the source files to check, with the language and rules that apply to each.

use std::error::Error;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::config::ConfigResolver;
use crate::git::{Ignored, ignored_under, is_repository};
use crate::languages::{Language, language_of};
use crate::model::Rules;

const SKIPPED_PARTS: [&str; 6] = [".git", ".venv", "__pycache__", "node_modules", "pb", "vendor"];

pub struct Target {
    pub path: PathBuf,
    pub language: &'static Language,
    pub rules: Rules,
}

/// A search that hands over each file as soon as it is found, so checking can start before the search ends.
struct Search<'a> {
    configs: ConfigResolver,
    found: &'a mut dyn FnMut(Target),
}

impl Search<'_> {
    /// Search a path the user named.
    fn named(&mut self, path: &Path) -> Result<(), Box<dyn Error>> {
        let root: PathBuf = path.components().filter(|part| *part != Component::CurDir).collect();
        if root.components().any(|part| is_skipped(part.as_os_str())) {
            return Ok(());
        }
        let resolved = in_file(path, path.canonicalize())?;
        if root.is_file() {
            self.file(root, &resolved)
        } else {
            self.directory(&root, &resolved, &ignored_under(&resolved))
        }
    }

    /// Hand over a source file with the rules its nearest configuration assigns, unless that excludes it.
    fn file(&mut self, path: PathBuf, resolved: &Path) -> Result<(), Box<dyn Error>> {
        let Some(language) = language_of(&path) else {
            return Ok(());
        };
        let directory = resolved.parent().unwrap_or(Path::new("/"));
        let config = self.configs.config_for(directory)?;
        if let Some(rules) = config.rules_for(resolved, language.name) {
            (self.found)(Target { path, language, rules });
        }
        Ok(())
    }

    /// Search a directory for files that git does not ignore; symlinks to directories are not followed.
    ///
    /// `resolved` is the directory's absolute path, and `ignored` is what git ignores in its repository. Entries are
    /// taken by name, which gives the files the same order as sorting their paths.
    fn directory(&mut self, directory: &Path, resolved: &Path, ignored: &Ignored) -> Result<(), Box<dyn Error>> {
        let is_current = directory.as_os_str().is_empty();
        let listed = if is_current { Path::new(".") } else { directory };
        let entries: io::Result<Vec<fs::DirEntry>> = in_file(listed, fs::read_dir(listed))?.collect();
        let mut entries = in_file(listed, entries)?;
        entries.sort_by_cached_key(fs::DirEntry::file_name);
        for entry in entries {
            let name = entry.file_name();
            let path = directory.join(&name);
            let file_type = in_file(&path, entry.file_type())?;
            let is_candidate = if file_type.is_dir() {
                !is_skipped(&name)
            } else {
                language_of(&path).is_some()
            };
            let resolved = resolved.join(&name);
            if !is_candidate || ignored.contains(&resolved) {
                continue;
            }
            if file_type.is_dir() {
                if is_repository(&resolved) {
                    // A repository inside another one, such as a submodule, has its own rules.
                    self.directory(&path, &resolved, &ignored_under(&resolved))?;
                } else {
                    self.directory(&path, &resolved, ignored)?;
                }
            } else if file_type.is_file() {
                self.file(path, &resolved)?;
            } else if path.is_file() {
                // A symlink, whose configuration is the one nearest to the file it leads to.
                let resolved = in_file(&path, path.canonicalize())?;
                self.file(path, &resolved)?;
            }
        }
        Ok(())
    }
}

/// Hand over the source files under paths, in order; excluded files are left out.
pub fn find_targets(paths: &[PathBuf], found: &mut dyn FnMut(Target)) -> Result<(), Box<dyn Error>> {
    for path in paths {
        in_file(path, fs::metadata(path))?;
    }
    let mut search = Search {
        configs: ConfigResolver::default(),
        found,
    };
    paths.iter().try_for_each(|path| search.named(path))
}

/// Name the file an operation failed on.
pub fn in_file<T>(path: &Path, result: io::Result<T>) -> Result<T, String> {
    result.map_err(|error| format!("{}: {error}", path.display()))
}

fn is_skipped(name: &OsStr) -> bool {
    SKIPPED_PARTS.iter().any(|skipped| name == *skipped)
}
