// Which setup a project uses: decided here once, so every reader makes the same choice.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "load_chosen calls pick from the next commits")
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SetupSource {
    Committed,
    Private,
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "load_chosen calls pick from the next commits")
)]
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

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "load_chosen calls pick from the next commits")
)]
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
