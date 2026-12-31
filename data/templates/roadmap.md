## Form

```toml
kind = "roadmap"
outcome = "ready-for-review"
input = "the approved goal, with its numbered done-when items"
```

## Goal
The goal's name, and in a line what it is for.

## Slices
The slices and proof steps in one toml block. A proof step meets a done-when item that no automated test can show. Dependencies are written only as `after`; the waves are computed. Parallel slices own different paths. Join small slices; one that stays small says why in one line under the toml block: `<slice> stays small: <why>`. For a goal over several repositories each slice also names its own with the key `repo`; for one repository the key is left out.

```toml
goal = "goal-name"

[[slice]]
name = "first-slice"
after = []
meets = ["DW1"]
owns = ["src/first.rs"]
test_drive = false

[[proof]]
name = "owner-proof"
after = ["first-slice"]
meets = ["DW2"]
how = "what the owner does by hand, and where"
```

## Shared contracts
One item per interface that two slices share, `the interface lands first in slice name`, or the single item `none`.

## Owner decisions
One item per decision the owner must make, `the decision, before slice name` (the slice that cannot start without it), or the single item `none`. Say in plain words what the owner chooses between, for an owner who has read no build plan.

## Risks
One list for the whole roadmap, or the single item `none`. Each item names what settles it: `the risk, settled by slice name` or `the risk, settled by spike name`.
