<!-- Managed by stan. Change stan.toml instead. -->

# Command line tools

## exit-codes

**Give a failure and a wrong call their own exit codes**

Core rule, checked by a reviewer.

A script can then tell a failure from a mistake in how it called the command.
For a command that checks something, finding a problem also counts as a failure.

A reviewer asks: Does each command exit with 0 when it worked, 1 when it failed, and 2 on a wrong option or setting?

Bad:

```console
$ notes check --colour; echo $?
unknown option --colour
1
```

Good:

```console
$ notes check --colour; echo $?
unknown option --colour
2
```

## json-output

**Offer results as JSON**

Core rule, checked by a reviewer.

Programs and agents then don't have to read text that is made for people, and that
text can change freely.

A reviewer asks: Can a program get each result as JSON, with nothing else on standard output?

Bad:

```console
$ notes list --json
Loading notes...
[{ "text": "Buy milk" }]
```

Good:

```console
$ notes list --json
[{ "text": "Buy milk" }]
```

## no-surprise-writes

**Change files only after a flag or a yes**

Core rule, checked by a reviewer.

People try a command to see what it does. That has to be safe.

A reviewer asks: Does a command only change or delete files after a flag or a yes that asks for it?

Bad:

```console
$ notes clean
Deleted 12 notes.
```

Good:

```console
$ notes clean
12 notes are older than a year. To delete them, run notes clean --yes
```

## stop-before-writing

**Find every error before the first write**

Core rule, checked by a reviewer.

A run that stops halfway leaves files that don't belong together, and nobody knows
which ones are new.

A reviewer asks: Does a command work out everything it will write before it writes the first file?

Bad:

```console
$ notes export
Wrote a.html
Wrote b.html
c.txt: not a note
```

Good:

```console
$ notes export
c.txt: not a note
Nothing was written.
```
