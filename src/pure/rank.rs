use std::cmp::Reverse;
use std::fmt;

use serde::Serialize;

use crate::pure::agent_ledger::{Admitted, goal_runs, seconds};
use crate::pure::claude_hook::GateRole;
use crate::pure::failure::Failure;
use crate::pure::model_order::Model;
use crate::pure::setup::{Effort, Role, Setup};
use crate::pure::text::plain;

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
            plain(&worker.model)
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

// Where the author's run must be: a slice's name, or `roadmap` for a roadmap plan review, which
// is how the gate records it.
pub(crate) struct AuthorRole<'a> {
    pub(crate) goal: &'a str,
    pub(crate) slice: &'a str,
    pub(crate) role: &'a str,
}

impl AuthorRole<'_> {
    fn holds(&self, line: &Admitted) -> bool {
        line.role == self.role
            && line.goal.as_deref() == Some(self.goal)
            && line.slice.as_deref() == Some(self.slice)
    }

    fn place(&self) -> String {
        format!("{}/{}", self.goal, self.slice)
    }
}

// The record is a file anyone can edit: its text is shown plain, never as it is.
fn shown(line: &Admitted) -> String {
    match &line.effort {
        Some(effort) => format!("{}:{}", plain(&line.model), plain(effort)),
        None => plain(&line.model),
    }
}

// Only an admitted line with a run line is a run: `goal_runs` pairs through the run line, so a
// start whose call failed counts for nothing.
pub(crate) fn role_runs(log: &str, of: &AuthorRole<'_>) -> Vec<(String, Admitted)> {
    goal_runs(log, of.goal)
        .into_iter()
        .filter_map(|(agent, line)| {
            let line = line?;
            of.holds(&line).then_some((agent, line))
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pick {
    Highest,
    Newest,
}

// A run of the record. The model is its text as recorded: `rank_of` judges it as it judges a typed one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Recorded {
    pub(crate) agent: String,
    model: String,
    effort: Option<Effort>,
}

impl fmt::Display for Recorded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.effort {
            Some(effort) => write!(f, "{}:{}", plain(&self.model), effort_name(effort)),
            None => f.write_str(&plain(&self.model)),
        }
    }
}

pub(crate) fn recorded_of(agent: &str, line: &Admitted) -> Recorded {
    Recorded {
        agent: agent.to_owned(),
        model: line.model.clone(),
        effort: line.effort.as_deref().and_then(Effort::parse),
    }
}

// Every run counts, whatever its model text and effort, so no edit of the record makes a run
// vanish. The author is the highest placed run (another vendor's only when none is placed); the
// reviewer the newest, at the same time the lower place, which the rank rule judges more strictly.
// Any remaining tie goes to the later line.
pub(crate) fn pick_run(
    policy: &Setup,
    runs: &[(String, Admitted)],
    pick: Pick,
) -> Option<Recorded> {
    let place = |line: &Admitted| policy.agents.order.place(&line.model);
    let chosen = match pick {
        Pick::Highest => runs
            .iter()
            .max_by_key(|(_, line)| (place(line), seconds(&line.time))),
        Pick::Newest => runs.iter().max_by_key(|(_, line)| {
            (
                seconds(&line.time),
                Reverse(place(line).unwrap_or(u64::MAX)),
            )
        }),
    };
    chosen.map(|(agent, line)| recorded_of(agent, line))
}

// The model of the highest ranked maker run of a slice: the ceiling of its reader.
pub(crate) fn highest_maker(policy: &Setup, log: &str, goal: &str, slice: &str) -> Option<String> {
    let of = AuthorRole {
        goal,
        slice,
        role: GateRole::Maker.key(),
    };
    pick_run(policy, &role_runs(log, &of), Pick::Highest).map(|run| run.model)
}

// Effort never counts for rank, so the typed effort can change nothing the rule judges.
pub(crate) fn recorded_worker(recorded: &Recorded, typed: Option<&Worker>) -> Option<Worker> {
    Some(Worker {
        model: recorded.model.clone(),
        effort: recorded
            .effort
            .or_else(|| typed.map(|typed| typed.effort))?,
    })
}

// Effort is never compared: the receipts name the model. With no typed author nothing is compared.
pub(crate) fn author_admitted(
    author: Option<&Worker>,
    agent: &str,
    line: Option<&Admitted>,
    of: &AuthorRole<'_>,
) -> Result<(), Failure> {
    let Some(line) = line else {
        return Err(Failure::no(format!(
            "no admitted run of agent {agent} in the agent record: name the agent id that the \
             author's Agent call returned"
        )));
    };
    if !of.holds(line) {
        return Err(Failure::no(format!(
            "agent {agent} is not a {} run of {} in the agent record: name the author's run",
            of.role,
            of.place()
        )));
    }
    if let Some(author) = author.filter(|author| line.model != author.model) {
        return Err(Failure::no(format!(
            "--author {author} is not the model the gate admitted for agent {agent} ({})",
            shown(line)
        )));
    }
    Ok(())
}

// A model with no place in the order (another vendor's) is not compared.
pub(crate) fn author_not_below(
    policy: &Setup,
    author: &Worker,
    runs: &[(String, Admitted)],
    of: &AuthorRole<'_>,
) -> Result<(), Failure> {
    let Some(own) = policy.agents.order.place(&author.model) else {
        return Ok(());
    };
    let mut highest: Option<(u64, &(String, Admitted))> = None;
    for run in runs {
        let Some(place) = policy.agents.order.place(&run.1.model) else {
            continue;
        };
        if place > own && highest.is_none_or(|(best, _)| place > best) {
            highest = Some((place, run));
        }
    }
    match highest {
        None => Ok(()),
        Some((_, (agent, line))) => Err(Failure::no(format!(
            "--author {author} ranks below agent {agent} ({}), a {} run of {}: name that run",
            shown(line),
            of.role,
            of.place()
        ))),
    }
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
    use crate::pure::agent_ledger::{MakerRecord, record_line, utc_text};
    use crate::pure::testing::ranges_with;

    const GOALS: [&str; 2] = ["demo", "w2"];
    const SLICES: [&str; 3] = ["beta", "gamma", "roadmap"];
    const ROLES: [&str; 3] = ["maker", "planner", "informed_review"];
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

    // One admitted line of a call: its role, goal and slice, and the model and effort it started on.
    fn line(
        call: &str,
        (role, goal, slice): (&str, &str, &str),
        (model, effort): (&str, Option<&str>),
    ) -> Admitted {
        Admitted {
            session: "s1".to_owned(),
            call: call.to_owned(),
            role: role.to_owned(),
            model: model.to_owned(),
            effort: effort.map(str::to_owned),
            label: format!("{goal}·{slice}·{role}·{model}"),
            goal: Some(goal.to_owned()),
            slice: Some(slice.to_owned()),
            owner_model: false,
            time: "2026-11-30T00:00:00Z".to_owned(),
        }
    }

    fn log_of(records: &[MakerRecord]) -> String {
        records.iter().fold(String::new(), |mut log, record| {
            log.push_str(&record_line(record));
            log
        })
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
        fn the_roles_runs_are_its_admitted_lines_with_a_run_line(
            specs in proptest::collection::vec(
                (0..GOALS.len(), 0..SLICES.len(), 0..ROLES.len(), any::<bool>()),
                0..8,
            ),
        ) {
            let mut records = Vec::new();
            let mut expected = Vec::new();
            for (at, (goal, slice, role, run)) in specs.iter().enumerate() {
                let call = format!("c{at}");
                records.push(MakerRecord::Admitted(line(
                    &call,
                    (ROLES[*role], GOALS[*goal], SLICES[*slice]),
                    ("opus", None),
                )));
                if *run {
                    records.push(MakerRecord::Run {
                        session: "s1".to_owned(),
                        call,
                        agent: format!("a{at}"),
                    });
                    if (*goal, *slice, *role) == (0, 0, 0) {
                        expected.push(format!("a{at}"));
                    }
                }
            }
            let of = AuthorRole { goal: "demo", slice: "beta", role: "maker" };
            let found: Vec<String> = role_runs(&log_of(&records), &of)
                .into_iter()
                .map(|(agent, _)| agent)
                .collect();
            prop_assert_eq!(found, expected);
        }

        #[test]
        fn the_highest_maker_is_the_top_model_of_the_slices_maker_runs(
            specs in proptest::collection::vec(
                (0..GOALS.len(), 0..SLICES.len(), 0..ROLES.len(), 0..MODELS.len(), any::<bool>()),
                0..8,
            ),
        ) {
            let mut records = Vec::new();
            let mut top: Option<usize> = None;
            for (at, (goal, slice, role, model, run)) in specs.iter().enumerate() {
                let call = format!("c{at}");
                records.push(MakerRecord::Admitted(line(
                    &call,
                    (ROLES[*role], GOALS[*goal], SLICES[*slice]),
                    (MODELS[*model], None),
                )));
                if *run {
                    records.push(MakerRecord::Run {
                        session: "s1".to_owned(),
                        call,
                        agent: format!("a{at}"),
                    });
                    if (*goal, *slice, *role) == (0, 0, 0) {
                        top = top.max(Some(*model));
                    }
                }
            }
            let found = highest_maker(&ranges_with(&[]), &log_of(&records), "demo", "beta");
            prop_assert_eq!(found, top.map(|model| MODELS[model].to_owned()));
        }

        #[test]
        fn the_author_is_the_model_the_gate_admitted(
            author in some_worker(),
            admitted in proptest::option::of((
                0..ROLES.len(),
                0..GOALS.len(),
                0..SLICES.len(),
                0..=MODELS.len(),
                proptest::option::of("[a-z]{1,4}[\\x00-\\x1f\\x7f]{0,2}"),
            )),
        ) {
            let author = worker(&author);
            let of = AuthorRole { goal: "demo", slice: "beta", role: "maker" };
            // A hand-edited record can hold any text; the last model is such a line.
            let found = admitted.map(|(role, goal, slice, model, effort)| {
                line(
                    "c1",
                    (ROLES[role], GOALS[goal], SLICES[slice]),
                    (
                        MODELS.get(model).copied().unwrap_or("son\u{1b}[31mnet\nshipit: fake"),
                        effort.as_deref(),
                    ),
                )
            });
            let verdict = author_admitted(Some(&author), "a1", found.as_ref(), &of);
            let expected = match &found {
                None => Err(Failure::no(
                    "no admitted run of agent a1 in the agent record: name the agent id that the author's Agent call returned",
                )),
                Some(found) if !of.holds(found) => Err(Failure::no(
                    "agent a1 is not a maker run of demo/beta in the agent record: name the author's run",
                )),
                Some(found) if found.model != author.model => Err(Failure::no(format!(
                    "--author {author} is not the model the gate admitted for agent a1 ({})",
                    found.effort.as_ref().map_or_else(
                        || plain(&found.model),
                        |effort| format!("{}:{}", plain(&found.model), plain(effort)),
                    )
                ))),
                Some(_) => Ok(()),
            };
            prop_assert_eq!(verdict, expected);
        }

        #[test]
        fn an_author_below_a_run_of_its_role_is_refused(
            author in some_worker(),
            runs in proptest::collection::vec(
                (0..MODELS.len() + VENDORS.len(), 0..EFFORTS.len()),
                0..6,
            ),
        ) {
            let author = worker(&author);
            let policy = vendors();
            let of = AuthorRole { goal: "demo", slice: "beta", role: "maker" };
            let names: Vec<&str> = MODELS.iter().chain(VENDORS.iter()).copied().collect();
            let runs: Vec<(String, Admitted)> = runs
                .iter()
                .enumerate()
                .map(|(at, (model, effort))| {
                    (
                        format!("a{at}"),
                        line(
                            &format!("c{at}"),
                            ("maker", "demo", "beta"),
                            (names[*model], Some(EFFORTS[*effort])),
                        ),
                    )
                })
                .collect();
            let own = place_of(&author.model);
            let top = runs.iter().map(|(_, run)| place_of(&run.model)).max().unwrap_or(0);
            let verdict = author_not_below(&policy, &author, &runs, &of);
            if top <= own {
                prop_assert_eq!(verdict, Ok(()));
            } else {
                let (agent, run) = runs
                    .iter()
                    .find(|(_, run)| place_of(&run.model) == top)
                    .expect("the highest run");
                let effort = run.effort.as_deref().unwrap_or("");
                prop_assert_eq!(
                    verdict,
                    Err(Failure::no(format!(
                        "--author {author} ranks below agent {agent} ({}:{effort}), a maker run of demo/beta: name that run",
                        run.model
                    )))
                );
            }
        }

        #[test]
        fn the_author_is_the_highest_run_and_the_reviewer_the_newest(
            specs in proptest::collection::vec(
                (
                    0..MODELS.len() + VENDORS.len(),
                    proptest::option::of(0..EFFORTS.len()),
                    0..4i64,
                ),
                0..6,
            ),
            typed in proptest::option::of(some_worker()),
        ) {
            let policy = vendors();
            let names: Vec<&str> = MODELS.iter().chain(VENDORS.iter()).copied().collect();
            let runs: Vec<(String, Admitted)> = specs
                .iter()
                .enumerate()
                .map(|(at, (model, effort, hour))| {
                    let mut run = line(
                        &format!("c{at}"),
                        ("maker", "demo", "beta"),
                        (names[*model], effort.map(|effort| EFFORTS[effort])),
                    );
                    run.time = utc_text(hour * 3600);
                    (format!("a{at}"), run)
                })
                .collect();
            let place = |run: &Admitted| policy.agents.order.place(&run.model);
            let time = |run: &Admitted| seconds(&run.time);
            let typed = typed.map(|text| worker(&text));
            for pick in [Pick::Highest, Pick::Newest] {
                let Some(found) = pick_run(&policy, &runs, pick) else {
                    prop_assert!(runs.is_empty());
                    continue;
                };
                let (_, run) = runs
                    .iter()
                    .find(|(agent, _)| *agent == found.agent)
                    .expect("a run of the list");
                prop_assert_eq!(&found.model, &run.model);
                prop_assert_eq!(found.effort, run.effort.as_deref().and_then(Effort::parse));
                match pick {
                    Pick::Highest => {
                        let top = runs.iter().map(|(_, run)| place(run)).max().flatten();
                        prop_assert_eq!(place(run), top);
                        let newest = runs
                            .iter()
                            .filter(|(_, run)| place(run) == top)
                            .map(|(_, run)| time(run))
                            .max()
                            .flatten();
                        prop_assert_eq!(time(run), newest);
                    }
                    Pick::Newest => {
                        let latest = runs.iter().map(|(_, run)| time(run)).max().flatten();
                        prop_assert_eq!(time(run), latest);
                        let strictest = runs
                            .iter()
                            .filter(|(_, run)| time(run) == latest)
                            .map(|(_, run)| place(run).unwrap_or(u64::MAX))
                            .min();
                        prop_assert_eq!(Some(place(run).unwrap_or(u64::MAX)), strictest);
                    }
                }
                let expected = found
                    .effort
                    .or(typed.as_ref().map(|typed| typed.effort))
                    .map(|effort| Worker { model: found.model.clone(), effort });
                prop_assert_eq!(recorded_worker(&found, typed.as_ref()), expected);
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
