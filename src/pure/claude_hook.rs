// What the hooks of Claude Code hand in and expect back: the part of a hook event the gates
// read, and the one decision object they may print. Only the fields an event needs are read.

use std::path::PathBuf;

use serde_json::{Value, json};

use crate::pure::agent_ledger::{branch_line, safe_id};
use crate::pure::model_order::{Choice, Model};
use crate::pure::setup::{Role, Roles};

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct HookInput {
    pub(crate) tool_name: Option<String>,
    pub(crate) tool_input: Option<Value>,
    pub(crate) cwd: PathBuf,
    pub(crate) event: String,
    pub(crate) session_id: Option<String>,
    pub(crate) tool_use_id: Option<String>,
    pub(crate) agent_id: Option<String>,
    pub(crate) agent_type: Option<String>,
    pub(crate) launched_agent: Option<String>,
    pub(crate) source: Option<String>,
    pub(crate) background_subagents: Option<usize>,
}

// Only the folder is required: every other field is read by the event that needs it, so a
// missing one is that event's bad input and never another's.
pub(crate) fn parse_input(bytes: &[u8]) -> Result<HookInput, String> {
    let value: Value = serde_json::from_slice(bytes).map_err(|why| format!("not JSON: {why}"))?;
    let object = value.as_object().ok_or("not a JSON object")?;
    let cwd = object
        .get("cwd")
        .and_then(Value::as_str)
        .filter(|cwd| !cwd.is_empty())
        .ok_or("no cwd")?;
    let text = |key: &str| object.get(key).and_then(Value::as_str).map(str::to_owned);
    Ok(HookInput {
        tool_name: text("tool_name"),
        tool_input: object.get("tool_input").cloned(),
        cwd: PathBuf::from(cwd),
        event: text("hook_event_name").unwrap_or_default(),
        session_id: text("session_id"),
        tool_use_id: text("tool_use_id"),
        agent_id: text("agent_id"),
        agent_type: text("agent_type"),
        launched_agent: object
            .get("tool_response")
            .and_then(|response| response.get("agentId"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        source: text("source"),
        background_subagents: object
            .get("background_tasks")
            .and_then(Value::as_array)
            .map(|tasks| {
                tasks
                    .iter()
                    .filter(|task| task.get("type").and_then(Value::as_str) == Some("subagent"))
                    .count()
            }),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Answer {
    Pass,
    Deny(String),
}

pub(crate) fn answer_json(answer: &Answer) -> Option<String> {
    let (decision, reason) = match answer {
        Answer::Pass => return None,
        Answer::Deny(reason) => ("deny", reason),
    };
    Some(
        json!({
            "hookSpecificOutput": {
                "hookEventName": "PreToolUse",
                "permissionDecision": decision,
                "permissionDecisionReason": reason,
            }
        })
        .to_string(),
    )
}

pub(crate) const WORK_REVIEWER: &str = "shipit:work-reviewer";
pub(crate) const TESTER: &str = "shipit:tester";
pub(crate) const BRANCH_LINE: &str = "shipit-branch:";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Target {
    NotGated,
    Gated {
        role: String,
        branch: Option<String>,
    },
    Bad(String),
}

// A reviewer of the work or a tester is started with the Agent tool; the branch it is to judge
// is the one named by a line of the prompt. Two different names, or an empty one, cannot be
// judged and are refused.
pub(crate) fn review_target(input: &HookInput) -> Target {
    let tool_input = input.tool_input.as_ref();
    let text = |key: &str| {
        tool_input
            .and_then(|value| value.get(key))
            .and_then(Value::as_str)
    };
    let Some(role) = text("subagent_type").filter(|role| [WORK_REVIEWER, TESTER].contains(role))
    else {
        return Target::NotGated;
    };
    if !agent_call(input) {
        return Target::NotGated;
    }
    let branch = match branch_line(text("prompt").unwrap_or_default()) {
        Ok(branch) => branch.map(str::to_owned),
        Err(why) => return Target::Bad(why.to_owned()),
    };
    Target::Gated {
        role: role.to_owned(),
        branch,
    }
}

// A field that becomes a file name: it must be there and be made of safe characters.
pub(crate) fn safe_field<'a>(value: Option<&'a str>, name: &str) -> Result<&'a str, String> {
    value
        .filter(|text| safe_id(text))
        .ok_or_else(|| format!("the hook input has no safe {name}"))
}

pub(crate) fn agent_call(input: &HookInput) -> bool {
    matches!(input.tool_name.as_deref(), Some("Agent" | "Task"))
}

pub(crate) const MAKER: &str = "shipit:maker";

pub(crate) const NO_SLICE_FOLDER: &str = "ShipIt: start shipit:maker with isolation \"worktree\" and a line \"shipit-branch: <slice branch>\" in its prompt, or from a session opened in the slice's worktree (docs/claude-code.md, Parallel makers).";

// The agent types are the roles of the setup; the work-reviewer has two, and the lead's own label
// says which. `lead` and `slice_lead` are sessions, never Agent calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GateRole {
    Planner,
    BuildPlanReviewer,
    Maker,
    InformedReview,
    SecondOpinion,
    Reader,
    Tester,
    Scout,
    ModelScout,
}

impl GateRole {
    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::Planner => "planner",
            Self::BuildPlanReviewer => "build_plan_reviewer",
            Self::Maker => "maker",
            Self::InformedReview => "informed_review",
            Self::SecondOpinion => "second_opinion",
            Self::Reader => "reader",
            Self::Tester => "tester",
            Self::Scout => "scout",
            Self::ModelScout => "model_scout",
        }
    }
}

// The third part of a description of exactly four `·` parts: `<goal>·<slice>·<role>·<model>:<effort>`.
pub(crate) fn label_role(description: &str) -> Option<&str> {
    match description.split('·').collect::<Vec<_>>().as_slice() {
        [_goal, _slice, role, _model] => Some(role),
        _ => None,
    }
}

// The role table is a match, not names: the agents that the review gate does not judge stay out
// of its constants.
pub(crate) fn gate_role(agent_type: &str, label_role: Option<&str>) -> Option<GateRole> {
    match agent_type {
        MAKER => Some(GateRole::Maker),
        WORK_REVIEWER => Some(if label_role == Some(GateRole::SecondOpinion.key()) {
            GateRole::SecondOpinion
        } else {
            GateRole::InformedReview
        }),
        TESTER => Some(GateRole::Tester),
        "shipit:plan-reviewer" => Some(GateRole::BuildPlanReviewer),
        "shipit:reader" => Some(GateRole::Reader),
        "shipit:scout" => Some(GateRole::Scout),
        "shipit:model-scout" => Some(GateRole::ModelScout),
        "shipit:slice" => Some(GateRole::Planner),
        _ => None,
    }
}

// What the base setup says of one role: the models it may start on, its default and its risky
// choice. The effort is never checked: the label and the record carry it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RoleList {
    pub(crate) models: Vec<String>,
    pub(crate) default: Choice,
    pub(crate) risky: Option<Choice>,
}

pub(crate) fn role_list(roles: &Roles, role: GateRole) -> RoleList {
    let listed = |models: &[Model], default: &Choice, risky: Option<&Choice>| RoleList {
        models: models
            .iter()
            .map(|model| model.as_str().to_owned())
            .collect(),
        default: default.clone(),
        risky: risky.cloned(),
    };
    let plain = |role: &Role| listed(&role.models, &role.default, role.risky.as_ref());
    match role {
        GateRole::Planner => plain(&roles.planner),
        GateRole::BuildPlanReviewer => plain(&roles.build_plan_reviewer),
        GateRole::Maker => plain(&roles.maker),
        GateRole::InformedReview => plain(&roles.informed_review),
        GateRole::SecondOpinion => plain(&roles.second_opinion),
        GateRole::Reader => plain(&roles.reader),
        GateRole::Tester => plain(&roles.tester),
        GateRole::Scout => listed(&roles.scout.models, &roles.scout.default, None),
        GateRole::ModelScout => plain(&roles.model_scout),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    Listed,
    Risky,
    Off,
}

// A call with no model is off the list: the model it would run on cannot be seen.
pub(crate) fn start_verdict(list: &RoleList, model: Option<&str>) -> Verdict {
    let Some(model) = model else {
        return Verdict::Off;
    };
    if list.models.iter().any(|listed| listed == model) {
        Verdict::Listed
    } else if list
        .risky
        .as_ref()
        .is_some_and(|risky| risky.model.as_str() == model)
    {
        Verdict::Risky
    } else {
        Verdict::Off
    }
}

const BLIND_HINT: &str = " For the blind review, write second_opinion as the role in the label.";

fn blind_hint(agent_type: &str, label_role: Option<&str>) -> &'static str {
    let review = [
        GateRole::InformedReview.key(),
        GateRole::SecondOpinion.key(),
    ];
    if agent_type == WORK_REVIEWER && !label_role.is_some_and(|written| review.contains(&written)) {
        BLIND_HINT
    } else {
        ""
    }
}

pub(crate) fn role_refusal(
    agent_type: &str,
    role: GateRole,
    list: &RoleList,
    label_role: Option<&str>,
) -> String {
    let key = role.key();
    let risky = list
        .risky
        .as_ref()
        .map(|risky| format!("; risky: {risky}"))
        .unwrap_or_default();
    format!(
        "ShipIt: start {agent_type} on a model of the setup's {key} list (agents.roles.{key}.models: {}{risky}), or on the default ({}), or ask the owner once; when the owner names a model for this one run, log it first: shipit log <slice> note --text \"owner model: {key} <model>:<effort>\".{}",
        list.models.join(", "),
        list.default,
        blind_hint(agent_type, label_role),
    )
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::pure::setup::Setup;
    use crate::pure::testing::{ranges_with, setup_with};

    fn bare(tool: &str, tool_input: Value) -> HookInput {
        HookInput {
            tool_name: Some(tool.to_owned()),
            tool_input: Some(tool_input),
            cwd: PathBuf::from("/r"),
            event: String::new(),
            session_id: None,
            tool_use_id: None,
            agent_id: None,
            agent_type: None,
            launched_agent: None,
            source: None,
            background_subagents: None,
        }
    }

    const MODELS: [&str; 3] = ["sonnet", "opus", "fable"];
    const EFFORTS: [&str; 3] = ["low", "medium", "high"];

    fn choice(text: &str) -> Choice {
        Choice::parse(text).expect("a choice")
    }

    fn list() -> impl Strategy<Value = RoleList> {
        (
            proptest::sample::subsequence(MODELS.to_vec(), 1..=MODELS.len()).prop_shuffle(),
            proptest::option::of(proptest::sample::select(MODELS.to_vec())),
        )
            .prop_map(|(models, risky)| RoleList {
                models: models.into_iter().map(str::to_owned).collect(),
                default: choice("sonnet:low"),
                risky: risky.map(|model| choice(&format!("{model}:high"))),
            })
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn only_a_missing_or_non_string_cwd_or_non_json_is_refused(
            cwd in prop_oneof![
                Just(json!(null)), Just(json!(3)), Just(json!(["x"])), Just(json!({})),
                Just(json!("")), "/[a-z]{1,8}".prop_map(Value::from),
            ],
            with_cwd in any::<bool>(),
            name in proptest::option::of(prop_oneof![Just(json!("Bash")), Just(json!(7))]),
            input in proptest::option::of(Just(json!({"command": "ls"}))),
            junk in "[a-z ]{0,8}",
        ) {
            let mut object = serde_json::Map::new();
            if with_cwd {
                object.insert("cwd".to_owned(), cwd.clone());
            }
            for (key, value) in [("tool_name", name), ("tool_input", input)] {
                if let Some(value) = value {
                    object.insert(key.to_owned(), value);
                }
            }
            let bytes = Value::Object(object).to_string();
            let parsed = parse_input(bytes.as_bytes());
            let good_cwd = with_cwd && cwd.as_str().is_some_and(|text| !text.is_empty());
            prop_assert_eq!(parsed.is_ok(), good_cwd);
            let broken = format!("x{junk}[");
            prop_assert!(parse_input(broken.as_bytes()).is_err());
            prop_assert!(parse_input(b"[1]").is_err());
        }

        #[test]
        fn branch_line_rules(
            first in "[a-z][a-z/0-9-]{0,10}",
            second in "[a-z][a-z/0-9-]{0,10}",
            before in "[a-zA-Z ]{0,10}",
            role in prop_oneof![Just(WORK_REVIEWER), Just(TESTER)],
        ) {
            let call = |prompt: String| {
                review_target(&bare("Agent", json!({"subagent_type": role, "prompt": prompt})))
            };
            let gated = |branch: Option<&str>| Target::Gated {
                role: role.to_owned(),
                branch: branch.map(str::to_owned),
            };
            prop_assert_eq!(call(before.clone()), gated(None));
            prop_assert_eq!(
                call(format!("{before}\n  shipit-branch: {first}\nmore")),
                gated(Some(&first))
            );
            prop_assert_eq!(
                call(format!("shipit-branch: {first}\n{before}\nshipit-branch:   {first}")),
                gated(Some(&first))
            );
            if first != second {
                prop_assert_eq!(
                    call(format!("shipit-branch: {first}\nshipit-branch: {second}")),
                    Target::Bad("the prompt names two branches".to_owned())
                );
            }
            // A branch name cannot end in a full stop, so a sentence's own is not the name's.
            prop_assert_eq!(call(format!("shipit-branch: {first}.")), gated(Some(&first)));
            prop_assert_eq!(
                call(format!("shipit-branch: {first}\nshipit-branch: {first}.")),
                gated(Some(&first))
            );
            prop_assert_eq!(
                call("shipit-branch: ..".to_owned()),
                Target::Bad("the shipit-branch line names no branch".to_owned())
            );
            prop_assert_eq!(
                call("shipit-branch:  ".to_owned()),
                Target::Bad("the shipit-branch line names no branch".to_owned())
            );
        }

        #[test]
        fn gated_iff_work_reviewer_or_tester(
            tool in prop_oneof![Just("Agent"), Just("Task"), Just("Bash"), Just("Read")],
            kind in prop_oneof![
                Just(WORK_REVIEWER.to_owned()), Just(TESTER.to_owned()),
                Just("shipit:plan-reviewer".to_owned()), Just("general-purpose".to_owned()),
                "[a-z:-]{0,16}",
            ],
        ) {
            let target = review_target(&bare(tool, json!({"subagent_type": kind, "prompt": "p"})));
            let gated = matches!(tool, "Agent" | "Task") && (kind == WORK_REVIEWER || kind == TESTER);
            prop_assert_eq!(target != Target::NotGated, gated);
        }

        #[test]
        fn background_tasks_count_only_the_subagents(subagents in 0_usize..5, others in 0_usize..5) {
            let mut tasks = vec![json!({"type": "subagent"}); subagents];
            tasks.extend(vec![json!({"type": "shell"}); others]);
            tasks.push(json!("not an object"));
            let text = json!({"cwd": "/r", "background_tasks": tasks}).to_string();
            prop_assert_eq!(
                parse_input(text.as_bytes()).map(|input| input.background_subagents),
                Ok(Some(subagents))
            );
        }

        #[test]
        fn a_maker_starts_on_any_model_of_its_list_at_any_effort(
            list in list(),
            kind in proptest::sample::select(vec![MAKER, "shipit:reader"]),
            model in proptest::option::of(proptest::sample::select(MODELS.to_vec())),
            effort in proptest::option::of(proptest::sample::select(EFFORTS.to_vec())),
        ) {
            let mut call = serde_json::json!({ "subagent_type": kind });
            for (key, value) in [("model", model), ("effort", effort)] {
                if let Some(value) = value {
                    call[key] = serde_json::json!(value);
                }
            }
            let role = gate_role(kind, None);
            prop_assert_eq!(role == Some(GateRole::Maker), kind == MAKER);
            let listed = model.is_some_and(|model| list.models.iter().any(|m| m == model));
            let verdict = start_verdict(&list, call.get("model").and_then(Value::as_str));
            prop_assert_eq!(verdict == Verdict::Listed, listed);
        }

        #[test]
        fn a_start_is_listed_risky_or_off_the_list(
            list in list(),
            model in proptest::option::of(proptest::sample::select(vec![
                "sonnet", "opus", "fable", "haiku",
            ])),
        ) {
            let listed = model.is_some_and(|model| list.models.iter().any(|m| m == model));
            let risky = model.is_some_and(|model| {
                list.risky.as_ref().is_some_and(|risky| risky.model.as_str() == model)
            });
            let wanted = if listed {
                Verdict::Listed
            } else if risky {
                Verdict::Risky
            } else {
                Verdict::Off
            };
            prop_assert_eq!(start_verdict(&list, model), wanted);
        }
    }

    #[test]
    fn a_start_on_the_risky_model_or_with_no_model() {
        let list = RoleList {
            models: vec!["opus".to_owned()],
            default: choice("opus:high"),
            risky: Some(choice("fable:high")),
        };
        assert_eq!(start_verdict(&list, Some("fable")), Verdict::Risky);
        assert_eq!(start_verdict(&list, None), Verdict::Off);
    }

    #[test]
    fn every_agent_type_has_one_role_of_the_setup() {
        let keys =
            |agent_type: &str, label: Option<&str>| gate_role(agent_type, label).map(GateRole::key);
        for (agent_type, key) in [
            ("shipit:maker", "maker"),
            ("shipit:plan-reviewer", "build_plan_reviewer"),
            ("shipit:work-reviewer", "informed_review"),
            ("shipit:reader", "reader"),
            ("shipit:tester", "tester"),
            ("shipit:scout", "scout"),
            ("shipit:model-scout", "model_scout"),
            ("shipit:slice", "planner"),
        ] {
            assert_eq!(keys(agent_type, None), Some(key), "{agent_type}");
        }
        assert_eq!(
            keys("shipit:work-reviewer", Some("second_opinion")),
            Some("second_opinion")
        );
        for label in ["informed_review", "maker"] {
            assert_eq!(
                keys("shipit:work-reviewer", Some(label)),
                Some("informed_review")
            );
        }
        for agent_type in ["general-purpose", "Explore", "shipit:nobody", ""] {
            assert_eq!(gate_role(agent_type, None), None, "{agent_type}");
        }
        let table = serde_json::to_value(&ranges_with(&[]).agents.roles).expect("JSON");
        for role in [
            GateRole::Planner,
            GateRole::BuildPlanReviewer,
            GateRole::Maker,
            GateRole::InformedReview,
            GateRole::SecondOpinion,
            GateRole::Reader,
            GateRole::Tester,
            GateRole::Scout,
            GateRole::ModelScout,
        ] {
            assert!(table.get(role.key()).is_some(), "{}", role.key());
        }
        assert_eq!(
            label_role("v1·x·second_opinion·opus:high"),
            Some("second_opinion")
        );
        assert_eq!(label_role("d"), None);
        assert_eq!(label_role("a·b·c"), None);
    }

    #[test]
    fn the_role_lists_are_read_from_either_shape() {
        let named = |names: &[&str]| {
            names
                .iter()
                .map(|name| (*name).to_owned())
                .collect::<Vec<_>>()
        };
        let list = |setup: &Setup, role: GateRole| role_list(&setup.agents.roles, role);
        let ranges = ranges_with(&[]);
        let maker = list(&ranges, GateRole::Maker);
        assert_eq!(maker.models, named(&["sonnet", "opus"]));
        assert_eq!(maker.default, choice("sonnet:medium"));
        assert_eq!(maker.risky, None);
        let review = list(&ranges, GateRole::InformedReview);
        assert_eq!(review.models, named(&["opus"]));
        assert_eq!(review.risky, Some(choice("fable:high")));
        assert_eq!(
            list(&ranges, GateRole::Reader).risky,
            Some(choice("sonnet:medium"))
        );
        let scout = list(&ranges, GateRole::Scout);
        assert_eq!(scout.models, named(&["haiku", "sonnet"]));
        assert_eq!(scout.risky, None);
        let old = setup_with(&[]);
        let maker = list(&old, GateRole::Maker);
        assert_eq!(maker.models, named(&["sonnet"]));
        assert_eq!(maker.default, choice("sonnet:high"));
        assert_eq!(
            list(&old, GateRole::BuildPlanReviewer).models,
            named(&["fable"])
        );
        for role in [GateRole::Maker, GateRole::Reader, GateRole::InformedReview] {
            assert_eq!(list(&old, role).risky, None, "{}", role.key());
        }
    }

    #[test]
    fn a_role_off_its_list_is_denied_with_the_list() {
        let ranges = ranges_with(&[]);
        let refusal = |agent_type: &str, role: GateRole, label: Option<&str>| {
            role_refusal(
                agent_type,
                role,
                &role_list(&ranges.agents.roles, role),
                label,
            )
        };
        assert_eq!(
            refusal(MAKER, GateRole::Maker, None),
            "ShipIt: start shipit:maker on a model of the setup's maker list (agents.roles.maker.models: sonnet, opus), or on the default (sonnet:medium), or ask the owner once; when the owner names a model for this one run, log it first: shipit log <slice> note --text \"owner model: maker <model>:<effort>\"."
        );
        let review = "ShipIt: start shipit:work-reviewer on a model of the setup's informed_review list (agents.roles.informed_review.models: opus; risky: fable:high), or on the default (opus:high), or ask the owner once; when the owner names a model for this one run, log it first: shipit log <slice> note --text \"owner model: informed_review <model>:<effort>\".";
        assert_eq!(
            refusal(
                WORK_REVIEWER,
                GateRole::InformedReview,
                Some("informed_review")
            ),
            review
        );
        assert_eq!(
            refusal(WORK_REVIEWER, GateRole::InformedReview, None),
            format!(
                "{review} For the blind review, write second_opinion as the role in the label."
            )
        );
        let blind = refusal(
            WORK_REVIEWER,
            GateRole::SecondOpinion,
            Some("second_opinion"),
        );
        assert!(blind.contains("the setup's second_opinion list"));
        assert!(!blind.contains("blind review"));
    }

    #[test]
    fn the_other_fields_are_optional_and_read_when_present() {
        let input =
            parse_input(br#"{"cwd":"/r","tool_name":"Bash","tool_input":{"command":"ls"}}"#)
                .expect("reads");
        assert_eq!(input.tool_name.as_deref(), Some("Bash"));
        assert_eq!(input.tool_input, Some(json!({"command": "ls"})));
        let minimal = parse_input(br#"{"cwd":"/r"}"#).expect("reads");
        assert_eq!(minimal.tool_name, None);
        assert_eq!(minimal.tool_input, None);
        assert_eq!(minimal.event, "");
        assert_eq!(minimal.session_id, None);
        assert_eq!(minimal.background_subagents, None);
        assert_eq!(minimal.launched_agent, None);
        for (response, agent) in [
            (r#"{"agentId":"a1"}"#, Some("a1")),
            (r#"{"agentId":7}"#, None),
            (r#"{"status":"done"}"#, None),
            (r#""a1""#, None),
        ] {
            let text = format!(r#"{{"cwd":"/r","tool_response":{response}}}"#);
            let parsed = parse_input(text.as_bytes()).expect("reads");
            assert_eq!(parsed.launched_agent.as_deref(), agent, "{response}");
        }
        let event = parse_input(
            br#"{"cwd":"/r","hook_event_name":"SubagentStart","session_id":"s","tool_use_id":"t","agent_id":"a","source":"startup"}"#,
        )
        .expect("reads");
        assert_eq!(event.event, "SubagentStart");
        assert_eq!(
            (
                event.session_id,
                event.tool_use_id,
                event.agent_id,
                event.source
            ),
            (
                Some("s".to_owned()),
                Some("t".to_owned()),
                Some("a".to_owned()),
                Some("startup".to_owned())
            )
        );
    }

    #[test]
    fn a_decision_is_exactly_one_object() {
        assert_eq!(answer_json(&Answer::Pass), None);
        let text = answer_json(&Answer::Deny("why".to_owned())).expect("a decision");
        let value: Value = serde_json::from_str(&text).expect("JSON");
        assert_eq!(
            value,
            json!({"hookSpecificOutput": {
                "hookEventName": "PreToolUse",
                "permissionDecision": "deny",
                "permissionDecisionReason": "why",
            }})
        );
        assert!(!text.contains('\n'));
    }
}
