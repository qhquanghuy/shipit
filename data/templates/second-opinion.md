## Form

```toml
kind = "second-opinion"
outcome = "approve | approve-after-fixes | rework"
input = "the change alone, without the goal or the build plan"
```

## Summary
One short paragraph: what you think the change does and how sure you are. Every outcome.

## Correctness
Items that start `none found: `, `concern: ` or `not relevant: `, then the reason. Does the change do what it must? You do not know the goal or the build plan: judge it against the done-when or the claim you were given. For example edge cases, error paths, running twice or at the same time, and old data; the examples in this part and the next two are a start, not the limit: also look for what this change in particular can break. Each item names the case looked at and how: the command run, or `<file>:<line>`. Every outcome; never leave it out. An approve with any `concern: ` item is refused, even when a non-blocking finding names it: a concern means approve-after-fixes or rework. The word counts wherever a line starts with it in the file, headings included, except inside a code fence. A bug is also a finding, with its proof level.

## Security
Items that start `none found: `, `concern: ` or `not relevant: `, then the reason. What can someone reach, read, change or break through this change that they should not? For example input that crosses a boundary, secrets, permissions, what a hostile input can reach, input that ends up in a command, a query or a path, private data in logs or error messages, a new dependency or download, and a default that is open. Every outcome; never leave it out. An approve with any `concern: ` item is refused, even when a non-blocking finding names it: a concern means approve-after-fixes or rework. The word counts wherever a line starts with it in the file, headings included, except inside a code fence.

## Performance
Items that start `none found: `, `concern: ` or `not relevant: `, then the reason. Does the work or the waiting grow with the input, the data or the number of users more than it need? Structural problems only; for example the antipatterns Microsoft lists: chatty I/O, extraneous fetching, N+1 queries, no batching, repeated work that is not cached, hidden quadratic work, unbounded growth, synchronous I/O in loops, missing timeouts. No micro-tuning unless the owner asks or the goal sets a budget. An approve with any `concern: ` item is refused, even when a non-blocking finding names it: a concern means approve-after-fixes or rework. The word counts wherever a line starts with it in the file, headings included, except inside a code fence.

## Findings
Needed for approve-after-fixes and rework (at least one must-fix finding); allowed with approve only when none is a must fix. One item per finding, written as a Conventional Comment: `issue (blocking, shown): text`, `issue (blocking, traced, security): text`, `suggestion (non-blocking): text`, `question: text` or `nitpick: text`. A must-fix finding names its proof level. `shown`: a command you ran fails today; try a test of your own, then the project's program with an input of your own, then a search, before a trace (a lint output counts as a search); give the command, what it printed and what was expected, and your test as text, which the maker commits first. `traced`: only when none of those can show it; give the steps from an input to the wrong result, each with its file and line, and why no test can show it. A finding about a broken convention (a rule of the project's guide, the domain pack or an add-on) ends with `check: <the lint, type or test that would enforce it>` or `check: none, <why>`; when a check can enforce it, the fix adds that check. Any other finding is an opinion (`opinion`, or no level): a question or nice to fix, never blocking. The owner reads blocking as must fix, non-blocking and nitpick as nice to fix, and a question as must answer. No praise.

## Verified
Items that name the command or test that ran, in a code span that is not empty, then what it showed: `bats tests/x.bats`, a test name. Write `none` as the only item when nothing was run. Every outcome.

## Inferred
Items reasoned from the code or the docs and not run, each with what it rests on. This is the list the reader of the review must check. Write `none` as the only item when there are none. Every outcome.

## Unverifiable
Items that could not be checked here, each with why: no network, needs the owner's account, a live session. Write `none` as the only item when there are none. Every outcome.
