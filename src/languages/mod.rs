//! The languages conga supports: the one place a new language is registered.

use std::path::Path;

use crate::model::Extractor;

pub mod go;
mod import_names;
pub mod javascript;
mod javascript_names;
pub mod python;
mod python_names;
pub(crate) mod syntax;

pub struct Language {
    /// Also the language's table name in the configuration file; grammars that share rules share a name.
    pub name: &'static str,
    /// File extensions, without the dot.
    pub extensions: &'static [&'static str],
    pub extract: Extractor,
    /// Whether conga leaves a file alone, such as generated code.
    pub is_skipped: fn(&Path, &str) -> bool,
}

pub static LANGUAGES: [Language; 5] = [
    Language {
        name: "python",
        extensions: &["py"],
        extract: python::extract_python,
        is_skipped: |_, _| false,
    },
    Language {
        name: "go",
        extensions: &["go"],
        extract: go::extract_go,
        is_skipped: |_, source| go::is_generated_go(source),
    },
    Language {
        name: "javascript",
        extensions: &["js", "jsx", "mjs", "cjs"],
        extract: javascript::extract_javascript,
        is_skipped: javascript::is_bundle_or_commonjs,
    },
    Language {
        name: "javascript",
        extensions: &["ts", "mts", "cts"],
        extract: javascript::extract_typescript,
        is_skipped: |_, _| false,
    },
    Language {
        name: "javascript",
        extensions: &["tsx"],
        extract: javascript::extract_tsx,
        is_skipped: |_, _| false,
    },
];

/// The language of a file, by its extension.
pub fn language_of(path: &Path) -> Option<&'static Language> {
    let extension = path.extension()?.to_str()?;
    LANGUAGES
        .iter()
        .find(|language| language.extensions.contains(&extension))
}
