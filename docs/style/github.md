<!-- Managed by stan. Change stan.toml instead. -->

# GitHub workflows

## ignore-reason

**Give the reason when you silence zizmor**

Core rule, checked by git-grep.

A comment that silences a tool should say why the workflow is right. Without
that, nobody can tell whether it is still needed.

Bad:

```yaml
name: Notes

on: push

permissions: {}

jobs:
  notes:
    runs-on: ubuntu-latest
    steps:
      - uses: example/notes@v5 # zizmor: ignore[unpinned-uses]
```

Good:

```yaml
name: Notes

on: push

permissions: {}

jobs:
  notes:
    runs-on: ubuntu-latest
    steps:
      - uses: example/notes@v5 # zizmor: ignore[unpinned-uses] released together with this repo
```

## job-timeouts

**Give every job a time limit**

Core rule, checked by a reviewer.

GitHub lets a job run for six hours before it stops it. A job that hangs then
costs money and blocks the ones behind it. A job that calls another workflow
can't have a limit, so the jobs in that workflow need one.

A reviewer asks: Does every job with steps set timeout-minutes, a little above the time it needs?

Bad:

```yaml
name: Notes

on: push

permissions: {}

jobs:
  notes:
    runs-on: ubuntu-latest
    steps:
      - run: echo "Notes"
```

Good:

```yaml
name: Notes

on: push

permissions: {}

jobs:
  notes:
    runs-on: ubuntu-latest
    timeout-minutes: 5
    steps:
      - run: echo "Notes"
```

## least-permissions

**Give a workflow only the permissions it uses**

Core rule, checked by zizmor, git-grep.

Every step can use the workflow's token, also one that someone tampered with.
Start with few permissions or none, and give a job the ones it needs. Without
`permissions`, the repo's settings decide, and those often allow writing.

Bad:

```yaml
name: Notes

on: push

permissions: write-all

jobs:
  notes:
    runs-on: ubuntu-latest
    steps:
      - run: echo "Notes"
```

```yaml
name: Notes

on: push

permissions:
  write-all

jobs:
  notes:
    runs-on: ubuntu-latest
    steps:
      - run: echo "Notes"
```

```yaml
name: Notes

on: push

jobs:
  notes:
    runs-on: ubuntu-latest
    steps:
      - run: echo "Notes"
```

Good:

```yaml
name: Notes

on: push

permissions: {}

jobs:
  notes:
    runs-on: ubuntu-latest
    permissions:
      contents: read
    steps:
      - run: echo "Notes"
```

## pinned-actions

**Pin an action to a commit**

Core rule, checked by zizmor.

A tag can move to other code at any time, and that code then runs with the
repo's permissions. A commit can't change. Put the version in a comment behind
it, so that Dependabot can update both.

Bad:

```yaml
name: Notes

on: push

permissions: {}

jobs:
  notes:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v7
        with:
          persist-credentials: false
```

Good:

```yaml
name: Notes

on: push

permissions: {}

jobs:
  notes:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1
        with:
          persist-credentials: false
```

## safe-workflows

**Don't let outsiders run code in a workflow**

Core rule, checked by zizmor.

Anyone can open a pull request, and GitHub pastes its title into a script as it
is. Pass such a value through `env`, where the shell treats it as text. A
checkout also leaves the token on disk for later steps, unless you turn that off.

Bad:

```yaml
name: Notes

on: pull_request

permissions: {}

jobs:
  notes:
    runs-on: ubuntu-latest
    steps:
      - run: echo "${{ github.event.pull_request.title }}"
```

```yaml
name: Notes

on: push

permissions: {}

jobs:
  notes:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1
```

Good:

```yaml
name: Notes

on: pull_request

permissions: {}

jobs:
  notes:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1
        with:
          persist-credentials: false
      - env:
          TITLE: ${{ github.event.pull_request.title }}
        run: echo "$TITLE"
```

## valid-workflows

**Find a broken workflow before GitHub does**

Core rule, checked by actionlint.

GitHub only reports a mistake once the workflow runs, and a release workflow may
not run for weeks. A wrong name often isn't reported at all: it is just empty.

Bad:

```yaml
name: Notes

on: push

permissions: {}

jobs:
  notes:
    runs-on: ubuntu-latest
    needs: tests
    steps:
      - run: echo "Notes"
```

Good:

```yaml
name: Notes

on: push

permissions: {}

jobs:
  tests:
    runs-on: ubuntu-latest
    steps:
      - run: echo "Tests"
  notes:
    runs-on: ubuntu-latest
    needs: tests
    steps:
      - run: echo "Notes"
```
