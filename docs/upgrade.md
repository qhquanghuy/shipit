# Upgrading ShipIt

## From 0.1.0 to 0.2.0

0.2.0 ranks a reviewer by model alone: effort never counts. The setup holds one list of models, lowest first (`agents.order`), and each role names the models it may use. The tables of 0.1.0 (`agents.tiers` and `agents.effort_cap`) are read only by ShipIt 0.2.0, as a way to build the new lists in memory and print them. The releases after 0.2.0 do not read them: every command that loads the setup stops with exit 2 and one line that sends you here. So a 0.1.0 setup is rewritten with ShipIt 0.2.0 (the commit tagged `v0.2.0`) first. ShipIt never rewrites your setup file: 0.2.0 prints the lines, and you paste them.

### Before you start

The rank rule changes with the binary, not with the file. Once you rebuild, every setup ranks by model only. A stored receipt whose stand-in model ranks below its author no longer counts (a review on the author's model now counts as the same rank). It cannot simply be recorded again: `shipit receipt` refuses a second receipt for the same version (`a <kind> receipt for this version already exists (<time>)`). To replace it, make a new version of the work or the build plan and review that on a higher model. Easier: finish the open slices first, and rebuild when no open slice holds such a receipt.

### Steps

1. Build ShipIt 0.2.0, or pin the plugin whose `bin/shipit` you use, to the commit tagged `v0.2.0`, for these steps. Then `shipit --version` prints `shipit 0.2.0`; if it prints another version, you run another binary.
2. Run `shipit setup >/dev/null`. It is a hidden command (`shipit help setup` describes it). For a 0.1.0 setup it prints, on stderr, this line and then the replacement lines built from your values: `<label> has the 0.1.0 [agents] tables (tiers and effort_cap); they read as the shape below, and rank is by model only. Replace every [agents...] table with these lines (docs/upgrade.md):`
3. In `.config/shipit.toml`, delete every table whose name starts with `[agents` (also each `[[agents.tiers]]` entry) and paste the printed lines in their place. Delete the comments that describe the removed tables, above or inside them. Keep your own comments that still hold.
4. Read the derived roles and set the models and defaults you want, for example the ones of the starting setup. The printed lines keep your 0.1.0 choices; the starting setup is the default for a new project. It is the file `data/packs/model/claude/starting-setup.toml` in the ShipIt repo. No command prints it alone. To read it, run `shipit init --no-hook` in a scratch git repository with one commit: it writes `.config/shipit.toml`, and the `[agents]` part of that file is the starting setup. Add a `risky` choice to a reviewer role, and `agents.other_vendors`, if you use them.
   A role's `models` is written lowest first, like `agents.order`, and a `risky` choice names one of the role's models. Two messages say what to change: `.agents.roles.<role>.models[<i>]: must come later in agents.order than the model before it` (reorder the list) and `.agents.roles.<role>.risky: must name a model in agents.roles.<role>.models` (add the risky model to the list, as the starting setup now does).
5. Optional: set the `[review]` keys (`docs/setup.md`).
6. Read step 7 first: its pins may need a pull request before this one. Commit the file alone on a branch of its own, made from the base. `shipit check` judges the whole branch against the base, not one commit: a branch that changes any file other than `.config/shipit.toml` and the files the base's `gate.setup_files` lists is refused, even when the setup file has its own commit. On that branch `shipit check` marks the change a setup change, and the owner approves it by merging.
   Then run `shipit setup` again: it prints the setup and no notice, and exits 0. Run it after the commit: `shipit setup` reads the setup at HEAD, so before the commit it still prints the notice.
7. Move the ShipIt pin to release 0.2.0. Release 0.2.0 is the commit tagged `v0.2.0`. Pin that tag, or a commit whose `shipit --version` prints `shipit 0.2.0`; a commit before it prints `shipit 0.1.0`, so a pin on one is still the old binary. A 0.1.0 binary refuses the new setup (exit 2; the first problem it lists is `.agents.order: unknown key`), and GitHub runs the workflow file of the pull request itself, so the CI of the pull request that holds the setup change must already use 0.2.0. A project pins ShipIt in up to two places, and both stay on the same commit:
   - the CI workflow: `uses: qhquanghuy/shipit@<commit>`, set to that commit hash or to `v0.2.0`;
   - `flake.lock`, if your flake has an input for ShipIt: `nix flake lock --override-input <input> github:qhquanghuy/shipit/<commit>`, with the name of that input. You may use the tag `v0.2.0` instead of the commit.

   Before you commit the pins, read `gate.setup_files` on the base branch. `shipit check` takes a pin file together with the setup file only when that list names it. If one pin file is not named, it refuses the whole branch: `shipit: this slice changes the checks (<fields>); the owner merges setup changes on <base> first (or merge/rebase <base> if it moved on)`. `<fields>` names listed files only, so the cause is the file that is missing there. For each pin file the list does not name (the workflow file, `flake.lock`), choose one:
   - list it in `gate.setup_files` in an earlier pull request (the setup file alone; 0.1.0 passes it);
   - or move that pin in a pull request of its own before the setup change (0.2.0 reads the 0.1.0 setup, so its CI passes).
   Then commit the pins as a second commit of the setup pull request.

### If `shipit setup` exits 2

The 0.1.0 file breaks one of two rules on a tier's `model`. Every command stops the same way until you fix it.

- `.agents.tiers[<i>].model: must be a model name, written like sonnet`: remove spaces, control characters, `:` and `@` from the name.
- `.agents.tiers[<i>].model: must not repeat an earlier tier's model`: give the tier its own model, or delete the tier, renumber the tiers after it, and move each role that named it.

### What has no replacement

- `agents.effort_cap`: there is no cap. Each role's `default` names its effort.
- Stand-ins: a stand-in reviewer has no replacement, and an `@<tier>` tag is refused. A reviewer must be a model of `agents.order` that does not come before the author's model, or a model of `agents.other_vendors`.
- Effort in rank: a review on the author's model counts as the same rank at any effort, so the old flag for a pass on the top model is gone.

## From 0.2.0 to the next release

The next release refuses the `skill` and `model` keys of `[packs]`: a setup holds `domain` and, if you use them, `addons` there, and nothing else.

1. In `.config/shipit.toml`, delete the `skill` and `model` keys of `[packs]`.
2. Commit that file alone, in a pull request that changes only `.config/shipit.toml`. It is a setup change: the owner approves it by merging.

Until it merges, `shipit status`, `shipit start`, `shipit receipt` and the agent gate refuse, because they read the base branch's setup.

### If a command exits 2

- `.packs.skill: unknown key` or `.packs.model: unknown key`: the setup is a 0.2.0 one. Delete that key, as above.
- `<label> has the 0.1.0 [agents] tables (tiers or effort_cap), which this ShipIt does not read: rewrite them with ShipIt 0.2.0, as docs/upgrade.md says`: the setup is a 0.1.0 one. Follow "From 0.1.0 to 0.2.0" with ShipIt 0.2.0 first, then this section.
