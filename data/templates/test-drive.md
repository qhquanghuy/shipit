## Form

```toml
kind = "test-drive"
outcome = "pass | findings"
input = "the built result, its docs and sample data, with the goal and the done-when"
```

## Done-when
One item per done-when item you tried, starting `[pass] ` or `[fail] `, then what you did and saw. With a fail the outcome is not pass.

## Exploration
What else you tried as a user of the result, and what happened.

## Findings
Needed for findings, with at least one blocking; allowed with pass when none is blocking. One item per finding: `issue (blocking): text`, `suggestion (non-blocking): text`, `question: text` or `nitpick: text`.

## Verified
One item per command or test you ran, in a code span (`shipit check`), then what it showed, or the single item `none`.

## Inferred
One item per thing you reasoned from what you read and did not run, with what it rests on, or the single item `none`.

## Unverifiable
One item per thing you could not check here, with why, or the single item `none`.
