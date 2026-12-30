use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt as _;
use std::path::{Path, PathBuf};

use crate::pure::agent_ledger::safe_id;
use crate::pure::branch::parse_slice_branch;
use crate::pure::goal::GoalName;
use crate::pure::receipt::Oid;
use crate::pure::roadmap::SliceName;

const REVIEW: &str = "review";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listed {
    pub(crate) path: PathBuf,
    pub(crate) branch: Option<String>,
    pub(crate) prunable: bool,
    pub(crate) locked: bool,
    pub(crate) head: Option<Oid>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MakerPlace {
    Ready,
    Make,
    HeldElsewhere(PathBuf),
    SliceOnOther,
    Gone,
}

// `git worktree list --porcelain -z`: one NUL-ended field per attribute, an entry opening with
// its `worktree` field; any path, newline included, reads back as written.
pub(crate) fn parse_list(bytes: &[u8]) -> Vec<Listed> {
    let mut listed: Vec<Listed> = Vec::new();
    for field in bytes.split(|byte| *byte == 0) {
        if let Some(path) = field.strip_prefix(b"worktree ") {
            listed.push(Listed {
                path: PathBuf::from(OsString::from_vec(path.to_vec())),
                branch: None,
                prunable: false,
                locked: false,
                head: None,
            });
        } else if let Some(last) = listed.last_mut() {
            if let Some(branch) = field.strip_prefix(b"branch refs/heads/") {
                last.branch = Some(String::from_utf8_lossy(branch).into_owned());
            } else if let Some(hash) = field.strip_prefix(b"HEAD ") {
                // A branch with no commit yet lists the all-zero hash, which no commit has.
                last.head = std::str::from_utf8(hash)
                    .ok()
                    .filter(|hash| !hash.bytes().all(|byte| byte == b'0'))
                    .and_then(Oid::parse);
            } else if field == b"prunable" || field.starts_with(b"prunable ") {
                last.prunable = true;
            } else if field == b"locked" || field.starts_with(b"locked ") {
                last.locked = true;
            }
        }
    }
    listed
}

// A common dir that is not `<folder>/.git` (a bare repository) has no main working copy, so the
// folder the command runs in stands for it.
pub(crate) fn main_top(common: &Path, top: &Path) -> PathBuf {
    match (common.file_name(), common.parent()) {
        (Some(name), Some(parent)) if name == ".git" => parent.to_path_buf(),
        (Some(_) | None, Some(_) | None) => top.to_path_buf(),
    }
}

// `git worktree list` cannot say where the main working copy is when the git folder is kept
// elsewhere (it names that folder), so a main working copy is the folder git runs in, and a linked
// worktree made by ShipIt names its main in its own path. Any other linked worktree, and a bare
// repository's, falls back to `main_top`.
pub(crate) fn main_working_copy(common: &Path, top: &Path, linked: bool, bare: bool) -> PathBuf {
    if !linked {
        return top.to_path_buf();
    }
    slice_of_worktree(top)
        .filter(|_| !bare)
        .and_then(|_| top.ancestors().nth(4))
        .map_or_else(|| main_top(common, top), Path::to_path_buf)
}

pub(crate) fn slice_worktree(main_top: &Path, goal: &GoalName, slice: &SliceName) -> PathBuf {
    main_top
        .join(".shipit")
        .join("wt")
        .join(goal.to_string())
        .join(slice.to_string())
}

// The inverse of `slice_worktree`: `<folder>/.shipit/wt/<goal>/<slice>`.
pub(crate) fn slice_of_worktree(top: &Path) -> Option<(GoalName, SliceName)> {
    let slice = top.file_name()?.to_str()?;
    let goal_folder = top.parent()?;
    let goal = goal_folder.file_name()?.to_str()?;
    let wt = goal_folder.parent()?;
    let shipit = wt.parent()?;
    if wt.file_name()? != "wt" || shipit.file_name()? != ".shipit" {
        return None;
    }
    Some((GoalName::parse(goal)?, SliceName::parse(slice)?))
}

// The slice's folder decides first: a branch is held elsewhere only when the folder is not listed.
pub(crate) fn maker_place(list: &[Listed], branch: &str, slice_path: &Path) -> MakerPlace {
    match list.iter().find(|entry| entry.path == slice_path) {
        Some(entry) if entry.branch.as_deref() != Some(branch) => MakerPlace::SliceOnOther,
        Some(entry) if entry.prunable => MakerPlace::Gone,
        Some(_) => MakerPlace::Ready,
        None => list
            .iter()
            .find(|entry| entry.branch.as_deref() == Some(branch))
            .map_or(MakerPlace::Make, |holder| {
                MakerPlace::HeldElsewhere(holder.path.clone())
            }),
    }
}

pub(crate) fn place_text(place: &MakerPlace, branch: &str, slice_path: &Path) -> Option<String> {
    let slice = slice_path.display();
    match place {
        MakerPlace::Ready | MakerPlace::Make => None,
        MakerPlace::HeldElsewhere(holder) => Some(format!(
            "{branch} is checked out in {}; a maker works only in the slice's worktree {slice}: \
             switch that working copy to another branch first",
            holder.display()
        )),
        MakerPlace::SliceOnOther => Some(format!(
            "the slice's worktree {slice} is not on {branch}; switch it back to {branch} there"
        )),
        MakerPlace::Gone => Some(format!(
            "the slice's worktree {slice} is listed but its folder is gone; run git worktree \
             prune, then start again"
        )),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Why {
    AgentEnded(String),
    SliceShipped(GoalName, SliceName),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Removable {
    pub(crate) path: PathBuf,
    pub(crate) why: Why,
    pub(crate) locked: bool,
}

// Only a folder git still has: a prunable entry is for `git worktree prune`. A slice worktree is
// told by its own branch, so one made under the older folder layout is found too; a reviewer's has
// no branch and is told by its place.
pub(crate) fn removable(
    list: &[Listed],
    main_top: &Path,
    ended_agents: &[String],
    shipped: &[(GoalName, SliceName)],
) -> Vec<Removable> {
    let agents = main_top.join(".claude").join("worktrees");
    let slices = main_top.join(".shipit").join("wt");
    list.iter()
        .filter(|entry| !entry.prunable)
        .filter_map(|entry| {
            let ended = agent_of_worktree(&entry.path).filter(|id| {
                entry.path == agents.join(format!("agent-{id}")) && ended_agents.contains(id)
            });
            if let Some(id) = ended {
                return Some(Removable {
                    path: entry.path.clone(),
                    why: Why::AgentEnded(id),
                    locked: entry.locked,
                });
            }
            let of_slice = match entry.branch.as_deref() {
                Some(branch) => {
                    parse_slice_branch(branch).filter(|_| entry.path.starts_with(&slices))
                }
                None => review_of_worktree(main_top, &entry.path),
            };
            of_slice
                .filter(|slice| shipped.contains(slice))
                .map(|(goal, slice)| Removable {
                    path: entry.path.clone(),
                    why: Why::SliceShipped(goal, slice),
                    locked: entry.locked,
                })
        })
        .collect()
}

// Deleting a folder deletes every worktree in it, also one that git ignores there.
pub(crate) fn held_worktrees(
    list: &[Listed],
    folder: &Path,
    going: impl Fn(&Path) -> bool,
) -> Vec<PathBuf> {
    list.iter()
        .filter(|other| {
            !other.prunable
                && other.path != folder
                && other.path.starts_with(folder)
                && !going(&other.path)
        })
        .map(|other| other.path.clone())
        .collect()
}

// Where ShipIt makes the worktrees of a slice's reviewers when the session is not in the slice's
// repository. The goal and the slice are folders, so that status can tell when they may go.
pub(crate) fn review_folder(main_top: &Path, goal: &GoalName, slice: &SliceName) -> PathBuf {
    main_top
        .join(".claude")
        .join("worktrees")
        .join(REVIEW)
        .join(goal.to_string())
        .join(slice.to_string())
}

pub(crate) fn review_worktree(
    main_top: &Path,
    goal: &GoalName,
    slice: &SliceName,
    name: &str,
) -> Result<PathBuf, String> {
    agent_worktree(main_top, &format!("{REVIEW}/{goal}/{slice}/{name}"))
}

// The inverse of `review_worktree`.
fn review_of_worktree(main_top: &Path, path: &Path) -> Option<(GoalName, SliceName)> {
    let name = path.file_name()?.to_str()?;
    let slice_folder = path.parent()?;
    let slice = SliceName::parse(slice_folder.file_name()?.to_str()?)?;
    let goal = GoalName::parse(slice_folder.parent()?.file_name()?.to_str()?)?;
    let own = review_worktree(main_top, &goal, &slice, name).ok()?;
    (own == path).then_some((goal, slice))
}

const UNITS: [(&str, u64); 4] = [
    ("kB", 1_000),
    ("MB", 1_000_000),
    ("GB", 1_000_000_000),
    ("TB", 1_000_000_000_000),
];

// The decimal is cut down, not rounded, so a size never reads as the next unit's 1.0.
pub(crate) fn size_text(bytes: u64) -> String {
    let Some((unit, step)) = UNITS.iter().rev().find(|(_, step)| bytes >= *step) else {
        return format!("{bytes} B");
    };
    let tenths = bytes / (step / 10);
    format!("{}.{} {unit}", tenths / 10, tenths % 10)
}

pub(crate) fn removable_line(removable: &Removable, base: Option<&Path>, size: u64) -> String {
    let path = base
        .and_then(|base| removable.path.strip_prefix(base).ok())
        .unwrap_or(&removable.path)
        .display();
    let size = size_text(size);
    // Git refuses a locked worktree unless it is forced twice.
    let remove = if removable.locked {
        format!("git worktree remove {path} -f -f")
    } else {
        format!("git worktree remove {path} --force")
    };
    match &removable.why {
        Why::AgentEnded(id) => format!(
            "worktree {path}, {size}, its agent ended: {remove}, then git branch -d worktree-agent-{id}"
        ),
        Why::SliceShipped(goal, slice) => {
            format!("worktree {path}, {size}, slice {goal}/{slice} shipped: {remove}")
        }
    }
}

// The worktree lines sit under the first line and share the one cut with the rest, so the
// limit holds whatever their number; the cut line counts them too.
pub(crate) fn place_worktree_lines(
    mut lines: Vec<String>,
    worktrees: Vec<String>,
    limit: Option<u64>,
) -> Vec<String> {
    let first = lines.len().min(1);
    lines.splice(first..first, worktrees);
    let Some(limit) = limit else {
        return lines;
    };
    let keep = usize::try_from(limit.saturating_sub(1)).unwrap_or(0);
    if u64::try_from(lines.len()).is_ok_and(|total| total <= limit) {
        return lines;
    }
    let hidden = lines.split_off(keep).len();
    lines.push(format!("… {hidden} more: shipit status --all"));
    lines
}

// The worktree Claude Code made for agent <id>: `<anything>/.claude/worktrees/agent-<id>`.
fn agent_of_worktree(top: &Path) -> Option<String> {
    let id = top.file_name()?.to_str()?.strip_prefix("agent-")?;
    let worktrees = top.parent()?;
    let claude = worktrees.parent()?;
    (worktrees.file_name()? == "worktrees" && claude.file_name()? == ".claude" && safe_id(id))
        .then(|| id.to_owned())
}

// The name becomes a folder and a branch name: plain segments only, so it cannot leave
// `.claude/worktrees` or name a flag.
pub(crate) fn agent_worktree(main_top: &Path, name: &str) -> Result<PathBuf, String> {
    let plain_segment = |segment: &str| {
        !segment.starts_with('.')
            && !segment.is_empty()
            && segment
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    };
    if (1..=200).contains(&name.len()) && name.split('/').all(plain_segment) {
        Ok(main_top.join(".claude").join("worktrees").join(name))
    } else {
        Err(format!("the worktree name \"{name}\" is not a plain name"))
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[derive(Debug, Clone)]
    enum Shape {
        OnBranch(String),
        Detached,
        Bare,
        Prunable(String),
        Locked(String),
        LockedWithoutReason(String),
        // A branch with no commit yet.
        Unborn(String),
    }

    fn shape() -> impl Strategy<Value = Shape> {
        let branch = "[a-z][a-z0-9/-]{0,8}";
        prop_oneof![
            branch.prop_map(Shape::OnBranch),
            Just(Shape::Detached),
            Just(Shape::Bare),
            branch.prop_map(Shape::Prunable),
            branch.prop_map(Shape::Locked),
            branch.prop_map(Shape::LockedWithoutReason),
            branch.prop_map(Shape::Unborn),
        ]
    }

    // One entry as `git worktree list --porcelain -z` writes it, and what it must read back as.
    fn porcelain(path: &str, shape: &Shape, hash: &str) -> (String, Listed) {
        let head_field = format!("HEAD {hash}");
        let head = &head_field;
        let (fields, branch, prunable) = match shape {
            Shape::OnBranch(name) => (
                format!("{head}\0branch refs/heads/{name}"),
                Some(name.clone()),
                false,
            ),
            Shape::Detached => (format!("{head}\0detached"), None, false),
            Shape::Bare => ("bare".to_owned(), None, false),
            Shape::Prunable(name) => (
                format!(
                    "{head}\0branch refs/heads/{name}\0prunable gitdir file points to a missing location"
                ),
                Some(name.clone()),
                true,
            ),
            Shape::Locked(name) => (
                format!("{head}\0branch refs/heads/{name}\0locked in use"),
                Some(name.clone()),
                false,
            ),
            Shape::LockedWithoutReason(name) => (
                format!("{head}\0branch refs/heads/{name}\0locked"),
                Some(name.clone()),
                false,
            ),
            Shape::Unborn(name) => (
                format!("HEAD {}\0branch refs/heads/{name}", "0".repeat(40)),
                Some(name.clone()),
                false,
            ),
        };
        let locked = matches!(shape, Shape::Locked(_) | Shape::LockedWithoutReason(_));
        let head = match shape {
            Shape::Bare | Shape::Unborn(_) => None,
            Shape::OnBranch(_)
            | Shape::Detached
            | Shape::Prunable(_)
            | Shape::Locked(_)
            | Shape::LockedWithoutReason(_) => Oid::parse(hash),
        };
        (
            format!("worktree {path}\0{fields}\0\0"),
            Listed {
                path: PathBuf::from(path),
                branch,
                prunable,
                locked,
                head,
            },
        )
    }

    fn noise() -> impl Strategy<Value = Vec<Listed>> {
        proptest::collection::vec(
            ("/n/[a-z]{1,5}", proptest::option::of("[b-z][a-z]{0,5}")),
            0..4,
        )
        .prop_map(|entries| {
            entries
                .into_iter()
                .map(|(path, branch)| Listed {
                    path: PathBuf::from(path),
                    branch,
                    prunable: false,
                    locked: false,
                    head: None,
                })
                .collect()
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_listed_worktree_reads_back_its_path_and_branch(
            entries in proptest::collection::vec(("/[a-z \n]{1,8}", shape(), "[1-9a-f][0-9a-f]{39}"), 0..5),
        ) {
            let written: Vec<(String, Listed)> = entries
                .iter()
                .map(|(path, shape, hash)| porcelain(path, shape, hash))
                .collect();
            let bytes: String = written.iter().map(|(text, _)| text.as_str()).collect();
            let wanted: Vec<Listed> = written.into_iter().map(|(_, listed)| listed).collect();
            prop_assert_eq!(parse_list(bytes.as_bytes()), wanted);
        }

        #[test]
        fn the_slice_worktree_sits_under_the_main_working_copy(
            main in "/[a-z]{1,5}(/[a-z]{1,5}){0,3}",
            top in "/[a-z]{1,5}(/[a-z]{1,5}){0,3}",
            bare in "[a-z]{1,5}\\.git",
            goal in "[a-z][a-z0-9-]{0,8}",
            slice in "[a-z][a-z0-9-]{0,8}",
        ) {
            prop_assume!(slice != "roadmap");
            let goal = GoalName::parse(&goal).expect("a goal name");
            let slice = SliceName::parse(&slice).expect("a slice name");
            let folder = |top: &Path| slice_worktree(top, &goal, &slice);
            let under = |top: &str| Path::new(top).join(".shipit/wt").join(goal.to_string()).join(slice.to_string());

            let common = PathBuf::from(&main).join(".git");
            prop_assert_eq!(folder(&main_top(&common, Path::new(&top))), under(&main));
            let common = PathBuf::from(&main).join(&bare);
            prop_assert_eq!(folder(&main_top(&common, Path::new(&top))), under(&top));
        }

        #[test]
        fn the_main_working_copy_holds_the_slice_worktree_whatever_the_git_folder_is_called(
            main in "/[a-z]{1,5}(/[a-z]{1,5}){0,3}",
            top in "/[a-z]{1,5}(/[a-z]{1,5}){0,3}",
            git_folder in "/[a-z]{1,5}/(\\.git|[a-z]{1,5}\\.git|[a-z]{1,5})",
            goal in "[a-z][a-z0-9-]{0,8}",
            slice in "[a-z][a-z0-9-]{0,8}",
            bare in any::<bool>(),
        ) {
            prop_assume!(slice != "roadmap");
            let goal = GoalName::parse(&goal).expect("a goal name");
            let slice = SliceName::parse(&slice).expect("a slice name");
            let common = PathBuf::from(&git_folder);
            let top = PathBuf::from(&top);
            // Not linked: the folder git runs in, even when the git folder is named .git elsewhere.
            prop_assert_eq!(main_working_copy(&common, &top, false, bare), top.clone());
            // Linked in a slice worktree: the main it sits under, wherever the git folder is.
            let inside = slice_worktree(Path::new(&main), &goal, &slice);
            prop_assert_eq!(
                main_working_copy(&common, &inside, true, false),
                PathBuf::from(&main)
            );
            // Linked elsewhere, or of a bare repository: today's guess.
            prop_assert_eq!(
                main_working_copy(&common, &inside, true, true),
                main_top(&common, &inside)
            );
            prop_assert_eq!(
                main_working_copy(&common, &top, true, bare),
                main_top(&common, &top)
            );
        }

        #[test]
        fn a_slice_worktree_reads_back_its_goal_and_slice_and_no_other_folder_does(
            main in "/[a-z]{1,5}(/[a-z]{1,5}){0,3}",
            goal in "[a-z][a-z0-9-]{0,8}",
            slice in "[a-z][a-z0-9-]{0,8}",
        ) {
            prop_assume!(slice != "roadmap");
            let goal = GoalName::parse(&goal).expect("a goal name");
            let slice = SliceName::parse(&slice).expect("a slice name");
            let top = slice_worktree(Path::new(&main), &goal, &slice);
            prop_assert_eq!(slice_of_worktree(&top), Some((goal.clone(), slice.clone())));
            let (goal, slice) = (goal.to_string(), slice.to_string());
            for other in [
                format!("{main}/.shipit/wt/{goal}"),
                format!("{main}/.shipit/wt/{goal}/{slice}/extra"),
                format!("{main}/.shipit/work/{goal}/{slice}"),
                format!("{main}/shipit/wt/{goal}/{slice}"),
                format!("{main}/.claude/worktrees/agent-{slice}"),
                format!("{main}/.shipit/wt/{goal}/Roadmap-{slice}"),
            ] {
                prop_assert_eq!(slice_of_worktree(Path::new(&other)), None, "{}", other);
            }
        }

        #[test]
        fn a_maker_lands_only_where_its_branch_is_free_or_in_its_slice_worktree(
            before in noise(),
            after in noise(),
            held in "/n/h[a-z]{1,5}",
            other in "[b-z][a-z]{0,5}",
            detached in any::<bool>(),
        ) {
            let slice = Path::new("/r/.shipit/wt/g/a");
            let branch = "slice/g/a";
            let with = |middle: Option<Listed>| -> Vec<Listed> {
                before.iter().cloned().chain(middle).chain(after.iter().cloned()).collect()
            };
            let entry = |path: &Path, on: Option<&str>, prunable: bool| Listed {
                path: path.to_path_buf(),
                branch: on.map(str::to_owned),
                prunable,
                locked: false,
                head: None,
            };
            prop_assert_eq!(
                maker_place(&with(Some(entry(slice, Some(branch), false))), branch, slice),
                MakerPlace::Ready
            );
            prop_assert_eq!(
                maker_place(&with(Some(entry(slice, Some(branch), true))), branch, slice),
                MakerPlace::Gone
            );
            let elsewhere = if detached { None } else { Some(other.as_str()) };
            prop_assert_eq!(
                maker_place(&with(Some(entry(slice, elsewhere, false))), branch, slice),
                MakerPlace::SliceOnOther
            );
            prop_assert_eq!(
                maker_place(&with(Some(entry(Path::new(&held), Some(branch), false))), branch, slice),
                MakerPlace::HeldElsewhere(PathBuf::from(&held))
            );
            prop_assert_eq!(maker_place(&with(None), branch, slice), MakerPlace::Make);
        }
    }

    #[test]
    fn a_refused_place_is_told_with_its_text_and_a_usable_one_with_none() {
        let slice = Path::new("/r/.shipit/wt/g/a");
        let text = |place: &MakerPlace| place_text(place, "slice/g/a", slice);
        assert_eq!(text(&MakerPlace::Ready), None);
        assert_eq!(text(&MakerPlace::Make), None);
        assert_eq!(
            text(&MakerPlace::HeldElsewhere(PathBuf::from("/r"))).as_deref(),
            Some(
                "slice/g/a is checked out in /r; a maker works only in the slice's worktree /r/.shipit/wt/g/a: switch that working copy to another branch first"
            )
        );
        assert_eq!(
            text(&MakerPlace::SliceOnOther).as_deref(),
            Some(
                "the slice's worktree /r/.shipit/wt/g/a is not on slice/g/a; switch it back to slice/g/a there"
            )
        );
        assert_eq!(
            text(&MakerPlace::Gone).as_deref(),
            Some(
                "the slice's worktree /r/.shipit/wt/g/a is listed but its folder is gone; run git worktree prune, then start again"
            )
        );
    }

    #[derive(Debug, Clone)]
    enum Folder {
        Agent(String, bool, bool),
        Slice(String, String, bool, bool),
        Elsewhere(String),
        Main,
    }

    fn folder() -> impl Strategy<Value = Folder> {
        let id = "[a-c]{1,2}";
        let goal = "[ab]";
        let slice = "[xy]";
        prop_oneof![
            (id, any::<bool>(), any::<bool>())
                .prop_map(|(id, prunable, locked)| Folder::Agent(id, prunable, locked)),
            (goal, slice, any::<bool>(), any::<bool>()).prop_map(
                |(goal, slice, prunable, locked)| Folder::Slice(goal, slice, prunable, locked)
            ),
            id.prop_map(Folder::Elsewhere),
            Just(Folder::Main),
        ]
    }

    // The entry git lists for a folder, and what it must be taken for.
    fn entry(folder: &Folder) -> (Listed, Option<Removable>) {
        let listed = |path: String, branch: String, (prunable, locked): (bool, bool)| Listed {
            path: PathBuf::from(path),
            branch: Some(branch),
            prunable,
            locked,
            head: None,
        };
        match folder {
            Folder::Agent(id, prunable, locked) => {
                let path = format!("/r/.claude/worktrees/agent-{id}");
                let found = Removable {
                    path: PathBuf::from(&path),
                    why: Why::AgentEnded(id.clone()),
                    locked: *locked,
                };
                (
                    listed(path, format!("worktree-agent-{id}"), (*prunable, *locked)),
                    Some(found),
                )
            }
            Folder::Slice(goal, slice, prunable, locked) => {
                let path = format!("/r/.shipit/wt/{goal}/{slice}");
                let found = Removable {
                    path: PathBuf::from(&path),
                    why: Why::SliceShipped(
                        GoalName::parse(goal).expect("a goal name"),
                        SliceName::parse(slice).expect("a slice name"),
                    ),
                    locked: *locked,
                };
                (
                    listed(path, format!("slice/{goal}/{slice}"), (*prunable, *locked)),
                    Some(found),
                )
            }
            Folder::Elsewhere(id) => (
                listed(
                    format!("/o/.claude/worktrees/agent-{id}"),
                    format!("worktree-agent-{id}"),
                    (false, false),
                ),
                None,
            ),
            Folder::Main => (
                listed("/r".to_owned(), "slice/a/x".to_owned(), (false, false)),
                None,
            ),
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_removable_worktree_is_an_ended_agents_or_a_shipped_slices(
            folders in proptest::collection::vec(folder(), 0..8),
            ended in proptest::collection::vec("[a-c]{1,2}", 0..4),
            shipped in proptest::collection::vec(("[ab]", "[xy]"), 0..4),
        ) {
            let shipped: Vec<(GoalName, SliceName)> = shipped
                .iter()
                .map(|(goal, slice)| {
                    (
                        GoalName::parse(goal).expect("a goal name"),
                        SliceName::parse(slice).expect("a slice name"),
                    )
                })
                .collect();
            let (list, found): (Vec<Listed>, Vec<Option<Removable>>) =
                folders.iter().map(entry).unzip();
            let wanted: Vec<Removable> = list
                .iter()
                .zip(found)
                .filter_map(|(listed, found)| {
                    let found = found.filter(|_| !listed.prunable)?;
                    let known = match &found.why {
                        Why::AgentEnded(id) => ended.contains(id),
                        Why::SliceShipped(goal, slice) => {
                            shipped.contains(&(goal.clone(), slice.clone()))
                        }
                    };
                    known.then_some(found)
                })
                .collect();
            prop_assert_eq!(removable(&list, Path::new("/r"), &ended, &shipped), wanted);
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn the_worktree_of_a_reviewer_is_read_back_from_its_path(
            main in "/[a-z]{1,5}(/[a-z]{1,5}){0,2}",
            goal in "[a-z][a-z0-9-]{0,8}",
            slice in "[a-z][a-z0-9-]{0,8}",
            name in "[a-z0-9_-][a-z0-9._-]{0,8}",
            odd in prop_oneof![Just(""), Just(".x"), Just("a b"), Just("a+b"), Just("..")],
        ) {
            prop_assume!(slice != "roadmap");
            let main = Path::new(&main);
            let folder = main.join(".claude/worktrees/review").join(&goal).join(&slice);
            let goal = GoalName::parse(&goal).expect("a goal name");
            let slice = SliceName::parse(&slice).expect("a slice name");
            let path = folder.join(&name);
            prop_assert_eq!(review_worktree(main, &goal, &slice, &name), Ok(path.clone()));
            prop_assert_eq!(review_of_worktree(main, &path), Some((goal.clone(), slice.clone())));
            prop_assert!(review_worktree(main, &goal, &slice, odd).is_err());
            let elsewhere = Path::new("/else/where");
            for (top, other) in [
                (main, folder.join(odd)),
                (main, path.join("deeper")),
                (main, slice_worktree(main, &goal, &slice)),
                (main, main.join(".claude/worktrees/other").join(&name).join(&name).join(&name)),
                (elsewhere, path),
            ] {
                prop_assert_eq!(review_of_worktree(top, &other), None, "{}", other.display());
            }
        }

        #[test]
        fn the_worktree_of_a_reviewer_is_removable_once_its_slice_has_shipped(
            name in "[a-z0-9]{1,5}",
            shipped in any::<bool>(),
            branch in proptest::option::of(prop_oneof![Just("slice/g/a"), Just("feature")]),
            (prunable, locked) in any::<(bool, bool)>(),
        ) {
            let slice = |name: &str| {
                (GoalName::parse("g").expect("a goal name"), SliceName::parse(name).expect("a slice name"))
            };
            let listed = Listed {
                path: PathBuf::from(format!("/r/.claude/worktrees/review/g/a/{name}")),
                branch: branch.map(str::to_owned),
                prunable,
                locked,
                head: None,
            };
            let (goal, own) = slice("a");
            let wanted = (shipped && branch.is_none() && !prunable).then(|| Removable {
                path: listed.path.clone(),
                why: Why::SliceShipped(goal, own),
                locked,
            });
            let gone = [slice("b"), slice(if shipped { "a" } else { "c" })];
            prop_assert_eq!(
                removable(&[listed], Path::new("/r"), &[], &gone),
                wanted.into_iter().collect::<Vec<_>>()
            );
        }

        // Short segments from two letters, so that nesting and siblings such as /r/a and /r/ab
        // are drawn often.
        #[test]
        fn a_folder_holds_the_listed_worktrees_inside_it_that_do_not_go(
            entries in proptest::collection::vec(
                (proptest::collection::vec("[ab]{1,2}", 1..5), any::<bool>(), any::<bool>()),
                1..8,
            ),
            at in any::<proptest::sample::Index>(),
        ) {
            let list: Vec<Listed> = entries
                .iter()
                .map(|(segments, prunable, _)| Listed {
                    path: PathBuf::from(format!("/r/{}", segments.join("/"))),
                    branch: None,
                    prunable: *prunable,
                    locked: false,
                    head: None,
                })
                .collect();
            let going: Vec<PathBuf> = list
                .iter()
                .zip(&entries)
                .filter(|(_, (_, _, goes))| *goes)
                .map(|(listed, _)| listed.path.clone())
                .collect();
            let folder = at.get(&list).path.clone();
            let wanted: Vec<PathBuf> = list
                .iter()
                .filter(|listed| {
                    !listed.prunable
                        && listed.path.starts_with(&folder)
                        && listed.path != folder
                        && !going.contains(&listed.path)
                })
                .map(|listed| listed.path.clone())
                .collect();
            prop_assert_eq!(
                held_worktrees(&list, &folder, |path| going.iter().any(|gone| gone == path)),
                wanted
            );
        }

        #[test]
        fn a_size_is_told_in_the_largest_unit_that_keeps_it_at_least_one(
            bytes in (0_u32..64, any::<u64>()).prop_map(|(shift, bytes)| bytes >> shift),
        ) {
            let text = size_text(bytes);
            if bytes < 1_000 {
                prop_assert_eq!(text, format!("{bytes} B"));
                return Ok(());
            }
            let (number, unit) = text.split_once(' ').expect("a number and a unit");
            let (whole, tenth) = number.split_once('.').expect("one decimal");
            let (whole, tenth): (u64, u64) = (
                whole.parse().expect("a whole part"),
                tenth.parse().expect("a tenth"),
            );
            let step: u64 = match unit {
                "kB" => 1_000,
                "MB" => 1_000_000,
                "GB" => 1_000_000_000,
                "TB" => 1_000_000_000_000,
                other => return Err(TestCaseError::fail(format!("unit {other}"))),
            };
            prop_assert!(tenth < 10 && whole >= 1);
            // The decimal is cut down: the told size never exceeds the real one by a tenth.
            let told = (whole * 10 + tenth) * (step / 10);
            prop_assert!(told <= bytes && bytes < told + step / 10);
            // Largest unit: the next one up would tell less than 1.
            prop_assert!(unit == "TB" || whole < 1_000);
        }

        #[test]
        fn a_removable_line_is_relative_to_its_base_or_absolute(
            top in "/main-[a-z]{3,6}",
            id in "[a-z0-9]{1,4}",
            goal in "[a-z][a-z0-9-]{0,8}",
            slice in "[a-z][a-z0-9-]{0,8}",
            of_slice in any::<bool>(),
            locked in any::<bool>(),
            size in any::<u64>(),
        ) {
            prop_assume!(slice != "roadmap");
            let top = PathBuf::from(top);
            let (path, why) = if of_slice {
                let (goal, slice) = (
                    GoalName::parse(&goal).expect("a goal name"),
                    SliceName::parse(&slice).expect("a slice name"),
                );
                (
                    slice_worktree(&top, &goal, &slice),
                    Why::SliceShipped(goal, slice),
                )
            } else {
                (
                    top.join(".claude/worktrees").join(format!("agent-{id}")),
                    Why::AgentEnded(id.clone()),
                )
            };
            let found = Removable { path: path.clone(), why, locked };
            // Git needs force twice for a locked worktree.
            let command = |path: &str| {
                if locked {
                    format!("remove {path} -f -f")
                } else {
                    format!("remove {path} --force")
                }
            };
            let relative = path.strip_prefix(&top).expect("under the top").display().to_string();
            let named = if of_slice { format!("{goal}/{slice}") } else { format!("worktree-agent-{id}") };

            let with_base = removable_line(&found, Some(&top), size);
            prop_assert!(with_base.contains(&format!("worktree {relative}, ")), "{}", with_base);
            prop_assert!(with_base.contains(&command(&relative)), "{}", with_base);
            prop_assert!(!with_base.contains(&top.display().to_string()), "{}", with_base);
            prop_assert!(with_base.contains(&named), "{}", with_base);

            let without = removable_line(&found, None, size);
            let absolute = path.display().to_string();
            prop_assert!(without.contains(&format!("worktree {absolute}, ")), "{}", without);
            prop_assert!(without.contains(&command(&absolute)), "{}", without);
            prop_assert!(without.contains(&named), "{}", without);
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn the_output_never_has_more_lines_than_the_limit_whatever_the_worktree_lines(
            lines in proptest::collection::vec("[a-z]{1,6}", 0..8),
            worktrees in proptest::collection::vec("w[a-z]{1,6}", 0..12),
            limit in proptest::option::of(1_u64..14),
        ) {
            let out = place_worktree_lines(lines.clone(), worktrees.clone(), limit);
            if let Some(limit) = limit {
                prop_assert!(u64::try_from(out.len()).expect("a count") <= limit, "{:?}", out);
            }
            let mut whole = lines.clone();
            let first = whole.len().min(1);
            whole.splice(first..first, worktrees);
            let fits = limit.is_none_or(|limit| u64::try_from(whole.len()).expect("a count") <= limit);
            if fits {
                prop_assert_eq!(out, whole);
            } else {
                let (cut, kept) = out.split_last().expect("a cut line");
                prop_assert_eq!(kept, &whole[..kept.len()]);
                let hidden = whole.len() - kept.len();
                prop_assert_eq!(cut, &format!("… {hidden} more: shipit status --all"));
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn an_agent_worktree_is_read_from_its_path(
            parent in "(/[a-z]{1,6}){1,3}",
            id in "[a-zA-Z0-9_-]{1,20}",
        ) {
            let top = |rest: &str| PathBuf::from(format!("{parent}/{rest}"));
            prop_assert_eq!(
                agent_of_worktree(&top(&format!(".claude/worktrees/agent-{id}"))),
                Some(id.clone())
            );
            for other in [
                format!(".claude/trees/agent-{id}"),
                format!("claude/worktrees/agent-{id}"),
                format!(".claude/worktrees/work-{id}"),
                format!(".claude/worktrees/agent-{id}."),
                ".claude/worktrees/agent-".to_owned(),
            ] {
                prop_assert_eq!(agent_of_worktree(&top(&other)), None, "{}", other);
            }
        }
    }

    fn segment() -> impl Strategy<Value = String> {
        "[A-Za-z0-9_-][A-Za-z0-9._-]{0,15}"
    }

    fn refusal(name: &str) -> Result<PathBuf, String> {
        Err(format!("the worktree name \"{name}\" is not a plain name"))
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn an_agent_worktree_name_is_plain_or_refused(
            segments in proptest::collection::vec(segment(), 1..4),
            bad in proptest::sample::select(vec!["", ".", "..", ".hidden", "a b", "a:b", "é", "a\\b", "a\nb"]),
            at in 0_usize..4,
        ) {
            let top = Path::new("/r");
            let name = segments.join("/");
            prop_assert_eq!(
                agent_worktree(top, &name),
                Ok(PathBuf::from(format!("/r/.claude/worktrees/{name}")))
            );
            let mut spoiled = segments.clone();
            spoiled.insert(at.min(segments.len()), bad.to_owned());
            let spoiled = spoiled.join("/");
            prop_assert_eq!(agent_worktree(top, &spoiled), refusal(&spoiled));
        }
    }

    #[test]
    fn an_agent_worktree_name_examples_and_the_length_limit() {
        let top = Path::new("/r");
        assert_eq!(
            agent_worktree(top, "agent-a1"),
            Ok(PathBuf::from("/r/.claude/worktrees/agent-a1"))
        );
        assert_eq!(
            agent_worktree(top, "feature/auth"),
            Ok(PathBuf::from("/r/.claude/worktrees/feature/auth"))
        );
        for name in ["../x", ".x", "a//b", "", "a/", "/a"] {
            assert_eq!(agent_worktree(top, name), refusal(name), "{name:?}");
        }
        let longest = "a".repeat(200);
        assert!(agent_worktree(top, &longest).is_ok());
        let too_long = "a".repeat(201);
        assert_eq!(agent_worktree(top, &too_long), refusal(&too_long));
    }
}
