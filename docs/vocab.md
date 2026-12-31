# ShipIt vocabulary

Framework name: **ShipIt**. Skills: `shipit`, `shipit-roadmap`, `shipit-slice`, `shipit-test-drive`, `shipit-review`.

Flow: goal → roadmap → build plan → make → check → review (light: informed review; full: + second opinion) + test drive* → fix rounds → recheck → ship
(* only slices the roadmap marks)

## Terms
| Term | Meaning | Coding-pack example |
|---|---|---|
| flow | the fixed order of phases, goal to ship | issue to merged PR |
| goal | what the owner wants and why, with its done-when | a GitHub issue, or a milestone for a version |
| done-when | what must be true for the goal to count as met; written before work | "every `--help` example runs" |
| roadmap | the ordered list of slices: contents, dependencies, parallel groups, which need a test drive | a release: A+D in parallel, then B, C |
| slice | one piece complete end to end, under the cap, shippable alone; never a broken piece | one PR that leaves main releasable |
| stands on | what a slice was made on: the base, or the open branch of one other slice until that one is merged; its own changes are those since then | `beta`, made on `slice/shop/alpha` |
| cap | size limit per slice; the domain pack says how size is measured | ≤ 60 changed files |
| build plan | how one slice is made and how each part is checked | steps that name their tests and commands |
| facts file | what several build plans of a goal need to know, written once by a scout before them | `.shipit/td/<goal>/facts.md` |
| cross-check | one reviewer reads all build plans of a goal and checks that they agree, before any slice is made | `.shipit/td/<goal>/cross-check.md` |
| make | doing the slice | implementing on a branch |
| check | a script, pass/fail, no judgement; also the phase | `scripts/check`: size, fmt, clippy, tests |
| receipt | record of a check, review or test drive: who, on exactly which version, result | stamp keyed by git tree hash |
| informed review | review that knows the goal and build plan | code review with context |
| second opinion | review that sees only the work | fresh code review |
| light, full | the two review levels: light is the informed review; full adds the second opinion and the reader's teach-back | a small diff is light; a risky one is full |
| risky | one rule decides it: a risky path, more than `[review] light_max_files` files (default 10), a mapped test edited or removed, or a lock file changed; a risky slice is reviewed at the full level | a change to the setup file |
| test drive | using the result as its audience would, knowing only goal and done-when; never sees the code | fresh agent in a temp dir with binary, docs, seed data |
| finding | one problem reported by a review or test drive | |
| shown, traced, opinion | the proof levels of a finding: shown (a failing test or command; blocks), traced (steps with file and line; blocks if the maker agrees, else an owner question), opinion (never starts a fix round alone) | |
| fix round | fix findings, then check and review / test drive again; limited | at most 2 per slice; the build plan review has its own 2 |
| known issue | a finding left open on purpose, written down with a reason, passed to the owner | listed in the PR body |
| recheck | every check rerun where the maker has no control, except the runs of each named test at the commit that added it; trusts no receipt and writes none | CI on the PR |
| ship | the owner's yes that lets work out; only the owner | owner merges; owner says go for tags |
| decision point | where the flow stops and asks the owner | roadmap approval, disagreements, merge |
| the owner's moments | the only times ShipIt asks the owner: a decision point, verifying (the Inferred list of a pull request), an optional code review, and the merge or the release | |
| small change | a change that meets no done-when item of any goal (a few lines, a setup value) | a setup value |
| plain pull request | the path of a small change: no goal, roadmap or build plan, on the branch `plain/<name>`; a reviewer reads it only when it touches a risky path or a setup file | `plain/fix-typo` |
| scratch worktree | a worktree made by hand only to run something at one commit, then removed; ShipIt makes none: a work reviewer runs a test in the worktree its start gave it, and the lead makes no scratch worktree | `git worktree add --detach <dir> <commit>` |
| rule | holds in every domain; no pack or setup can switch it off | the four rules |
| setup | the project's one config file: cap, fix-round limit, model order and each role's models, packs | repo config file |
| model order | `agents.order`: the models, lowest first; a model's rank is its place in it; effort is not part of rank | haiku, sonnet, opus, fable |
| agent label | the description of an Agent call, `<goal>·<slice>·<role>·<model>:<effort>` | `shop·cart·maker·sonnet:high` |
| pack | plug-in: the domain pack (what slice/cap/check/test drive mean, and the rules for the code). Rules beat pack defaults | coding |
| add-on | an optional part of the domain pack, named in the setup, that adds rules for the work; off unless named | `functional`, `property-tests` |
| logbook | append-only record per slice of what happened: events, known issues. A slice's state is computed from it and from the receipts; it is never written down as a status | shared file outside git history, removed when the goal is completed |

## Roles
| Role | Job | Coding-pack example |
|---|---|---|
| owner | sets the goal, answers decision points, ships; always a person | the user |
| lead, main lead | runs the flow at the goal level, writes the roadmap, starts the slice leads, asks the owner | main session |
| slice lead | runs one slice, or one phase of it (its build plan only, before any code), from build plan to open pull request and starts every agent it needs; never asks the owner | subagent `shipit:slice` |
| scout | collects background facts; writes the facts file of a goal | haiku agent |
| planner | writes a build plan as a draft; for the roadmap, the lead is the planner | subagent `shipit:planner` |
| maker | does make | sonnet, medium effort |
| reviewer | informed review or second opinion; not ranked below whoever made the thing | Opus reviewing Sonnet |
| tester | does the test drive | fresh isolated agent |
| reader | teach-back: explains the diff without the plan, as a signal for the informed reviewer; after the last round, writes the reading path | haiku agent, ranked below the maker |

## Four rules
1. Someone else confirms your work, never ranked below you.
2. Nothing counts without a receipt.
3. Known issues are written down, never hidden.
4. Only the owner ships.

## Writing rules
- Never bare "plan": say "roadmap" or "build plan".
- Never bare "test" for the test drive.
- Not framework terms: task, unit, artifact, workflow, pipeline, milestone (GitHub's), release.
