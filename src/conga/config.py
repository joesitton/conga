"""Find and validate conga configuration, and resolve the rules that apply to each source file."""

from collections.abc import Mapping
from dataclasses import dataclass
from pathlib import Path, PurePosixPath
import tomllib

from conga.languages.registry import LANGUAGES
from conga.model import RULES, Rule

CONFIG_FILE = "conga.toml"
PYPROJECT_FILE = "pyproject.toml"

_LANGUAGE_NAMES = frozenset(language.name for language in LANGUAGES)
_TOP_KEYS = _LANGUAGE_NAMES | {"exclude", "override"}


class ConfigError(Exception):
    """Raised for a configuration file conga cannot use; the message names the file."""


@dataclass(frozen=True, slots=True)
class _Override:
    paths: tuple[str, ...]
    rules: frozenset[Rule]


@dataclass(frozen=True, slots=True)
class Config:
    """Settings from one configuration file; globs are relative to its directory."""

    root: Path
    rules: Mapping[str, frozenset[Rule]]
    exclude: tuple[str, ...] = ()
    overrides: tuple[_Override, ...] = ()

    def rules_for(self, path: Path, language: str) -> frozenset[Rule] | None:
        """The rules for a file, or None when the file is excluded. The last matching override wins."""
        relative = _relative(path, self.root)
        if relative is not None and any(relative.full_match(glob) for glob in self.exclude):
            return None
        rules = self.rules.get(language, RULES)
        for override in self.overrides:
            if relative is not None and any(relative.full_match(glob) for glob in override.paths):
                rules = override.rules
        return rules


DEFAULT = Config(root=Path(), rules={})


class ConfigResolver:
    """Find the nearest configuration for each file, caching per directory."""

    def __init__(self) -> None:
        self._by_directory: dict[Path, Config] = {}

    def config_for(self, path: Path) -> Config:
        directory = path.resolve().parent
        if directory not in self._by_directory:
            self._by_directory[directory] = self._discover(directory)
        return self._by_directory[directory]

    def _discover(self, directory: Path) -> Config:
        """Walk up to the git root; conga.toml wins over pyproject.toml in the same directory."""
        for candidate in (directory, *directory.parents):
            config = _load(candidate)
            if config is not None:
                return config
            if (candidate / ".git").exists():
                break
        return DEFAULT


def _relative(path: Path, root: Path) -> PurePosixPath | None:
    try:
        return PurePosixPath(path.resolve().relative_to(root.resolve()).as_posix())
    except ValueError:
        return None


def _load(directory: Path) -> Config | None:
    config_file = directory / CONFIG_FILE
    data = _read(config_file)
    if data is not None:
        return _parse(config_file, data)
    pyproject = directory / PYPROJECT_FILE
    tool = (_read(pyproject) or {}).get("tool", {})
    section = tool.get("conga") if isinstance(tool, dict) else None
    return _parse(pyproject, section) if section is not None else None


def _read(path: Path) -> dict[str, object] | None:
    """The parsed file, or None when there is no such file."""
    try:
        return tomllib.loads(path.read_text())
    except FileNotFoundError, IsADirectoryError:
        return None
    except tomllib.TOMLDecodeError as error:
        raise ConfigError(f"{path}: invalid TOML: {error}") from error


def _parse(path: Path, data: object) -> Config:
    table = _table(path, data, "configuration")
    for key in table:
        if key not in _TOP_KEYS:
            raise ConfigError(f"{path}: unknown key '{key}'")
    rules = {
        language: _rules(path, _table(path, table[language], language).get("rules", sorted(RULES)), language)
        for language in _LANGUAGE_NAMES
        if language in table
    }
    for language in rules:
        extra = set(_table(path, table[language], language)) - {"rules"}
        if extra:
            raise ConfigError(f"{path}: unknown key '{min(extra)}' in [{language}]")
    overrides = tuple(_override(path, item) for item in _list(path, table.get("override", []), "override"))
    exclude = tuple(_strings(path, table.get("exclude", []), "exclude"))
    return Config(root=path.parent, rules=rules, exclude=exclude, overrides=overrides)


def _table(path: Path, data: object, where: str) -> dict[str, object]:
    if not isinstance(data, dict):
        raise ConfigError(f"{path}: {where} must be a table")
    return data


def _rules(path: Path, data: object, where: str) -> frozenset[Rule]:
    names = _strings(path, data, f"{where} rules")
    for index, name in enumerate(names):
        if name not in RULES:
            raise ConfigError(f"{path}: unknown rule '{name}' in {where}; expected one of {', '.join(sorted(RULES))}")
        if name in names[:index]:
            raise ConfigError(f"{path}: rule '{name}' is listed twice in {where}")
    return frozenset(name for name in RULES if name in names)


def _strings(path: Path, data: object, where: str) -> list[str]:
    items = _list(path, data, where)
    if not all(isinstance(item, str) for item in items):
        raise ConfigError(f"{path}: {where} must be a list of strings")
    return [item for item in items if isinstance(item, str)]


def _list(path: Path, data: object, where: str) -> list[object]:
    if not isinstance(data, list):
        raise ConfigError(f"{path}: {where} must be a list")
    return data


def _override(path: Path, data: object) -> _Override:
    table = _table(path, data, "override")
    extra = set(table) - {"paths", "rules"}
    if extra:
        raise ConfigError(f"{path}: unknown key '{min(extra)}' in [[override]]")
    paths = _strings(path, table.get("paths", []), "override paths")
    if not paths:
        raise ConfigError(f"{path}: override needs a non-empty 'paths' list")
    if "rules" not in table:
        raise ConfigError(f"{path}: override needs a 'rules' list")
    return _Override(tuple(paths), _rules(path, table["rules"], "override"))
