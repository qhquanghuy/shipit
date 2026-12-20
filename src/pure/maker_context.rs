use std::fmt;

use crate::pure::roadmap::SliceName;
use crate::pure::run_record::RunLine;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ContextSize {
    pub(crate) input: u64,
    pub(crate) cache_write: u64,
    pub(crate) cache_read: u64,
}

impl ContextSize {
    pub(crate) const fn total(&self) -> u64 {
        self.input
            .saturating_add(self.cache_write)
            .saturating_add(self.cache_read)
    }
}

// None: the transcript, or the session that holds it, could not be read.
#[derive(Debug)]
pub(crate) struct MakerContext {
    pub(crate) agent: String,
    pub(crate) size: Option<ContextSize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NextMaker {
    Same,
    New,
}

#[derive(Debug)]
pub(crate) struct MakerView {
    agent: String,
    next: NextMaker,
    size: Option<ContextSize>,
    limit: u64,
}

impl MakerView {
    pub(crate) fn of(context: &MakerContext, limit: u64) -> Self {
        Self {
            agent: context.agent.clone(),
            next: next_maker(context.size.as_ref(), limit),
            size: context.size,
            limit,
        }
    }
}

impl fmt::Display for MakerView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.size {
            Some(size) => {
                let word = match self.next {
                    NextMaker::Same => "same",
                    NextMaker::New => "new",
                };
                write!(
                    f,
                    "Maker: {word} (context {} tokens, limit {}: input {}, cache write {}, cache read {})",
                    size.total(),
                    self.limit,
                    size.input,
                    size.cache_write,
                    size.cache_read
                )
            }
            None => write!(
                f,
                "Maker: new (the context of agent {} could not be read)",
                self.agent
            ),
        }
    }
}

pub(crate) fn next_maker(size: Option<&ContextSize>, limit: u64) -> NextMaker {
    match size {
        Some(size) if size.total() <= limit => NextMaker::Same,
        Some(_) | None => NextMaker::New,
    }
}

// The newest maker run of the slice; on the same time the later line.
pub(crate) fn last_maker<'a>(runs: &'a [RunLine], slice: &SliceName) -> Option<&'a RunLine> {
    runs.iter()
        .filter(|run| {
            run.role == "maker"
                && run.slice.as_deref().and_then(SliceName::parse).as_ref() == Some(slice)
        })
        .fold(None, |held: Option<&RunLine>, run| {
            held.filter(|older| older.time > run.time).or(Some(run))
        })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::pure::run_record::run_line;

    fn part() -> impl Strategy<Value = u64> {
        prop_oneof![0..=u64::from(u32::MAX), (u64::MAX - 1000)..=u64::MAX]
    }

    fn sizes() -> impl Strategy<Value = ContextSize> {
        (part(), part(), part()).prop_map(|(input, cache_write, cache_read)| ContextSize {
            input,
            cache_write,
            cache_read,
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn the_same_maker_goes_on_iff_its_context_is_within_the_limit(
            size in sizes(),
            far in 1..u64::MAX,
            delta in -2_i64..=2,
            near in any::<bool>(),
        ) {
            let sum = u128::from(size.input) + u128::from(size.cache_write) + u128::from(size.cache_read);
            // A limit at the sum or next to it, so that the boundary is drawn often.
            let limit = if near {
                size.total().saturating_add_signed(delta).clamp(1, u64::MAX - 1)
            } else {
                far
            };
            let wanted = if sum <= u128::from(limit) { NextMaker::Same } else { NextMaker::New };
            prop_assert_eq!(next_maker(Some(&size), limit), wanted);
            prop_assert_eq!(next_maker(None, limit), NextMaker::New);
            // The boundary is stated in every case, not only when the draw lands on it.
            if let Ok(at) = u64::try_from(sum) {
                prop_assert_eq!(next_maker(Some(&size), at), NextMaker::Same);
                if let Some(below) = at.checked_sub(1) {
                    prop_assert_eq!(next_maker(Some(&size), below), NextMaker::New);
                }
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn the_last_maker_is_the_newest_maker_run_of_the_slice(
            sent in proptest::collection::vec((0_usize..3, 0_usize..3, 0_u8..4), 0..10),
        ) {
            let roles = ["maker", "informed_review", "lead"];
            let slices = [Some("alpha"), Some("beta"), None];
            let lines: Vec<RunLine> = sent
                .iter()
                .enumerate()
                .map(|(at, (role, slice, time))| {
                    run_line(
                        (&format!("s{at}"), "a1"),
                        roles[*role],
                        ("demo", slices[*slice]),
                        &format!("2026-11-29T10:0{time}:00Z"),
                    )
                })
                .collect();
            let wanted = sent
                .iter()
                .enumerate()
                .filter(|(_at, (role, slice, _time))| *role == 0 && *slice == 0)
                .max_by_key(|(at, (_role, _slice, time))| (*time, *at))
                .map(|(at, _sent)| format!("s{at}"));
            let alpha = SliceName::parse("alpha").expect("a slice name");
            prop_assert_eq!(
                last_maker(&lines, &alpha).map(|found| found.session.clone()),
                wanted
            );
        }
    }

    #[test]
    fn the_maker_note_texts() {
        let size = ContextSize {
            input: 2,
            cache_write: 300,
            cache_read: 1200,
        };
        let same = MakerView::of(
            &MakerContext {
                agent: "a1".to_owned(),
                size: Some(size),
            },
            300_000,
        );
        assert_eq!(
            same.to_string(),
            "Maker: same (context 1502 tokens, limit 300000: input 2, cache write 300, cache read 1200)"
        );
        let unread = MakerView::of(
            &MakerContext {
                agent: "a1".to_owned(),
                size: None,
            },
            300_000,
        );
        assert_eq!(
            unread.to_string(),
            "Maker: new (the context of agent a1 could not be read)"
        );
    }
}
