# Upgrading ShipIt

## From 0.1.0 to 0.2.0

0.2.0 ranks a reviewer by model alone: effort never counts. The setup holds one list of models, lowest first (`agents.order`), and each role names the models it may use. The tables of 0.1.0 (`agents.tiers` and `agents.effort_cap`) still read, but only as a way to build the new lists in memory. `docs/setup.md` (The 0.1.0 shape) says how each role is derived. ShipIt never rewrites your setup file: it prints the lines, and you paste them.

### Before you start

The rank rule changes with the binary, not with the file. Once you rebuild, every setup ranks by model only. A stored receipt whose stand-in model ranks below its author no longer counts (a review on the author's model now counts as the same rank). It cannot simply be recorded again: `shipit receipt` refuses a second receipt for the same version (`a <kind> receipt for this version already exists (<time>)`). To replace it, make a new version of the work or the build plan and review that on a higher model. Easier: finish the open slices first, and rebuild when no open slice holds such a receipt.

### Steps

1. Rebuild ShipIt, or update the plugin whose `bin/shipit` you use. Then `shipit --version` prints `shipit 0.2.0`; if it still prints `shipit 0.1.0`, you run the old binary.
2. Run `shipit setup >/dev/null`. It is a hidden command (`shipit help setup` describes it). For a 0.1.0 setup it prints, on stderr, this line and then the replacement lines built from your values: `shipit: <label> has the 0.1.0 [agents] tables (tiers and effort_cap); they read as the shape below, and rank is by model only. Replace every [agents...] table with these lines (docs/upgrade.md):`
3. In `.config/shipit.toml`, delete every table whose name starts with `[agents` (also each `[[agents.tiers]]` entry) and paste the printed lines in their place. Delete the comments that describe the removed tables, above or inside them. Keep your own comments that still hold.
4. Read the derived roles and set the models and defaults you want, for example the ones of the starting setup. The printed lines keep your 0.1.0 choices; the starting setup is the default for a new project. It is the file `data/packs/model/claude/starting-setup.toml` in the ShipIt repo. No command prints it alone. To read it, run `shipit init --no-hook` in a scratch git repository with one commit: it writes `.config/shipit.toml`, and the `[agents]` part of that file is the starting setup. Add a `risky` choice to a reviewer role, and `agents.other_vendors`, if you use them.
   A role's `models` is written lowest first, like `agents.order`, and a `risky` choice names one of the role's models. Two messages say what to change: `.agents.roles.<role>.models[<i>]: must come later in agents.order than the model before it` (reorder the list) and `.agents.roles.<role>.risky: must name a model in agents.roles.<role>.models` (add the risky model to the list, as the starting setup now does).
5. Optional: set the `[review]` keys (`docs/setup.md`).
6. Commit the file alone on its own branch. If you already work on a branch, commit it there alone, as its own commit, so the setup change is the only change of that commit. `shipit check` marks it a setup change, and the owner approves it by merging.
   Then run `shipit setup` again: it prints the setup and no notice, and exits 0. Run it after the commit: `shipit setup` reads the setup at HEAD, so before the commit it still prints the notice.
7. Move the ShipIt pin to a 0.2.0 commit in the same pull request as the setup change, as a second commit. A 0.1.0 binary refuses the new setup (`.agents.roles.reader.tier: missing`, exit 2), and GitHub runs the workflow file of the pull request itself, so the CI of this pull request must already use 0.2.0. A project pins ShipIt in up to two places:
   - the CI workflow: `uses: qhquanghuy/shipit@<commit>`, set to the 0.2.0 commit hash;
   - `flake.lock`, if your flake has an input for ShipIt: `nix flake lock --override-input <input> github:qhquanghuy/shipit/<commit>`, with the name of that input (or a tag instead of the commit, once there is one).
   Keep both on the same commit. `shipit check` takes the setup together with other files only when the base's `gate.setup_files` lists them (`docs/setup.md`): if it does not list the workflow file, list it in an earlier pull request.

### If `shipit setup` exits 2

The 0.1.0 file breaks one of two rules on a tier's `model`. Every command stops the same way until you fix it.

- `.agents.tiers[<i>].model: must be a model name, written like sonnet`: remove spaces, control characters, `:` and `@` from the name.
- `.agents.tiers[<i>].model: must not repeat an earlier tier's model`: give the tier its own model, or delete the tier, renumber the tiers after it, and move each role that named it.

### What has no replacement

- `agents.effort_cap`: there is no cap. Each role's `default` names its effort.
- Stand-ins: a stand-in reviewer has no replacement, and an `@<tier>` tag is refused. A reviewer must be a model of `agents.order` that does not come before the author's model, or a model of `agents.other_vendors`.
- Effort in rank: a review on the author's model counts as the same rank at any effort, so the old flag for a pass on the top model is gone.
