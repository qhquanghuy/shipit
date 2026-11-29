// What the hooks of Claude Code hand in and expect back: the part of a hook event the gates
// read, and the one decision object they may print. Only the fields an event needs are read.

use std::path::PathBuf;

use serde_json::{Value, json};

use crate::pure::agent_ledger::{branch_line, safe_id};
use crate::pure::setup::Setup;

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

// The models a maker may start on: the setup's maker list. The effort is free: the receipts name
// the model that ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MakerRank {
    pub(crate) models: Vec<String>,
}

pub(crate) fn maker_rank(setup: &Setup) -> MakerRank {
    let models = setup
        .agents
        .roles
        .maker
        .models
        .iter()
        .map(|model| model.as_str().to_owned())
        .collect();
    MakerRank { models }
}

fn not_listed(maker: &MakerRank) -> String {
    format!(
        "ShipIt: start shipit:maker on a model of the setup's maker list (agents.roles.maker.models: {}); the receipts name that model as the author.",
        maker.models.join(", ")
    )
}

// None for an agent that is not the maker. For a maker: Ok when it starts on a model of the
// setup's maker list, at any effort, else the denial. The call's `cwd` is not read. The list is
// read only for a maker, and a setup that cannot be read is that denial.
pub(crate) fn maker_start(
    tool_input: &Value,
    maker: impl FnOnce() -> Result<MakerRank, String>,
) -> Option<Result<(), String>> {
    let text = |key: &str| tool_input.get(key).and_then(Value::as_str);
    if text("subagent_type") != Some(MAKER) {
        return None;
    }
    Some(maker().and_then(|rank| {
        let listed = text("model").is_some_and(|model| rank.models.iter().any(|m| m == model));
        if listed {
            Ok(())
        } else {
            Err(not_listed(&rank))
        }
    }))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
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

    fn rank() -> impl Strategy<Value = MakerRank> {
        proptest::sample::subsequence(MODELS.to_vec(), 1..=MODELS.len())
            .prop_shuffle()
            .prop_map(|models| MakerRank {
                models: models.into_iter().map(str::to_owned).collect(),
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
            rank in rank(),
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
            call["cwd"] = serde_json::json!("/anywhere");
            let listed = model.is_some_and(|model| rank.models.iter().any(|m| m == model));
            let wanted = if kind != MAKER {
                None
            } else if listed {
                Some(Ok(()))
            } else {
                Some(Err(not_listed(&rank)))
            };
            let loaded = rank.clone();
            prop_assert_eq!(maker_start(&call, move || Ok(loaded)), wanted);
            let unread = maker_start(&call, || Err("no setup".to_owned()));
            prop_assert_eq!(unread, (kind == MAKER).then(|| Err("no setup".to_owned())));
        }
    }

    #[test]
    fn a_maker_off_its_list_is_denied_with_the_list() {
        let list = MakerRank {
            models: vec!["sonnet".to_owned(), "opus".to_owned()],
        };
        let call = |model: &str, effort: &str| json!({"subagent_type": MAKER, "model": model, "effort": effort});
        let ranks = list.clone();
        assert_eq!(
            maker_start(&call("opus", "low"), move || Ok(ranks)),
            Some(Ok(()))
        );
        assert_eq!(
            maker_start(&call("fable", "high"), move || Ok(list)),
            Some(Err("ShipIt: start shipit:maker on a model of the setup's maker list (agents.roles.maker.models: sonnet, opus); the receipts name that model as the author.".to_owned()))
        );
    }

    #[test]
    fn the_maker_rank_is_the_maker_list_of_either_shape() {
        let models = |setup: &Setup| maker_rank(setup).models;
        let named = |names: &[&str]| {
            names
                .iter()
                .map(|name| (*name).to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(models(&ranges_with(&[])), named(&["sonnet", "opus"]));
        assert_eq!(models(&setup_with(&[])), named(&["sonnet"]));
        let top = setup_with(&[("agents.roles.maker.tier", toml::Value::Integer(4))]);
        assert_eq!(models(&top), named(&["fable"]));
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
