// A pushed slice branch only grows: its commits were reviewed, and a receipt is keyed by the
// change. The owner brings it up to date, so the lead neither rewrites it nor merges into it.

pub(crate) fn refusal(branch: &str, rewritten: bool, merges: bool) -> Option<String> {
    if rewritten {
        return Some(format!(
            "push blocked: this would rewrite {branch}, which was pushed and reviewed; push only new commits on top (no rebase, no force-push)"
        ));
    }
    merges.then(|| {
        format!(
            "push blocked: the new commits of {branch} hold a merge commit; the owner brings a pushed branch up to date, so do not merge the base into it"
        )
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn only_a_branch_that_grows_without_merges_passes(
            branch in "slice/[a-z]{1,6}/[a-z]{1,6}",
            rewritten in any::<bool>(),
            merges in any::<bool>(),
        ) {
            let refused = refusal(&branch, rewritten, merges);
            prop_assert_eq!(refused.is_none(), !rewritten && !merges);
            prop_assert!(refused.iter().all(|text| text.contains(&branch)));
            if rewritten {
                prop_assert!(refused.is_some_and(|text| text.contains("rewrite")));
            }
        }
    }
}
