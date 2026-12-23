# Fixtures for the rules in python.yml (make lint-semgrep-test).

from dataclasses import dataclass
import typing as typing_alias
import typing_extensions

# ok: no-type-checking
from typing import Protocol

# ruleid: no-type-checking
from typing import TYPE_CHECKING

# ruleid: no-type-checking
from typing_extensions import TYPE_CHECKING as EXT_TYPE_CHECKING

# ruleid: no-dunder-all
__all__ = []
# ok: no-dunder-all
exports = ["PublicName"]

# ruleid: no-type-checking
if typing_alias.TYPE_CHECKING:
    pass

# ruleid: no-type-checking
if typing_extensions.TYPE_CHECKING:
    pass


# ruleid: no-private-import
from package.module import _private_name

# ruleid: no-private-import
from package.module import _private_name as public_name

# ruleid: no-private-import
from package.module import _another_private_name, public_name

# ok: no-private-import
from package.module import public_name

# ok: no-private-import
from package._private_module import __version__


# ok: no-manual-slots
@dataclass(slots=True)
class _RuntimeState:
    handler: object | None = None


class ManualSlots:
    # ruleid: no-manual-slots
    __slots__ = ("value",)


# ruleid: no-module-state-holder-object
_runtime_state = _RuntimeState()


# ruleid: no-module-state-setter-wrapper
def bind_handler(handler: object) -> None:
    _runtime_state.handler = handler


def build_local_state() -> _RuntimeState:
    # ok: no-module-state-holder-object
    local_state = _RuntimeState()
    return local_state


class Owner:
    def __init__(self) -> None:
        # ok: no-module-state-holder-object
        self._state = _RuntimeState()

    # ok: no-module-state-setter-wrapper
    def set_handler(self, handler: object) -> None:
        self._state.handler = handler


class UntypedForwardingProperty:
    # ruleid: no-behavior-free-wrapper
    @property
    def profile(self):
        return self.topology.profile


class TypedForwardingProperty:
    # ruleid: no-behavior-free-wrapper
    @property
    def profile(self) -> str:
        return self.topology.profile


class FunctionForwardingProperty:
    # ruleid: no-behavior-free-wrapper
    @property
    def profile(self):
        return format_profile(self)


class TypedQualifiedFunctionForwardingProperty:
    # ruleid: no-behavior-free-wrapper
    @property
    def profile(self) -> str:
        return profile_formatter.format(self)


class AllowedProperties:
    @property
    def profile(self) -> str:
        # ok: no-behavior-free-wrapper
        return self._profile

    # ruleid: no-behavior-free-wrapper
    @property
    def public_profile(self) -> str:
        return self.topology.profile

    @property
    def normalized_profile(self) -> str:
        # ok: no-behavior-free-wrapper
        return self.topology.profile.lower()

    @property
    def required_profile(self) -> str:
        if not self.topology.profile:
            raise ValueError("Profile is required")
        # ok: no-behavior-free-wrapper
        return self.topology.profile

    @property
    def validated_external_profile(self) -> str:
        if not self.topology.profile:
            raise ValueError("Profile is required")
        # ok: no-behavior-free-wrapper
        return format_profile(self)

    @property
    def transformed_external_profile(self) -> str:
        # ok: no-behavior-free-wrapper
        return format_profile(self).lower()

    @property
    def contextual_external_profile(self) -> str:
        # ok: no-behavior-free-wrapper
        return format_profile(self, strict=True)


class ConstantStringProperty:
    # ruleid: no-constant-property
    @property
    def name(self) -> str:
        return "Change Guardrails"


class ConstantClassAttribute:
    # ok: no-constant-property
    name = "Change Guardrails"


class ComputedStringProperty:
    @property
    def name(self) -> str:
        if self.strict:
            return "Strict"
        # ok: no-constant-property
        return self.title.lower()


class ConditionalStringProperty:
    # ok: no-constant-property
    @property
    def status(self) -> str:
        return "failed" if self.gate_failed else "passed"


class BehaviorFreeMethodWrappers:
    # ruleid: no-behavior-free-wrapper
    def route(self, node):
        return self.valid_route(node)

    # ruleid: no-behavior-free-wrapper
    def typed_route(self, node: object) -> object:
        return self.valid_route(node)

    # ruleid: no-behavior-free-wrapper
    @classmethod
    def class_route(cls, node):
        return cls.valid_route(node)

    # ruleid: no-behavior-free-wrapper
    @classmethod
    def typed_class_route(cls, node: object) -> object:
        return cls.valid_route(node)

    # ruleid: no-behavior-free-wrapper
    def conditional_routes(self, node: object, *, include_tools: bool = True) -> tuple[object, ...]:
        """Return valid conditional routes."""
        return self.valid_routes(node, include_tools=include_tools)

    # ruleid: no-behavior-free-wrapper
    @classmethod
    def class_conditional_routes(cls, node: object, *, include_tools: bool = True) -> tuple[object, ...]:
        """Return valid conditional routes."""
        return cls.valid_routes(node, include_tools=include_tools)

    def delegated_close(self) -> None:
        # ok: no-behavior-free-wrapper
        return self.client.close()

    def normalized_route(self, node: object) -> bool:
        # ok: no-behavior-free-wrapper
        return bool(self.valid_route(node))

    def validated_route(self, node: object) -> object:
        """Return a validated route."""
        if node is None:
            raise ValueError("Node is required")
        # ok: no-behavior-free-wrapper
        return self.valid_route(node)


class PrivatePassThrough:
    # ruleid: no-behavior-free-wrapper
    def _update(self, value):
        return self.update(value)

    # ruleid: no-behavior-free-wrapper
    async def _update_async(self, value):
        return await self.update_async(value)


# ruleid: no-behavior-free-wrapper
def _sync_wrapper():
    return _sync_impl()


# ruleid: no-behavior-free-wrapper
def _single_call_wrapper(value):
    _sync_impl(value)


# ruleid: no-behavior-free-wrapper
def public_factory():
    return _RuntimeState()


# ruleid: no-behavior-free-wrapper
def public_sync_wrapper(value):
    return _sync_impl(value)


# ruleid: no-behavior-free-wrapper
async def public_async_wrapper(value):
    return await _async_impl(value)


# ruleid: no-behavior-free-wrapper
def public_single_call_wrapper(value):
    _sync_impl(value)


# ruleid: no-behavior-free-wrapper
async def public_async_single_call_wrapper(value):
    await _async_impl(value)


# ruleid: no-behavior-free-wrapper
def public_typed_keyword_wrapper(
    value: object,
    *,
    optional: object | None = None,
) -> object:
    return _sync_impl(value, optional)


def validated_public_wrapper(value):
    if value is None:
        raise ValueError("Value is required")
    # ok: no-behavior-free-wrapper
    return _sync_impl(value)


def transformed_public_wrapper(value):
    # ok: no-behavior-free-wrapper
    return _sync_impl(str(value))


class ContractDocstrings:
    # ruleid: contract-docstring
    @abstractmethod
    def run(self):
        pass

    # ruleid: contract-docstring
    @staticmethod
    @abstractmethod
    def build():
        pass

    # ruleid: contract-docstring
    @abstractmethod
    def late_string(self):
        value = 1
        "not a docstring"

    # ok: contract-docstring
    @asynccontextmanager
    async def documented_body(self):
        """Hold the lock while the caller runs."""
        value = 1
        yield value

    # ok: contract-docstring
    @abstractmethod
    def documented(self):
        """Run the step and return its outcome."""

    # ruleid: contract-docstring
    @contextmanager
    @abstractmethod
    def _private_abstract(self):
        yield


# ruleid: contract-docstring
@command("help")
def help_command():
    pass


# ruleid: contract-docstring
@app.command()
def sync_command():
    pass


# ruleid: contract-docstring
@cli.command
def bare_command():
    pass


# ruleid: contract-docstring
@contextlib.asynccontextmanager
async def open_async_resource():
    yield


# ruleid: contract-docstring
@contextmanager
def open_resource():
    yield


# ok: contract-docstring
@contextmanager
def _open_private_resource():
    yield


# ruleid: contract-docstring
@contextmanager
def __dunder_resource__():
    yield


# ok: contract-docstring
@command("status")
def status_command():
    """Print the current status."""


# ok: contract-docstring
@tool(description="Read data", args={})
def read_data():
    pass


# ok: contract-docstring
def undecorated():
    pass


def outer():
    # ok: contract-docstring
    @contextmanager
    def nested_resource():
        yield

    return nested_resource


# ruleid: no-future-annotations
from __future__ import annotations

# ok: no-future-annotations
from __future__ import division


def bump_counter():
    # ruleid: no-global-statement
    global counter
    # ok: no-global-statement
    globals_seen = 1
    return globals_seen


# ruleid: no-typing-cast
narrowed = typing_alias.cast(int, value)
# ruleid: no-typing-cast
narrowed = cast(int, value)
# ok: no-typing-cast
narrowed = int(value)
# ok: no-typing-cast
narrowed = broadcast(value)


def read_if_present(path):
    if path.exists():
        # ruleid: lbyl-file-race
        return path.read_text()
    try:
        # ok: lbyl-file-race
        return path.read_text()
    except FileNotFoundError:
        return None


async def bounded(operation, items):
    # ruleid: asyncio-wait-for
    await asyncio.wait_for(operation(), timeout=1)
    # ok: asyncio-wait-for
    async with asyncio.timeout(1):
        await operation()
    # ruleid: asyncio-gather
    await asyncio.gather(*items)
    # ok: asyncio-gather
    async with asyncio.TaskGroup() as group:
        for item in items:
            group.create_task(item)
