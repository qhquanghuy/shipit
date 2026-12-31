## Form

```toml
kind = "review"
outcome = "approve | approve-after-fixes | rework"
input = "the change, its claim and the reader's explanation; the goal and the build plan when there are any"
```

## Summary
One short paragraph: what the change does and why this outcome.

## Claim
What the change says it does, in a few lines: the title and body of the pull request, or the commit messages.

## Teach-back
One item per part the reader explained, starting `[matches] `, `[wrong] ` or `[unclear] `, then why: where the reader's reading differs from the claim, and the claim from the change. A signal for you, not a gate.

## Reading path
Written by a reader after the last round; `none` until then. The way through the change: one flow for each entry point it adds or alters (a hook event, an API handler, a command), under a `### Flow: <entry point>` heading, or the single item `none`. One item per step, in call order from the entry inward: the function or type in a code span, what it takes, what it returns, what it calls next, where it is (`<file>:<line>`, or a diff link `https://github.com/<owner>/<repo>/pull/<n>/files#diff-<sha256 of the path>R<line>`), and, where it needs care, `risk: high`, `risk: medium` or `risk: low` with why. Each flow ends with its Mermaid `sequenceDiagram` in a `mermaid` fence, drawn from the same steps.

## Other files
The changed files on no path, or the single item `none`. One item per group: the files, then `risk: high`, `risk: medium` or `risk: low` with why.

## Look here
First every changed test, one item each: was it edited, removed or weakened, and does it still prove what it proved? A weakening is a must-fix finding unless the build plan says why. Then the two or three spots you are least sure of. Each item says where (`<file>:<line>` or a diff link), then why.

## Findings
Needed for approve-after-fixes and rework, with at least one must fix; allowed with approve when none is a must fix. One item per finding: `issue (blocking, shown): text`, `issue (blocking, traced, security): text`, `suggestion (non-blocking): text`, `question: text` or `nitpick: text`. Blocking is must fix, non-blocking and nitpick are nice to fix, a question is must answer.

A must-fix finding names its proof level. `shown`: a command you ran fails today; give the command, what it printed, what was expected, and your test as text, which the maker commits first. Try a test of your own, then the project's program with an input of your own, then a search, before a trace (a lint output counts as a search). `traced`: only when none of those can show it; give the steps from an input to the wrong result, each with its file and line, and why no test can show it. Any other finding is an opinion (`opinion`, or no level) and never blocks.

A finding about a broken convention (a rule of the project's guide, the domain pack or an add-on) ends with `check: <the lint, type or test that would enforce it>` or `check: none, <why>`; when a check can enforce it, the fix adds that check. Two reviews that found the same problem make one item that says both found it.

## Correctness
Does the change do what it must, also with old data, on errors, and when it runs twice? Judge it against its claim. Each item starts `none found: `, `concern: ` or `not relevant: `, then the case you looked at and how: the command run, or `<file>:<line>`. A bug is also a finding, with its proof level. This part and the next two are a start, not the limit: look for what this change in particular can break. With a concern in any of them the outcome is not approve.

## Security
What can someone reach or break that they should not? Items start as in Correctness, then the reason.

## Performance
Does the work grow more than it must? Structural problems only, no micro-tuning unless the owner asks or the goal sets a budget. Items start as in Correctness, then the reason.

## Skipped
What this review did not do, each with why, or the single item `none`: a check not run (rank, receipt, coverage, validation), a file not read.

## Verified
One item per command or test you ran, in a code span (`shipit check`), then what it showed, or the single item `none`.

## Inferred
One item per thing you reasoned from the code or the docs and did not run, with what it rests on, or the single item `none`. The reader must check this list.

## Unverifiable
One item per thing you could not check here, with why, or the single item `none`.
