// The lead only fast-forwards the base; the change is made on a branch of its own, so a receipt
// names who made it. A detached HEAD (a rebase stop, an amend) is no commit on the base.

use crate::pure::base::BranchName;

pub(crate) fn refusal(branch: Option<&str>, base: &BranchName) -> Option<String> {
    (branch == Some(base.as_str())).then(|| {
        format!(
            "this is the base branch {base}, which only moves by fast-forward; make the change on a branch of its own: git switch -c plain/<name> (or a slice/* branch), then commit there"
        )
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::pure::testing::name;

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn only_a_commit_on_the_base_is_refused(
            base in "[a-z][a-z0-9-]{0,8}",
            other in "[a-z][a-z0-9/-]{0,8}",
        ) {
            let base = name(&base);
            let refused = refusal(Some(base.as_str()), &base);
            prop_assert!(refused.is_some_and(|text| text.contains(base.as_str())));
            prop_assert_eq!(refusal(None, &base), None);
            prop_assume!(other != base.as_str());
            prop_assert_eq!(refusal(Some(&other), &base), None);
        }
    }
}
