use std::fmt;

use serde::Serialize;

use crate::pure::failure::Failure;
use crate::pure::model_order::Model;
use crate::pure::setup::{Effort, Role, Setup};

pub(crate) const fn effort_name(effort: Effort) -> &'static str {
    match effort {
        Effort::Low => "low",
        Effort::Medium => "medium",
        Effort::High => "high",
        Effort::Xhigh => "xhigh",
        Effort::Max => "max",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Worker {
    pub(crate) model: String,
    pub(crate) effort: Effort,
}

impl fmt::Display for Worker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.model, effort_name(self.effort))
    }
}

pub(crate) fn parse_worker(text: &str) -> Option<Worker> {
    let (model, effort) = text.split_once(':')?;
    Some(Worker {
        model: Model::parse(model)?.as_str().to_owned(),
        effort: Effort::parse(effort)?,
    })
}

// A model of another vendor has no place in the order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Rank {
    pub(crate) model: String,
    pub(crate) effort: Effort,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) place: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Basis {
    Above,
    Same,
    OtherVendor,
}

impl fmt::Display for Basis {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Above => "above",
            Self::Same => "same",
            Self::OtherVendor => "other-vendor",
        })
    }
}

fn rank_of(policy: &Setup, worker: &Worker) -> Result<Rank, Failure> {
    let place = policy.agents.order.place(&worker.model);
    let vendor = policy
        .agents
        .other_vendors
        .iter()
        .any(|model| model.as_str() == worker.model);
    if place.is_none() && !vendor {
        return Err(Failure::usage(format!(
            "\"{}\" is not a model of the setup's order or of agents.other_vendors",
            worker.model
        )));
    }
    Ok(Rank {
        model: worker.model.clone(),
        effort: worker.effort,
        place,
    })
}

// Rank is the model's place in the order; effort never counts. The same model is `Same` before
// the vendor rule is looked at, so a vendor model against itself is `Same`.
pub(crate) fn rank_verdict(
    policy: &Setup,
    author: &Worker,
    by: &Worker,
) -> Result<(Rank, Rank, Basis), Failure> {
    let author_rank = rank_of(policy, author)?;
    let by_rank = rank_of(policy, by)?;
    let basis = match (author_rank.place, by_rank.place) {
        _ if author.model == by.model => Basis::Same,
        (Some(first), Some(second)) if second > first => Basis::Above,
        (Some(_), Some(_)) => {
            return Err(Failure::no(format!(
                "{by} ranks below its author {author} in the setup's order: use {} or a model \
                 above it",
                author.model
            )));
        }
        (None, _) | (_, None) => Basis::OtherVendor,
    };
    Ok((author_rank, by_rank, basis))
}

// The author is the setup's role when its model is one the role lists.
pub(crate) fn role_notice(name: &str, role: &Role, author: &Worker, rank: &Rank) -> Option<String> {
    if role.models.iter().any(|model| model.as_str() == rank.model) {
        return None;
    }
    let models = role
        .models
        .iter()
        .map(Model::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    Some(format!(
        "--author {author} is not the setup's {name} (models {models})"
    ))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use toml::Value;

    use super::*;
    use crate::pure::testing::ranges_with;

    const MODELS: [&str; 4] = ["haiku", "sonnet", "opus", "fable"];
    const VENDORS: [&str; 2] = ["gpt", "mini"];
    const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

    fn worker(text: &str) -> Worker {
        parse_worker(text).expect("a worker")
    }

    fn place_of(model: &str) -> u64 {
        MODELS
            .iter()
            .position(|name| *name == model)
            .map_or(0, |index| u64::try_from(index).unwrap_or(0) + 1)
    }

    fn some_worker() -> impl Strategy<Value = String> {
        (0..MODELS.len(), 0..EFFORTS.len())
            .prop_map(|(model, effort)| format!("{}:{}", MODELS[model], EFFORTS[effort]))
    }

    fn model_of(text: &str) -> &str {
        text.split_once(':').map_or(text, |(model, _)| model)
    }

    fn with_effort(text: &str, effort: &str) -> String {
        format!("{}:{effort}", model_of(text))
    }

    fn exit_of(failure: &Failure) -> u8 {
        failure.exit.code()
    }

    fn vendors() -> Setup {
        let names = VENDORS
            .iter()
            .map(|name| Value::String((*name).to_owned()))
            .collect();
        ranges_with(&[("agents.other_vendors", Value::Array(names))])
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn rank_is_the_place_in_the_order_and_effort_never_counts(
            author in some_worker(),
            by in some_worker(),
        ) {
            let policy = ranges_with(&[]);
            let judge = |author: &str, by: &str| rank_verdict(&policy, &worker(author), &worker(by));
            let (author_place, by_place) = (place_of(model_of(&author)), place_of(model_of(&by)));
            match judge(&author, &by) {
                Ok((author_rank, by_rank, basis)) => {
                    let expected = if author_place == by_place { Basis::Same } else { Basis::Above };
                    prop_assert!(by_place >= author_place);
                    prop_assert_eq!(basis, expected);
                    prop_assert_eq!(
                        (author_rank.place, by_rank.place),
                        (Some(author_place), Some(by_place))
                    );
                }
                Err(failure) => {
                    prop_assert!(by_place < author_place);
                    prop_assert_eq!(exit_of(&failure), 1);
                }
            }
            let verdict = |author: &str, by: &str| {
                judge(author, by).map(|(_, _, basis)| basis).map_err(|failure| exit_of(&failure))
            };
            for effort in EFFORTS {
                prop_assert_eq!(
                    verdict(&with_effort(&author, effort), &with_effort(&by, effort)),
                    verdict(&author, &by)
                );
            }
        }

        #[test]
        fn another_vendors_model_is_independent_and_any_other_name_is_refused(
            ours in 0..MODELS.len(),
            vendor in 0..VENDORS.len(),
            other in 0..VENDORS.len(),
            unknown in "[a-z]{1,6}",
            vendor_first in any::<bool>(),
        ) {
            let policy = vendors();
            let judge = |author: &str, by: &str| {
                rank_verdict(&policy, &worker(&format!("{author}:high")), &worker(&format!("{by}:high")))
            };
            let (mine, theirs) = (MODELS[ours], VENDORS[vendor]);
            let (author, by) = if vendor_first { (theirs, mine) } else { (mine, theirs) };
            let (author_rank, by_rank, basis) = judge(author, by).expect("a vendor model");
            prop_assert_eq!(basis, Basis::OtherVendor);
            prop_assert_eq!(
                (author_rank.place.is_none(), by_rank.place.is_none()),
                (vendor_first, !vendor_first)
            );
            let same = judge(theirs, theirs).expect("the same vendor model");
            prop_assert_eq!((same.2, same.0.place), (Basis::Same, None));
            let apart = judge(theirs, VENDORS[other]).expect("two vendor models");
            prop_assert_eq!(apart.2, if vendor == other { Basis::Same } else { Basis::OtherVendor });
            prop_assume!(!MODELS.contains(&unknown.as_str()) && !VENDORS.contains(&unknown.as_str()));
            for known in [mine, theirs] {
                for (author, by) in [(unknown.as_str(), known), (known, unknown.as_str())] {
                    let failure = judge(author, by).expect_err("a name in neither list");
                    prop_assert_eq!(exit_of(&failure), 2);
                }
            }
        }

        #[test]
        fn worker_text_parses_iff_model_colon_effort(
            model in "[a-z]{1,6}",
            effort in 0..EFFORTS.len(),
        ) {
            let text = format!("{model}:{}", EFFORTS[effort]);
            let parsed = parse_worker(&text).expect("parses");
            prop_assert_eq!(parsed.to_string(), text);
            for bad in [
                format!("{model}{}", EFFORTS[effort]),
                format!("{model}:fast"),
                format!("{model}:{}@4", EFFORTS[effort]),
                format!("{model}@4:{}", EFFORTS[effort]),
                format!(":{}", EFFORTS[effort]),
                format!("{model}\u{1b}[31m:{}", EFFORTS[effort]),
            ] {
                prop_assert_eq!(parse_worker(&bad), None);
            }
        }
    }

    #[test]
    fn the_notice_names_the_roles_models() {
        let policy = ranges_with(&[]);
        let notice = |name: &str, role: &Role, author: &str| {
            let author = worker(author);
            let rank = rank_of(&policy, &author).expect("in the order");
            role_notice(name, role, &author, &rank)
        };
        let roles = &policy.agents.roles;
        assert_eq!(
            notice("maker", &roles.maker, "fable:high"),
            Some("--author fable:high is not the setup's maker (models sonnet, opus)".to_owned())
        );
        assert_eq!(notice("maker", &roles.maker, "opus:low"), None);
        assert_eq!(
            notice("planner", &roles.planner, "sonnet:high"),
            Some("--author sonnet:high is not the setup's planner (models opus)".to_owned())
        );
    }
}
