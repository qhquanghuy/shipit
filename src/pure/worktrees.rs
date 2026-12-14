use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt as _;
use std::path::{Path, PathBuf};

use crate::pure::goal::GoalName;
use crate::pure::roadmap::SliceName;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listed {
    pub(crate) path: PathBuf,
    pub(crate) branch: Option<String>,
    pub(crate) prunable: bool,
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
            });
        } else if let Some(last) = listed.last_mut() {
            if let Some(branch) = field.strip_prefix(b"branch refs/heads/") {
                last.branch = Some(String::from_utf8_lossy(branch).into_owned());
            } else if field == b"prunable" || field.starts_with(b"prunable ") {
                last.prunable = true;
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

    const HEAD: &str = "HEAD 0000000000000000000000000000000000000000";

    #[derive(Debug, Clone)]
    enum Shape {
        OnBranch(String),
        Detached,
        Bare,
        Prunable(String),
        Locked(String),
    }

    fn shape() -> impl Strategy<Value = Shape> {
        let branch = "[a-z][a-z0-9/-]{0,8}";
        prop_oneof![
            branch.prop_map(Shape::OnBranch),
            Just(Shape::Detached),
            Just(Shape::Bare),
            branch.prop_map(Shape::Prunable),
            branch.prop_map(Shape::Locked),
        ]
    }

    // One entry as `git worktree list --porcelain -z` writes it, and what it must read back as.
    fn porcelain(path: &str, shape: &Shape) -> (String, Listed) {
        let (fields, branch, prunable) = match shape {
            Shape::OnBranch(name) => (
                format!("{HEAD}\0branch refs/heads/{name}"),
                Some(name.clone()),
                false,
            ),
            Shape::Detached => (format!("{HEAD}\0detached"), None, false),
            Shape::Bare => ("bare".to_owned(), None, false),
            Shape::Prunable(name) => (
                format!(
                    "{HEAD}\0branch refs/heads/{name}\0prunable gitdir file points to a missing location"
                ),
                Some(name.clone()),
                true,
            ),
            Shape::Locked(name) => (
                format!("{HEAD}\0branch refs/heads/{name}\0locked in use"),
                Some(name.clone()),
                false,
            ),
        };
        (
            format!("worktree {path}\0{fields}\0\0"),
            Listed {
                path: PathBuf::from(path),
                branch,
                prunable,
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
            entries in proptest::collection::vec(("/[a-z \n]{1,8}", shape()), 0..5),
        ) {
            let written: Vec<(String, Listed)> = entries
                .iter()
                .map(|(path, shape)| porcelain(path, shape))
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
    fn the_main_working_copy_holding_the_branch_is_told_by_its_path() {
        let list = [Listed {
            path: PathBuf::from("/r"),
            branch: Some("slice/g/a".to_owned()),
            prunable: false,
        }];
        assert_eq!(
            maker_place(&list, "slice/g/a", Path::new("/r/.shipit/wt/g/a")),
            MakerPlace::HeldElsewhere(PathBuf::from("/r"))
        );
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
