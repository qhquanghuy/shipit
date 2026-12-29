// What the hooks of Claude Code hand in and expect back: the part of a hook event the gates
// read, and the one decision object they may print. Only the fields an event needs are read.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::pure::agent_ledger::{Admitted, Group, branch_line, safe_id};
use crate::pure::branch::parse_slice_branch;
use crate::pure::goal::GoalName;
use crate::pure::goal_repo::shown_path;
use crate::pure::model_order::{Choice, Model, Order};
use crate::pure::rank::effort_name;
use crate::pure::roadmap::SliceName;
use crate::pure::setup::{Effort, Role, Roles};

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
    pub(crate) background_subagents: Option<Vec<String>>,
    pub(crate) transcript_path: Option<PathBuf>,
    pub(crate) agent_transcript_path: Option<PathBuf>,
    pub(crate) name: Option<String>,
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
            // One without an id leaves the whole list unknown.
            .and_then(|tasks| {
                tasks
                    .iter()
                    .filter(|task| task.get("type").and_then(Value::as_str) == Some("subagent"))
                    .map(|task| task.get("id").and_then(Value::as_str).map(str::to_owned))
                    .collect()
            }),
        transcript_path: text("transcript_path").map(PathBuf::from),
        agent_transcript_path: text("agent_transcript_path").map(PathBuf::from),
        name: text("name"),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Answer {
    Pass,
    Deny(String),
    // Text for the model of the agent that made the call; Claude Code decides as it would with no output.
    Warn(String),
}

pub(crate) fn answer_json(answer: &Answer) -> Option<String> {
    let (decision, reason) = match answer {
        Answer::Pass => return None,
        Answer::Warn(text) => {
            return Some(
                json!({
                    "hookSpecificOutput": {
                        "hookEventName": "PreToolUse",
                        "additionalContext": text,
                    }
                })
                .to_string(),
            );
        }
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

// The tool of a published plugin is `<plugin>/libexec/<system>/shipit`; a checkout and an
// installed tool are elsewhere.
pub(crate) fn from_published_plugin(exe: &Path) -> bool {
    exe.ancestors().nth(2).and_then(Path::file_name) == Some(OsStr::new("libexec"))
}

// The file that makes `<folder>/bin/<tool>` the launcher of a Claude Code plugin.
pub(crate) fn plugin_manifest(tool: &Path) -> Option<PathBuf> {
    let bin = tool.parent()?;
    (bin.file_name() == Some(OsStr::new("bin")))
        .then(|| bin.with_file_name(".claude-plugin").join("plugin.json"))
}

// Claude Code shows `systemMessage` to the owner; plain output of the hook reaches only the model.
pub(crate) fn other_shipit_notice(path: &Path) -> String {
    json!({
        "systemMessage": format!(
            "ShipIt: Claude's commands use {} in place of the plugin's own shipit. Remove it, so that the commands and the plugin are one version",
            path.display()
        )
    })
    .to_string()
}

pub(crate) const WORK_REVIEWER: &str = "shipit:work-reviewer";
pub(crate) const TESTER: &str = "shipit:tester";
pub(crate) const BRANCH_LINE: &str = "shipit-branch:";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Target {
    NotGated,
    // An isolated reviewer with no line: gated only when the session's folder is on a slice branch.
    LineOnSlice(String),
    Gated {
        role: String,
        branch: Option<String>,
    },
    Bad(String),
}

// A reviewer of the work or a tester is started with the Agent tool; the branch it is to judge
// is the one named by a line of the prompt. Two different names, or an empty one, cannot be
// judged and are refused. A work reviewer in a worktree of its own with no line reviews no slice
// (a pull request, a branch, a plain change): no receipt is asked, and `shipit receipt` still
// refuses a slice review without one.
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
    if branch.is_none() && role == WORK_REVIEWER && isolated(input) {
        return Target::LineOnSlice(role.to_owned());
    }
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

pub(crate) fn isolated(input: &HookInput) -> bool {
    input
        .tool_input
        .as_ref()
        .and_then(|value| value.get("isolation"))
        .and_then(Value::as_str)
        == Some("worktree")
}

pub(crate) fn call_kind(input: &HookInput) -> Option<&str> {
    input
        .tool_input
        .as_ref()
        .filter(|_| agent_call(input))
        .and_then(|value| value.get("subagent_type"))
        .and_then(Value::as_str)
}

fn started_as(input: &HookInput, role: &str) -> bool {
    call_kind(input) == Some(role)
}

pub(crate) const REVIEWER_ISOLATION: &str = "ShipIt: start shipit:work-reviewer with isolation \"worktree\": it reviews in a worktree of its own and takes the change there with git switch --detach <commit> (docs/claude-code.md, The gates).";

// Every work reviewer reviews in a worktree of its own: in the session's folder its runs and
// writes would land in the owner's working copy.
pub(crate) fn reviewer_not_isolated(input: &HookInput) -> bool {
    started_as(input, WORK_REVIEWER) && !isolated(input)
}

// `folder`: the slice's review folder, as the session names it.
pub(crate) fn review_place(folder: &str) -> String {
    format!(
        "ShipIt: start shipit:work-reviewer without isolation: this session is not in the slice's repository. Name a new worktree in its prompt, {folder}/<name>: ShipIt makes it at the checked commit (docs/claude-code.md, The gates)."
    )
}

pub(crate) fn review_of_no_slice(role: &str, cwd: &Path, repository: &Path) -> String {
    format!(
        "ShipIt: {role} cannot start in {}: with no slice there is no checked commit to make its worktree at. Run \"cd {}\" alone in its own Bash call, then start it again.",
        cwd.display(),
        shown_path(repository, None)
    )
}

pub(crate) const MAKER: &str = "shipit:maker";

pub(crate) const MAKER_ISOLATED: &str = "ShipIt: start shipit:maker without isolation: it works in the slice's worktree, which its prompt names, and a line \"shipit-branch: <slice branch>\" names the slice (docs/claude-code.md, Parallel makers).";

// Every maker of a slice works in the slice's one worktree, so a branch with a maker still
// running takes no second one.
pub(crate) fn maker_running(branch: &str, running: &[String]) -> Option<String> {
    running.iter().any(|busy| busy == branch).then(|| {
        format!(
            "ShipIt: a maker of {branch} is still running in the slice's worktree; start the next maker of this slice when it has ended (docs/claude-code.md, Parallel makers)."
        )
    })
}

// A headless maker runs in the foreground, unseen by the running-maker rule once it has started:
// one slice lead per slice is what keeps two makers out of one worktree there.
pub(crate) fn lead_running(role: GateRole, place: &Place, up: &[Admitted]) -> Option<String> {
    let same = |line: &Admitted| {
        line.role == GateRole::SliceLead.key()
            && line.goal.as_deref() == Some(place.goal.as_str())
            && line.slice.as_deref() == Some(place.slice.as_str())
    };
    (role == GateRole::SliceLead && up.iter().any(same)).then(|| {
        format!(
            "ShipIt: a slice lead of slice/{}/{} is still running; wait for it to end, or continue it with SendMessage (docs/claude-code.md, How slices run).",
            place.goal, place.slice
        )
    })
}

// The agent types are the roles of the setup; the work-reviewer has two, and the lead's own label
// says which. `lead` is a session, never an Agent call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GateRole {
    SliceLead,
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
    pub(crate) const ALL: [Self; 10] = [
        Self::SliceLead,
        Self::Planner,
        Self::BuildPlanReviewer,
        Self::Maker,
        Self::InformedReview,
        Self::SecondOpinion,
        Self::Reader,
        Self::Tester,
        Self::Scout,
        Self::ModelScout,
    ];

    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::SliceLead => "slice_lead",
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

// The role part of a label: `<goal>·<slice>·<role>·<model>:<effort>`, or `<role>·<model>:<effort>` for a
// start with no place.
pub(crate) fn label_role(description: &str) -> Option<&str> {
    match description.split('·').collect::<Vec<_>>().as_slice() {
        [_, _, role, _] | [role, _] => Some(role),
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
        "shipit:planner" => Some(GateRole::Planner),
        "shipit:slice" => Some(GateRole::SliceLead),
        _ => None,
    }
}

// What the folder of an agent start is to ShipIt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FolderKind {
    NoRepository,
    Repository,
    Project,
}

// A role that works on a slice needs a project. The others also serve a repository with no setup,
// where `shipit-review` reviews a change. `by_folder`: the folder judges this start whatever its
// prompt names, as it does for a goal in one repository, so no line of the prompt helps.
pub(crate) fn outside_refusal(
    agent_type: &str,
    role: GateRole,
    kind: FolderKind,
    cwd: &Path,
    by_folder: bool,
) -> Option<String> {
    let refused = match (kind, role) {
        (FolderKind::NoRepository, _)
        | (
            FolderKind::Repository,
            GateRole::SliceLead | GateRole::Planner | GateRole::Maker | GateRole::Tester,
        ) => true,
        (FolderKind::Project, _)
        | (
            FolderKind::Repository,
            GateRole::BuildPlanReviewer
            | GateRole::InformedReview
            | GateRole::SecondOpinion
            | GateRole::Reader
            | GateRole::Scout
            | GateRole::ModelScout,
        ) => false,
    };
    let lines = if by_folder {
        ""
    } else {
        " or name the slice (shipit-branch: <branch>) or the repository (shipit-repo: <path>) in its prompt,"
    };
    refused.then(|| {
        format!(
            "ShipIt: {agent_type} cannot start in {}: it is not in a ShipIt project. Run \"cd <project folder>\" alone in its own Bash call,{lines} then start it again.",
            cwd.display()
        )
    })
}

// A type that is missing or no role is an ordinary agent.
pub(crate) fn group_of(agent_type: Option<&str>) -> Group {
    if agent_type.and_then(|kind| gate_role(kind, None)) == Some(GateRole::SliceLead) {
        Group::SliceLead
    } else {
        Group::Other
    }
}

// What the base setup says of one role: the models it may start on, its default and its risky
// choice. The effort is never checked: the label and the record carry it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RoleList {
    pub(crate) models: Vec<String>,
    pub(crate) default: Choice,
    pub(crate) risky: Option<Choice>,
    // The model of the maker that the list was cut below.
    pub(crate) below: Option<String>,
}

pub(crate) fn role_list(roles: &Roles, role: GateRole) -> RoleList {
    let listed = |models: &[Model], default: &Choice, risky: Option<&Choice>| RoleList {
        models: models
            .iter()
            .map(|model| model.as_str().to_owned())
            .collect(),
        default: default.clone(),
        risky: risky.cloned(),
        below: None,
    };
    let plain = |role: &Role| listed(&role.models, &role.default, role.risky.as_ref());
    match role {
        GateRole::SliceLead => plain(&roles.slice_lead),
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

// A reader stays below the highest maker run of its slice: of its list only the models that rank
// below that maker may start it, or the maker's own model when none does. A maker with no place
// in the order, or a list wholly above it, is left as it is: no reader could start otherwise.
pub(crate) fn below_maker(list: RoleList, order: &Order, maker: &str) -> RoleList {
    let Some(ceiling) = order.place(maker) else {
        return list;
    };
    let below = |model: &str| order.place(model).is_some_and(|place| place < ceiling);
    let some_below = list.models.iter().any(|model| below(model));
    if !some_below && !list.models.iter().any(|model| model == maker) {
        return list;
    }
    let allowed = |model: &str| {
        if some_below {
            below(model)
        } else {
            model == maker
        }
    };
    RoleList {
        models: list
            .models
            .into_iter()
            .filter(|model| allowed(model))
            .collect(),
        risky: list.risky.filter(|risky| allowed(risky.model.as_str())),
        default: list.default,
        below: Some(maker.to_owned()),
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

// A work-reviewer whose label names neither review role has not said whether it is blind.
pub(crate) fn blind_review_unnamed(agent_type: &str, label_role: Option<&str>) -> bool {
    let review = [
        GateRole::InformedReview.key(),
        GateRole::SecondOpinion.key(),
    ];
    agent_type == WORK_REVIEWER && !label_role.is_some_and(|written| review.contains(&written))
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
    let default = &list.default;
    let (lead, models, default) = match &list.below {
        None => (
            String::new(),
            list.models.join(", "),
            format!(", or on the default ({default})"),
        ),
        // A default that the cut left out is no way to start.
        Some(maker) => (
            format!(
                " that {} the maker of this slice, {maker}",
                if list.models.iter().all(|model| model == maker) {
                    "does not rank above"
                } else {
                    "ranks below"
                }
            ),
            list.models.join(", "),
            if list
                .models
                .iter()
                .any(|model| model == default.model.as_str())
            {
                format!(", or on the default ({default})")
            } else {
                String::new()
            },
        ),
    };
    format!(
        "ShipIt: start {agent_type} on a model of the setup's {key} list{lead} (agents.roles.{key}.models: {models}{risky}){default}, or ask the owner once; when the owner names a model for this one run, log it first: shipit log <slice> note --text \"owner model: {key} <model>:<effort>\".{}",
        if blind_review_unnamed(agent_type, label_role) {
            BLIND_HINT
        } else {
            ""
        },
    )
}

// The owner's model for one run is a note of the slice's logbook, in this one fixed text; any
// other note is just a note. The role is named by its key, never by an agent type.
pub(crate) fn owner_note(text: &str) -> Option<(GateRole, Choice)> {
    let (key, choice) = text.trim().strip_prefix("owner model: ")?.split_once(' ')?;
    let role = GateRole::ALL.into_iter().find(|role| role.key() == key)?;
    Some((role, Choice::parse(choice)?))
}

// The goal and the slice of a start. `roadmap` is goal-level work and has no logbook entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    pub(crate) goal: String,
    pub(crate) slice: String,
}

fn place_of_branch(branch: Option<&str>) -> Option<Place> {
    let (goal, slice) = parse_slice_branch(branch?)?;
    Some(Place {
        goal: goal.to_string(),
        slice: slice.to_string(),
    })
}

fn place_of_label(written: &str) -> Option<Place> {
    match written.split('·').collect::<Vec<_>>().as_slice() {
        [goal, slice, _role, _model] => {
            let goal = GoalName::parse(goal)?;
            (SliceName::parse(slice).is_some() || *slice == "roadmap").then(|| Place {
                goal: goal.to_string(),
                slice: (*slice).to_owned(),
            })
        }
        _ => None,
    }
}

// The prompt's branch line names the place of a start, then the session's branch; the written
// label is the last resort.
pub(crate) fn place_of(
    branch_line: Option<&str>,
    session_branch: Option<&str>,
    written: &str,
) -> Option<Place> {
    place_of_branch(branch_line)
        .or_else(|| place_of_branch(session_branch))
        .or_else(|| place_of_label(written))
}

// A note is left while the starts that used it are fewer than the notes that name this role and
// model. The note's effort is not compared: effort is never checked.
pub(crate) fn owner_note_left(
    notes: &[String],
    admitted: &[Admitted],
    place: &Place,
    role: GateRole,
    model: &str,
) -> bool {
    let named = notes
        .iter()
        .filter_map(|text| owner_note(text))
        .filter(|(noted, choice)| *noted == role && choice.model.as_str() == model)
        .count();
    let used = admitted
        .iter()
        .filter(|line| {
            line.owner_model
                && line.goal.as_deref() == Some(place.goal.as_str())
                && line.slice.as_deref() == Some(place.slice.as_str())
                && line.role == role.key()
                && line.model == model
        })
        .count();
    used < named
}

// A call with no effort, or one off the scale, runs at an effort the gate cannot see.
pub(crate) fn label_of(
    place: Option<&Place>,
    role: GateRole,
    model: &str,
    effort: Option<Effort>,
) -> String {
    let mut label = String::new();
    if let Some(place) = place {
        label.push_str(&place.goal);
        label.push('·');
        label.push_str(&place.slice);
        label.push('·');
    }
    label.push_str(role.key());
    label.push('·');
    label.push_str(model);
    if let Some(effort) = effort {
        label.push(':');
        label.push_str(effort_name(effort));
    }
    label
}

pub(crate) fn label_context(label: &str, blind_hint: bool) -> String {
    format!(
        "ShipIt: this agent's label is {label}; give it as the description of the Agent call next time.{}",
        if blind_hint { BLIND_HINT } else { "" }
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
            transcript_path: None,
            agent_transcript_path: None,
            name: None,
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
                below: None,
            })
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_tool_is_the_plugins_binary_or_a_launcher_only_by_the_folder_it_is_in(
            root in "(/[a-z.]{1,6}[a-z]){0,3}",
            folder in prop_oneof![Just("libexec"), Just("bin"), Just("target"), Just("libexec2")],
            system in "[a-z0-9_-]{1,8}",
        ) {
            let ready = PathBuf::from(format!("{root}/{folder}/{system}/shipit"));
            prop_assert_eq!(from_published_plugin(&ready), folder == "libexec");
            let tool = PathBuf::from(format!("{root}/{folder}/shipit"));
            let manifest = PathBuf::from(format!("{root}/.claude-plugin/plugin.json"));
            prop_assert_eq!(plugin_manifest(&tool), (folder == "bin").then_some(manifest));
        }

        #[test]
        fn a_maker_is_refused_only_while_a_maker_of_its_branch_runs(
            branch in "slice/[a-z]{1,2}/[a-z]{1,2}",
            running in proptest::collection::vec("slice/[a-z]{1,2}/[a-z]{1,2}", 0..4),
        ) {
            let text = maker_running(&branch, &running);
            prop_assert_eq!(text.is_some(), running.contains(&branch));
            if let Some(text) = text {
                let wanted = format!("a maker of {branch} is still running");
                prop_assert!(text.contains(&wanted));
            }
        }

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
        fn an_isolated_work_reviewer_without_a_branch_line_needs_a_line_on_a_slice_branch(
            tool in prop_oneof![Just("Agent"), Just("Task")],
            kind in prop_oneof![Just(WORK_REVIEWER), Just(TESTER)],
            isolation in prop_oneof![
                Just(Some(json!("worktree"))), Just(None), Just(Some(json!("folder"))),
                Just(Some(json!(1))),
            ],
            branch in "[a-z][a-z/0-9-]{0,10}",
            prompt in 0_usize..4,
        ) {
            let lines = match prompt {
                0 => "Review it.".to_owned(),
                1 => format!("shipit-branch: {branch}\nReview it."),
                2 => format!("shipit-branch: {branch}\nshipit-branch: {branch}-2"),
                _ => "shipit-branch:  ".to_owned(),
            };
            let mut call = json!({"subagent_type": kind, "prompt": lines});
            if let (Some(object), Some(isolation)) = (call.as_object_mut(), isolation.clone()) {
                object.insert("isolation".to_owned(), isolation);
            }
            let isolated = isolation == Some(json!("worktree"));
            let wanted = match prompt {
                0 if kind == WORK_REVIEWER && isolated => Target::LineOnSlice(kind.to_owned()),
                0 => Target::Gated { role: kind.to_owned(), branch: None },
                1 => Target::Gated { role: kind.to_owned(), branch: Some(branch) },
                2 => Target::Bad("the prompt names two branches".to_owned()),
                _ => Target::Bad("the shipit-branch line names no branch".to_owned()),
            };
            prop_assert_eq!(review_target(&bare(tool, call)), wanted);
        }

        #[test]
        fn only_a_work_reviewer_started_without_isolation_is_refused_for_it(
            tool in prop_oneof![Just("Agent"), Just("Task"), Just("Bash"), Just("Read")],
            kind in prop_oneof![
                Just(WORK_REVIEWER.to_owned()), Just(TESTER.to_owned()),
                Just("shipit:plan-reviewer".to_owned()), Just("general-purpose".to_owned()),
                "[a-z:-]{0,16}",
            ],
            isolation in prop_oneof![
                Just(Some(json!("worktree"))), Just(None), Just(Some(json!("folder"))),
                Just(Some(json!(1))),
            ],
        ) {
            let mut call = json!({"subagent_type": kind, "prompt": "p"});
            if let (Some(object), Some(isolation)) = (call.as_object_mut(), isolation.clone()) {
                object.insert("isolation".to_owned(), isolation);
            }
            let refused = matches!(tool, "Agent" | "Task")
                && kind == WORK_REVIEWER
                && isolation != Some(json!("worktree"));
            prop_assert_eq!(reviewer_not_isolated(&bare(tool, call)), refused);
        }

        #[test]
        fn background_tasks_list_the_subagents_unless_one_has_no_id(
            subagents in proptest::collection::vec("[a-z0-9]{1,8}", 0..5),
            others in 0_usize..5,
            unnamed in proptest::option::of(proptest::sample::select(vec![
                json!({"type": "subagent"}),
                json!({"type": "subagent", "id": 7}),
            ])),
        ) {
            let mut tasks: Vec<Value> =
                subagents.iter().map(|id| json!({"type": "subagent", "id": id})).collect();
            tasks.extend(vec![json!({"type": "shell", "id": "b1"}); others]);
            tasks.push(json!({"type": "shell"}));
            tasks.push(json!("not an object"));
            let known = unnamed.is_none();
            tasks.extend(unnamed);
            let text = json!({"cwd": "/r", "background_tasks": tasks}).to_string();
            prop_assert_eq!(
                parse_input(text.as_bytes()).map(|input| input.background_subagents),
                Ok(known.then_some(subagents))
            );
        }

        #[test]
        fn a_slice_lead_is_refused_only_while_a_lead_of_its_slice_is_up(
            goal in "[ab]",
            slice in "[ab]",
            up in proptest::collection::vec(
                (proptest::sample::select(vec!["slice_lead", "maker"]), "[ab]", "[ab]"),
                0..4,
            ),
        ) {
            let place = Place { goal: goal.clone(), slice: slice.clone() };
            let lines: Vec<Admitted> = up
                .iter()
                .map(|(role, goal, slice)| Admitted {
                    session: "s1".to_owned(),
                    call: "c1".to_owned(),
                    role: (*role).to_owned(),
                    model: "sonnet".to_owned(),
                    effort: None,
                    label: "l".to_owned(),
                    goal: Some(goal.clone()),
                    slice: Some(slice.clone()),
                    owner_model: false,
                    time: "2026-11-29T09:00:00Z".to_owned(),
                })
                .collect();
            let busy = up.contains(&("slice_lead", goal, slice));
            prop_assert_eq!(lead_running(GateRole::SliceLead, &place, &lines).is_some(), busy);
            prop_assert_eq!(lead_running(GateRole::Planner, &place, &lines), None);
        }

        #[test]
        fn a_maker_starts_on_any_model_of_its_list_at_any_effort(
            list in list(),
            kind in proptest::sample::select(vec![MAKER, "shipit:reader"]),
            model in proptest::option::of(proptest::sample::select(MODELS.to_vec())),
        ) {
            let role = gate_role(kind, None);
            prop_assert_eq!(role == Some(GateRole::Maker), kind == MAKER);
            let listed = model.is_some_and(|model| list.models.iter().any(|m| m == model));
            let verdict = start_verdict(&list, model);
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
            ("shipit:planner", "planner"),
            ("shipit:slice", "slice_lead"),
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
            assert_eq!(group_of(Some(agent_type)), Group::Other, "{agent_type}");
        }
        assert_eq!(group_of(None), Group::Other);
        let table = serde_json::to_value(&ranges_with(&[]).agents.roles).expect("JSON");
        for role in GateRole::ALL {
            assert!(table.get(role.key()).is_some(), "{}", role.key());
        }
        assert_eq!(
            label_role("v1·x·second_opinion·opus:high"),
            Some("second_opinion")
        );
        assert_eq!(
            label_role("second_opinion·opus:high"),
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
        assert_eq!(review.models, named(&["opus", "fable"]));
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
    fn every_role_reads_its_own_list() {
        let order = ["haiku", "sonnet", "opus", "fable"];
        let models = order.map(|model| toml::Value::String(model.to_owned()));
        for role in GateRole::ALL {
            let at = |key: &str| format!("agents.roles.{}.{key}", role.key());
            let (models_at, default_at) = (at("models"), at("default"));
            let setup = ranges_with(&[
                (models_at.as_str(), toml::Value::Array(models.to_vec())),
                (
                    default_at.as_str(),
                    toml::Value::String("haiku:xhigh".to_owned()),
                ),
            ]);
            let list = role_list(&setup.agents.roles, role);
            assert_eq!(list.models, order.map(str::to_owned), "{}", role.key());
            assert_eq!(list.default, choice("haiku:xhigh"), "{}", role.key());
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
        let review = "ShipIt: start shipit:work-reviewer on a model of the setup's informed_review list (agents.roles.informed_review.models: opus, fable; risky: fable:high), or on the default (opus:high), or ask the owner once; when the owner names a model for this one run, log it first: shipit log <slice> note --text \"owner model: informed_review <model>:<effort>\".";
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

    const LADDER: [&str; 4] = ["haiku", "sonnet", "opus", "fable"];

    fn ladder() -> Order {
        Order::new(
            LADDER
                .iter()
                .map(|name| Model::parse(name).expect("a model"))
                .collect(),
        )
        .expect("an order")
    }

    fn rung(model: &str) -> Option<usize> {
        LADDER.iter().position(|name| *name == model)
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_reader_list_is_cut_to_the_models_below_the_maker_or_to_the_maker_itself(
            models in proptest::sample::subsequence(LADDER.to_vec(), 1..=LADDER.len()),
            risky in proptest::option::of(0..LADDER.len()),
            maker in prop_oneof![proptest::sample::select(LADDER.to_vec()), Just("gpt")],
            model in proptest::option::of(prop_oneof![
                proptest::sample::select(LADDER.to_vec()), Just("gpt"),
            ]),
        ) {
            let risky = risky.map(|at| choice(&format!("{}:high", models[at.min(models.len() - 1)])));
            let list = RoleList {
                models: models.iter().map(|name| (*name).to_owned()).collect(),
                default: choice(&format!("{}:low", models[0])),
                risky,
                below: None,
            };
            let cut = below_maker(list.clone(), &ladder(), maker);
            let Some(ceiling) = rung(maker) else {
                prop_assert_eq!(cut, list);
                return Ok(());
            };
            let some_below = models.iter().any(|name| rung(name) < Some(ceiling));
            prop_assume!(some_below || models.contains(&maker));
            let allowed = |name: &str| {
                if some_below { rung(name) < Some(ceiling) } else { name == maker }
            };
            let kept: Vec<String> = list.models.iter().filter(|name| allowed(name)).cloned().collect();
            prop_assert_eq!(&cut.models, &kept);
            prop_assert_eq!(
                cut.risky.as_ref(),
                list.risky.as_ref().filter(|risky| allowed(risky.model.as_str()))
            );
            prop_assert_eq!(&cut.default, &list.default);
            prop_assert_eq!(cut.below.as_deref(), Some(maker));
            let verdict = start_verdict(&cut, model);
            if let Some(model) = model.filter(|model| rung(model) >= Some(ceiling) && some_below) {
                prop_assert_eq!(verdict, Verdict::Off, "{}", model);
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_reader_list_wholly_above_the_maker_is_left_as_it_is(
            at in 0..LADDER.len() - 1,
            take in proptest::collection::vec(any::<bool>(), LADDER.len()),
            risky in any::<bool>(),
        ) {
            let models: Vec<String> = LADDER
                .iter()
                .enumerate()
                .filter(|(rung, _)| *rung > at && take[*rung])
                .map(|(_, name)| (*name).to_owned())
                .collect();
            prop_assume!(!models.is_empty());
            let list = RoleList {
                default: choice(&format!("{}:low", models[0])),
                risky: risky.then(|| choice(&format!("{}:high", models[0]))),
                models,
                below: None,
            };
            prop_assert_eq!(below_maker(list.clone(), &ladder(), LADDER[at]), list);
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_default_the_cut_removed_is_left_out_of_the_refusal(
            models in proptest::sample::subsequence(LADDER.to_vec(), 1..=LADDER.len()),
            default in proptest::sample::select(LADDER.to_vec()),
            maker in proptest::sample::select(LADDER.to_vec()),
        ) {
            let list = RoleList {
                models: models.iter().map(|name| (*name).to_owned()).collect(),
                default: choice(&format!("{default}:low")),
                risky: None,
                below: None,
            };
            let cut = below_maker(list, &ladder(), maker);
            prop_assume!(cut.below.is_some());
            let refusal = role_refusal("shipit:reader", GateRole::Reader, &cut, None);
            let named = refusal.contains(&format!("or on the default ({})", cut.default));
            prop_assert_eq!(named, cut.models.iter().any(|name| name == default), "{}", refusal);
        }
    }

    #[test]
    fn a_reader_cut_below_its_maker_is_denied_with_the_maker_and_the_models() {
        let ranges = ranges_with(&[]);
        let reader = role_list(&ranges.agents.roles, GateRole::Reader);
        let cut = below_maker(reader, &ladder(), "sonnet");
        assert_eq!(
            role_refusal("shipit:reader", GateRole::Reader, &cut, None),
            "ShipIt: start shipit:reader on a model of the setup's reader list that ranks below the maker of this slice, sonnet (agents.roles.reader.models: haiku), or on the default (haiku:high), or ask the owner once; when the owner names a model for this one run, log it first: shipit log <slice> note --text \"owner model: reader <model>:<effort>\"."
        );
    }

    #[test]
    fn a_reader_cut_to_the_maker_itself_is_not_said_to_rank_below_it() {
        let list = RoleList {
            models: vec!["haiku".to_owned(), "sonnet".to_owned()],
            default: choice("haiku:low"),
            risky: None,
            below: None,
        };
        let cut = below_maker(list, &ladder(), "haiku");
        let refusal = role_refusal("shipit:reader", GateRole::Reader, &cut, None);
        assert!(
            refusal.contains(
                "reader list that does not rank above the maker of this slice, haiku (agents.roles.reader.models: haiku)"
            ),
            "{refusal}"
        );
        assert!(!refusal.contains("ranks below"), "{refusal}");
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
        assert_eq!(minimal.name, None);
        let named = parse_input(br#"{"cwd":"/r","name":"agent-a1"}"#).expect("reads");
        assert_eq!(named.name.as_deref(), Some("agent-a1"));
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
            br#"{"cwd":"/r","hook_event_name":"SubagentStart","session_id":"s","tool_use_id":"t","agent_id":"a","agent_type":"shipit:slice","source":"startup"}"#,
        )
        .expect("reads");
        assert_eq!(event.event, "SubagentStart");
        assert_eq!(
            (
                event.session_id,
                event.tool_use_id,
                event.agent_id,
                event.agent_type,
                event.source
            ),
            (
                Some("s".to_owned()),
                Some("t".to_owned()),
                Some("a".to_owned()),
                Some("shipit:slice".to_owned()),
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
        let warn = answer_json(&Answer::Warn("w".to_owned())).expect("a decision");
        assert_eq!(
            serde_json::from_str::<Value>(&warn).expect("JSON"),
            json!({"hookSpecificOutput": {
                "hookEventName": "PreToolUse",
                "additionalContext": "w",
            }})
        );
        assert!(!warn.contains('\n'));
    }

    fn noted(place: &Place, role: GateRole, model: &str, owner_model: bool) -> Admitted {
        Admitted {
            session: "s1".to_owned(),
            call: "t1".to_owned(),
            role: role.key().to_owned(),
            model: model.to_owned(),
            effort: None,
            label: "l".to_owned(),
            goal: Some(place.goal.clone()),
            slice: Some(place.slice.clone()),
            owner_model,
            time: "2026-11-29T00:00:00Z".to_owned(),
        }
    }

    fn here() -> Place {
        Place {
            goal: "v1".to_owned(),
            slice: "w".to_owned(),
        }
    }

    #[test]
    fn an_owner_note_is_read_only_in_its_fixed_form() {
        let maker_on_opus = Some((GateRole::Maker, choice("opus:high")));
        assert_eq!(owner_note("owner model: maker opus:high"), maker_on_opus);
        assert_eq!(owner_note("  owner model: maker opus:high "), maker_on_opus);
        for text in [
            "owner model: maker opus",
            "owner model: boss opus:high",
            "Owner model: maker opus:high",
            "owner model: maker opus:high because",
            "owner model: shipit:maker opus:high",
            "owner model:  maker opus:high",
            "an ordinary note",
        ] {
            assert_eq!(owner_note(text), None, "{text}");
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_role_starts_outside_a_project_only_when_a_repository_is_enough_for_it(
            role in proptest::sample::select(GateRole::ALL.to_vec()),
            kind in proptest::sample::select(vec![
                FolderKind::NoRepository,
                FolderKind::Repository,
                FolderKind::Project,
            ]),
            by_folder in any::<bool>(),
        ) {
            let on_a_slice = ["slice_lead", "planner", "maker", "tester"].contains(&role.key());
            let refused = kind == FolderKind::NoRepository
                || kind == FolderKind::Repository && on_a_slice;
            let answer = outside_refusal("shipit:x", role, kind, Path::new("/r"), by_folder);
            prop_assert_eq!(answer.is_some(), refused);
        }

        #[test]
        fn an_owner_note_names_its_role_by_key(
            role in proptest::sample::select(GateRole::ALL.to_vec()),
            model in proptest::sample::select(MODELS.to_vec()),
            effort in proptest::sample::select(EFFORTS.to_vec()),
            pad in "[ \t]{0,3}",
        ) {
            let text = format!("{pad}owner model: {} {model}:{effort}{pad}", role.key());
            prop_assert_eq!(owner_note(&text), Some((role, choice(&format!("{model}:{effort}")))));
        }

        #[test]
        fn the_owners_notes_admit_as_many_starts_as_were_logged(
            role in proptest::sample::select(GateRole::ALL.to_vec()),
            notes in 0_usize..4,
            used in 0_usize..4,
            noise in 0_usize..3,
        ) {
            let place = here();
            let other_role = GateRole::ALL
                .into_iter()
                .find(|other| *other != role)
                .expect("another role");
            let elsewhere = Place { goal: "v1".to_owned(), slice: "x".to_owned() };
            let mut texts = vec![format!("owner model: {} opus:high", role.key()); notes];
            let mut lines = vec![noted(&place, role, "opus", true); used];
            for _ in 0..noise {
                texts.push(format!("owner model: {} opus:high", other_role.key()));
                texts.push(format!("owner model: {} fable:high", role.key()));
                texts.push("a plain note".to_owned());
                lines.push(noted(&place, other_role, "opus", true));
                lines.push(noted(&place, role, "fable", true));
                lines.push(noted(&elsewhere, role, "opus", true));
                lines.push(noted(&place, role, "opus", false));
            }
            prop_assert_eq!(owner_note_left(&texts, &lines, &place, role, "opus"), used < notes);
        }

        #[test]
        fn the_true_label_comes_from_the_place_the_role_and_the_call(
            names in proptest::collection::vec(
                ("[a-z][a-z0-9-]{0,8}", "[a-z][a-z0-9-]{0,8}"), 3,
            ),
            present in proptest::collection::vec(any::<bool>(), 3),
            free in "[a-z ]{0,12}",
            role in proptest::sample::select(GateRole::ALL.to_vec()),
            model in proptest::sample::select(MODELS.to_vec()),
            effort in proptest::option::of(proptest::sample::select(vec![
                Effort::Low, Effort::Medium, Effort::High, Effort::Xhigh, Effort::Max,
            ])),
        ) {
            prop_assume!(names.iter().all(|(_goal, slice)| slice != "roadmap"));
            let branch = |at: usize| format!("slice/{}/{}", names[at].0, names[at].1);
            let line = present[0].then(|| branch(0));
            let session = present[1].then(|| branch(1));
            let written = if present[2] {
                format!("{}·{}·tester·haiku:low", names[2].0, names[2].1)
            } else {
                free
            };
            let place = place_of(line.as_deref(), session.as_deref(), &written);
            let at = [present[0].then_some(0), present[1].then_some(1), present[2].then_some(2)]
            .into_iter()
            .flatten()
            .next();
            let wanted = at.map(|at| Place {
                goal: names[at].0.clone(),
                slice: names[at].1.clone(),
            });
            prop_assert_eq!(&place, &wanted);
            let label = label_of(place.as_ref(), role, model, effort);
            let tail = effort.map_or(String::new(), |effort| format!(":{}", effort_name(effort)));
            let head = place
                .as_ref()
                .map_or(String::new(), |place| format!("{}·{}·", place.goal, place.slice));
            prop_assert_eq!(label, format!("{head}{}·{model}{tail}", role.key()));
        }
    }

    #[test]
    fn the_true_label_names_the_slice_of_a_goal_level_start() {
        let sonnet =
            |place: Option<&Place>, effort| label_of(place, GateRole::Maker, "sonnet", effort);
        assert_eq!(
            place_of(
                Some("slice/v1/x"),
                Some("slice/v1/w"),
                "v9·y·tester·haiku:low"
            ),
            Some(Place {
                goal: "v1".to_owned(),
                slice: "x".to_owned()
            })
        );
        let roadmap = place_of(None, Some("main"), "v0-2·roadmap·anything·x");
        assert_eq!(
            roadmap,
            Some(Place {
                goal: "v0-2".to_owned(),
                slice: "roadmap".to_owned()
            })
        );
        assert_eq!(
            label_of(
                roadmap.as_ref(),
                GateRole::BuildPlanReviewer,
                "fable",
                Some(Effort::Medium)
            ),
            "v0-2·roadmap·build_plan_reviewer·fable:medium"
        );
        assert_eq!(place_of(None, None, "d"), None);
        assert_eq!(
            label_of(
                None,
                GateRole::BuildPlanReviewer,
                "fable",
                Some(Effort::Medium)
            ),
            "build_plan_reviewer·fable:medium"
        );
        let x = place_of(Some("slice/v1/x"), None, "");
        assert_eq!(
            sonnet(x.as_ref(), Some(Effort::Low)),
            "v1·x·maker·sonnet:low"
        );
        assert_eq!(sonnet(x.as_ref(), None), "v1·x·maker·sonnet");
        assert_eq!(
            label_context("v1·x·maker·sonnet:high", false),
            "ShipIt: this agent's label is v1·x·maker·sonnet:high; give it as the description of the Agent call next time."
        );
        assert!(
            label_context("l", true).ends_with("write second_opinion as the role in the label.")
        );
    }
}
