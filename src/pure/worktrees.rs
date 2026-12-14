#![cfg_attr(
    not(test),
    expect(dead_code, reason = "stand-in until the code commit")
)]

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

pub(crate) fn parse_list(_bytes: &[u8]) -> Vec<Listed> {
    Vec::new()
}

pub(crate) fn main_top(_common: &Path, top: &Path) -> PathBuf {
    top.to_path_buf()
}

pub(crate) fn slice_worktree(main_top: &Path, _goal: &GoalName, slice: &SliceName) -> PathBuf {
    main_top.join(".shipit").join("wt").join(slice.to_string())
}

pub(crate) fn maker_place(_list: &[Listed], _branch: &str, _slice_path: &Path) -> MakerPlace {
    MakerPlace::Make
}

pub(crate) fn place_text(_place: &MakerPlace, _branch: &str, _slice_path: &Path) -> Option<String> {
    None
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
}
