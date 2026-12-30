## Form

```toml
kind = "build-plan"
outcome = "ready-for-review"
input = "one slice of the roadmap, its goal and the done-when items it meets"
```

## Goal
What the slice makes true, in one or two sentences, and which done-when items it meets.

## Architecture
How the change is built: the types, the modules and where the effects sit. Name each file the slice adds or changes.

## Files
The files the build plan changes or relies on, one by one, in one toml block under this heading; also a file that is not there yet and that an earlier slice adds. `commit` is what `git rev-parse HEAD` prints in the folder the files were read in: `shipit start` refuses the slice when one of them has changed since.

```toml
commit = "a0e4914eef201b7017629170ff994c38e9aedf03"
files = ["src/a.rs", "docs/a.md"]
```

## Global constraints
Rules for every step: the project's own, the files the slice may not touch, the exit codes and messages a contract fixes.

## Done-when coverage
The tests that prove each done-when item the slice meets, in one toml block under this heading; no test name holds a done-when id. An empty block says the slice meets none.

```toml
DW1 = ["a test name", "another test name"]
```

## Steps
The steps in order. Each step names:

- its files and the interface;
- the tests, written first, by name with an example input and result, each named as the test command prints it, in a line `shipit coverage` counts (`shipit help coverage`);
- for each test, the commit that adds it failing and the stub that lets that commit build;
- the edge cases, the files and code to reuse, and what must not change;
- the command that must pass to show the step is done.

## Review focus
The few places a reviewer should look first, each with the test that holds it.

## Needs from other slices
What this slice takes from the others and what it gives them, or none.

## Decisions for the owner
Choices only the owner can make, or none. Each is a decision point that stands on its own, for an owner who has not read this build plan: what is being built, what happens today, and what each choice changes.
