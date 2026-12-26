<!-- Managed by stan. Change stan.toml instead. -->

# Rust

## format

**Let rustfmt decide the layout**

Core rule, checked by rustfmt.

Nobody has to think about layout, and a diff shows only what changed.
`mise run format` does all of it. rustfmt doesn't read `stan.toml`, so generated
code needs `#[rustfmt::skip] // generated` above its `mod` line. Add the file to
`exclude` in `stan.toml` too, because the type check can't follow that line. In
other code, put the attribute on the items in the file, not on the `mod` line.

Bad:

```rust
//! Join notes.

/// Put notes on one line.
pub fn join(notes: &[String]) -> String {
  notes.join( " " )
}
```

Good:

```rust
//! Join notes.

/// Put notes on one line.
pub fn join(notes: &[String]) -> String {
    notes.join(" ")
}
```

## lint

**Leave no warnings**

Core rule, checked by clippy, git-grep.

The compiler and Clippy warn about code that is probably wrong, or that has a
simpler form. A warning that stays teaches everyone to skip the next one too.
When one is wrong, allow it above the code and say why:
`#[allow(clippy::len_zero, reason = "…")]`.
Lint also checks the code with every feature turned on. So all features have to
work together, on the Rust version that the repo uses.

Bad:

```rust
//! Count notes.

/// Say whether there are any notes.
pub fn has_notes(notes: &[String]) -> bool {
    notes.len() > 0
}
```

```rust
//! Prepare the build.

fn main() {
    println!("cargo::rustc-env=CLIPPY_ARGS=");
}
```

Good:

```rust
//! Count notes.

/// Say whether there are any notes.
pub fn has_notes(notes: &[String]) -> bool {
    !notes.is_empty()
}
```

## no-unsafe

**Write no unsafe code**

Core rule, checked by clippy.

In an `unsafe` block, the compiler no longer checks that memory is used
correctly, and a mistake there can show up anywhere. A library that many
projects use has had more eyes on such code than this repo will. No `#[allow]`
turns this rule off.

Bad:

```rust
//! Read notes.

/// Return the first note.
pub fn first(notes: &[String]) -> &String {
    unsafe { notes.get_unchecked(0) }
}
```

Good:

```rust
//! Read notes.

/// Return the first note, if there is one.
pub fn first(notes: &[String]) -> Option<&String> {
    notes.first()
}
```
