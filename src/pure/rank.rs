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

// `<model>:<effort>`, or `<model>:<effort>@<tier>` as old receipts wrote a stand-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Worker {
    pub(crate) model: String,
    pub(crate) effort: Effort,
    pub(crate) stands_in: Option<u64>,
}

impl fmt::Display for Worker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.model, effort_name(self.effort))?;
        match self.stands_in {
            Some(tier) => write!(f, "@{tier}"),
            None => Ok(()),
        }
    }
}

pub(crate) fn parse_worker(text: &str) -> Option<Worker> {
    let (head, tier) = match text.split_once('@') {
        Some((head, tier)) => (head, Some(tier)),
        None => (text, None),
    };
    let stands_in = match tier {
        Some(digits) if digits.bytes().all(|b| b.is_ascii_digit()) => Some(digits.parse().ok()?),
        Some(_) => return None,
        None => None,
    };
    let (model, effort) = head.split_once(':')?;
    let plain = !model.is_empty() && !model.contains(|c: char| c.is_whitespace() || c.is_control());
    plain.then_some(Worker {
        model: model.to_owned(),
        effort: Effort::parse(effort)?,
        stands_in,
    })
}

// `tier` holds the model's place in the order and `stand_in` is always false: receipts keep the
// fields they were written with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Rank {
    pub(crate) model: String,
    pub(crate) effort: Effort,
    pub(crate) tier: u64,
    pub(crate) stand_in: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Basis {
    Tier,
    Fresh,
}

impl fmt::Display for Basis {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Tier => "tier",
            Self::Fresh => "fresh",
        })
    }
}

fn rank_of(policy: &Setup, worker: &Worker) -> Result<Rank, Failure> {
    if worker.stands_in.is_some() {
        return Err(Failure::usage(format!(
            "{worker}: the setup has no stand-ins; name the model that ran"
        )));
    }
    let place = policy.agents.order.place(&worker.model).ok_or_else(|| {
        Failure::usage(format!(
            "\"{}\" is not a model in the setup's order",
            worker.model
        ))
    })?;
    Ok(Rank {
        model: worker.model.clone(),
        effort: worker.effort,
        tier: place,
        stand_in: false,
    })
}

fn fresh_allowed(policy: &Setup, author: &Worker, by: &Worker) -> bool {
    policy
        .agents
        .order
        .top()
        .is_some_and(|top| top.as_str() == author.model && top.as_str() == by.model)
}

// Rank is the model's place in the order; effort never counts. The order of the rules is the order
// of the messages a worker sees (docs: `shipit help receipt`).
pub(crate) fn rank_verdict(
    policy: &Setup,
    author: &Worker,
    by: &Worker,
    fresh: bool,
    role: (&str, &Role),
) -> Result<(Rank, Rank, Basis), Failure> {
    let author_rank = rank_of(policy, author)?;
    let by_rank = rank_of(policy, by)?;
    if fresh && !fresh_allowed(policy, author, by) {
        return Err(Failure::usage(
            "--fresh is only for a reviewer on the author's model when that model is the top of \
             the setup's order",
        ));
    }
    if author.model == by.model && fresh {
        return Ok((author_rank, by_rank, Basis::Fresh));
    }
    if by_rank.tier <= author_rank.tier {
        return Err(Failure::no(format!(
            "{by} does not rank above {author} (rank {} in the setup's order): use a model \
             higher in the order",
            author_rank.tier
        )));
    }
    // A false `--author` gains nothing: the reviewer also outranks the setup's own role. Fail
    // closed (owner): the gate admits the role on any model of its list, and a receipt does not
    // yet record which one ran, so the reviewer must outrank the highest; ranks-recorded replaces
    // this with the model the gate admitted.
    let (name, role) = role;
    let highest = role
        .models
        .iter()
        .filter_map(|model| {
            policy
                .agents
                .order
                .place(model.as_str())
                .map(|place| (place, model))
        })
        .max_by_key(|(place, _)| *place)
        .unwrap_or((u64::MAX, &role.default.model));
    if by_rank.tier <= highest.0 {
        return Err(Failure::no(format!(
            "{by} does not rank above the setup's {name} (highest model {}): use a model higher \
             in the order",
            highest.1.as_str()
        )));
    }
    Ok((author_rank, by_rank, Basis::Tier))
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
    use crate::pure::testing::{ranges_with, setup_with};

    const MODELS: [&str; 4] = ["haiku", "sonnet", "opus", "fable"];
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

    fn models_value(models: &[&str]) -> Value {
        Value::Array(
            models
                .iter()
                .map(|model| Value::String((*model).to_owned()))
                .collect(),
        )
    }

    fn text(value: &str) -> Value {
        Value::String(value.to_owned())
    }

    // The verdict for a work review: the setup's maker is the role.
    fn judged(
        policy: &Setup,
        author: &Worker,
        by: &Worker,
        fresh: bool,
    ) -> Result<(Rank, Rank, Basis), Failure> {
        rank_verdict(
            policy,
            author,
            by,
            fresh,
            ("maker", &policy.agents.roles.maker),
        )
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
            role_models in proptest::sample::subsequence(MODELS.to_vec(), 1..=MODELS.len()),
            default_index in 0..MODELS.len(),
            role_name in proptest::sample::select(vec!["planner", "maker"]),
        ) {
            let default_model = role_models
                .get(default_index % role_models.len())
                .copied()
                .unwrap_or("haiku");
            let default = format!("{default_model}:low");
            let highest = role_models.iter().map(|model| place_of(model)).max().unwrap_or(0);
            let policy = ranges_with(&[
                (&format!("agents.roles.{role_name}.models"), models_value(&role_models)),
                (&format!("agents.roles.{role_name}.default"), text(&default)),
            ]);
            let role = if role_name == "planner" {
                &policy.agents.roles.planner
            } else {
                &policy.agents.roles.maker
            };
            let judge = |author: &str, by: &str| {
                rank_verdict(&policy, &worker(author), &worker(by), false, (role_name, role))
            };
            let by_place = place_of(model_of(&by));
            let passes = by_place > place_of(model_of(&author)) && by_place > highest;
            match judge(&author, &by) {
                Ok((_, by_rank, basis)) => {
                    prop_assert!(passes);
                    prop_assert_eq!((basis, by_rank.tier, by_rank.stand_in), (Basis::Tier, by_place, false));
                }
                Err(failure) => {
                    prop_assert!(!passes);
                    prop_assert_eq!(exit_of(&failure), 1);
                }
            }
            for effort in EFFORTS {
                let moved = judge(&with_effort(&author, effort), &with_effort(&by, effort));
                prop_assert_eq!(moved.is_ok(), passes);
            }
        }

        #[test]
        fn a_build_plan_reviewer_at_or_below_the_planners_rank_is_refused(
            by in some_worker(),
            planner_model in 0..MODELS.len(),
            author in some_worker(),
        ) {
            // The default is the lowest model; the highest of the list is what the reviewer must pass.
            let listed = MODELS.get(..=planner_model).unwrap_or(&MODELS);
            let policy = ranges_with(&[
                ("agents.roles.planner.models", models_value(listed)),
                ("agents.roles.planner.default", text("haiku:high")),
            ]);
            let judge = |author: &str| {
                rank_verdict(
                    &policy,
                    &worker(author),
                    &worker(&by),
                    false,
                    ("planner", &policy.agents.roles.planner),
                )
            };
            let by_place = place_of(model_of(&by));
            let above_planner = by_place > place_of(MODELS[planner_model]);
            if !above_planner {
                let failure = judge(&author).expect_err("not above the planner");
                prop_assert_eq!(exit_of(&failure), 1);
            }
            prop_assert_eq!(judge("haiku:low").is_ok(), above_planner && by_place > 1);
        }

        #[test]
        fn a_pass_on_the_authors_model_needs_fresh_and_the_top_model(
            model in 0..MODELS.len(),
            author_effort in 0..EFFORTS.len(),
            by_effort in 0..EFFORTS.len(),
            other in 0..MODELS.len(),
        ) {
            let policy = setup_with(&[]);
            let author = worker(&format!("{}:{}", MODELS[model], EFFORTS[author_effort]));
            let by = worker(&format!("{}:{}", MODELS[model], EFFORTS[by_effort]));
            let plain = judged(&policy, &author, &by, false).expect_err("the same model");
            prop_assert_eq!(exit_of(&plain), 1);
            let fresh = judged(&policy, &author, &by, true);
            if MODELS[model] == "fable" {
                prop_assert_eq!(fresh.map(|(_, _, basis)| basis), Ok(Basis::Fresh));
            } else {
                prop_assert_eq!(fresh.map_err(|failure| exit_of(&failure)), Err(2));
            }
            prop_assume!(other != model);
            let apart = worker(&format!("{}:{}", MODELS[other], EFFORTS[by_effort]));
            let mixed = judged(&policy, &author, &apart, true);
            prop_assert_eq!(mixed.map_err(|failure| exit_of(&failure)).err(), Some(2));
        }

        #[test]
        fn worker_text_parses_iff_model_colon_effort_with_optional_tier(
            model in "[a-z]{1,6}",
            effort in 0..5_usize,
            tier in proptest::option::of(1..9_u64),
        ) {
            let names = ["low", "medium", "high", "xhigh", "max"];
            let text = match tier {
                Some(tier) => format!("{model}:{}@{tier}", names[effort]),
                None => format!("{model}:{}", names[effort]),
            };
            let parsed = parse_worker(&text).expect("parses");
            prop_assert_eq!(parsed.stands_in, tier);
            prop_assert_eq!(parsed.to_string(), text);
            for bad in [format!("{model}{}", names[effort]), format!("{model}:fast"), format!("{model}:high@x"), format!(":{}", names[effort]), format!("{model}\u{1b}[31m:{}", names[effort])] {
                prop_assert_eq!(parse_worker(&bad), None);
            }
        }
    }

    #[test]
    fn the_examples_on_the_0_1_0_fixture() {
        let policy = setup_with(&[]);
        let refused = |author: &str, by: &str| {
            judged(&policy, &worker(author), &worker(by), false).expect_err("refused")
        };
        assert_eq!(
            refused("opus:high", "sonnet:high"),
            Failure::no(
                "sonnet:high does not rank above opus:high (rank 3 in the setup's order): use a model higher in the order"
            )
        );
        assert_eq!(
            refused("haiku:low", "sonnet:max"),
            Failure::no(
                "sonnet:max does not rank above the setup's maker (highest model sonnet): use a model higher in the order"
            )
        );
        let (_, _, basis) = judged(&policy, &worker("sonnet:high"), &worker("opus:low"), false)
            .expect("a later model");
        assert_eq!(basis, Basis::Tier);
    }

    #[test]
    fn a_setup_refuses_a_model_outside_its_order_and_any_tier_tag() {
        let policy = setup_with(&[]);
        let outside = judged(&policy, &worker("gpt:low"), &worker("opus:low"), false);
        assert_eq!(
            outside.expect_err("not in the order"),
            Failure::usage("\"gpt\" is not a model in the setup's order")
        );
        let tagged = judged(&policy, &worker("haiku:low"), &worker("opus:high@4"), false);
        assert_eq!(
            tagged.expect_err("a stand-in"),
            Failure::usage("opus:high@4: the setup has no stand-ins; name the model that ran")
        );
    }

    #[test]
    fn a_fresh_pass_skips_the_role_check_on_a_role_at_the_top() {
        let policy = ranges_with(&[
            (
                "agents.roles.planner.models",
                Value::Array(vec![text("fable")]),
            ),
            ("agents.roles.planner.default", text("fable:high")),
        ]);
        let judge = |fresh: bool| {
            rank_verdict(
                &policy,
                &worker("fable:high"),
                &worker("fable:high"),
                fresh,
                ("planner", &policy.agents.roles.planner),
            )
        };
        assert_eq!(judge(true).map(|(_, _, basis)| basis), Ok(Basis::Fresh));
        assert_eq!(
            judge(false).map_err(|failure| exit_of(&failure)).err(),
            Some(1)
        );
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
