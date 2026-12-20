use std::collections::BTreeSet;

use crate::pure::goal::GoalName;
use crate::pure::repo_path::RepoPath;
use crate::pure::roadmap::SliceName;
use crate::pure::text::comma_list;

pub(crate) struct Owner<'a> {
    pub(crate) goal: &'a GoalName,
    pub(crate) slice: &'a SliceName,
    pub(crate) owns: &'a [RepoPath],
}

// A path of one side that equals, lies under or lies above a path of the other, written as the
// narrower of the two.
fn shared<'a>(mine: &'a [RepoPath], theirs: &'a [RepoPath]) -> BTreeSet<&'a str> {
    mine.iter()
        .flat_map(|path| theirs.iter().map(move |other| (path, other)))
        .filter(|(path, other)| path.touches(other.as_str().as_bytes()))
        .map(|(path, other)| {
            if path.as_str().len() >= other.as_str().len() {
                path.as_str()
            } else {
                other.as_str()
            }
        })
        .collect()
}

// Slices of different goals are ordered by no `after`, so the roadmap check cannot see them.
pub(crate) fn overlap_refusal(this: &Owner<'_>, started: &[Owner<'_>]) -> Option<String> {
    started.iter().find_map(|other| {
        let paths = shared(this.owns, other.owns);
        (!paths.is_empty()).then(|| {
            let (mine, theirs) = (
                format!("{}/{}", this.goal, this.slice),
                format!("{}/{}", other.goal, other.slice),
            );
            format!(
                "{mine} and {theirs} own overlapping paths ({}): wait for {theirs} to ship",
                comma_list(paths)
            )
        })
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn paths(prefix: &'static str) -> impl Strategy<Value = Vec<RepoPath>> {
        proptest::collection::vec("[a-c]{1,2}(/[a-c]{1,2}){0,2}", 1..4).prop_map(move |texts| {
            texts
                .iter()
                .filter_map(|text| RepoPath::parse(&format!("{prefix}/{text}")))
                .collect()
        })
    }

    fn names() -> (GoalName, SliceName, GoalName, SliceName) {
        (
            GoalName::parse("g1").expect("a goal name"),
            SliceName::parse("one").expect("a slice name"),
            GoalName::parse("g2").expect("a goal name"),
            SliceName::parse("two").expect("a slice name"),
        )
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn what_is_shared_does_not_depend_on_the_side(
            a in paths("src"),
            b in paths("src"),
        ) {
            prop_assert_eq!(shared(&a, &b), shared(&b, &a));
        }

        #[test]
        fn paths_under_different_folders_never_refuse(
            a in paths("left"),
            b in paths("right"),
        ) {
            let (g1, s1, g2, s2) = names();
            let this = Owner { goal: &g1, slice: &s1, owns: &a };
            let other = Owner { goal: &g2, slice: &s2, owns: &b };
            prop_assert_eq!(overlap_refusal(&this, &[other]), None);
        }

        #[test]
        fn a_refusal_names_both_slices_and_the_shared_paths(
            a in paths("src"),
            b in paths("src"),
        ) {
            let (g1, s1, g2, s2) = names();
            let this = Owner { goal: &g1, slice: &s1, owns: &a };
            let other = Owner { goal: &g2, slice: &s2, owns: &b };
            let said = overlap_refusal(&this, &[other]);
            let common = shared(&a, &b);
            match said {
                None => prop_assert!(common.is_empty()),
                Some(text) => {
                    prop_assert!(text.starts_with("g1/one and g2/two own overlapping paths ("));
                    prop_assert!(text.ends_with("): wait for g2/two to ship"));
                    for path in common {
                        prop_assert!(text.contains(path));
                    }
                }
            }
        }

        #[test]
        fn a_folder_overlaps_the_files_under_it(
            folder in paths("src"),
            file in "[a-c]{1,2}",
        ) {
            let inside: Vec<RepoPath> = folder
                .iter()
                .filter_map(|path| RepoPath::parse(&format!("{path}/{file}")))
                .collect();
            prop_assert!(!shared(&folder, &inside).is_empty());
        }
    }
}
