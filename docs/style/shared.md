<!-- Managed by stan. Change stan.toml instead. -->

# Every language

## cognitive-complexity

**Keep functions simple enough to follow**

Core rule, checked by clippy.

Cognitive complexity counts branches and loops, and counts them more the deeper
they are nested. Above 15, move a part with a clear purpose to its own function.
In Rust, Clippy counts a nested branch like any other.

Bad:

```rust
//! Price parcels.

/// Add up the postage of parcels, without those that are too heavy.
pub fn postage(bags: &[Vec<u32>], limit: u32) -> u32 {
    let mut total = 0;
    for bag in bags {
        if bag.is_empty() {
            continue;
        }
        for &grams in bag {
            if grams > limit {
                continue;
            }
            if grams > 10_000 {
                total += 24;
            } else if grams > 5_000 {
                total += 18;
            } else if grams > 3_000 {
                total += 14;
            } else if grams > 2_000 {
                total += 11;
            } else if grams > 1_000 {
                total += 8;
            } else if grams > 750 {
                total += 7;
            } else if grams > 500 {
                total += 6;
            } else if grams > 250 {
                total += 4;
            } else if grams > 100 {
                total += 3;
            } else if grams > 50 {
                total += 2;
            } else if grams > 20 {
                total += 1;
            }
        }
    }
    total
}
```

Good:

```rust
//! Price parcels.

/// Each price, after the weight above which it counts.
const PRICES: [(u32, u32); 11] = [
    (10_000, 24),
    (5_000, 18),
    (3_000, 14),
    (2_000, 11),
    (1_000, 8),
    (750, 7),
    (500, 6),
    (250, 4),
    (100, 3),
    (50, 2),
    (20, 1),
];

/// Add up the postage of parcels, without those that are too heavy.
pub fn postage(bags: &[Vec<u32>], limit: u32) -> u32 {
    let parcels = bags.iter().flatten().filter(|&&grams| grams <= limit);
    parcels.map(|&grams| price(grams)).sum()
}

fn price(grams: u32) -> u32 {
    let found = PRICES.iter().find(|&&(above, _)| grams > above);
    found.map_or(0, |&(_, price)| price)
}
```

## conventional-commits

**Start a commit message with its type**

Core rule, checked by committed.

The type says what a change means for someone who uses the code, and tools read
it to write a changelog. Write the subject in lowercase, as an order: "add", not
"added". Keep it within 72 characters, with the type, because GitHub cuts off
the rest. A pull request's title follows the same form, because a squash merge
turns it into the commit.

Bad:

```text
Added notes
```

```text
feature: add notes
```

```text
feat: add notes.
```

```text
feat: add notes, sort them by date, and show the newest one first in the list of the day
```

Good:

```text
feat: add notes
```

```text
fix(list): show the newest note first
```

```text
feat!: drop notes without a date
```

## declaration-order

**Put public code first, and helpers below their callers**

Core rule, checked by conga.

A file then reads from top to bottom: what it offers comes first, and how it
works follows in the order you need it. `mise run format` moves the code.

Bad:

```rust
//! Greet people.

fn polite(name: &str) -> String {
    format!("dear {name}")
}

/// Return a greeting.
pub fn greet(name: &str) -> String {
    format!("Hello, {}", polite(name))
}
```

Good:

```rust
//! Greet people.

/// Return a greeting.
pub fn greet(name: &str) -> String {
    format!("Hello, {}", polite(name))
}

fn polite(name: &str) -> String {
    format!("dear {name}")
}
```

## file-purpose

**Start each file with what it is for**

Core rule, checked by ast-grep.

One line at the top tells a reader whether this is the right file.
When the line is hard to write, the file probably does too much.
Tests don't need one, because their name already says what they test.
In Go, one file of a package opens with `// Package name …`. In the others, an
empty line after the comment keeps it out of the package's documentation.
In Rust, a line that starts with `//!` is about the file.

Bad:

```rust
/// Return the first letter of each part of a name.
pub fn initials(name: &str) -> String {
    name.split(' ').filter_map(|part| part.chars().next()).collect()
}
```

Good:

```rust
//! Shorten names for places with little room.

/// Return the first letter of each part of a name.
pub fn initials(name: &str) -> String {
    name.split(' ').filter_map(|part| part.chars().next()).collect()
}
```

## folder-holds-one-kind

**Keep one kind of thing in a folder**

Guideline, checked by a reviewer.

A folder's name tells a reader what is in it, and what isn't. One file of
another kind makes every other name less certain.

A reviewer asks: Does every file in a folder match what the folder's name says it holds?

Bad:

```text
languages/
  go.py
  python.py
  walk_files.py
```

Good:

```text
files.py
languages/
  go.py
  python.py
```

## guard-clauses

**Leave early instead of nesting**

Guideline, checked by a reviewer.

Handle the special cases first and return. The main path then stays at the left,
and a reader doesn't have to remember the conditions around it.

A reviewer asks: Do functions handle the special cases first and return, instead of nesting the main path?

Bad:

```python
"""Shorten notes."""


def shorten(note: str, limit: int, *, is_public: bool) -> str:
    """Return the start of a note."""
    if is_public:
        if note:
            return note[:limit]
        return "empty"
    return "private"
```

```typescript
// Shorten notes.

export function shorten(note: string, limit: number, isPublic: boolean): string {
  if (isPublic) {
    if (note !== "") {
      return note.slice(0, limit)
    }
    return "empty"
  }
  return "private"
}
```

```go
// Package notes shortens notes.
package notes

// Shorten returns the start of a note.
func Shorten(note string, limit int, isPublic bool) string {
	if isPublic {
		if note != "" {
			if len(note) > limit {
				if limit > 0 {
					return note[:limit]
				}
				return ""
			}
			return note
		}
		return "empty"
	}
	return "private"
}
```

Good:

```python
"""Shorten notes."""


def shorten(note: str, limit: int, *, is_public: bool) -> str:
    """Return the start of a note."""
    if not is_public:
        return "private"
    if not note:
        return "empty"
    return note[:limit]
```

```typescript
// Shorten notes.

export function shorten(note: string, limit: number, isPublic: boolean): string {
  if (!isPublic) {
    return "private"
  }
  if (note === "") {
    return "empty"
  }
  return note.slice(0, limit)
}
```

```go
// Package notes shortens notes.
package notes

// Shorten returns the start of a note.
func Shorten(note string, limit int, isPublic bool) string {
	if !isPublic {
		return "private"
	}
	if note == "" {
		return "empty"
	}
	return note[:max(0, min(limit, len(note)))]
}
```

## no-known-defect-comments

**Fix a known defect instead of writing it in a comment**

Core rule, checked by a reviewer.

Nobody looks for a defect in a comment, so it stays. Fix it in the same change.
When that is too much, tell the person who asked for the change what is wrong and
what it costs.

A reviewer asks: Is the change free of comments that admit a defect, such as a TODO or "for now"?

Bad:

```python
"""Read notes."""

from pathlib import Path


def read(path: Path) -> str:
    """Return the notes."""
    # TODO: fails when the notes aren't UTF-8
    return path.read_text(encoding="utf-8")
```

Good:

```python
"""Read notes."""

from pathlib import Path


def read(path: Path) -> str:
    """Return the notes."""
    try:
        return path.read_text(encoding="utf-8")
    except UnicodeDecodeError as error:
        raise ValueError(f"{path} isn't UTF-8") from error
```

## no-pass-through-wrappers

**Call a function directly instead of wrapping it**

Core rule, checked by a reviewer.

A function that only passes its arguments on is one more name to learn and one
more place to look. Keep it when it adds something, such as a check, a clearer
error or a default.

A reviewer asks: Does every new function add something to the one it calls?

Bad:

```python
"""Read settings."""

from tomllib import loads


def parse(text: str) -> dict[str, object]:
    """Return the settings in a text."""
    return loads(text)
```

```python
"""Compare names."""

from difflib import get_close_matches


def similar(name: str, names: list[str]) -> list[str]:
    """Return the names that look like this one."""
    return get_close_matches(name, names)
```

```typescript
// Read settings.

export function parse(text: string): unknown {
  return JSON.parse(text)
}
```

```go
// Package notes cleans notes.
package notes

import "strings"

// Clean removes the space around a note.
func Clean(note string) string {
	return strings.TrimSpace(note)
}
```

Good:

```typescript
// Read settings.

export function parse(text: string): unknown {
  try {
    return JSON.parse(text)
  } catch (error) {
    throw new Error("these are not settings", { cause: error })
  }
}
```

```go
// Package notes cleans notes.
package notes

import "strings"

// Clean puts a note on one line, with one space between words.
func Clean(note string) string {
	return strings.Join(strings.Fields(note), " ")
}
```

```python
"""Read settings."""

from tomllib import TOMLDecodeError, loads


def parse(text: str) -> dict[str, object]:
    """Return the settings in a text."""
    try:
        return loads(text)
    except TOMLDecodeError as error:
        raise ValueError(f"these are not settings: {error}") from error
```

## no-secrets

**Keep secrets out of the repo**

Core rule, checked by betterleaks.

Anyone who can read the repo can use a secret in it, and deleting it later
leaves it in the history. Read it from the environment instead. When one did get
in, make a new one first, and then remove the old one.

This also covers the code that `exclude` in `stan.toml` keeps from other tools.
For a value that only looks like a secret, add an exception for its file.

Bad:

```python
"""Ask for notes."""

TOKEN = "the token itself"
```

Good:

```python
"""Ask for notes."""

import os


def token() -> str:
    """Return the token of whoever runs this."""
    return os.environ["NOTES_TOKEN"]
```

## no-silent-test-skips

**Fail a test that can't run**

Core rule, checked by a reviewer.

A test that quietly skips itself looks like one that passed. Fail with the name
of what is missing, so that someone installs it.

A reviewer asks: Does a test that misses a tool say so, and does CI fail without that tool?

Bad:

```typescript
// Test how notes are converted.

import { expect, test } from "bun:test"

test("pandoc converts notes", () => {
  const pandoc = Bun.which("pandoc")
  if (pandoc === null) {
    return
  }
  expect(Bun.spawnSync([pandoc, "notes.md"]).exitCode).toBe(0)
})
```

Good:

```typescript
// Test how notes are converted.

import { expect, test } from "bun:test"

test("pandoc converts notes", () => {
  const pandoc = Bun.which("pandoc")
  if (pandoc === null) {
    throw new Error("this test needs pandoc, which isn't installed")
  }
  expect(Bun.spawnSync([pandoc, "notes.md"]).exitCode).toBe(0)
})
```

## setting-lives-with-owner

**Keep a setting with the one part that uses it**

Core rule, checked by a reviewer.

A flag or an environment variable for the whole program looks as if everything
follows it. Set the value where the part is built, as its other settings are.

A reviewer asks: Is a setting that only one part uses given to that part, and not set for the whole program?

Bad:

```python
"""Send notes."""

from dataclasses import dataclass
import os

RETRIES = int(os.environ["NOTES_RETRIES"])


@dataclass(frozen=True)
class Sender:
    """Sends notes to a server."""

    address: str

    def attempts(self) -> range:
        """Count the times to try."""
        return range(RETRIES)
```

Good:

```python
"""Send notes."""

from dataclasses import dataclass


@dataclass(frozen=True)
class Sender:
    """Sends notes to a server."""

    address: str
    retries: int = 3

    def attempts(self) -> range:
        """Count the times to try."""
        return range(self.retries)
```

## suppression-reason

**Name the rule and the reason when you silence a tool**

Core rule, checked by ast-grep, git-grep.

A comment that silences a tool should say which rule it is about and why the
code is right. Without that, nobody can tell whether it is still needed.
To turn a rule off for a whole folder, add an exception to `stan.toml`.

Bad:

```rust
//! Count notes.

/// Say whether there are any notes.
#[allow(clippy::len_zero)]
pub fn has_notes(notes: &[String]) -> bool {
    notes.len() > 0
}
```

```rust
// ast-grep-ignore: suppression-reason-rust

//! Count notes.

/// Say whether there are any notes.
#[allow(clippy::len_zero)]
pub fn has_notes(notes: &[String]) -> bool {
    notes.len() > 0
}
```

Good:

```rust
//! Count notes.

/// Say whether there are any notes.
#[allow(clippy::len_zero, reason = "the same words as in the manual")]
pub fn has_notes(notes: &[String]) -> bool {
    notes.len() > 0
}
```

```rust
//! A small table.

/// Two rows of two.
#[rustfmt::skip] // one row on each line
pub const ROWS: [u8; 4] = [
    1, 0,
    0, 1,
];
```

## test-behavior

**Test what the code does, not how it is written**

Core rule, checked by a reviewer.

A test that looks for a line in the source passes when the line is wrong, and
fails when someone writes it better. Only check text that a user has to see.

A reviewer asks: Do the tests run the code, rather than search its source text?

Bad:

```typescript
// Test how names are shortened.

import { expect, test } from "bun:test"

test("a name becomes its first letter", async () => {
  const source = await Bun.file("src/names.ts").text()
  expect(source).toContain("name.charAt(0)")
})
```

Good:

```typescript
// Test how names are shortened.

import { expect, test } from "bun:test"
import { initial } from "./names"

test("a name becomes its first letter", () => {
  expect(initial("Ada")).toBe("A")
})
```

## timeouts-and-cancellation

**Give a caller a way to stop what waits**

Core rule, checked by a reviewer.

A request without a limit can wait forever, and keeps its caller waiting too.
Pass on what the caller gave you, so that one timeout covers all the work.

A reviewer asks: Can the caller stop everything that waits, with a timeout or a signal?

Bad:

```python
"""Load notes."""

from urllib.request import urlopen


def load() -> bytes:
    """Ask for the notes."""
    with urlopen("https://example.com/notes") as answer:
        return answer.read()
```

```typescript
// Load notes.

export async function load(): Promise<string> {
  const answer = await fetch("https://example.com/notes")
  return answer.text()
}
```

```go
// Package notes loads notes.
package notes

import "net/http"

// Load asks for the notes.
func Load(client *http.Client) (*http.Response, error) {
	return client.Get("https://example.com/notes")
}
```

```go
// Package notes loads notes.
package notes

import (
	"context"
	"net/http"
)

// Load asks for the notes.
func Load(ctx context.Context, client *http.Client) (*http.Response, error) {
	if err := ctx.Err(); err != nil {
		return nil, err
	}
	return ask(context.Background(), client)
}

func ask(ctx context.Context, client *http.Client) (*http.Response, error) {
	request, err := http.NewRequestWithContext(ctx, http.MethodGet, "https://example.com/notes", nil)
	if err != nil {
		return nil, err
	}
	return client.Do(request)
}
```

Good:

```python
"""Load notes."""

from urllib.request import urlopen


def load(timeout: float) -> bytes:
    """Ask for the notes, and wait this many seconds at most."""
    with urlopen("https://example.com/notes", timeout=timeout) as answer:
        return answer.read()
```

```typescript
// Load notes.

export async function load(signal: AbortSignal): Promise<string> {
  const answer = await fetch("https://example.com/notes", { signal })
  return answer.text()
}
```

```go
// Package notes loads notes.
package notes

import (
	"context"
	"net/http"
)

// Load asks for the notes.
func Load(ctx context.Context, client *http.Client) (*http.Response, error) {
	request, err := http.NewRequestWithContext(ctx, http.MethodGet, "https://example.com/notes", nil)
	if err != nil {
		return nil, err
	}
	return client.Do(request)
}
```

## typed-output-for-free-text

**Turn free text into checked values, not keyword matches**

Core rule, checked by a reviewer.

People say the same thing in many ways, and "no refund, please" also contains
"refund". Ask a model for one of the values you know, and check its answer.
Searching for exact text and parsing a fixed format are fine.

A reviewer asks: Is text that people write freely turned into typed, checked values, instead of searched for keywords?

Bad:

```typescript
// Find out what a message is about.

export function wantsRefund(message: string): boolean {
  return message.toLowerCase().includes("refund")
}
```

Good:

```typescript
// Check what a model says a message is about.

const TOPICS = ["refund", "question", "other"] as const

type Topic = (typeof TOPICS)[number]

export function topic(answer: unknown): Topic {
  const known = TOPICS.find((name) => name === answer)
  if (known === undefined) {
    throw new Error(`not a topic: ${String(answer)}`)
  }
  return known
}
```

## visible-errors

**Handle the errors you expect, and let the others through**

Core rule, checked by a reviewer.

Code that catches everything also hides its own mistakes, such as a misspelled
name. Name the error you can do something about. In Go, look at every error that
a call returns, and pass on the ones you don't expect.

A reviewer asks: Is every unexpected error passed on, and not turned into a default or a panic?

Bad:

```rust
//! Read notes.

use std::fs;

/// Return the notes, or nothing without a file.
pub fn read(path: &str) -> String {
    fs::read_to_string(path).unwrap_or_default()
}
```

Good:

```rust
//! Read notes.

use std::{fs, io};

/// Return the notes, or nothing without a file.
pub fn read(path: &str) -> io::Result<String> {
    match fs::read_to_string(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        notes => notes,
    }
}
```
