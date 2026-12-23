// What the agent hooks leave for the commands that read them later: the line of an agent that
// ran, the file of a session's transcript, and whether a transcript holds a reply. Nothing here
// reads a file or the clock: the transcript and the time come in as text.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

// One line of `goals/<goal>/runs.jsonl`: an agent of a role that ran for the goal. A line of an
// older version with more keys still reads; one of a session has no agent and is not read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RunLine {
    pub(crate) kind: String,
    pub(crate) version: u32,
    pub(crate) session: String,
    pub(crate) agent: String,
    pub(crate) role: String,
    pub(crate) goal: String,
    pub(crate) slice: Option<String>,
    pub(crate) time: String,
}

const RUN_KIND: &str = "run";
const RUN_VERSION: u32 = 2;
const READ_VERSIONS: [u32; 2] = [1, 2];

pub(crate) fn run_line(
    (session, agent): (&str, &str),
    role: &str,
    (goal, slice): (&str, Option<&str>),
    time: &str,
) -> RunLine {
    RunLine {
        kind: RUN_KIND.to_owned(),
        version: RUN_VERSION,
        session: session.to_owned(),
        agent: agent.to_owned(),
        role: role.to_owned(),
        goal: goal.to_owned(),
        slice: slice.map(str::to_owned),
        time: time.to_owned(),
    }
}

pub(crate) fn run_text(line: &RunLine) -> Result<String, String> {
    let mut text = serde_json::to_string(line).map_err(|why| why.to_string())?;
    text.push('\n');
    Ok(text)
}

// A line of another kind, version or form is not a run line.
pub(crate) fn read_runs(text: &str) -> Vec<RunLine> {
    text.lines()
        .filter_map(|line| serde_json::from_str::<RunLine>(line).ok())
        .filter(|found| found.kind == RUN_KIND && READ_VERSIONS.contains(&found.version))
        .collect()
}

// One line of `sessions.jsonl`: where a session's transcript is, so that the transcripts of its
// agents can be found while it is open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SessionLine {
    pub(crate) session: String,
    pub(crate) transcript: PathBuf,
    pub(crate) branch: Option<String>,
    pub(crate) time: String,
}

pub(crate) fn session_text(line: &SessionLine) -> Result<String, String> {
    let mut text = serde_json::to_string(line).map_err(|why| why.to_string())?;
    text.push('\n');
    Ok(text)
}

// The newest line of each session; a line that cannot be read is skipped.
pub(crate) fn read_sessions(text: &str) -> BTreeMap<String, SessionLine> {
    let mut seen: BTreeMap<String, SessionLine> = BTreeMap::new();
    for line in text
        .lines()
        .filter_map(|line| serde_json::from_str::<SessionLine>(line).ok())
    {
        if seen
            .get(&line.session)
            .is_none_or(|older| older.time <= line.time)
        {
            seen.insert(line.session.clone(), line);
        }
    }
    seen
}

// The file of an agent's transcript: the path the hook names, else where its session keeps it.
pub(crate) fn agent_transcript(
    agent_path: Option<&Path>,
    session_path: Option<&Path>,
    session: &str,
    agent: &str,
) -> Option<PathBuf> {
    agent_path.map(Path::to_path_buf).or_else(|| {
        session_path?.parent().map(|folder| {
            folder
                .join(session)
                .join("subagents")
                .join(format!("agent-{agent}.jsonl"))
        })
    })
}

enum Reply {
    Counted,
    // Claude Code's own messages (a model id that starts with `<`) hold no counts.
    Synthetic,
    Unread,
}

// Whether an iteration of the message holds a token count.
fn counted_in_iterations(iterations: Option<&Value>) -> bool {
    const KEYS: [&str; 4] = [
        "input_tokens",
        "output_tokens",
        "cache_creation_input_tokens",
        "cache_read_input_tokens",
    ];
    iterations.and_then(Value::as_array).is_some_and(|all| {
        all.iter().any(|each| {
            KEYS.iter()
                .any(|key| each.get(key).and_then(Value::as_u64).is_some_and(|n| n > 0))
        })
    })
}

fn reply_of(message: Option<&Value>) -> Reply {
    let Some(message) = message else {
        return Reply::Unread;
    };
    let model = message.get("model").and_then(Value::as_str);
    if model.is_some_and(|text| text.starts_with('<')) {
        return Reply::Synthetic;
    }
    let (Some(_id), Some(_model), Some(usage)) = (
        message.get("id").and_then(Value::as_str),
        model,
        message.get("usage"),
    ) else {
        return Reply::Unread;
    };
    let count = |key: &str| usage.get(key).and_then(Value::as_u64);
    // A message without all four counts cannot say whether it holds a reply.
    let (Some(input), Some(output), Some(written), Some(read)) = (
        count("input_tokens"),
        count("output_tokens"),
        count("cache_creation_input_tokens"),
        count("cache_read_input_tokens"),
    ) else {
        return Reply::Unread;
    };
    // A message whose counts are only in its iterations would count as nothing.
    let all = [input, output, written, read]
        .into_iter()
        .fold(0, u64::saturating_add);
    if all == 0 && counted_in_iterations(usage.get("iterations")) {
        return Reply::Unread;
    }
    Reply::Counted
}

// Whether the newest assistant message of an agent's own file can be counted; a synthetic message,
// a torn line and a line of another type are skipped. A newest message that cannot be counted
// says no: an older reply would hide that the agent has not answered yet.
pub(crate) fn holds_reply(transcript: &[u8]) -> bool {
    transcript
        .split(|byte| *byte == b'\n')
        .rev()
        .filter_map(|raw| std::str::from_utf8(raw).ok())
        .find_map(|line| {
            let value = serde_json::from_str::<Value>(line).ok()?;
            if value.get("type").and_then(Value::as_str) != Some("assistant") {
                return None;
            }
            match reply_of(value.get("message")) {
                Reply::Counted => Some(true),
                Reply::Unread => Some(false),
                Reply::Synthetic => None,
            }
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;

    fn assistant(model: &str, usage: &Value) -> String {
        json!({"type": "assistant", "message": {"id": "m", "model": model, "usage": usage}})
            .to_string()
    }

    fn counts(input: u32, written: u32, read: u32) -> Value {
        json!({
            "input_tokens": input,
            "output_tokens": 7,
            "cache_creation_input_tokens": written,
            "cache_read_input_tokens": read,
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn the_newest_counted_message_says_whether_the_transcript_holds_a_reply(
            sent in proptest::collection::vec(
                (0_u8..6, (0_u32..1_000_000, 0_u32..1_000_000, 0_u32..1_000_000)),
                0..12,
            ),
        ) {
            let mut lines = Vec::new();
            let mut wanted = false;
            for (kind, (input, written, read)) in sent {
                match kind {
                    0 => {
                        lines.push(assistant("claude-sonnet-5-5", &counts(input, written, read)));
                        wanted = true;
                    }
                    1 => lines.push(assistant("<synthetic>", &counts(input, written, read))),
                    2 => lines.push(json!({"type": "user"}).to_string()),
                    3 => lines.push("{\"type\":\"assistant\"".to_owned()),
                    // A message that cannot be counted leaves no reply, not an older one.
                    4 => {
                        lines.push(assistant("claude-sonnet-5-5", &json!({"input_tokens": input})));
                        wanted = false;
                    }
                    // Its counts are only in its iterations: not read, so no reply either.
                    _ => {
                        let usage = json!({
                            "input_tokens": 0,
                            "output_tokens": 0,
                            "cache_creation_input_tokens": 0,
                            "cache_read_input_tokens": 0,
                            "iterations": [{"input_tokens": input.max(1)}],
                        });
                        lines.push(assistant("claude-sonnet-5-5", &usage));
                        wanted = false;
                    }
                }
            }
            prop_assert_eq!(holds_reply(lines.join("\n").as_bytes()), wanted);
        }

        #[test]
        fn run_lines_round_trip_and_an_older_form_still_reads(
            session in "[a-z0-9]{1,8}",
            agent in "[a-z0-9]{1,8}",
            slice in proptest::option::of("[a-z]{1,6}"),
        ) {
            let line = run_line((&session, &agent), "maker", ("demo", slice.as_deref()), "2026-11-29T10:00:00Z");
            let text = run_text(&line).expect("a line");
            prop_assert_eq!(read_runs(&text), vec![line.clone()]);
            let mut older: Value = serde_json::from_str(&text).expect("json");
            older["models"] = json!({});
            older["turns"] = json!(2);
            prop_assert_eq!(read_runs(&older.to_string()), vec![line]);
            older["agent"] = Value::Null;
            prop_assert!(read_runs(&older.to_string()).is_empty());
        }
    }

    #[test]
    fn the_agent_transcript_path_wins_else_the_session_folder_holds_it() {
        let named = Path::new("/p/a.jsonl");
        let session = Path::new("/x/s1.jsonl");
        assert_eq!(
            agent_transcript(Some(named), Some(session), "s1", "a1"),
            Some(PathBuf::from("/p/a.jsonl"))
        );
        assert_eq!(
            agent_transcript(None, Some(session), "s1", "a1"),
            Some(PathBuf::from("/x/s1/subagents/agent-a1.jsonl"))
        );
        assert_eq!(agent_transcript(None, None, "s1", "a1"), None);
    }
}
