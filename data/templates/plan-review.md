## Form

```toml
kind = "plan-review"
outcome = "approve | approve-after-fixes | rework"
input = "a roadmap or a build plan, and the goal it answers"
```

## Summary
One short paragraph: what you reviewed and why this outcome.

## Done-when
One item per done-when item to meet (a roadmap: every item of the goal; a build plan: the items of its slice): `[covered] ` or `[gap] `, its id, then the slice or test that covers it or what is missing, for example `- [covered] DW3: slice alpha`. With a gap the outcome is not approve.

## Findings
Needed for approve-after-fixes and rework, with at least one must fix; allowed with approve when none is a must fix. One item per finding: `issue (blocking): text`, `suggestion (non-blocking): text`, `question: text` or `nitpick: text`. Blocking is must fix, non-blocking and nitpick are nice to fix, a question is must answer.

## Verified
One item per command or test you ran, in a code span (`shipit validate roadmap`), then what it showed, or the single item `none`.

## Inferred
One item per thing you reasoned from the text and did not run, with what it rests on, or the single item `none`. The reader must check this list.

## Unverifiable
One item per thing you could not check here, with why, or the single item `none`.
