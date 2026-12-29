use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::Path;

use crate::commands::setup::load_setup_table;
use crate::commands::validate::not_valid;
use crate::edge::clock::now_utc;
use crate::edge::files::read_text;
use crate::edge::git::Git;
use crate::edge::goal_place::{goal_git, repo_goals, slice_git, stand};
use crate::edge::hook_process::record_text;
use crate::edge::places::{Goals, Repo};
use crate::edge::records::{
    WriteNew, append_logbook, build_plan_path, hinted, load_goal, newest_roadmap, receipt_path,
    store_relative, write_new,
};
use crate::edge::setup_file::setup_used;
use crate::edge::slice_git::{branch_tip, file_hash, load_policy, tip_of};
use crate::edge::store::read_json;
use crate::pure::agent_ledger::{admitted_of, safe_id};
use crate::pure::branch::slice_branch;
use crate::pure::failure::Failure;
use crate::pure::finding::{Class, Finding, Outcome, outcome_problems, parse_finding};
use crate::pure::flags::{goal_flag, once, take_value, unknown_argument, worker_flag};
use crate::pure::goal::GoalName;
use crate::pure::goal_pick::{element_named, which_goal};
use crate::pure::logbook::{Entry, line};
use crate::pure::messages::{NOT_A_RESULT, say};
use crate::pure::rank::{
    AuthorRole, Basis, Pick, Rank, Recorded, Worker, author_admitted, author_not_below, pick_run,
    rank_verdict, recorded_of, recorded_worker, role_notice, role_runs,
};
use crate::pure::receipt::Oid;
use crate::pure::review::{
    Claimed, Receipt, ReceiptKind, Subject, form_result, receipt_time, tool,
};
use crate::pure::roadmap::{Element, Roadmap, SliceName};
use crate::pure::setup::{HEAD, Setup};
use crate::pure::text::plain;

pub(crate) const HIDDEN: bool = false;
pub(crate) const NEEDS_SETUP: bool = true;
pub(crate) const USAGE: &str = "usage: shipit receipt <plan-review|informed-review|second-opinion|test-drive> <slice|roadmap> (--from <file> | --result <r> [--finding <t>]…) [--author <w>] [--by <w>] [--author-agent <id>] [--commit <c>] [--goal <name>]";
pub(crate) const SUMMARY: &str = "Records a review or test-drive receipt for the current version of a plan or of the work, with the result and the findings of the checked review file (--from) or typed (--result, --finding), after checking that the reviewer does not rank below the author under the base branch's setup.";
pub(crate) const EXITS: [&str; 4] = [
    "receipt written",
    "refused: rank rule (a reviewer below its author), the author's run, a receipt for this version exists, no check receipt for this content, or no changes against the base",
    "usage, setup, goal, roadmap or finding error",
    "",
];

#[derive(Debug, Default)]
struct Args {
    positional: Vec<String>,
    author: Option<String>,
    author_agent: Option<String>,
    by: Option<String>,
    from: Option<String>,
    result: Option<String>,
    commit: Option<String>,
    findings: Vec<String>,
    goal: Option<GoalName>,
}

fn parse_args(args: &[OsString]) -> Result<Args, Failure> {
    let mut parsed = Args::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.to_str() {
            Some("--author") => once(&mut parsed.author, "--author", rest.next(), USAGE)?,
            Some("--author-agent") => once(
                &mut parsed.author_agent,
                "--author-agent",
                rest.next(),
                USAGE,
            )?,
            Some("--by") => once(&mut parsed.by, "--by", rest.next(), USAGE)?,
            Some("--from") => once(&mut parsed.from, "--from", rest.next(), USAGE)?,
            Some("--result") => once(&mut parsed.result, "--result", rest.next(), USAGE)?,
            Some("--commit") => once(&mut parsed.commit, "--commit", rest.next(), USAGE)?,
            Some("--finding") => parsed
                .findings
                .push(take_value("--finding", rest.next(), USAGE)?.to_owned()),
            Some("--goal") => goal_flag(&mut parsed.goal, rest.next(), USAGE)?,
            Some(flag) if flag.starts_with("--") => return Err(unknown_argument(arg, USAGE)),
            Some(word) => parsed.positional.push(word.to_owned()),
            None => return Err(unknown_argument(arg, USAGE)),
        }
    }
    Ok(parsed)
}

struct Request {
    kind: ReceiptKind,
    target: String,
    author: Option<Worker>,
    author_agent: Option<String>,
    by: Option<Worker>,
    outcome: Outcome,
    findings: Vec<Finding>,
    commit: Option<String>,
    goal: Option<GoalName>,
}

fn request(args: Args) -> Result<Request, Failure> {
    let [kind, target] = args.positional.as_slice() else {
        return Err(Failure::usage(USAGE));
    };
    let kind = ReceiptKind::parse(kind)
        .ok_or_else(|| Failure::usage(format!("unknown kind \"{kind}\"; {USAGE}")))?;
    let (outcome, findings) = match (&args.from, &args.result) {
        (Some(_), Some(_)) => Err(from_and_typed()),
        (Some(_), None) if !args.findings.is_empty() => Err(from_and_typed()),
        (Some(file), None) => from_file(kind, file),
        (None, Some(result)) => typed(kind, result, &args.findings),
        (None, None) => Err(Failure::usage(format!(
            "--from or --result is required; {USAGE}"
        ))),
    }?;
    if args.commit.is_some() && kind == ReceiptKind::PlanReview {
        return Err(Failure::usage(format!(
            "--commit is for work, not a plan; {USAGE}"
        )));
    }
    if let Some(id) = args.author_agent.as_deref().filter(|id| !safe_id(id)) {
        return Err(Failure::usage(format!(
            "--author-agent '{id}' is not an agent id; {USAGE}"
        )));
    }
    Ok(Request {
        kind,
        target: target.clone(),
        author: typed_worker("--author", args.author.as_deref())?,
        author_agent: args.author_agent,
        by: typed_worker("--by", args.by.as_deref())?,
        outcome,
        findings,
        commit: args.commit,
        goal: args.goal,
    })
}

fn typed_worker(flag: &str, text: Option<&str>) -> Result<Option<Worker>, Failure> {
    text.map(|text| worker_flag(flag, Some(text), USAGE))
        .transpose()
}

fn from_and_typed() -> Failure {
    Failure::usage(format!(
        "--from takes the result and the findings from the file: give no --result or --finding; {USAGE}"
    ))
}

// The checks of `shipit validate`, so a file it refuses gives no receipt.
fn from_file(kind: ReceiptKind, file: &str) -> Result<(Outcome, Vec<Finding>), Failure> {
    let text = read_text(Path::new(file))?;
    form_result(kind, file, &text).map_err(|problems| not_valid(file, kind.name(), problems))
}

fn typed(
    kind: ReceiptKind,
    result: &str,
    texts: &[String],
) -> Result<(Outcome, Vec<Finding>), Failure> {
    let outcome = Outcome::parse(result)
        .ok_or_else(|| Failure::usage(say(NOT_A_RESULT, &[("word", &result)])))?;
    let findings = texts
        .iter()
        .enumerate()
        .map(|(index, text)| parse_finding(index, text))
        .collect::<Result<Vec<_>, _>>()
        .map_err(Failure::usage)?;
    let problems = outcome_problems(kind.result_kind(), outcome, &findings);
    if !problems.is_empty() {
        return Err(Failure::usage(problems.join("\n")));
    }
    Ok((outcome, findings))
}

// What a receipt is about: the slice it names (none for a roadmap), where it is kept, the key
// that makes it this version's, and what it says it is about.
struct Target {
    slice: Option<SliceName>,
    key: Oid,
    subject: Subject,
    tree: Option<Oid>,
    commit: Option<Oid>,
}

fn unknown_slice(target: &str, goal: &GoalName) -> Failure {
    Failure::usage(format!(
        "no slice named \"{target}\" in the roadmap of goal \"{goal}\""
    ))
}

fn plan_target(
    git: &Git,
    goals: &Goals,
    goal: &GoalName,
    roadmap: &Roadmap,
    target: &str,
) -> Result<Target, Failure> {
    let (slice, file) = match SliceName::parse(target) {
        None => (None, newest_roadmap(goals, goal)?),
        Some(slice) => match element_named(roadmap, &slice) {
            None => return Err(unknown_slice(target, goal)),
            Some(Element::Proof(_)) => {
                return Err(Failure::usage(format!(
                    "\"{target}\" is a proof step: it has no build plan"
                )));
            }
            Some(Element::Slice(_)) => {
                let file = build_plan_path(goals, goal, &slice);
                (Some(slice), file)
            }
        },
    };
    let key = file_hash(git, &file)?;
    let relative = store_relative(goals, &file);
    Ok(Target {
        slice,
        key,
        subject: Subject::File { file: relative },
        tree: None,
        commit: None,
    })
}

fn work_target(
    git: &Git,
    repo: &Repo,
    (goal, roadmap): (&GoalName, &Roadmap),
    request: &Request,
) -> Result<Target, Failure> {
    let slice =
        SliceName::parse(&request.target).ok_or_else(|| unknown_slice(&request.target, goal))?;
    match element_named(roadmap, &slice).ok_or_else(|| unknown_slice(&request.target, goal))? {
        Element::Proof(_) => {
            return Err(Failure::usage(format!(
                "\"{}\" is a proof step: it has no work to review",
                request.target
            )));
        }
        Element::Slice(found) => {
            if request.kind == ReceiptKind::TestDrive && !found.test_drive {
                return Err(Failure::usage(format!(
                    "slice \"{}\" has no test drive in the roadmap",
                    request.target
                )));
            }
        }
    }
    let branch = slice_branch(goal, &slice);
    let branch_head = branch_tip(git, &branch)
        .ok_or_else(|| Failure::usage(format!("branch {branch} not found")))?;
    // A review of another slice's commit must not stand for this slice's work.
    let commit = match &request.commit {
        Some(rev) => {
            let commit = git
                .commit_of(OsStr::new(rev))
                .ok_or_else(|| Failure::usage(format!("'{rev}' is not a commit")))?;
            if !git.is_ancestor(&commit, &branch_head) {
                return Err(Failure::no(format!("{rev} is not on {branch}")));
            }
            commit
        }
        None => branch_head,
    };
    let tip = tip_of(git, (repo, Some(&setup_used(git)?)), commit)?;
    let checked = tip.checked.ok_or_else(|| match tip.stale {
        Some(stale) => Failure::no(format!("{}: run shipit check on {branch}", stale.reason())),
        None => Failure::no(format!(
            "no check receipt for this content: run shipit check on {branch}"
        )),
    })?;
    let key = match request.kind {
        ReceiptKind::TestDrive => tip.tree.clone(),
        ReceiptKind::PlanReview | ReceiptKind::InformedReview | ReceiptKind::SecondOpinion => {
            checked.patch_id.ok_or_else(|| {
                Failure::no(format!("the slice has no changes against {}", checked.base))
            })?
        }
    };
    Ok(Target {
        slice: Some(slice),
        key,
        subject: Subject::Work {
            branch,
            commit: tip.commit.to_string(),
            tree: tip.tree.to_string(),
            merge_base: checked.merge_base.to_string(),
        },
        tree: Some(tip.tree),
        commit: Some(tip.commit),
    })
}

fn log_receipt(
    goals: &Goals,
    goal: &GoalName,
    (request, target): (&Request, &Target),
    (author, by): (&Worker, &Worker),
    (basis, time): (Basis, &str),
) -> Result<(), Failure> {
    let Some(slice) = &target.slice else {
        return Ok(());
    };
    let entry = Entry::Receipt {
        kind: request.kind.name().to_owned(),
        key: target.key.to_string(),
        tree: target.tree.as_ref().map(ToString::to_string),
        commit: target.commit.as_ref().map(ToString::to_string),
        result: request.outcome.to_string(),
        findings: u64::try_from(request.findings.len()).unwrap_or(u64::MAX),
        author: author.to_string(),
        by: by.to_string(),
        rank: basis.to_string(),
    };
    let text = line(&entry, slice, time, &tool()).map_err(Failure::usage)?;
    append_logbook(goals, goal, &text)
}

// One side of a receipt: the run of the record when there is one, else the typed flag, claimed.
struct Side {
    worker: Worker,
    agent: Option<String>,
    claimed: bool,
}

// A typed flag that disagrees with the record is no refusal: the record is used.
fn side(
    flag: &str,
    typed: Option<&Worker>,
    (run, role): (Option<Recorded>, &str),
    err: &mut dyn Write,
) -> Result<Side, Failure> {
    let Some(run) = run else {
        let worker = typed
            .cloned()
            .ok_or_else(|| Failure::usage(format!("{flag} is required; {USAGE}")))?;
        return Ok(Side {
            worker,
            agent: None,
            claimed: true,
        });
    };
    let agent = plain(&run.agent);
    let worker = recorded_worker(&run, typed).ok_or_else(|| {
        Failure::usage(format!(
            "{flag} needs an effort: the recorded run {agent} names none; {USAGE}"
        ))
    })?;
    if let Some(typed) = typed.filter(|typed| **typed != worker) {
        writeln!(
            err,
            "shipit: {flag} {typed} is not the recorded {role} run {agent} ({run}): the record is used"
        )
        .ok();
    }
    Ok(Side {
        worker,
        agent: Some(run.agent),
        claimed: false,
    })
}

const fn reviewer_role(kind: ReceiptKind) -> &'static str {
    match kind {
        ReceiptKind::PlanReview => "build_plan_reviewer",
        ReceiptKind::InformedReview => "informed_review",
        ReceiptKind::SecondOpinion => "second_opinion",
        ReceiptKind::TestDrive => "tester",
    }
}

// The author is the highest run of its role, the reviewer the newest run of the review's role, on
// the slice (`roadmap` for a roadmap review). Outside Claude Code, or with a deleted record, there
// is no run and the typed flags stand, claimed.
fn workers(
    git: &Git,
    policy: &Setup,
    (request, goal): (&Request, &GoalName),
    (role, slice): (&str, Option<&SliceName>),
    err: &mut dyn Write,
) -> Result<(Side, Side), Failure> {
    let log = record_text(git).map_err(Failure::usage)?;
    let goal = goal.to_string();
    let slice = slice.map_or_else(|| "roadmap".to_owned(), ToString::to_string);
    let of = AuthorRole {
        goal: &goal,
        slice: &slice,
        role,
    };
    let runs = role_runs(&log, &of);
    let author_run = match &request.author_agent {
        None => pick_run(policy, &runs, Pick::Highest),
        Some(agent) => {
            let line = admitted_of(&log, agent);
            author_admitted(request.author.as_ref(), agent, line.as_ref(), &of)?;
            line.map(|line| recorded_of(agent, &line))
        }
    };
    let author = side("--author", request.author.as_ref(), (author_run, role), err)?;
    author_not_below(policy, &author.worker, &runs, &of)?;
    let reviewer = AuthorRole {
        goal: &goal,
        slice: &slice,
        role: reviewer_role(request.kind),
    };
    let by_run = pick_run(policy, &role_runs(&log, &reviewer), Pick::Newest);
    let by = side("--by", request.by.as_ref(), (by_run, reviewer.role), err)?;
    Ok((author, by))
}

// An author who is not the setup's role is recorded, with a notice; the rank rule alone refuses.
fn print_notice(notice: Option<&str>, err: &mut dyn Write) {
    if let Some(notice) = notice {
        writeln!(err, "shipit: {notice}").ok();
    }
}

// A blocking finding with no level is recorded and counted as before: the review skill asks for one, the tool does not refuse.
fn print_no_level_notices(kind: ReceiptKind, findings: &[Finding], err: &mut dyn Write) {
    match kind {
        ReceiptKind::InformedReview | ReceiptKind::SecondOpinion => {
            for finding in findings
                .iter()
                .filter(|finding| finding.class == Class::MustFix && finding.proof.is_none())
            {
                writeln!(
                    err,
                    "shipit: {} names no proof level: a blocking finding is shown or traced",
                    finding.id
                )
                .ok();
            }
        }
        ReceiptKind::PlanReview | ReceiptKind::TestDrive => {}
    }
}

// The `receipt written` line: the rank basis, and the sides typed with no run.
fn print_written(
    out: &mut dyn Write,
    (kind, target): (ReceiptKind, &Target),
    (author, by): (&Worker, &Worker),
    (by_rank, basis): (&Rank, Basis),
    claimed: Claimed,
) {
    let short = target.key.as_str().get(..12).unwrap_or(target.key.as_str());
    let rank = match basis {
        Basis::Above => format!("{by} above {author}"),
        Basis::Same if kind == ReceiptKind::SecondOpinion => {
            format!("{by} same rank as {author}, blind")
        }
        Basis::Same => format!("{by} same rank as {author}"),
        // A reviewer with a place in the order leaves the author as the other vendor's model.
        Basis::OtherVendor if by_rank.place.is_some() => {
            format!("{by} independent of {author}, an author of another vendor")
        }
        Basis::OtherVendor => format!("{by} of another vendor, independent of {author}"),
    };
    let claims = claimed
        .who()
        .map_or_else(String::new, |who| format!(" (claimed: {who})"));
    writeln!(
        out,
        "receipt written: {} for {} ({short}), {rank}{claims}",
        kind.name(),
        target
            .slice
            .as_ref()
            .map_or_else(|| "roadmap".to_owned(), ToString::to_string),
    )
    .ok();
}

// Only a plan review's receipt is in the user folder.
fn write_failed(goals: &Goals, kind: ReceiptKind, failure: Failure) -> Failure {
    match kind {
        ReceiptKind::PlanReview => hinted(goals)(failure),
        ReceiptKind::InformedReview | ReceiptKind::SecondOpinion | ReceiptKind::TestDrive => {
            failure
        }
    }
}

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    let stand = stand(args)?;
    stand.gate()?;
    let request = request(parse_args(args)?)?;
    let found = repo_goals(stand.git())?;
    let goals = found.goals();
    let goal = which_goal(
        request.goal.as_ref(),
        stand.git().current_branch().as_deref(),
        &found.names(),
    )?;
    found.own(&goal)?;
    let roadmap = load_goal(goals, &goal)?;
    let git = match SliceName::parse(&request.target) {
        Some(slice) => slice_git(stand, &found, (&goal, &roadmap), &slice)?,
        None => goal_git(stand, &found, &goal)?,
    };
    let (head, _table) = load_setup_table(&git, OsStr::new(HEAD))?;
    let (policy, _base_ref) = load_policy(&git, head, err)?;
    let repo = Repo::of(&git.common_dir()?);

    let (target, role, role_of) = match request.kind {
        ReceiptKind::PlanReview => (
            plan_target(&git, goals, &goal, &roadmap, &request.target)?,
            "planner",
            &policy.agents.roles.planner,
        ),
        ReceiptKind::InformedReview | ReceiptKind::SecondOpinion | ReceiptKind::TestDrive => (
            work_target(&git, &repo, (&goal, &roadmap), &request)?,
            "maker",
            &policy.agents.roles.maker,
        ),
    };
    let (author, by) = workers(
        &git,
        &policy,
        (&request, &goal),
        (role, target.slice.as_ref()),
        err,
    )?;
    let (author_rank, by_rank, basis) = rank_verdict(&policy, &author.worker, &by.worker)?;
    let notice = role_notice(role, role_of, &author.worker, &author_rank);
    print_notice(notice.as_deref(), err);
    let is_role = Some(notice.is_none());
    let is_planner = is_role.filter(|_| request.kind == ReceiptKind::PlanReview);
    let is_maker = is_role.filter(|_| request.kind != ReceiptKind::PlanReview);
    let claimed = Claimed {
        author: author.claimed,
        by: by.claimed,
    };
    let time = now_utc();
    let receipt = Receipt {
        kind: request.kind.name(),
        version: 2,
        key: target.key.to_string(),
        slice: target.slice.as_ref(),
        subject: target.subject.clone(),
        author: &author_rank,
        author_agent: author.agent.as_deref(),
        author_is_maker: is_maker,
        author_is_planner: is_planner,
        by: &by_rank,
        by_agent: by.agent.as_deref(),
        claimed: claimed.words(),
        rank: basis,
        result: request.outcome,
        findings: &request.findings,
        time: time.clone(),
        tool: tool(),
    };
    let path = receipt_path(goals, &repo, request.kind, &target.key);
    match write_new(&path, &receipt) {
        Ok(()) => {}
        Err(WriteNew::Exists) => {
            let when = receipt_time(read_json(&path).as_deref())
                .unwrap_or_else(|| "unreadable".to_owned());
            return Err(Failure::no(format!(
                "a {} receipt for this version already exists ({when})",
                request.kind.name()
            )));
        }
        Err(WriteNew::Cannot(failure)) => return Err(write_failed(goals, request.kind, failure)),
    }
    log_receipt(
        goals,
        &goal,
        (&request, &target),
        (&author.worker, &by.worker),
        (basis, &time),
    )?;
    print_no_level_notices(request.kind, &request.findings, err);
    print_written(
        out,
        (request.kind, &target),
        (&author.worker, &by.worker),
        (&by_rank, basis),
        claimed,
    );
    writeln!(out, "Next: shipit status").ok();
    Ok(())
}
