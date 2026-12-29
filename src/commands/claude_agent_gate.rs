use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::commands::setup::load_setup_table;
use crate::commands::verify::verify_at;
use crate::edge::agent_across::{Judged, judged};
use crate::edge::agent_store::{Ledger, RecordLock, append_record, lock_makers};
use crate::edge::clock::now_utc;
use crate::edge::git::Git;
use crate::edge::goal_place::{canonical, owned_goal};
use crate::edge::hook_process::{
    base_names, exists, folder_kind, gate_folder, record_text, run_gate, shipit_project,
    slice_notes,
};
use crate::edge::personal::in_use;
use crate::edge::setup_file::has_setup;
use crate::edge::slice_git::load_policy;
use crate::edge::worktrees::{add_review_worktree, drop_review_worktree, list};
use crate::pure::agent_across::{GoalIs, Work, named_by, path_in_prompt, review_name};
use crate::pure::agent_ledger::{
    Admitted, Change, Entry, Group, MakerRecord, admit, admitted, branch_line, live_calls,
    live_maker_branches, record_line, running_maker_branches, seconds, up,
};
use crate::pure::base::BranchName;
use crate::pure::branch::{is_slice_branch, parse_slice_branch};
use crate::pure::claude_hook::{
    Answer, GateRole, HookInput, MAKER, MAKER_ISOLATED, Place, REVIEWER_ISOLATION, Target, Verdict,
    WORK_REVIEWER, agent_call, below_maker, blind_review_unnamed, call_kind, gate_role, group_of,
    isolated, label_context, label_of, label_role, lead_running, maker_running, outside_refusal,
    owner_note_left, place_of, review_of_no_slice, review_place, review_target,
    reviewer_not_isolated, role_list, role_refusal, safe_field, start_verdict,
};
use crate::pure::failure::{Exit, Failure};
use crate::pure::goal::GoalName;
use crate::pure::goal_repo::shown_path;
use crate::pure::rank::{effort_name, highest_maker};
use crate::pure::receipt::Oid;
use crate::pure::roadmap::SliceName;
use crate::pure::setup::{Effort, HEAD, SETUP_PATH, Setup};
use crate::pure::user_folder::repo_record;
use crate::pure::worktrees::{
    MakerPlace, maker_place, place_text, review_folder, review_worktree, slice_worktree,
};

pub(crate) const HIDDEN: bool = true;
pub(crate) const NEEDS_SETUP: bool = false;
pub(crate) const USAGE: &str =
    "usage: shipit claude-agent-gate (the hook input is read from stdin)";
pub(crate) const SUMMARY: &str = "A Claude Code hook; reads one JSON event from stdin and prints nothing, one deny decision, or an additionalContext note that tells the lead the true label of an agent; outside a ShipIt project it refuses only a ShipIt role that cannot work there.";
pub(crate) const EXITS: [&str; 4] = [
    "no decision, or one decision printed",
    "",
    "internal failure: the hook blocks",
    "",
];

fn deny(text: String) -> Answer {
    Answer::Deny(text)
}

// The branch the prompt names must be a local branch that is not a base: a revision such as
// HEAD, a tag or a remote branch would be judged as some other work.
fn named_branch(git: &Git, branch: &str, bases: &[String]) -> Option<String> {
    let name = BranchName::parse(branch).filter(|name| is_slice_branch(name.as_str()))?;
    if bases.iter().any(|base| base == name.as_str()) {
        return None;
    }
    let full = format!("refs/heads/{name}");
    git.commit_of(OsStr::new(&full)).map(|_commit| full)
}

fn name_the_slice(role: &str) -> String {
    format!(
        "ShipIt: name the slice: add a line \"shipit-branch: <branch>\" to the prompt of {role}."
    )
}

fn name_the_worktree(path: &str) -> String {
    format!("ShipIt: name the slice's worktree: add its path {path} to the prompt of {MAKER}.")
}

fn not_a_slice_branch(branch: &str) -> String {
    format!(
        "ShipIt: \"shipit-branch: {branch}\" must name a local slice branch, not a base branch or another revision."
    )
}

fn receipt_answer(
    role: &str,
    branch: Option<&str>,
    result: Result<String, Failure>,
) -> Option<Answer> {
    let failure = result.err()?;
    Some(deny(match failure.exit {
        Exit::No => format!(
            "ShipIt: {role} needs a check receipt: {}. Run \"shipit check\" on {}, then start it again.",
            failure.message,
            branch.unwrap_or("this working copy")
        ),
        Exit::Usage | Exit::Unclean => {
            format!("ShipIt: {role} cannot start: {}.", failure.message)
        }
    }))
}

fn review_gate(git: &Git, input: &HookInput) -> Option<Answer> {
    let (role, branch) = match review_target(input) {
        Target::NotGated => return None,
        Target::LineOnSlice(role) => {
            return git
                .current_branch()
                .is_some_and(|current| is_slice_branch(&current))
                .then(|| deny(name_the_slice(&role)));
        }
        Target::Bad(why) => {
            return Some(deny(cannot_start(why)));
        }
        Target::Gated { role, branch } => (role, branch),
    };
    let bases = base_names(git);
    if let Some(branch) = branch {
        let Some(full) = named_branch(git, &branch, &bases) else {
            return Some(deny(not_a_slice_branch(&branch)));
        };
        let result = verify_at(git, Some(OsStr::new(&full)));
        receipt_answer(&role, Some(&branch), result)
    } else {
        if git
            .current_branch()
            .is_some_and(|current| bases.contains(&current))
        {
            return Some(deny(name_the_slice(&role)));
        }
        receipt_answer(&role, None, verify_at(git, None))
    }
}

// The cap and each role's models are the base branch's word, as every other limit is: a slice
// cannot raise its own. The setup is the one in use, committed or private: a setup file that is
// only in the working tree says nothing yet. The person's settings come over it.
fn policy_of(git: &Git) -> Result<Setup, Failure> {
    if !has_setup(git, OsStr::new(HEAD)) && exists(&git.top().join(SETUP_PATH)) {
        return Err(Failure::usage(
            "the setup file .config/shipit.toml is not committed, and the setup is read as committed: commit it first",
        ));
    }
    let (head, _table) = load_setup_table(git, OsStr::new(HEAD))?;
    let mut ignored = Vec::new();
    let (policy, _base) = load_policy(git, head, &mut ignored)?;
    in_use(git, policy)
}

fn cap_of(git: &Git, group: Group) -> Result<u64, Failure> {
    let parallel = policy_of(git)?.agents.parallel;
    Ok(match group {
        Group::SliceLead => u64::from(&parallel.slices),
        Group::Other => u64::from(&parallel.agents),
    })
}

// An admitted start of a role: what the record and the label say of it.
struct Start {
    role: GateRole,
    model: String,
    effort: Option<Effort>,
    place: Option<Place>,
    label: String,
    // Some when the owner's note admitted the start: the refusal if the note is used up by then.
    by_note: Option<String>,
    // Some when the description is not the true label: what the lead is told.
    told: Option<String>,
}

// The owner's notes of a slice that no admitted start has used yet.
fn note_left(git: &Git, place: &Place, role: GateRole, model: &str) -> Result<bool, String> {
    let (Some(goal), Some(slice)) = (GoalName::parse(&place.goal), SliceName::parse(&place.slice))
    else {
        return Ok(false);
    };
    let Some(goal) = owned_goal(git, goal).map_err(|failure| failure.message)? else {
        return Ok(false);
    };
    let notes = slice_notes(&goal, &slice)?;
    let record = record_text(git)?;
    Ok(owner_note_left(
        &notes,
        &admitted(&record),
        place,
        role,
        model,
    ))
}

// Every agent of a role starts on a model of the role's list, on its risky choice, or on the
// owner's model for one run, as the base setup and the slice's logbook say; the call's effort is
// never checked. An agent that is no role is not judged here. The call is never changed: a wrong
// description is only told.
fn role_gate(git: &Git, input: &HookInput, from: Option<&Path>) -> Result<Option<Start>, Answer> {
    let Some(tool_input) = input.tool_input.as_ref() else {
        return Ok(None);
    };
    let text = |key: &str| tool_input.get(key).and_then(Value::as_str);
    let Some(agent_type) = text("subagent_type") else {
        return Ok(None);
    };
    let description = text("description").unwrap_or_default();
    let written = label_role(description);
    let Some(role) = gate_role(agent_type, written) else {
        return Ok(None);
    };
    let policy = policy_of(git).map_err(|failure| deny(cannot_start(failure.message)))?;
    let list = role_list(&policy.agents.roles, role);
    let line = branch_line(text("prompt").unwrap_or_default())
        .ok()
        .flatten();
    let session_branch = from.map_or_else(|| git.current_branch(), |_other| None);
    let place = place_of(line, session_branch.as_deref(), description);
    let list = match (role, place.as_ref()) {
        (GateRole::Reader, Some(place)) => {
            let record = record_text(git).map_err(|why| deny(cannot_start(why)))?;
            match highest_maker(&policy, &record, &place.goal, &place.slice) {
                Some(maker) => below_maker(list, &policy.agents.order, &maker),
                None => list,
            }
        }
        _ => list,
    };
    // The rule of one slice lead for each slice reads the place.
    if role == GateRole::SliceLead && place.is_none() {
        return Err(deny(name_the_slice(agent_type)));
    }
    let refusal = role_refusal(agent_type, role, &list, written);
    let by_note = match start_verdict(&list, text("model")) {
        Verdict::Listed | Verdict::Risky => None,
        Verdict::Off => {
            let left = match (text("model"), place.as_ref()) {
                (Some(model), Some(place)) => {
                    note_left(git, place, role, model).map_err(|why| deny(cannot_start(why)))?
                }
                _ => false,
            };
            if !left {
                return Err(deny(refusal));
            }
            Some(refusal)
        }
    };
    let model = text("model").unwrap_or_default().to_owned();
    let effort = text("effort").and_then(Effort::parse);
    let label = label_of(place.as_ref(), role, &model, effort);
    let told = (description != label)
        .then(|| label_context(&label, blind_review_unnamed(agent_type, written)));
    Ok(Some(Start {
        role,
        model,
        effort,
        place,
        label,
        by_note,
        told,
    }))
}

// A maker works in its slice's worktree, which the slice start made and its prompt names; its
// prompt names the slice branch too, and that branch is the Ok of an admitted maker. It starts
// without isolation: Claude Code cannot tell the worktree hook which slice a new worktree is for.
// No other working copy may hold the branch, or the maker could not switch to it.
fn maker_gate(
    git: &Git,
    input: &HookInput,
    role: GateRole,
    from: Option<&Path>,
) -> Result<Option<String>, Answer> {
    let Some(tool_input) = input.tool_input.as_ref() else {
        return Ok(None);
    };
    if role != GateRole::Maker {
        return Ok(None);
    }
    if isolated(input) {
        return Err(deny(MAKER_ISOLATED.to_owned()));
    }
    let prompt = tool_input
        .get("prompt")
        .and_then(Value::as_str)
        .unwrap_or_default();
    match branch_line(prompt) {
        Err(why) => Err(deny(cannot_start(why))),
        Ok(None) => Err(deny(name_the_slice(MAKER))),
        Ok(Some(branch)) => {
            let place = named_branch(git, branch, &base_names(git))
                .and_then(|_full| parse_slice_branch(branch))
                .ok_or_else(|| deny(not_a_slice_branch(branch)))?;
            let top = git
                .main_top()
                .map_err(|failure| deny(cannot_start(failure.message)))?;
            let slice_path = slice_worktree(&top, &place.0, &place.1);
            // From another folder the short path would lead nowhere.
            let (named, path) = match from {
                None => {
                    let short = format!(".shipit/wt/{}/{}", place.0, place.1);
                    (prompt.contains(&short), short)
                }
                Some(session) => (
                    path_in_prompt(prompt, &slice_path, session),
                    shown_path(&slice_path, from),
                ),
            };
            if !named {
                return Err(deny(name_the_worktree(&path)));
            }
            let listed = list(git).map_err(|failure| deny(cannot_start(failure.message)))?;
            let found = maker_place(&listed, branch, &slice_path);
            if found == MakerPlace::Make {
                return Err(deny(cannot_start(format!(
                    "the slice's worktree {} is missing; shipit start makes it, or git worktree add it on {branch}",
                    slice_path.display()
                ))));
            }
            match place_text(&found, branch, &slice_path) {
                Some(text) => Err(deny(cannot_start(text))),
                None => Ok(Some(branch.to_owned())),
            }
        }
    }
}

fn cannot_start(why: impl std::fmt::Display) -> String {
    format!("ShipIt: the agent cannot start: {why}.")
}

// The proof of an admitted start. It is read later as proof, so a line that cannot be written
// refuses the start.
fn append_admitted(
    record: &RecordLock,
    repo: &Path,
    session: &str,
    call: &str,
    start: &Start,
) -> Result<(), String> {
    let line = record_line(&MakerRecord::Admitted(Admitted {
        session: session.to_owned(),
        call: call.to_owned(),
        role: start.role.key().to_owned(),
        model: start.model.clone(),
        effort: start.effort.map(|effort| effort_name(effort).to_owned()),
        label: start.label.clone(),
        goal: start.place.as_ref().map(|place| place.goal.clone()),
        slice: start.place.as_ref().map(|place| place.slice.clone()),
        owner_model: start.by_note.is_some(),
        time: now_utc(),
    }));
    append_record(record, &repo_record(repo, &line)?)
}

// The text of the denial when the start is not admitted. A start on the owner's note counts the
// notes again under the record's lock, which every session of the machine shares, and holds it
// until its admitted line is written: two starts never share a note.
fn admit_start(
    git: &Git,
    input: &HookInput,
    start: Option<&Start>,
    maker_branch: Option<&str>,
    whose: Option<&Path>,
) -> Result<(), String> {
    let session = safe_field(input.session_id.as_deref(), "session_id").map_err(cannot_start)?;
    let call = safe_field(input.tool_use_id.as_deref(), "tool_use_id").map_err(cannot_start)?;
    let group = group_of(call_kind(input));
    let cap = cap_of(git, group).map_err(|failure| cannot_start(failure.message))?;
    let now = seconds(&now_utc()).ok_or_else(|| cannot_start("cannot read the clock"))?;
    let ledger = Ledger::open(session, true)
        .map_err(|why| format!("ShipIt cannot count the running agents: {why}."))?
        .ok_or_else(|| cannot_start("the ledger is missing"))?;
    let held = ledger.locked().map_err(cannot_start)?;
    let entries = held.entries();
    admit(&entries, group, now, cap, whose)?;
    // A record that cannot be read leaves no maker starting or running; the append that follows
    // refuses. Makers of one message are told apart by their start lines, as the ones still
    // starting; the launched ones are running.
    let record = record_text(git).unwrap_or_default();
    let mut busy = live_maker_branches(&record, session, &live_calls(&entries, now));
    busy.extend(running_maker_branches(&record, &entries));
    if let Some(text) = maker_branch.and_then(|branch| maker_running(branch, &busy)) {
        return Err(text);
    }
    if let Some(start) = start
        && let Some(place) = start.place.as_ref()
        && let Some(text) = lead_running(start.role, place, &up(&record, session, &entries, now))
    {
        return Err(text);
    }
    let noted = match start.and_then(|start| Some((start, start.by_note.as_ref()?))) {
        None => None,
        Some((start, refusal)) => {
            let lock = lock_makers().map_err(cannot_start)?;
            let left = match start.place.as_ref() {
                Some(place) => {
                    note_left(git, place, start.role, &start.model).map_err(cannot_start)?
                }
                None => false,
            };
            if !left {
                return Err(refusal.clone());
            }
            Some(lock)
        }
    };
    let reserved = Entry::Reserved {
        group,
        tool_use_id: call.to_owned(),
        at: now,
    };
    held.apply(&[Change::Write(reserved.clone())])
        .map_err(cannot_start)?;
    if let Some(start) = start {
        let written = noted.map_or_else(lock_makers, Ok).and_then(|record| {
            let common = git.common_dir().map_err(|failure| failure.message)?;
            append_admitted(&record, &common, session, call, start)?;
            maker_branch.map_or(Ok(()), |branch| {
                append_start(&record, &common, session, call, branch)
            })
        });
        if let Err(why) = written {
            held.apply(&[Change::Remove(reserved)]).ok();
            return Err(cannot_start(why));
        }
    }
    Ok(())
}

// The start line is what holds the slice while its maker starts, so it is written with the
// reservation, under the ledger's lock.
fn append_start(
    record: &RecordLock,
    repo: &Path,
    session: &str,
    call: &str,
    branch: &str,
) -> Result<(), String> {
    let line = record_line(&MakerRecord::Start {
        session: session.to_owned(),
        call: call.to_owned(),
        branch: branch.to_owned(),
    });
    append_record(record, &repo_record(repo, &line)?)
}

// A session can start in a parent folder of its projects, where no other gate judges a role.
fn outside_answer(input: &HookInput, folder: &Path, goal: GoalIs) -> Option<Answer> {
    let agent_type = call_kind(input)?;
    let role = gate_role(agent_type, None)?;
    let by_folder = goal == GoalIs::One;
    outside_refusal(agent_type, role, folder_kind(folder), folder, by_folder).map(deny)
}

fn judge(input: &HookInput) -> Result<Judged, Answer> {
    let role = call_kind(input).and_then(|kind| gate_role(kind, None));
    if role.is_none() {
        return Ok(Judged::Here(GoalIs::Unknown));
    }
    judged(&named_by(input), &input.cwd).map_err(|why| deny(cannot_start(why)))
}

// The branch of the other repository's main working copy says nothing about this start, so what
// the folder's gates read from it, the prompt has to name.
fn answer_there(git: &Git, input: &HookInput) -> Answer {
    if let Some(answer) = outside_answer(input, git.top(), GoalIs::Unknown) {
        return answer;
    }
    if !shipit_project(git) {
        return Answer::Pass;
    }
    if let Target::Gated { role, branch: None } | Target::LineOnSlice(role) = review_target(input) {
        let of_slice = matches!(named_by(input).work, Some(Work::Slice(..)));
        return deny(if of_slice || role != WORK_REVIEWER {
            name_the_slice(&role)
        } else {
            review_of_no_slice(&role, &input.cwd, git.top())
        });
    }
    if let Some(answer) = review_gate(git, input) {
        return answer;
    }
    let session = canonical(&input.cwd);
    match review_tree(git, input, &session) {
        Ok(tree) => start_answer(git, input, Some(&session), tree.as_ref(), true),
        Err(answer) => answer,
    }
}

// The worktree of a reviewer, to be made at the commit whose receipt was judged.
struct ReviewTree {
    path: PathBuf,
    commit: Oid,
}

// Claude Code isolates an agent only in a worktree of the session's repository, so ShipIt makes
// the one of a reviewer of another repository, where its prompt says.
fn review_tree(git: &Git, input: &HookInput, session: &Path) -> Result<Option<ReviewTree>, Answer> {
    if call_kind(input) != Some(WORK_REVIEWER) {
        return Ok(None);
    }
    let refused = |why: String| deny(cannot_start(why));
    let prompt = input
        .tool_input
        .as_ref()
        .and_then(|value| value.get("prompt"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let branch = branch_line(prompt)
        .map_err(|why| refused(why.to_owned()))?
        .unwrap_or_default();
    // The review gate has refused a base branch already.
    let (Some((goal, slice)), Some(commit)) = (
        parse_slice_branch(branch),
        named_branch(git, branch, &[]).and_then(|full| git.commit_of(OsStr::new(&full))),
    ) else {
        return Err(deny(not_a_slice_branch(branch)));
    };
    let top = git.main_top().map_err(|failure| refused(failure.message))?;
    let folder = review_folder(&top, &goal, &slice);
    let name = review_name(prompt, &folder, session).map_err(|why| refused(why.to_owned()))?;
    let Some(name) = name.filter(|_| !isolated(input)) else {
        return Err(deny(review_place(&shown_path(&folder, Some(session)))));
    };
    let path = review_worktree(&top, &goal, &slice, name).map_err(refused)?;
    if exists(&path) {
        return Err(refused(format!(
            "{} is there already: give the reviewer a new name",
            path.display()
        )));
    }
    Ok(Some(ReviewTree { path, commit }))
}

fn decide(input: &Result<HookInput, String>) -> Answer {
    let goal = match input.as_ref().map(|input| (input, judge(input))) {
        Ok((_, Err(answer))) => return answer,
        Ok((input, Ok(Judged::There(git)))) => return answer_there(&git, input),
        Ok((_, Ok(Judged::Here(goal)))) => goal,
        Err(_why) => GoalIs::Unknown,
    };
    answer_here(input, goal)
}

fn answer_here(input: &Result<HookInput, String>, goal: GoalIs) -> Answer {
    if let Some(answer) = input
        .as_ref()
        .ok()
        .and_then(|input| outside_answer(input, &input.cwd, goal))
    {
        return answer;
    }
    let Some(git) = gate_folder(input) else {
        return Answer::Pass;
    };
    let input = match input {
        Ok(input) => input,
        Err(why) => return deny(cannot_start(why)),
    };
    // The receipt is judged before the isolation, so a reviewer of unchecked work is told to check
    // it first.
    if let Some(answer) = review_gate(&git, input) {
        return answer;
    }
    if reviewer_not_isolated(input) {
        return deny(REVIEWER_ISOLATION.to_owned());
    }
    if !agent_call(input) {
        return Answer::Pass;
    }
    start_answer(&git, input, None, None, goal == GoalIs::Several)
}

// `from`: the session's folder, when it is not in the repository that judges the start. `name_limit`:
// the refusal of a full limit names that repository. For a goal in the one repository the session is
// in, that goes without saying.
fn start_answer(
    git: &Git,
    input: &HookInput,
    from: Option<&Path>,
    tree: Option<&ReviewTree>,
    name_limit: bool,
) -> Answer {
    let start = match role_gate(git, input, from) {
        Ok(start) => start,
        Err(answer) => return answer,
    };
    let recorded = match start
        .as_ref()
        .map_or(Ok(None), |start| maker_gate(git, input, start.role, from))
    {
        Ok(branch) => branch,
        Err(answer) => return answer,
    };
    let whose = match name_limit.then(|| git.main_top()).transpose() {
        Ok(whose) => whose,
        Err(failure) => return deny(cannot_start(failure.message)),
    };
    // Before the ledger's lock is taken: a long checkout must not hold up the other starts.
    if let Some(tree) = tree
        && let Err(failure) = add_review_worktree(git, &tree.path, &tree.commit)
    {
        return deny(cannot_start(failure.message));
    }
    match admit_start(
        git,
        input,
        start.as_ref(),
        recorded.as_deref(),
        whose.as_deref(),
    ) {
        Ok(()) => start
            .and_then(|start| start.told)
            .map_or(Answer::Pass, Answer::Warn),
        Err(text) => {
            if let Some(tree) = tree {
                drop_review_worktree(git, &tree.path);
            }
            deny(text)
        }
    }
}

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    _err: &mut dyn Write,
) -> Result<(), Failure> {
    run_gate(args, out, USAGE, decide)
}
