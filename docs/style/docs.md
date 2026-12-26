<!-- Managed by stan. Change stan.toml instead. -->

# Documentation

## docs-in-same-change

**Update the docs in the change that makes them wrong**

Core rule, checked by a reviewer.

A page that was right last month costs more time than no page. Whoever changes the
behavior also knows best what to write.

A reviewer asks: Does a change to behavior, commands or settings also update the pages that describe them?

Bad:

```text
feat: rename notes list to notes show

  src/commands.py
```

Good:

```text
feat: rename notes list to notes show

  README.md
  src/commands.py
```

## short-readme

**Keep the README to what a reader needs**

Core rule, checked by a reviewer.

A reader wants to know what this is, how to install it and which commands to run.
Leave out what they already know, such as what a linter is, and what the project
doesn't do.

A reviewer asks: Does the README only hold what a reader needs to use this, without background or lists of what is missing?

Bad:

```markdown
# Notes

Taking notes is as old as writing itself. Many tools exist for it today.

## Not supported

- Windows
- Pictures
```

Good:

```markdown
# Notes

Keep notes in plain text files.

- `notes add "Buy milk"` adds a note
- `notes list` shows all of them
```
