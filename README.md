# ShipIt

Give your agents a goal. Get back pull requests that are small enough to read, checked, reviewed by other agents, and open about what was not proven. ShipIt is a plugin for Claude Code.

## The problem

An agent says "done, tests pass". You cannot see if it is true.

- The agent that wrote the code also judges it.
- The pull request is too big to read.
- You are asked everything, or nothing.

## The flow

You act at the gold steps. Agents do the rest.

```mermaid
flowchart TD
  goal["You: set the goal"] --> roadmap["Roadmap: small slices"]
  roadmap --> approve["You: approve the roadmap"]
  approve --> make["Make a slice"]
  make --> check["Check"]
  check --> review["Review"]
  review -->|problems found| fix["Fix round"]
  fix --> check
  review -->|approved| pr["Pull request"]
  pr --> merge["You: read and merge"]
  merge -->|next slice| make
  classDef owner fill:gold,stroke:black,color:black
  class goal,approve,merge owner
```

| Step | What happens | Protects you from |
|---|---|---|
| Goal | You write what must be true at the end. | Missing the point |
| Roadmap | The goal becomes slices (small pull requests). Another agent reviews them; you approve. | Surprises, giant changes |
| Make | An agent builds one slice: failing test first, then code. | Tests that prove nothing |
| Check | Your checks run on the commit; a pass writes a receipt for exactly that content. | "Tests pass" that nobody ran |
| Review | Another agent judges the work; a risky slice gets two. | Agents that approve themselves |
| Fix round | Two rounds by default. Open problems are written down or come to you. | Endless loops, hidden problems |
| Pull request | It says what was verified, inferred or not checkable. | Guessing what to look at |

ShipIt asks only what you alone can decide, with a recommendation.

One goal can change several repositories, with a pull request for each slice in its own ([guide](docs/guide.md#slices-and-sessions)).

## What the tool enforces

- **No receipt, no review.** A slice's reviewer starts only with a receipt.
- **Red, then green.** A test named as proof must fail before its code and pass after it. (Your test command must run under `shipit coverage`.)
- **No weaker reviewer.** A review by a model ranked below the author's is refused. The same model is allowed.
- **Risk is a rule.** The tool marks risky paths and big changes for a second review; no agent can lower that.
- **Small enough to read.** A change over the cap (60 files by default) fails the check.
- **CI trusts nobody.** It reruns your checks and accepts no local receipt. It does not repeat the "must fail first" run.

## An example

```
Goal (login): users can sign in with email and password.
Done when:
1. A user with a wrong password sees an error and stays out.
```

Code and test arrive in one commit. The tests pass, but `shipit check` refuses (real output, shortened):

```
ok 2 a wrong password is refused
shipit: red-green: login:DW1 "A user with a wrong password sees an error and stays out.": a wrong password is refused passed at db0768e, the commit that added it; commit the test failing before its code
```

Once the agent commits the failing test first, the check writes a receipt and a reviewer can start.

## Try it

You need Linux, git, bash and `gh` (without `gh`, agents only push the branch). In Claude Code 2.1.275 or later:

```
/plugin install shipit --marketplace qhquanghuy/shipit
```

Start a new session in your project and type `/shipit:shipit`. It offers `shipit init`: your setup, in one pull request you merge. Then tell it your goal.

To try it alone first, with no pull request and no tracked file: `shipit init --private`, then `shipit init` moves it to the team ([docs/adopt.md](docs/adopt.md), Try ShipIt privately).

## Limits

- Still early.
- Its hooks are guardrails, not security. No hook stops an agent that merges: protect your main branch.
- It uses more agent runs than one prompt. Send a small change as a plain pull request: no roadmap.
- The Superpowers plugin is optional; where the two differ, ShipIt's flow wins.

## Docs

- [Guide](docs/guide.md): your part
- [Adopt](docs/adopt.md): setup, hooks, CI, teams
- [Claude Code](docs/claude-code.md): other installs (older versions, Nix), gates, permissions
- [Check](docs/check.md): receipts, the base
- [Setup file](docs/setup.md), [design](docs/design.md), [words](docs/vocab.md), [upgrade](docs/upgrade.md)
- Develop: `nix develop`, `CLAUDE.md`
