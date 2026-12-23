"""The languages conga supports: the one place a new language is registered."""

from collections.abc import Callable
from dataclasses import dataclass

from conga.languages.go import extract_go, is_generated_go
from conga.languages.python import extract_python
from conga.model import Extractor


@dataclass(frozen=True, slots=True)
class Language:
    # Also the language's table name in the configuration file.
    name: str
    suffixes: tuple[str, ...]
    extract: Extractor
    # Whether a source is generated code, which conga skips.
    is_generated: Callable[[bytes], bool] = lambda _source: False


LANGUAGES = (
    Language("python", (".py",), extract_python),
    Language("go", (".go",), extract_go, is_generated_go),
)
BY_SUFFIX = {suffix: language for language in LANGUAGES for suffix in language.suffixes}
