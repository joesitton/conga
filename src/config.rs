//! Find and validate conga configuration, and resolve the rules that apply to each source file.

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use toml::{Table, Value};

use crate::glob;
use crate::languages::LANGUAGES;
use crate::model::{RULES, Rule, Rules};

const CONFIG_FILE: &str = "conga.toml";
const PYPROJECT_FILE: &str = "pyproject.toml";

/// A configuration file conga cannot use.
#[derive(Debug)]
pub struct ConfigError {
    path: PathBuf,
    problem: String,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "{}: {}", self.path.display(), self.problem)
    }
}

impl std::error::Error for ConfigError {}

/// Settings from one configuration file; globs are relative to its directory.
#[derive(Default)]
pub struct Config {
    root: PathBuf,
    /// Rules by language name.
    rules: HashMap<&'static str, Rules>,
    exclude: Vec<String>,
    overrides: Vec<Override>,
}

struct Override {
    paths: Vec<String>,
    rules: Rules,
}

impl Config {
    /// The rules for a file, or None when the file is excluded. The last matching override wins.
    pub fn rules_for(&self, path: &Path, language: &str) -> io::Result<Option<Rules>> {
        let path = path.canonicalize()?;
        let relative = path.strip_prefix(&self.root).unwrap_or(Path::new("")).to_string_lossy();
        let components: Vec<&str> = relative.split('/').collect();
        let matches = |globs: &[String]| globs.iter().any(|glob| glob::matches(glob, &components));
        if matches(&self.exclude) {
            return Ok(None);
        }
        let last = self.overrides.iter().rfind(|item| matches(&item.paths));
        let rules = last.map(|item| &item.rules).or_else(|| self.rules.get(language));
        Ok(Some(rules.cloned().unwrap_or_else(|| Rules::from(RULES))))
    }
}

/// Finds the nearest configuration for each file, caching per directory.
#[derive(Default)]
pub struct ConfigResolver {
    by_directory: HashMap<PathBuf, Rc<Config>>,
}

impl ConfigResolver {
    /// The configuration for the files in a directory, given as an absolute path.
    pub fn config_for(&mut self, directory: &Path) -> Result<Rc<Config>, ConfigError> {
        if let Some(config) = self.by_directory.get(directory) {
            return Ok(Rc::clone(config));
        }
        let config = Rc::new(discover(directory)?);
        self.by_directory.insert(directory.to_owned(), Rc::clone(&config));
        Ok(config)
    }
}

/// Walk up to the git root; conga.toml wins over pyproject.toml in the same directory.
fn discover(directory: &Path) -> Result<Config, ConfigError> {
    for candidate in directory.ancestors() {
        if let Some(config) = load(candidate)? {
            return Ok(config);
        }
        if candidate.join(".git").exists() {
            break;
        }
    }
    Ok(Config::default())
}

fn load(directory: &Path) -> Result<Option<Config>, ConfigError> {
    let file = ConfigFile(directory.join(CONFIG_FILE));
    if let Some(table) = file.read()? {
        return file.parse(&table).map(Some);
    }
    let file = ConfigFile(directory.join(PYPROJECT_FILE));
    let table = file.read()?.unwrap_or_default();
    let section = table.get("tool").and_then(|tool| tool.get("conga"));
    section
        .map(|section| file.parse(file.table(section, "configuration")?))
        .transpose()
}

struct ConfigFile(PathBuf);

impl ConfigFile {
    /// The parsed file, or None when there is no such file.
    fn read(&self) -> Result<Option<Table>, ConfigError> {
        match fs::read_to_string(&self.0) {
            Ok(text) => match text.parse() {
                Ok(table) => Ok(Some(table)),
                Err(error) => self.fail(format!("invalid TOML: {}", error.to_string().trim_end())),
            },
            Err(error) if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::IsADirectory) => Ok(None),
            Err(error) => self.fail(error.to_string()),
        }
    }

    fn parse(&self, table: &Table) -> Result<Config, ConfigError> {
        let mut config = Config {
            root: self.0.parent().unwrap_or(Path::new("")).to_owned(),
            ..Config::default()
        };
        for (key, value) in table {
            let language = LANGUAGES.iter().find(|language| language.name == key);
            if let Some(language) = language {
                config.rules.insert(language.name, self.language_rules(value, key)?);
            } else if !matches!(key.as_str(), "exclude" | "override") {
                return self.fail(format!("unknown key '{key}'"));
            }
        }
        if let Some(overrides) = table.get("override") {
            let overrides = self.list(overrides, "override")?;
            config.overrides = overrides
                .iter()
                .map(|item| self.parse_override(item))
                .collect::<Result<_, _>>()?;
        }
        if let Some(exclude) = table.get("exclude") {
            config.exclude = self.strings(exclude, "exclude")?;
        }
        Ok(config)
    }

    fn language_rules(&self, value: &Value, language: &str) -> Result<Rules, ConfigError> {
        let table = self.table(value, language)?;
        self.refuse_unknown_keys(table, &["rules"], &format!("[{language}]"))?;
        match table.get("rules") {
            Some(rules) => self.rules(rules, language),
            None => Ok(Rules::from(RULES)),
        }
    }

    fn parse_override(&self, item: &Value) -> Result<Override, ConfigError> {
        let table = self.table(item, "override")?;
        self.refuse_unknown_keys(table, &["paths", "rules"], "[[override]]")?;
        let paths = match table.get("paths") {
            Some(paths) => self.strings(paths, "override paths")?,
            None => Vec::new(),
        };
        if paths.is_empty() {
            return self.fail("override needs a non-empty 'paths' list");
        }
        let Some(rules) = table.get("rules") else {
            return self.fail("override needs a 'rules' list");
        };
        Ok(Override {
            paths,
            rules: self.rules(rules, "override")?,
        })
    }

    fn refuse_unknown_keys(&self, table: &Table, known: &[&str], place: &str) -> Result<(), ConfigError> {
        match table.keys().filter(|key| !known.contains(&key.as_str())).min() {
            Some(key) => self.fail(format!("unknown key '{key}' in {place}")),
            None => Ok(()),
        }
    }

    fn table<'v>(&self, value: &'v Value, place: &str) -> Result<&'v Table, ConfigError> {
        match value.as_table() {
            Some(table) => Ok(table),
            None => self.fail(format!("{place} must be a table")),
        }
    }

    fn rules(&self, value: &Value, place: &str) -> Result<Rules, ConfigError> {
        let mut rules = Rules::new();
        for name in self.strings(value, &format!("{place} rules"))? {
            let Some(rule) = RULES.into_iter().find(|rule| rule.name() == name) else {
                let known = RULES.map(Rule::name).join(", ");
                return self.fail(format!("unknown rule '{name}' in {place}; expected one of {known}"));
            };
            if !rules.insert(rule) {
                return self.fail(format!("rule '{name}' is listed twice in {place}"));
            }
        }
        Ok(rules)
    }

    fn strings(&self, value: &Value, place: &str) -> Result<Vec<String>, ConfigError> {
        let items = self.list(value, place)?.iter();
        match items.map(|item| item.as_str().map(str::to_owned)).collect() {
            Some(strings) => Ok(strings),
            None => self.fail(format!("{place} must be a list of strings")),
        }
    }

    fn list<'v>(&self, value: &'v Value, place: &str) -> Result<&'v [Value], ConfigError> {
        match value.as_array() {
            Some(list) => Ok(list),
            None => self.fail(format!("{place} must be a list")),
        }
    }

    fn fail<T>(&self, problem: impl Into<String>) -> Result<T, ConfigError> {
        Err(ConfigError {
            path: self.0.clone(),
            problem: problem.into(),
        })
    }
}
