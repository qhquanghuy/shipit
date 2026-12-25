use serde::Serialize;

pub(crate) const PRIVATE_LABEL: &str = ".git/shipit/setup.toml";

// Which setup a project uses: decided here once, so every reader makes the same choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SetupSource {
    Committed,
    Private,
}

#[derive(Debug, Clone, Copy)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "four independent facts of one repository"
)]
pub(crate) struct SetupFacts {
    pub(crate) head: bool,
    pub(crate) base: bool,
    pub(crate) private: bool,
    pub(crate) recheck: bool,
}

pub(crate) const fn pick(facts: SetupFacts) -> SetupSource {
    if facts.private && !facts.head && !facts.base && !facts.recheck {
        SetupSource::Private
    } else {
        SetupSource::Committed
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    proptest! {
        #[test]
        fn the_private_setup_counts_only_when_none_is_committed_and_outside_recheck(
            head: bool,
            base: bool,
            private: bool,
            recheck: bool,
        ) {
            let facts = SetupFacts { head, base, private, recheck };
            let expected = if facts.private && !facts.head && !facts.base && !facts.recheck {
                SetupSource::Private
            } else {
                SetupSource::Committed
            };
            prop_assert_eq!(pick(facts), expected);
        }
    }
}
