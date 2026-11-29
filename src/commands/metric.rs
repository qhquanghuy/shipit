use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::Path;

use serde::Serialize;

use crate::commands::setup::load_setup_table;
use crate::edge::check_env::branch_name;
use crate::edge::clock::now_utc;
use crate::edge::files::read_text;
use crate::edge::git::Git;
use crate::edge::records::{
    goal_names, goal_runs, kept_files, kept_metrics, load_goal, metric_record_path, metric_records,
    read_logbook, receipt_findings, store_dir,
};
use crate::edge::slice_git::refuse_unclean_work;
use crate::edge::store::write_json_atomic;
use crate::pure::agent_ledger::{MAKERS_LOG, goal_agents};
use crate::pure::branch::parse_slice_branch;
use crate::pure::complete::{kept, lost_receipts};
use crate::pure::failure::Failure;
use crate::pure::flags::unknown_argument;
use crate::pure::goal::GoalName;
use crate::pure::metric::{
    MetricName, MetricValue, history, kept_models, outlier, parse_kept, read_record,
};
use crate::pure::review::tool;
use crate::pure::roadmap::SliceName;
use crate::pure::run_record::{newest, slice_sums};
use crate::pure::setup::{HEAD, toml_table};

pub(crate) const HIDDEN: bool = false;
pub(crate) const NEEDS_SETUP: bool = true;
pub(crate) const USAGE: &str =
    "usage: shipit metric <name> <value> | shipit metric --runs [--goal <name>]";
pub(crate) const SUMMARY: &str = "Records one measured number for this version of the work and says when it is an outlier against the project's history; it never fails on an outlier; with --runs, prints each goal's run records and kept numbers per slice, and works on uncommitted changes.";
pub(crate) const EXITS: [&str; 4] = [
    "recorded",
    "",
    "usage or setup error",
    "uncommitted changes",
];

#[derive(Serialize)]
struct MetricFile<'a> {
    kind: &'static str,
    version: u8,
    key: String,
    goal: Option<&'a GoalName>,
    slice: Option<&'a SliceName>,
    name: &'a MetricName,
    value: MetricValue,
    time: String,
    tool: String,
}

fn numbers_text(numbers: &BTreeMap<MetricName, MetricValue>) -> String {
    let parts: Vec<String> = numbers
        .iter()
        .map(|(name, value)| format!("{name} {value}"))
        .collect();
    parts.join(", ")
}

fn slice_line(
    slice: &SliceName,
    numbers: &BTreeMap<MetricName, MetricValue>,
    models: Option<&BTreeMap<String, String>>,
) -> String {
    let mut line = format!("  {slice}: {}", numbers_text(numbers));
    if let Some(roles) = models.filter(|roles| !roles.is_empty()) {
        let parts: Vec<String> = roles
            .iter()
            .map(|(role, ids)| format!("{role} {ids}"))
            .collect();
        line.push_str("; models: ");
        line.push_str(&parts.join(", "));
    }
    line
}

// An open goal's numbers are computed now, from its records, its sessions that have not ended,
// its logbook and the receipts the logbook names. A goal with no roadmap yet is skipped, so the
// other goals still print.
fn open_goal(
    common: &Path,
    store: &Path,
    goal: &GoalName,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    if let Err(failure) = load_goal(common, goal) {
        writeln!(err, "shipit: {}; skipped", failure.message).ok();
        return Ok(());
    }
    let entries = read_logbook(store, goal)?;
    let runs = goal_runs(common, store, goal);
    let records: Vec<_> = metric_records(store)
        .iter()
        .filter_map(read_record)
        .collect();
    let findings = receipt_findings(store, &entries);
    for lost in lost_receipts(&entries, &findings) {
        writeln!(err, "shipit: {lost}").ok();
    }
    let numbers = kept(goal, &records, &runs, &entries, &findings);
    let lines = newest(&runs);
    let sums = slice_sums(&lines);
    writeln!(out, "goal {goal} (open):").ok();
    for (slice, each) in &numbers.numbers {
        writeln!(
            out,
            "{}",
            slice_line(slice, each, numbers.models.get(slice))
        )
        .ok();
    }
    let rest: BTreeMap<MetricName, MetricValue> = sums
        .goal
        .metrics()
        .into_iter()
        .filter(|(name, _value)| name.to_string() != "run-count")
        .collect();
    if sums.goal.tokens > 0 || sums.goal.turns > 0.0 || sums.goal.unpriced > 0 {
        writeln!(out, "  no slice: {}", numbers_text(&rest)).ok();
    }
    if lines.iter().any(|run| run.dollars.is_none()) {
        let mut why: Vec<String> = sums.unpriced.iter().cloned().collect();
        if sums.unread > 0 {
            why.push(format!("{} lines not read", sums.unread));
        }
        if why.is_empty() {
            why.push("runs with no turn".to_owned());
        }
        writeln!(out, "  not priced: {}", why.join("; ")).ok();
    }
    let record = read_text(&common.join(MAKERS_LOG)).unwrap_or_default();
    let own: BTreeSet<String> = lines.iter().filter_map(|run| run.agent.clone()).collect();
    let waiting = goal_agents(&record, &goal.to_string())
        .difference(&own)
        .count();
    if waiting > 0 {
        writeln!(out, "  admitted agents with no run record yet: {waiting}").ok();
    }
    Ok(())
}

// A completed goal's numbers are the ones its kept file holds.
fn completed_goal(goal: &GoalName, text: Option<&str>, out: &mut dyn Write, err: &mut dyn Write) {
    let parsed = text
        .and_then(|text| toml_table(text.as_bytes()).ok())
        .and_then(|table| {
            parse_kept(goal.clone(), &table).map(|found| (found, kept_models(&table)))
        });
    let Some((found, models)) = parsed else {
        writeln!(
            err,
            "shipit: metrics/{goal}.toml is not a metrics file; skipped"
        )
        .ok();
        return;
    };
    writeln!(out, "goal {goal} (completed):").ok();
    for (slice, numbers) in &found.slices {
        writeln!(out, "{}", slice_line(slice, numbers, models.get(slice))).ok();
    }
}

fn print_runs(
    git: &Git,
    only: Option<GoalName>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    let common = git.common_dir()?;
    let store = store_dir(&common);
    let open: BTreeSet<GoalName> = goal_names(&store).into_iter().collect();
    let kept = kept_files(&store);
    let goals: BTreeSet<GoalName> = match only {
        Some(goal) => {
            if !open.contains(&goal) && !kept.iter().any(|(name, _text)| *name == goal) {
                return Err(Failure::usage(format!(
                    "no goal named \"{goal}\" in the store"
                )));
            }
            BTreeSet::from([goal])
        }
        None => open
            .iter()
            .cloned()
            .chain(kept.iter().map(|(name, _text)| name.clone()))
            .collect(),
    };
    if goals.is_empty() {
        writeln!(out, "no run records and no kept metrics").ok();
    }
    for goal in &goals {
        if open.contains(goal) {
            open_goal(&common, &store, goal, out, err)?;
        } else if let Some((_name, text)) = kept.iter().find(|(name, _text)| name == goal) {
            completed_goal(goal, text.as_deref(), out, err);
        }
    }
    Ok(())
}

fn runs_goal(rest: &[OsString]) -> Result<Option<GoalName>, Failure> {
    match rest {
        [] => Ok(None),
        [flag, name] if flag == "--goal" => name
            .to_str()
            .and_then(GoalName::parse)
            .map(Some)
            .ok_or_else(|| {
                Failure::usage(format!(
                    "'{}' is not a goal name; {USAGE}",
                    name.to_string_lossy()
                ))
            }),
        [other, ..] => Err(unknown_argument(other, USAGE)),
    }
}

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    let git = Git::find()?;
    let (_head, _table) = load_setup_table(&git, OsStr::new(HEAD))?;
    if let Some((first, rest)) = args.split_first()
        && first == "--runs"
    {
        return print_runs(&git, runs_goal(rest)?, out, err);
    }
    let [name, number] = args else {
        return Err(Failure::usage(USAGE));
    };
    let name = name.to_str().and_then(MetricName::parse).ok_or_else(|| {
        Failure::usage(format!(
            "'{}' is not a metric name (lowercase letters, digits and \"-\", starting with a \
                 letter); {USAGE}",
            name.to_string_lossy()
        ))
    })?;
    if name.reserved() {
        return Err(Failure::usage(format!(
            "'{name}' is kept by the run records (names that start with run- or findings-, and \
             fix-rounds); {USAGE}"
        )));
    }
    let value = number
        .to_str()
        .and_then(MetricValue::parse)
        .ok_or_else(|| {
            Failure::usage(format!(
                "'{}' is not a number that is finite and not negative; {USAGE}",
                number.to_string_lossy()
            ))
        })?;
    refuse_unclean_work(&git)?;

    let tree = git.tree_of(OsStr::new(HEAD))?;
    let on = branch_name(&git).as_deref().and_then(parse_slice_branch);
    let store = store_dir(&git.common_dir()?);
    let (kept, skipped) = kept_metrics(&store);
    for goal in skipped {
        writeln!(
            err,
            "shipit: metrics/{goal}.toml is not a metrics file; skipped"
        )
        .ok();
    }
    let others = history(
        &metric_records(&store)
            .iter()
            .filter_map(read_record)
            .collect::<Vec<_>>(),
        &kept,
        &name,
        on.as_ref().map(|(goal, slice)| (goal, slice)),
    );
    let file = MetricFile {
        kind: "metric",
        version: 1,
        key: tree.to_string(),
        goal: on.as_ref().map(|(goal, _)| goal),
        slice: on.as_ref().map(|(_, slice)| slice),
        name: &name,
        value,
        time: now_utc(),
        tool: tool(),
    };
    write_json_atomic(&metric_record_path(&store, &tree, &name), &file)?;
    let flag = outlier(value, &others).map_or_else(String::new, |fence| {
        format!(
            " (outlier: above {} from {} slices, local history)",
            fence.above, fence.from
        )
    });
    writeln!(out, "metric: {name} {value}{flag}").ok();
    Ok(())
}
