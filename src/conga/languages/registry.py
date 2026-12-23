"""The languages conga supports: the one place a new language is registered."""

from collections.abc import Callable
from dataclasses import dataclass
from pathlib import Path

from conga.languages.go import extract_go, is_generated_go
from conga.languages.javascript import extract_javascript, extract_tsx, extract_typescript, is_bundle_or_commonjs
from conga.languages.python import extract_python
from conga.model import Extractor


@dataclass(frozen=True, slots=True)
class Language:
    # Also the language's table name in the configuration file; grammars that share rules share a name.
    name: str
    suffixes: tuple[str, ...]
    extract: Extractor
    # Whether conga leaves a file alone, such as generated code.
    is_skipped: Callable[[Path, bytes], bool] = lambda _path, _source: False


LANGUAGES = (
    Language("python", (".py",), extract_python),
    Language("go", (".go",), extract_go, is_generated_go),
    Language("javascript", (".js", ".jsx", ".mjs", ".cjs"), extract_javascript, is_bundle_or_commonjs),
    Language("javascript", (".ts", ".mts", ".cts"), extract_typescript),
    Language("javascript", (".tsx",), extract_tsx),
)
BY_SUFFIX = {suffix: language for language in LANGUAGES for suffix in language.suffixes}
