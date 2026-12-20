use serde::{Serialize, Serializer};
use toml::{Table, Value};

use crate::pure::base::BranchName;
use crate::pure::model_order::{
    Choice, Model, NAME as MODEL_NAME, Order, parse_choice, parse_models, parse_order,
    parse_other_vendors,
};
use crate::pure::packs::Addon;
use crate::pure::quote::json_string;
use crate::pure::repo_path::RepoPath;
use crate::pure::risk::{LockName, RiskPath};
use crate::pure::rules::{
    Parsed, Problem, Problems, at, fail, integer_at_most, invalid, non_empty, object_at, optional,
    present, shape, whole,
};
use crate::pure::text::comma_list;

pub(crate) const SETUP_PATH: &str = ".config/shipit.toml";
pub(crate) const HEAD: &str = "HEAD";

const ONE_OF: &str = "must be one of low, medium, high, xhigh, max";
const TIER_REF: &str = "must be the number of an existing tier";
const NOT_EMPTY: &str = "must be a non-empty string";
const SETUP_FILES_ARRAY: &str = "must be an array of paths";
const SETUP_FILES_ITEM: &str =
    "must be a path inside the repository, written like deny.toml or .config/";
const DECISIONS_FILE: &str = "must be a path inside the repository, written like docs/decisions.md";
const BRANCH: &str = "must be a branch name (see git check-ref-format --branch)";
pub(crate) const TOP_KEYS: [&str; 5] = ["version", "gate", "agents", "packs", "owner"];
pub(crate) const TOP_OPTIONAL: [&str; 2] = ["review", "metrics"];
pub(crate) const METRICS_OPTIONAL: [&str; 1] = ["keep"];
pub(crate) const REVIEW_OPTIONAL: [&str; 3] = ["full_paths", "light_max_files", "lock_files"];
const DEFAULT_LIGHT_FILES: u64 = 10;
pub(crate) const GATE_KEYS: [&str; 4] = ["base", "max_files", "check", "environment"];
pub(crate) const GATE_OPTIONAL: [&str; 2] = ["setup_files", "recheck"];
pub(crate) const AGENTS_KEYS: [&str; 3] = ["max_fix_rounds", "order", "roles"];
pub(crate) const AGENTS_OPTIONAL: [&str; 3] = ["other_vendors", "parallel", "maker_context_limit"];
const TIER_AGENTS_KEYS: [&str; 4] = ["max_fix_rounds", "effort_cap", "tiers", "roles"];
pub(crate) const PACKS_KEYS: [&str; 1] = ["domain"];
pub(crate) const PACKS_OPTIONAL: [&str; 1] = ["addons"];
pub(crate) const OWNER_KEYS: [&str; 2] = ["max_lines", "status_update_max_lines"];
pub(crate) const OWNER_OPTIONAL: [&str; 2] = ["example_max_lines", "decisions"];
const DEFAULT_EXAMPLE_LINES: u64 = 15;
const PARALLEL_OPTIONAL: [&str; 2] = ["slices", "agents"];
const DEFAULT_SLICES: u64 = 3;
const DEFAULT_AGENTS: u64 = 4;
const DEFAULT_MAKER_CONTEXT: u64 = 300_000;
const TIER_ROLE_NAMES: [&str; 5] = ["scout", "planner", "maker", "tester", "reader"];
const ROLE_NAMES: [&str; 11] = [
    "lead",
    "slice_lead",
    "planner",
    "build_plan_reviewer",
    "maker",
    "informed_review",
    "second_opinion",
    "reader",
    "tester",
    "scout",
    "model_scout",
];
const RISKY_ROLES: [&str; 4] = [
    "build_plan_reviewer",
    "informed_review",
    "second_opinion",
    "reader",
];
// A 0.1.0 role without an effort took any effort of its tier; medium is the default effort of
// most models (notes/model-ranges-0.2.0.md).
const UNSET_EFFORT: Effort = Effort::Medium;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Effort {
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl Effort {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        match text {
            "low" => Some(Self::Low),
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            "xhigh" => Some(Self::Xhigh),
            "max" => Some(Self::Max),
            _ => None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Version;

impl Serialize for Version {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u8(1)
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub(crate) struct NonEmpty(String);

impl NonEmpty {
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub(crate) struct CheckCommand(String);

impl CheckCommand {
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub(crate) struct Cap(u64);

impl Cap {
    pub(crate) const fn get(self) -> u64 {
        self.0
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub(crate) struct Lines(u64);

impl From<&Lines> for u64 {
    fn from(lines: &Lines) -> Self {
        lines.0
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub(crate) struct SliceCap(u64);

impl From<&SliceCap> for u64 {
    fn from(cap: &SliceCap) -> Self {
        cap.0
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub(crate) struct AgentCap(u64);

impl From<&AgentCap> for u64 {
    fn from(cap: &AgentCap) -> Self {
        cap.0
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Parallel {
    pub(crate) slices: SliceCap,
    pub(crate) agents: AgentCap,
}

impl Default for Parallel {
    fn default() -> Self {
        Self {
            slices: SliceCap(DEFAULT_SLICES),
            agents: AgentCap(DEFAULT_AGENTS),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub(crate) struct LightFiles(u64);

impl LightFiles {
    pub(crate) const fn get(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub(crate) struct ContextLimit(u64);

impl ContextLimit {
    pub(crate) const fn get(self) -> u64 {
        self.0
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Review {
    pub(crate) full_paths: Vec<RiskPath>,
    pub(crate) light_max_files: LightFiles,
    pub(crate) lock_files: Vec<LockName>,
}

impl Default for Review {
    fn default() -> Self {
        Self {
            full_paths: Vec::new(),
            light_max_files: LightFiles(DEFAULT_LIGHT_FILES),
            lock_files: Vec::new(),
        }
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Environment {
    pub(crate) prefix: Vec<NonEmpty>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Role {
    pub(crate) models: Vec<Model>,
    pub(crate) default: Choice,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) risky: Option<Choice>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Scout {
    pub(crate) models: Vec<Model>,
    pub(crate) default: Choice,
    pub(crate) retries: u64,
    pub(crate) escalate_to: Choice,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Roles {
    pub(crate) lead: Role,
    pub(crate) slice_lead: Role,
    pub(crate) planner: Role,
    pub(crate) build_plan_reviewer: Role,
    pub(crate) maker: Role,
    pub(crate) informed_review: Role,
    pub(crate) second_opinion: Role,
    pub(crate) reader: Role,
    pub(crate) tester: Role,
    pub(crate) scout: Scout,
    pub(crate) model_scout: Role,
}

// What the 0.1.0 tables said, held only until `derived_roles` turns them into the new shape.
struct TierRole {
    tier: u64,
    effort: Option<Effort>,
}

struct TierScout {
    tier: u64,
    effort: Option<Effort>,
    retries: u64,
    escalate_to: u64,
}

struct TierRoles {
    scout: TierScout,
    planner: TierRole,
    maker: TierRole,
    tester: TierRole,
    reader: TierRole,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Packs {
    pub(crate) domain: NonEmpty,
    pub(crate) addons: Vec<Addon>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Owner {
    pub(crate) max_lines: Lines,
    pub(crate) status_update_max_lines: Lines,
    pub(crate) example_max_lines: Lines,
    pub(crate) decisions: Option<RepoPath>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Gate {
    pub(crate) base: BranchName,
    pub(crate) max_files: Cap,
    pub(crate) check: Vec<CheckCommand>,
    pub(crate) environment: Environment,
    pub(crate) setup_files: Vec<RepoPath>,
    pub(crate) recheck: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Agents {
    pub(crate) max_fix_rounds: u64,
    pub(crate) order: Order,
    pub(crate) other_vendors: Vec<Model>,
    pub(crate) roles: Roles,
    pub(crate) parallel: Parallel,
    pub(crate) maker_context_limit: ContextLimit,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Setup {
    pub(crate) version: Version,
    pub(crate) gate: Gate,
    pub(crate) agents: Agents,
    pub(crate) packs: Packs,
    pub(crate) owner: Owner,
    pub(crate) review: Review,
    pub(crate) metrics: Metrics,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Metrics {
    pub(crate) keep: bool,
}

impl Default for Metrics {
    fn default() -> Self {
        Self { keep: true }
    }
}

// What the rules need from other fields, read even when those fields are themselves wrong.
#[derive(Clone, Copy)]
struct Context {
    cap: Option<Effort>,
    count: Option<u64>,
}

pub(crate) fn setup_label(rev: &str) -> String {
    if rev == HEAD {
        SETUP_PATH.to_owned()
    } else {
        format!("{rev}:{SETUP_PATH}")
    }
}

pub(crate) fn toml_table(bytes: &[u8]) -> Result<Table, String> {
    let text = std::str::from_utf8(bytes).map_err(|why| why.to_string())?;
    toml::from_str(text).map_err(|why| why.to_string())
}

fn non_empty_value(value: &Value) -> Option<NonEmpty> {
    non_empty(value).map(|text| NonEmpty(text.to_owned()))
}

fn strings<T>(value: &Value, path: &str, make: fn(String) -> T) -> Parsed<Vec<T>> {
    let Some(items) = value.as_array() else {
        return fail(path, "must be an array of non-empty strings");
    };
    let mut problems = Vec::new();
    let mut found = Vec::new();
    for (index, item) in items.iter().enumerate() {
        match non_empty(item) {
            Some(text) => found.push(make(text.to_owned())),
            None => problems.push(Problem::new(format!("{path}[{index}]"), NOT_EMPTY)),
        }
    }
    if problems.is_empty() {
        Ok(found)
    } else {
        Err(problems)
    }
}

// An array whose every item is a string `parse` accepts; each other item is reported at its index.
fn parsed_list<T>(
    value: &Value,
    path: &str,
    parse: fn(&str) -> Option<T>,
    (array, item_message): (&str, &str),
) -> Parsed<Vec<T>> {
    let Some(items) = value.as_array() else {
        return fail(path, array);
    };
    let mut problems = Vec::new();
    let mut found = Vec::new();
    for (index, item) in items.iter().enumerate() {
        match item.as_str().and_then(parse) {
            Some(parsed) => found.push(parsed),
            None => problems.push(Problem::new(format!("{path}[{index}]"), item_message)),
        }
    }
    if problems.is_empty() {
        Ok(found)
    } else {
        Err(problems)
    }
}

fn repo_paths(value: &Value, path: &str) -> Parsed<Vec<RepoPath>> {
    parsed_list(
        value,
        path,
        RepoPath::parse,
        (SETUP_FILES_ARRAY, SETUP_FILES_ITEM),
    )
}

fn effort_value(value: &Value, path: &str, cap: Option<Effort>) -> Parsed<Effort> {
    match value.as_str().and_then(Effort::parse) {
        None => fail(path, ONE_OF),
        Some(effort) if cap.is_some_and(|cap| effort > cap) => {
            fail(path, "must not be above agents.effort_cap")
        }
        Some(effort) => Ok(effort),
    }
}

fn effort_at(object: &Table, path: &str, cap: Option<Effort>) -> Parsed<Option<Effort>> {
    optional(object, "effort", |value| {
        effort_value(value, &format!("{path}.effort"), cap)
    })
}

fn tier_ref(value: &Value, count: Option<u64>) -> Option<u64> {
    whole(value).filter(|n| *n >= 1 && count.is_none_or(|count| *n <= count))
}

fn tier_at(object: &Table, path: &str, context: Context) -> Parsed<u64> {
    at(
        object,
        "tier",
        path,
        |value| tier_ref(value, context.count),
        TIER_REF,
    )
}

// A stand-in is checked as it always was and then dropped: nothing reads it any more.
fn parse_stand_in(value: &Value, path: &str, cap: Option<Effort>) -> Parsed<()> {
    let object = object_at(value, path)?;
    let mut problems = Problems::default();
    problems.add(shape(path, object, &["model", "effort"], &[]));
    let model = problems.take(at(object, "model", path, non_empty_value, NOT_EMPTY));
    let effort = problems.take(present(object, "effort", |value| {
        effort_value(value, &format!("{path}.effort"), cap)
    }));
    problems.finish(|| {
        model?;
        effort?;
        Some(())
    })
}

fn tier_model(object: &Table, path: &str, earlier: &[Model]) -> Parsed<Model> {
    let at = format!("{path}.model");
    let Some(value) = object.get("model") else {
        return Err(Vec::new());
    };
    let Some(text) = non_empty(value) else {
        return fail(&at, NOT_EMPTY);
    };
    let Some(model) = Model::parse(text) else {
        return fail(&at, MODEL_NAME);
    };
    if earlier.contains(&model) {
        return fail(&at, "must not repeat an earlier tier's model");
    }
    Ok(model)
}

fn parse_tier(
    value: &Value,
    (number, index): (u64, usize),
    cap: Option<Effort>,
    earlier: &[Model],
) -> Parsed<Model> {
    let path = format!(".agents.tiers[{index}]");
    let object = object_at(value, &path)?;
    let mut problems = Problems::default();
    problems.add(shape(&path, object, &["tier", "model"], &["stand_in"]));
    let tier = problems.take(at(
        object,
        "tier",
        &path,
        |value| (whole(value) == Some(number)).then_some(()),
        &format!("must be {number} (tiers are numbered 1..n in order)"),
    ));
    let model = problems.take(tier_model(object, &path, earlier));
    let stand_in = problems.take(optional(object, "stand_in", |value| {
        parse_stand_in(value, &format!("{path}.stand_in"), cap)
    }));
    problems.finish(|| {
        tier?;
        stand_in?;
        model
    })
}

fn parse_tiers(value: &Value, cap: Option<Effort>) -> Parsed<Vec<Model>> {
    let Some(items) = value.as_array().filter(|items| !items.is_empty()) else {
        return fail(".agents.tiers", "must be a non-empty array of objects");
    };
    let mut problems = Problems::default();
    let mut models: Vec<Model> = Vec::new();
    for ((index, item), number) in items.iter().enumerate().zip(1_u64..) {
        if let Some(model) = problems.take(parse_tier(item, (number, index), cap, &models)) {
            models.push(model);
        }
    }
    problems.finish(|| Some(models))
}

fn parse_tier_role(value: &Value, path: &str, context: Context) -> Parsed<TierRole> {
    let object = object_at(value, path)?;
    let mut problems = Problems::default();
    problems.add(shape(path, object, &["tier"], &["effort"]));
    let tier = problems.take(tier_at(object, path, context));
    let effort = problems.take(effort_at(object, path, context.cap));
    problems.finish(|| {
        Some(TierRole {
            tier: tier?,
            effort: effort?,
        })
    })
}

fn parse_escalate_to(value: &Value, scout_tier: Option<&Value>, context: Context) -> Parsed<u64> {
    let path = ".agents.roles.scout.escalate_to";
    let object = object_at(value, path)?;
    let mut problems = Problems::default();
    problems.add(shape(path, object, &["tier"], &[]));
    let tier = object.get("tier").and_then(|value| {
        let found = tier_ref(value, context.count);
        let at = format!("{path}.tier");
        if found.is_none() {
            problems.push(Problem::new(&at, TIER_REF));
        }
        if scout_tier.is_some_and(|scout| integer_at_most(value, scout)) {
            problems.push(Problem::new(&at, "must be above agents.roles.scout.tier"));
        }
        found
    });
    problems.finish(|| tier)
}

fn parse_tier_scout(value: &Value, context: Context) -> Parsed<TierScout> {
    let path = ".agents.roles.scout";
    let object = object_at(value, path)?;
    let mut problems = Problems::default();
    problems.add(shape(
        path,
        object,
        &["tier", "retries", "escalate_to"],
        &["effort"],
    ));
    let tier = problems.take(tier_at(object, path, context));
    let effort = problems.take(effort_at(object, path, context.cap));
    let retries = problems.take(at(
        object,
        "retries",
        path,
        whole,
        "must be an integer of at least 0",
    ));
    let escalate_to = problems.take(present(object, "escalate_to", |value| {
        parse_escalate_to(value, object.get("tier"), context)
    }));
    problems.finish(|| {
        Some(TierScout {
            tier: tier?,
            effort: effort?,
            retries: retries?,
            escalate_to: escalate_to?,
        })
    })
}

fn parse_tier_roles(value: &Value, context: Context) -> Parsed<TierRoles> {
    let object = object_at(value, ".agents.roles")?;
    let mut problems = Problems::default();
    problems.add(shape(".agents.roles", object, &TIER_ROLE_NAMES, &[]));
    let scout = problems.take(present(object, "scout", |value| {
        parse_tier_scout(value, context)
    }));
    let planner = problems.take(present(object, "planner", |value| {
        parse_tier_role(value, ".agents.roles.planner", context)
    }));
    let maker = problems.take(present(object, "maker", |value| {
        parse_tier_role(value, ".agents.roles.maker", context)
    }));
    let tester = problems.take(present(object, "tester", |value| {
        parse_tier_role(value, ".agents.roles.tester", context)
    }));
    let reader = problems.take(present(object, "reader", |value| {
        parse_tier_role(value, ".agents.roles.reader", context)
    }));
    problems.finish(|| {
        Some(TierRoles {
            scout: scout?,
            planner: planner?,
            maker: maker?,
            tester: tester?,
            reader: reader?,
        })
    })
}

// Each 0.1.0 role reads as the role of the new shape it stands for (docs/setup.md, The 0.1.0
// shape); a lookup that cannot fail after the rules still ends the parse as a missing value.
fn derived_roles(order: &Order, tiers: &TierRoles) -> Option<Roles> {
    let top = u64::try_from(order.models().len()).ok()?;
    let model_at = |tier: u64| {
        let index = usize::try_from(tier.checked_sub(1)?).ok()?;
        order.models().get(index).cloned()
    };
    let role_at = |tier: u64, effort: Option<Effort>| {
        let model = model_at(tier)?;
        Some(Role {
            default: Choice {
                model: model.clone(),
                effort: effort.unwrap_or(UNSET_EFFORT),
            },
            models: vec![model],
            risky: None,
        })
    };
    let above = |tier: u64| tier.saturating_add(1).min(top);
    let (planner, maker, scout) = (&tiers.planner, &tiers.maker, &tiers.scout);
    let scout_effort = scout.effort.unwrap_or(UNSET_EFFORT);
    let (first, then) = (model_at(scout.tier)?, model_at(scout.escalate_to)?);
    Some(Roles {
        lead: role_at(planner.tier, planner.effort)?,
        slice_lead: role_at(maker.tier, maker.effort)?,
        planner: role_at(planner.tier, planner.effort)?,
        build_plan_reviewer: role_at(above(planner.tier), planner.effort)?,
        maker: role_at(maker.tier, maker.effort)?,
        informed_review: role_at(above(maker.tier), maker.effort)?,
        second_opinion: role_at(above(maker.tier), maker.effort)?,
        reader: role_at(tiers.reader.tier, tiers.reader.effort)?,
        tester: role_at(tiers.tester.tier, tiers.tester.effort)?,
        scout: Scout {
            models: vec![first.clone(), then.clone()],
            default: Choice {
                model: first,
                effort: scout_effort,
            },
            retries: scout.retries,
            escalate_to: Choice {
                model: then,
                effort: scout_effort,
            },
        },
        model_scout: role_at(planner.tier, planner.effort)?,
    })
}

fn parse_default(
    value: &Value,
    (path, name): (&str, &str),
    models: Option<&[Model]>,
) -> Parsed<Choice> {
    let at = format!("{path}.default");
    let choice = parse_choice(value, &at, "sonnet:medium")?;
    if models.is_some_and(|models| !models.contains(&choice.model)) {
        return fail(
            &at,
            &format!("must name a model in agents.roles.{name}.models"),
        );
    }
    Ok(choice)
}

fn parse_risky(
    value: &Value,
    (path, name): (&str, &str),
    models: Option<&[Model]>,
) -> Parsed<Choice> {
    let at = format!("{path}.risky");
    let choice = parse_choice(value, &at, "fable:high")?;
    if models.is_some_and(|models| !models.contains(&choice.model)) {
        return fail(
            &at,
            &format!("must name a model in agents.roles.{name}.models"),
        );
    }
    Ok(choice)
}

// Only a lower place is reported: a list with a repeat is refused while its models are parsed,
// so two models of one list never share a place here.
fn lowest_first(models: &[Model], path: &str, order: Option<&Order>) -> Vec<Problem> {
    let Some(order) = order else {
        return Vec::new();
    };
    let places: Vec<Option<u64>> = models
        .iter()
        .map(|model| order.place(model.as_str()))
        .collect();
    places
        .iter()
        .enumerate()
        .skip(1)
        .zip(places.iter())
        .filter(|((_index, place), before)| place < before)
        .map(|((index, _place), _before)| {
            Problem::new(
                format!("{path}[{index}]"),
                "must come later in agents.order than the model before it",
            )
        })
        .collect()
}

fn parse_order_role(value: &Value, name: &str, order: Option<&Order>) -> Parsed<Role> {
    let path = format!(".agents.roles.{name}");
    let object = object_at(value, &path)?;
    let allowed: &[&str] = if RISKY_ROLES.contains(&name) {
        &["risky"]
    } else {
        &[]
    };
    let mut problems = Problems::default();
    problems.add(shape(&path, object, &["models", "default"], allowed));
    let models = problems.take(present(object, "models", |value| {
        parse_models(value, &format!("{path}.models"), order)
    }));
    if let Some(models) = &models {
        problems.add(lowest_first(models, &format!("{path}.models"), order));
    }
    let default = problems.take(present(object, "default", |value| {
        parse_default(value, (&path, name), models.as_deref())
    }));
    // On another role `shape` already reports the key; its value is not read twice.
    let risky = if allowed.is_empty() {
        Some(None)
    } else {
        problems.take(optional(object, "risky", |value| {
            parse_risky(value, (&path, name), models.as_deref())
        }))
    };
    problems.finish(|| {
        Some(Role {
            models: models?,
            default: default?,
            risky: risky?,
        })
    })
}

// The scout's next model is one of its own, and above its first in the order.
fn parse_escalate_choice(
    value: &Value,
    models: Option<&[Model]>,
    (default, order): (Option<&Choice>, Option<&Order>),
) -> Parsed<Choice> {
    let path = ".agents.roles.scout.escalate_to";
    let choice = parse_choice(value, path, "sonnet:medium")?;
    if models.is_some_and(|models| !models.contains(&choice.model)) {
        return fail(path, "must name a model in agents.roles.scout.models");
    }
    let place = |model: &Model| {
        let order = order?;
        order.place(model.as_str())
    };
    if let (Some(then), Some(first)) = (
        place(&choice.model),
        default.and_then(|default| place(&default.model)),
    ) && then <= first
    {
        return fail(
            path,
            "must name a model above the default's in agents.order",
        );
    }
    Ok(choice)
}

fn parse_order_scout(value: &Value, order: Option<&Order>) -> Parsed<Scout> {
    let path = ".agents.roles.scout";
    let object = object_at(value, path)?;
    let mut problems = Problems::default();
    problems.add(shape(
        path,
        object,
        &["models", "default", "retries", "escalate_to"],
        &[],
    ));
    let models = problems.take(present(object, "models", |value| {
        parse_models(value, &format!("{path}.models"), order)
    }));
    if let Some(models) = &models {
        problems.add(lowest_first(models, &format!("{path}.models"), order));
    }
    let default = problems.take(present(object, "default", |value| {
        parse_default(value, (path, "scout"), models.as_deref())
    }));
    let retries = problems.take(at(
        object,
        "retries",
        path,
        whole,
        "must be an integer of at least 0",
    ));
    let escalate_to = problems.take(present(object, "escalate_to", |value| {
        parse_escalate_choice(value, models.as_deref(), (default.as_ref(), order))
    }));
    problems.finish(|| {
        Some(Scout {
            models: models?,
            default: default?,
            retries: retries?,
            escalate_to: escalate_to?,
        })
    })
}

fn role_in(
    problems: &mut Problems,
    object: &Table,
    name: &str,
    order: Option<&Order>,
) -> Option<Role> {
    problems.take(present(object, name, |value| {
        parse_order_role(value, name, order)
    }))
}

fn parse_order_roles(value: &Value, order: Option<&Order>) -> Parsed<Roles> {
    let object = object_at(value, ".agents.roles")?;
    let mut problems = Problems::default();
    problems.add(shape(".agents.roles", object, &ROLE_NAMES, &[]));
    let lead = role_in(&mut problems, object, "lead", order);
    let slice_lead = role_in(&mut problems, object, "slice_lead", order);
    let planner = role_in(&mut problems, object, "planner", order);
    let build_plan_reviewer = role_in(&mut problems, object, "build_plan_reviewer", order);
    let maker = role_in(&mut problems, object, "maker", order);
    let informed_review = role_in(&mut problems, object, "informed_review", order);
    let second_opinion = role_in(&mut problems, object, "second_opinion", order);
    let reader = role_in(&mut problems, object, "reader", order);
    let tester = role_in(&mut problems, object, "tester", order);
    let scout = problems.take(present(object, "scout", |value| {
        parse_order_scout(value, order)
    }));
    let model_scout = role_in(&mut problems, object, "model_scout", order);
    problems.finish(|| {
        Some(Roles {
            lead: lead?,
            slice_lead: slice_lead?,
            planner: planner?,
            build_plan_reviewer: build_plan_reviewer?,
            maker: maker?,
            informed_review: informed_review?,
            second_opinion: second_opinion?,
            reader: reader?,
            tester: tester?,
            scout: scout?,
            model_scout: model_scout?,
        })
    })
}

fn parse_environment(value: &Value) -> Parsed<Environment> {
    let path = ".gate.environment";
    let object = object_at(value, path)?;
    let mut problems = Problems::default();
    problems.add(shape(path, object, &["prefix"], &[]));
    let prefix = problems.take(present(object, "prefix", |value| {
        strings(value, ".gate.environment.prefix", NonEmpty)
    }));
    problems.finish(|| Some(Environment { prefix: prefix? }))
}

fn parse_packs(value: &Value) -> Parsed<Packs> {
    let path = ".packs";
    let object = object_at(value, path)?;
    let mut problems = Problems::default();
    let known: Vec<&str> = PACKS_KEYS.iter().chain(&PACKS_OPTIONAL).copied().collect();
    problems.add(shape(path, object, &PACKS_KEYS, &known));
    let domain = problems.take(at(object, "domain", path, non_empty_value, NOT_EMPTY));
    let addons = problems.take(optional(object, "addons", parse_addons));
    problems.finish(|| {
        Some(Packs {
            domain: domain?,
            addons: addons?.unwrap_or_default(),
        })
    })
}

// A repeated unknown name is reported as unknown each time, never as a repeat.
fn parse_addons(value: &Value) -> Parsed<Vec<Addon>> {
    let path = ".packs.addons";
    let Some(items) = value.as_array() else {
        return fail(path, "must be an array of add-on names");
    };
    let unknown = format!(
        "must be an add-on of this binary: {}",
        comma_list(Addon::all().into_iter().map(Addon::name))
    );
    let mut problems = Vec::new();
    let mut found: Vec<Addon> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let at = format!("{path}[{index}]");
        match item.as_str().and_then(Addon::parse) {
            None => problems.push(Problem::new(at, &unknown)),
            Some(addon) => {
                if found.contains(&addon) {
                    problems.push(Problem::new(at, "must not repeat an earlier add-on"));
                }
                found.push(addon);
            }
        }
    }
    if problems.is_empty() {
        Ok(found)
    } else {
        Err(problems)
    }
}

fn lines(value: &Value) -> Option<Lines> {
    whole(value).filter(|n| *n >= 1).map(Lines)
}

fn parse_owner(value: &Value) -> Parsed<Owner> {
    let path = ".owner";
    let object = object_at(value, path)?;
    let mut problems = Problems::default();
    problems.add(shape(path, object, &OWNER_KEYS, &OWNER_OPTIONAL));
    let message = "must be an integer of at least 1";
    let max_lines = problems.take(at(object, "max_lines", path, lines, message));
    let status = problems.take(at(object, "status_update_max_lines", path, lines, message));
    // Optional so that a setup written before example blocks existed stays valid.
    let example = problems.take(optional(object, "example_max_lines", |value| {
        at_least_one(value, &format!("{path}.example_max_lines"), Lines)
    }));
    if let (Some(max), Some(update)) = (&max_lines, &status)
        && update.0 > max.0
    {
        problems.push(Problem::new(
            format!("{path}.status_update_max_lines"),
            "must not be above max_lines",
        ));
    }
    let decisions = problems.take(optional(object, "decisions", |value| {
        value
            .as_str()
            .and_then(RepoPath::parse)
            .ok_or_else(|| vec![Problem::new(format!("{path}.decisions"), DECISIONS_FILE)])
    }));
    problems.finish(|| {
        Some(Owner {
            max_lines: max_lines?,
            status_update_max_lines: status?,
            example_max_lines: example?.unwrap_or(Lines(DEFAULT_EXAMPLE_LINES)),
            decisions: decisions?,
        })
    })
}

fn parse_gate(value: &Value) -> Parsed<Gate> {
    let path = ".gate";
    let object = object_at(value, path)?;
    let mut problems = Problems::default();
    problems.add(shape(path, object, &GATE_KEYS, &GATE_OPTIONAL));
    let base = problems.take(at(
        object,
        "base",
        path,
        |value| value.as_str().and_then(BranchName::parse),
        BRANCH,
    ));
    let max_files = problems.take(at(
        object,
        "max_files",
        path,
        |value| whole(value).filter(|n| *n >= 1).map(Cap),
        "must be an integer of at least 1",
    ));
    let check = problems.take(present(object, "check", |value| {
        strings(value, ".gate.check", CheckCommand)
    }));
    let environment = problems.take(present(object, "environment", parse_environment));
    // Optional so that a setup written before the key existed stays valid.
    let setup_files = problems.take(optional(object, "setup_files", |value| {
        repo_paths(value, ".gate.setup_files")
    }));
    let recheck = problems.take(optional(object, "recheck", |value| {
        flag(value, ".gate.recheck")
    }));
    problems.finish(|| {
        Some(Gate {
            base: base?,
            max_files: max_files?,
            check: check?,
            environment: environment?,
            setup_files: setup_files?.unwrap_or_default(),
            recheck: recheck?.unwrap_or(true),
        })
    })
}

fn flag(value: &Value, path: &str) -> Parsed<bool> {
    value
        .as_bool()
        .ok_or_else(|| vec![Problem::new(path, "must be true or false")])
}

fn at_least_one<T>(value: &Value, path: &str, make: fn(u64) -> T) -> Parsed<T> {
    whole(value)
        .filter(|n| *n >= 1)
        .map(make)
        .ok_or_else(|| vec![Problem::new(path, "must be an integer of at least 1")])
}

// The table and each cap are optional: a setup written before the table existed means the
// defaults, so the schema grows without a break.
fn parse_parallel(value: &Value) -> Parsed<Parallel> {
    let path = ".agents.parallel";
    let object = object_at(value, path)?;
    let mut problems = Problems::default();
    problems.add(shape(path, object, &[], &PARALLEL_OPTIONAL));
    let slices = problems.take(optional(object, "slices", |value| {
        at_least_one(value, &format!("{path}.slices"), SliceCap)
    }));
    let agents = problems.take(optional(object, "agents", |value| {
        at_least_one(value, &format!("{path}.agents"), AgentCap)
    }));
    problems.finish(|| {
        Some(Parallel {
            slices: slices?.unwrap_or(SliceCap(DEFAULT_SLICES)),
            agents: agents?.unwrap_or(AgentCap(DEFAULT_AGENTS)),
        })
    })
}

// The 0.1.0 shape: tiers or an effort cap, and no order.
fn is_tier_shape(object: &Table) -> bool {
    !object.contains_key("order")
        && (object.contains_key("tiers") || object.contains_key("effort_cap"))
}

fn parse_agents(value: &Value) -> Parsed<Agents> {
    let object = object_at(value, ".agents")?;
    if is_tier_shape(object) {
        parse_tier_agents(object)
    } else {
        parse_order_agents(object)
    }
}

fn parse_order_agents(object: &Table) -> Parsed<Agents> {
    let path = ".agents";
    let mut problems = Problems::default();
    problems.add(shape(path, object, &AGENTS_KEYS, &AGENTS_OPTIONAL));
    let max_fix_rounds = problems.take(at(
        object,
        "max_fix_rounds",
        path,
        whole,
        "must be an integer of at least 0",
    ));
    let order = problems.take(present(object, "order", parse_order));
    let other_vendors = problems.take(optional(object, "other_vendors", |value| {
        parse_other_vendors(value, order.as_ref())
    }));
    let roles = problems.take(present(object, "roles", |value| {
        parse_order_roles(value, order.as_ref())
    }));
    let parallel = problems.take(optional(object, "parallel", parse_parallel));
    let maker_context_limit = problems.take(optional(object, "maker_context_limit", |value| {
        at_least_one(value, ".agents.maker_context_limit", ContextLimit)
    }));
    problems.finish(|| {
        Some(Agents {
            max_fix_rounds: max_fix_rounds?,
            order: order?,
            other_vendors: other_vendors?.unwrap_or_default(),
            roles: roles?,
            parallel: parallel?.unwrap_or_default(),
            maker_context_limit: maker_context_limit?
                .unwrap_or(ContextLimit(DEFAULT_MAKER_CONTEXT)),
        })
    })
}

fn parse_tier_agents(object: &Table) -> Parsed<Agents> {
    let path = ".agents";
    let context = Context {
        cap: object
            .get("effort_cap")
            .and_then(Value::as_str)
            .and_then(Effort::parse),
        count: object
            .get("tiers")
            .and_then(Value::as_array)
            .and_then(|tiers| u64::try_from(tiers.len()).ok()),
    };
    let mut problems = Problems::default();
    problems.add(shape(path, object, &TIER_AGENTS_KEYS, &["parallel"]));
    let max_fix_rounds = problems.take(at(
        object,
        "max_fix_rounds",
        path,
        whole,
        "must be an integer of at least 0",
    ));
    let effort_cap = problems.take(at(
        object,
        "effort_cap",
        path,
        |value| value.as_str().and_then(Effort::parse),
        ONE_OF,
    ));
    let tiers = problems.take(present(object, "tiers", |value| {
        parse_tiers(value, context.cap)
    }));
    let roles = problems.take(present(object, "roles", |value| {
        parse_tier_roles(value, context)
    }));
    let parallel = problems.take(optional(object, "parallel", parse_parallel));
    problems.finish(|| {
        effort_cap?;
        let order = Order::new(tiers?)?;
        let roles = derived_roles(&order, &roles?)?;
        Some(Agents {
            max_fix_rounds: max_fix_rounds?,
            order,
            other_vendors: Vec::new(),
            roles,
            parallel: parallel?.unwrap_or_default(),
            maker_context_limit: ContextLimit(DEFAULT_MAKER_CONTEXT),
        })
    })
}

fn quoted_list<'a>(names: impl Iterator<Item = &'a Model>) -> String {
    let items: Vec<String> = names.map(|name| json_string(name.as_str())).collect();
    format!("[{}]", items.join(", "))
}

fn choice_line(key: &str, choice: &Choice) -> String {
    format!("{key} = {}", json_string(&choice.to_string()))
}

fn role_table(name: &str, role: &Role) -> String {
    let mut lines = vec![
        format!("[agents.roles.{name}]"),
        format!("models = {}", quoted_list(role.models.iter())),
        choice_line("default", &role.default),
    ];
    lines.extend(role.risky.iter().map(|risky| choice_line("risky", risky)));
    lines.join("\n")
}

fn scout_table(scout: &Scout) -> String {
    [
        "[agents.roles.scout]".to_owned(),
        format!("models = {}", quoted_list(scout.models.iter())),
        choice_line("default", &scout.default),
        format!("retries = {}", scout.retries),
        choice_line("escalate_to", &scout.escalate_to),
    ]
    .join("\n")
}

// The [agents] tables of the model-order shape, each table after a blank line, in the order of
// docs/setup.md.
pub(crate) fn agents_lines(agents: &Agents) -> String {
    let roles = &agents.roles;
    let head = [
        "[agents]".to_owned(),
        format!("max_fix_rounds = {}", agents.max_fix_rounds),
        format!("order = {}", quoted_list(agents.order.models().iter())),
        format!(
            "other_vendors = {}",
            quoted_list(agents.other_vendors.iter())
        ),
    ]
    .join("\n");
    let parallel = [
        "[agents.parallel]".to_owned(),
        format!("slices = {}", u64::from(&agents.parallel.slices)),
        format!("agents = {}", u64::from(&agents.parallel.agents)),
    ]
    .join("\n");
    let tables = [
        head,
        role_table("lead", &roles.lead),
        role_table("slice_lead", &roles.slice_lead),
        role_table("planner", &roles.planner),
        role_table("build_plan_reviewer", &roles.build_plan_reviewer),
        role_table("maker", &roles.maker),
        role_table("informed_review", &roles.informed_review),
        role_table("second_opinion", &roles.second_opinion),
        role_table("reader", &roles.reader),
        role_table("tester", &roles.tester),
        scout_table(&roles.scout),
        role_table("model_scout", &roles.model_scout),
        parallel,
    ];
    format!("{}\n", tables.join("\n\n"))
}

pub(crate) fn upgrade_notice(label: &str, table: &Table, setup: &Setup) -> Option<String> {
    let agents = table.get("agents")?.as_table()?;
    is_tier_shape(agents).then(|| {
        format!(
            "shipit: {label} has the 0.1.0 [agents] tables (tiers and effort_cap); they read as the shape below, and rank is by model only. Replace every [agents...] table with these lines (docs/upgrade.md):\n{}",
            agents_lines(&setup.agents)
        )
    })
}
// The table and each key are optional: a setup without it means the defaults.
fn parse_review(value: &Value) -> Parsed<Review> {
    let path = ".review";
    let object = object_at(value, path)?;
    let mut problems = Problems::default();
    problems.add(shape(path, object, &[], &REVIEW_OPTIONAL));
    let full_paths = problems.take(optional(object, "full_paths", |value| {
        parsed_list(
            value,
            ".review.full_paths",
            RiskPath::parse,
            (
                SETUP_FILES_ARRAY,
                "must be a path inside the repository, written like src/ or src/commands/claude_*.rs (no **)",
            ),
        )
    }));
    let light_max_files = problems.take(optional(object, "light_max_files", |value| {
        whole(value).map(LightFiles).ok_or_else(|| {
            vec![Problem::new(
                ".review.light_max_files",
                "must be an integer of at least 0",
            )]
        })
    }));
    let lock_files = problems.take(optional(object, "lock_files", |value| {
        parsed_list(
            value,
            ".review.lock_files",
            LockName::parse,
            (
                "must be an array of file names",
                "must be a file name, written like deps.lock",
            ),
        )
    }));
    problems.finish(|| {
        Some(Review {
            full_paths: full_paths?.unwrap_or_default(),
            light_max_files: light_max_files?.unwrap_or(LightFiles(DEFAULT_LIGHT_FILES)),
            lock_files: lock_files?.unwrap_or_default(),
        })
    })
}

// The table and its key are optional: a setup without them keeps the metrics.
fn parse_metrics(value: &Value) -> Parsed<Metrics> {
    let path = ".metrics";
    let object = object_at(value, path)?;
    let mut problems = Problems::default();
    problems.add(shape(path, object, &[], &METRICS_OPTIONAL));
    let keep = problems.take(optional(object, "keep", |value| {
        flag(value, ".metrics.keep")
    }));
    problems.finish(|| {
        Some(Metrics {
            keep: keep?.unwrap_or(true),
        })
    })
}

pub(crate) fn parse_setup(object: &Table) -> Parsed<Setup> {
    let mut problems = Problems::default();
    problems.add(shape("", object, &TOP_KEYS, &TOP_OPTIONAL));
    let version = problems.take(at(
        object,
        "version",
        "",
        |value| (whole(value) == Some(1)).then_some(Version),
        "must be the integer 1",
    ));
    let gate = problems.take(present(object, "gate", parse_gate));
    let agents = problems.take(present(object, "agents", parse_agents));
    let packs = problems.take(present(object, "packs", parse_packs));
    let owner = problems.take(present(object, "owner", parse_owner));
    let review = problems.take(optional(object, "review", parse_review));
    let metrics = problems.take(optional(object, "metrics", parse_metrics));
    problems.finish(|| {
        Some(Setup {
            version: version?,
            gate: gate?,
            agents: agents?,
            packs: packs?,
            owner: owner?,
            review: review?.unwrap_or_default(),
            metrics: metrics?.unwrap_or_default(),
        })
    })
}

pub(crate) fn read_setup(label: &str, table: &Table) -> Result<Setup, String> {
    parse_setup(table).map_err(|problems| invalid(label, &problems))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    // The tests here read the 0.1.0 tier tables, which the shared fixture no longer has.
    const TIER_FIXTURE: &str = r#"version = 1

[gate]
base = "main"
max_files = 60
check = ["nix flake check --print-build-logs"]

[gate.environment]
prefix = []

[agents]
max_fix_rounds = 2
effort_cap = "high"

[[agents.tiers]]
tier = 1
model = "haiku"

[[agents.tiers]]
tier = 2
model = "sonnet"

[[agents.tiers]]
tier = 3
model = "opus"

[[agents.tiers]]
tier = 4
model = "fable"
stand_in = { model = "opus", effort = "high" }

[agents.roles.scout]
tier = 1
retries = 1
escalate_to = { tier = 2 }

[agents.roles.planner]
tier = 3
effort = "high"

[agents.roles.maker]
tier = 2
effort = "high"

[agents.roles.tester]
tier = 3
effort = "medium"

[agents.roles.reader]
tier = 1

[packs]
domain = "coding"

[owner]
max_lines = 30
status_update_max_lines = 10"#;
    const RANGES: &str = include_str!("../../tests/fixtures/setup-ranges.toml");
    const RANGES_ORDER: [&str; 4] = ["haiku", "sonnet", "opus", "fable"];

    fn fixture() -> Value {
        toml::from_str(TIER_FIXTURE).unwrap()
    }

    fn ranges() -> Value {
        toml::from_str(RANGES).unwrap()
    }

    fn lines_of(value: &Value) -> Vec<String> {
        match value.as_table().map(parse_setup) {
            Some(Err(problems)) => problems.iter().map(ToString::to_string).collect(),
            Some(Ok(_)) | None => Vec::new(),
        }
    }

    fn lines_of_text(text: &str) -> Vec<String> {
        lines_of(&Value::Table(toml_table(text.as_bytes()).unwrap()))
    }

    fn config() -> ProptestConfig {
        ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        }
    }

    fn int(n: i64) -> Value {
        Value::Integer(n)
    }

    fn text(s: &str) -> Value {
        Value::String(s.to_owned())
    }

    // One value of every kind TOML has; a test picks the ones that differ from the current one.
    fn kinds() -> Vec<Value> {
        vec![
            Value::Boolean(true),
            int(5),
            text("7"),
            Value::Float(1.5),
            Value::Datetime("1979-05-27T07:32:00Z".parse().unwrap()),
            Value::Array(Vec::new()),
            Value::Table(Table::new()),
        ]
    }

    // The value at a pointer: "" is the document, "/a/0/b" is a key, an index, a key.
    fn look<'a>(value: &'a Value, pointer: &str) -> Option<&'a Value> {
        pointer
            .split('/')
            .skip(1)
            .try_fold(value, |here, key| match here {
                Value::Table(table) => table.get(key),
                Value::Array(items) => {
                    let index = key.parse::<usize>().ok()?;
                    items.get(index)
                }
                Value::String(_)
                | Value::Integer(_)
                | Value::Float(_)
                | Value::Boolean(_)
                | Value::Datetime(_) => None,
            })
    }

    fn look_mut<'a>(value: &'a mut Value, pointer: &str) -> Option<&'a mut Value> {
        pointer
            .split('/')
            .skip(1)
            .try_fold(value, |here, key| match here {
                Value::Table(table) => table.get_mut(key),
                Value::Array(items) => {
                    let index = key.parse::<usize>().ok()?;
                    items.get_mut(index)
                }
                Value::String(_)
                | Value::Integer(_)
                | Value::Float(_)
                | Value::Boolean(_)
                | Value::Datetime(_) => None,
            })
    }

    // Every value of the fixture below the top: its path as the problems write it, and its
    // pointer.
    fn places() -> Vec<(String, String)> {
        fn walk(value: &Value, path: &str, pointer: &str, found: &mut Vec<(String, String)>) {
            let children: Vec<(String, String, &Value)> = match value {
                Value::Table(table) => table
                    .iter()
                    .map(|(key, inner)| {
                        (format!("{path}.{key}"), format!("{pointer}/{key}"), inner)
                    })
                    .collect(),
                Value::Array(items) => items
                    .iter()
                    .enumerate()
                    .map(|(index, inner)| {
                        (
                            format!("{path}[{index}]"),
                            format!("{pointer}/{index}"),
                            inner,
                        )
                    })
                    .collect(),
                Value::String(_)
                | Value::Integer(_)
                | Value::Float(_)
                | Value::Boolean(_)
                | Value::Datetime(_) => Vec::new(),
            };
            for (child_path, child_pointer, inner) in children {
                found.push((child_path.clone(), child_pointer.clone()));
                walk(inner, &child_path, &child_pointer, found);
            }
        }
        let mut found = Vec::new();
        walk(&fixture(), "", "", &mut found);
        found
    }

    fn places_where(keep: impl Fn(&str, &Value) -> bool) -> Vec<(String, String)> {
        let value = fixture();
        places()
            .into_iter()
            .filter(|(path, pointer)| look(&value, pointer).is_some_and(|v| keep(path, v)))
            .collect()
    }

    fn places_of_another_kind() -> Vec<((String, String), Value)> {
        let value = fixture();
        places()
            .into_iter()
            .flat_map(|place| {
                let current = look(&value, &place.1).map(Value::type_str);
                kinds()
                    .into_iter()
                    .filter(move |wrong| current != Some(wrong.type_str()))
                    .map(move |wrong| (place.clone(), wrong))
            })
            .collect()
    }

    fn places_in_a_table() -> Vec<(String, String)> {
        let value = fixture();
        places()
            .into_iter()
            .filter(|(_path, pointer)| {
                pointer
                    .rsplit_once('/')
                    .and_then(|(parent, _key)| look(&value, parent))
                    .is_some_and(Value::is_table)
            })
            .collect()
    }

    fn put(value: &mut Value, pointer: &str, new: Value) {
        if let Some(slot) = look_mut(value, pointer) {
            *slot = new;
        } else if let Some((parent, key)) = pointer.rsplit_once('/')
            && let Some(Value::Table(table)) = look_mut(value, parent)
        {
            table.insert(key.to_owned(), new);
        }
    }

    fn remove(value: &mut Value, pointer: &str) {
        if let Some((parent, key)) = pointer.rsplit_once('/')
            && let Some(Value::Table(table)) = look_mut(value, parent)
        {
            table.remove(key);
        }
    }

    fn integer() -> impl Strategy<Value = i64> {
        prop_oneof![-3_i64..4, any::<i64>()]
    }

    const SCALE: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

    #[test]
    fn the_fixture_parses_and_serializes_back_to_itself_with_the_default_caps() {
        let setup = parse_setup(ranges().as_table().unwrap()).unwrap();
        let mut expected = ranges();
        put(
            &mut expected,
            "/agents/parallel",
            Value::Table(Table::new()),
        );
        put(&mut expected, "/agents/parallel/slices", int(3));
        put(&mut expected, "/agents/parallel/agents", int(4));
        put(&mut expected, "/agents/maker_context_limit", int(300_000));
        put(&mut expected, "/owner/example_max_lines", int(15));
        put(&mut expected, "/packs/addons", Value::Array(Vec::new()));
        put(&mut expected, "/gate/setup_files", Value::Array(Vec::new()));
        put(&mut expected, "/gate/recheck", Value::Boolean(true));
        put(&mut expected, "/metrics", Value::Table(Table::new()));
        put(&mut expected, "/metrics/keep", Value::Boolean(true));
        put(&mut expected, "/review", Value::Table(Table::new()));
        put(
            &mut expected,
            "/review/full_paths",
            Value::Array(Vec::new()),
        );
        put(&mut expected, "/review/light_max_files", int(10));
        put(
            &mut expected,
            "/review/lock_files",
            Value::Array(Vec::new()),
        );
        let mut expected = serde_json::to_value(expected).unwrap();
        if let Some(owner) = expected.get_mut("owner").and_then(|v| v.as_object_mut()) {
            owner.insert("decisions".to_owned(), serde_json::Value::Null);
        }
        assert_eq!(serde_json::to_value(&setup).unwrap(), expected);
    }

    #[test]
    fn a_wrong_optional_key_names_its_path_and_rule() {
        let mut value = fixture();
        put(&mut value, "/gate/recheck", text("no"));
        put(&mut value, "/owner/decisions", text("../x"));
        put(&mut value, "/metrics", int(3));
        assert_eq!(
            lines_of(&value),
            [
                ".gate.recheck: must be true or false",
                ".owner.decisions: must be a path inside the repository, written like docs/decisions.md",
                ".metrics: must be an object",
            ]
        );
        let mut value = fixture();
        put(&mut value, "/metrics", Value::Table(Table::new()));
        put(&mut value, "/metrics/keep", int(1));
        put(&mut value, "/metrics/color", Value::Boolean(true));
        assert_eq!(
            lines_of(&value),
            [
                ".metrics.color: unknown key",
                ".metrics.keep: must be true or false"
            ]
        );
    }

    #[test]
    fn the_review_table_is_optional_and_each_key_is_checked_with_its_path() {
        let with = |key: &str, new: Value| {
            let mut value = fixture();
            put(&mut value, "/review", Value::Table(Table::new()));
            put(&mut value, &format!("/review/{key}"), new);
            lines_of(&value)
        };
        for wrong in kinds() {
            if !wrong.is_table() {
                let mut value = fixture();
                put(&mut value, "/review", wrong.clone());
                assert_eq!(lines_of(&value), [".review: must be an object"]);
            }
            if !wrong.is_array() {
                assert_eq!(
                    with("full_paths", wrong.clone()),
                    [".review.full_paths: must be an array of paths"]
                );
                assert_eq!(
                    with("lock_files", wrong.clone()),
                    [".review.lock_files: must be an array of file names"]
                );
            }
            if !wrong.is_integer() {
                assert_eq!(
                    with("light_max_files", wrong),
                    [".review.light_max_files: must be an integer of at least 0"]
                );
            }
        }
        assert_eq!(
            with("light_max_files", int(-1)),
            [".review.light_max_files: must be an integer of at least 0"]
        );
        assert_eq!(
            with("full_paths", Value::Array(vec![int(1)])),
            [
                ".review.full_paths[0]: must be a path inside the repository, written like src/ or src/commands/claude_*.rs (no **)"
            ]
        );
        assert_eq!(
            with("full_paths", Value::Array(vec![text("src/**/a.rs")])),
            [
                ".review.full_paths[0]: must be a path inside the repository, written like src/ or src/commands/claude_*.rs (no **)"
            ]
        );
        assert_eq!(
            with("lock_files", Value::Array(vec![int(1)])),
            [".review.lock_files[0]: must be a file name, written like deps.lock"]
        );
        assert_eq!(with("extra", int(1)), [".review.extra: unknown key"]);
        let mut value = fixture();
        put(&mut value, "/review", Value::Table(Table::new()));
        put(
            &mut value,
            "/review/full_paths",
            Value::Array(vec![text("src/"), text("a/claude_*.rs")]),
        );
        put(&mut value, "/review/light_max_files", int(0));
        put(
            &mut value,
            "/review/lock_files",
            Value::Array(vec![text("deps.lock")]),
        );
        let setup = parse_setup(value.as_table().unwrap()).unwrap();
        assert_eq!(
            setup.review,
            Review {
                full_paths: vec![
                    RiskPath::parse("src/").unwrap(),
                    RiskPath::parse("a/claude_*.rs").unwrap()
                ],
                light_max_files: LightFiles(0),
                lock_files: vec![LockName::parse("deps.lock").unwrap()],
            }
        );
    }

    #[test]
    fn a_parallel_table_that_is_not_an_object_is_refused() {
        for wrong in kinds().into_iter().filter(|kind| !kind.is_table()) {
            let mut value = fixture();
            put(&mut value, "/agents/parallel", wrong);
            assert_eq!(lines_of(&value), [".agents.parallel: must be an object"]);
        }
    }

    #[test]
    fn efforts_are_the_five_names_in_ascending_order() {
        let scale: Vec<Option<Effort>> = SCALE.into_iter().map(Effort::parse).collect();
        assert_eq!(
            scale,
            vec![
                Some(Effort::Low),
                Some(Effort::Medium),
                Some(Effort::High),
                Some(Effort::Xhigh),
                Some(Effort::Max)
            ]
        );
        assert!(Effort::Low < Effort::Medium);
        assert!(Effort::Medium < Effort::High);
        assert!(Effort::High < Effort::Xhigh);
        assert!(Effort::Xhigh < Effort::Max);
    }

    #[test]
    fn no_tiers_is_reported_with_every_role_that_names_one() {
        let mut value = fixture();
        put(&mut value, "/agents/tiers", Value::Array(Vec::new()));
        assert_eq!(
            lines_of(&value),
            [
                ".agents.tiers: must be a non-empty array of objects",
                ".agents.roles.scout.tier: must be the number of an existing tier",
                ".agents.roles.scout.escalate_to.tier: must be the number of an existing tier",
                ".agents.roles.planner.tier: must be the number of an existing tier",
                ".agents.roles.maker.tier: must be the number of an existing tier",
                ".agents.roles.tester.tier: must be the number of an existing tier",
                ".agents.roles.reader.tier: must be the number of an existing tier",
            ]
        );
    }

    #[test]
    fn every_top_level_value_of_the_wrong_kind() {
        let mut value = fixture();
        for (_key, slot) in value.as_table_mut().unwrap() {
            *slot = Value::Boolean(false);
        }
        assert_eq!(
            lines_of(&value),
            [
                ".version: must be the integer 1",
                ".gate: must be an object",
                ".agents: must be an object",
                ".packs: must be an object",
                ".owner: must be an object",
            ]
        );
    }

    // The order of the messages inside `gate` and `agents` is the order the rules run in.
    #[test]
    fn every_value_inside_gate_and_agents_of_the_wrong_kind() {
        let mut value = fixture();
        for table in ["gate", "agents"] {
            if let Some(Value::Table(inner)) = look_mut(&mut value, &format!("/{table}")) {
                for (_key, slot) in inner {
                    *slot = Value::Boolean(false);
                }
            }
        }
        assert_eq!(
            lines_of(&value),
            [
                ".gate.base: must be a branch name (see git check-ref-format --branch)",
                ".gate.max_files: must be an integer of at least 1",
                ".gate.check: must be an array of non-empty strings",
                ".gate.environment: must be an object",
                ".agents.max_fix_rounds: must be an integer of at least 0",
                ".agents.effort_cap: must be one of low, medium, high, xhigh, max",
                ".agents.tiers: must be a non-empty array of objects",
                ".agents.roles: must be an object",
            ]
        );
    }

    #[test]
    fn several_broken_rules() {
        let mut value = fixture();
        put(&mut value, "/gate/max_files", int(0));
        put(&mut value, "/gate/base", text(""));
        put(&mut value, "/agents/roles/maker/effort", text("max"));
        put(&mut value, "/packs/domain", int(3));
        assert_eq!(
            lines_of(&value),
            [
                ".gate.base: must be a branch name (see git check-ref-format --branch)",
                ".gate.max_files: must be an integer of at least 1",
                ".agents.roles.maker.effort: must not be above agents.effort_cap",
                ".packs.domain: must be a non-empty string",
            ]
        );
    }

    #[test]
    fn a_wrong_addons_value_names_its_place_and_rule() {
        let mut value = fixture();
        put(&mut value, "/packs/addons", text("functional"));
        assert_eq!(
            lines_of(&value),
            [".packs.addons: must be an array of add-on names"]
        );
        let mut value = fixture();
        put(
            &mut value,
            "/packs/addons",
            Value::Array(vec![text("functional"), int(3)]),
        );
        assert_eq!(
            lines_of(&value),
            [".packs.addons[1]: must be an add-on of this binary: functional, property-tests"]
        );
    }

    #[test]
    fn the_reader_is_required_and_has_the_role_shape() {
        let mut value = fixture();
        remove(&mut value, "/agents/roles/reader");
        assert_eq!(lines_of(&value), [".agents.roles.reader: missing"]);
        let mut value = fixture();
        let mut reader = Table::new();
        reader.insert("tier".to_owned(), int(5));
        reader.insert("extra".to_owned(), int(1));
        put(&mut value, "/agents/roles/reader", Value::Table(reader));
        assert_eq!(
            lines_of(&value),
            [
                ".agents.roles.reader.extra: unknown key",
                ".agents.roles.reader.tier: must be the number of an existing tier"
            ]
        );
    }

    // An empty file is an empty table: the schema's own rules report what is missing.
    #[test]
    fn an_empty_file_lists_every_key_as_missing() {
        assert_eq!(
            lines_of_text(""),
            TOP_KEYS.map(|key| format!(".{key}: missing"))
        );
    }

    // The shape before the reshape: every old key is refused where it stands, and the new tables
    // are missing; `version` and `packs` kept their place, and `packs` loses its two 0.2.0 keys.
    #[test]
    fn the_old_shape_is_refused_key_by_key() {
        let old = include_str!("../../tests/fixtures/setup-old-shape.toml");
        let mut expected: Vec<String> = [
            "base",
            "cap",
            "check",
            "fix_rounds",
            "effort_cap",
            "environment",
            "tiers",
            "roles",
            "messages_to_owner",
        ]
        .map(|key| format!(".{key}: unknown key"))
        .into();
        expected.extend(["gate", "agents", "owner"].map(|key| format!(".{key}: missing")));
        expected.extend(["skill", "model"].map(|key| format!(".packs.{key}: unknown key")));
        assert_eq!(lines_of_text(old), expected);
    }

    #[test]
    fn stand_in_and_escalate_to_inline_or_as_a_table_are_the_same_setup() {
        let tables = TIER_FIXTURE
            .replace(
                "stand_in = { model = \"opus\", effort = \"high\" }\n",
                "\n[agents.tiers.stand_in]\nmodel = \"opus\"\neffort = \"high\"\n",
            )
            .replace(
                "escalate_to = { tier = 2 }\n",
                "\n[agents.roles.scout.escalate_to]\ntier = 2\n",
            );
        assert_ne!(tables, TIER_FIXTURE);
        let parsed = |text: &str| parse_setup(&toml_table(text.as_bytes()).unwrap());
        assert_eq!(parsed(&tables), parsed(TIER_FIXTURE));
        assert!(parsed(TIER_FIXTURE).is_ok());
    }

    #[test]
    fn the_label_names_the_ref_unless_it_is_head() {
        assert_eq!(setup_label("HEAD"), ".config/shipit.toml");
        assert_eq!(setup_label("main"), "main:.config/shipit.toml");
    }

    // The value of `agents` in four kinds: 0.1.0 tables with `tiers` or `effort_cap` dropped or kept
    // and `order` added or not, the model-order tables without `order`, and a value that is no table.
    fn arb_agents_value() -> impl Strategy<Value = Value> {
        let tables = (
            arb_tier_agents(),
            proptest::sample::select(vec![
                vec![],
                vec!["tiers"],
                vec!["effort_cap"],
                vec!["tiers", "effort_cap"],
            ]),
            any::<bool>(),
        )
            .prop_map(|(spec, dropped, ordered)| {
                let mut agents = Value::try_from(tier_json(&spec)).unwrap();
                for key in dropped {
                    remove(&mut agents, &format!("/{key}"));
                }
                if ordered {
                    put(&mut agents, "/order", strings(&["haiku"]));
                }
                agents
            });
        let without_order = Just(()).prop_map(|()| {
            let mut value = ranges();
            remove(&mut value, "/agents/order");
            look(&value, "/agents").cloned().unwrap()
        });
        prop_oneof![tables, without_order, Just(int(1))]
    }

    proptest! {
        #![proptest_config(config())]

        #[test]
        fn a_0_1_0_setup_gets_one_line_that_sends_the_user_to_shipit_0_2_0(
            agents in arb_agents_value(),
            old_packs in any::<bool>(),
            rev in prop_oneof![Just(HEAD.to_owned()), "[a-z]{1,8}"],
        ) {
            let label = setup_label(&rev);
            let mut value = ranges();
            put(&mut value, "/agents", agents.clone());
            if old_packs {
                put(&mut value, "/packs/skill", text("superpowers"));
                put(&mut value, "/packs/model", text("claude"));
            }
            let old_shape = agents.as_table().is_some_and(|table| {
                (table.contains_key("tiers") || table.contains_key("effort_cap"))
                    && !table.contains_key("order")
            });
            let read = read_setup(&label, value.as_table().unwrap());
            if old_shape {
                prop_assert_eq!(
                    read,
                    Err(format!(
                        "{label} has the 0.1.0 [agents] tables (tiers or effort_cap), which this ShipIt does not read: rewrite them with ShipIt 0.2.0, as docs/upgrade.md says"
                    ))
                );
            } else {
                let start = format!("{label} is invalid:");
                prop_assert!(matches!(&read, Err(why) if why.starts_with(&start)), "{:?}", read);
            }
        }
    }

    // The model-order fixture with one edit: the one problem it causes.
    fn alone(edit: impl FnOnce(&mut Value)) -> Vec<String> {
        let mut value = ranges();
        edit(&mut value);
        let lines = lines_of(&value);
        assert_eq!(lines.len(), 1, "{lines:?}");
        lines
    }

    fn alone_at(pointer: &str, new: Value) -> Vec<String> {
        alone(|value| put(value, pointer, new))
    }

    fn strings(names: &[&str]) -> Value {
        Value::Array(names.iter().map(|name| text(name)).collect())
    }

    #[test]
    fn each_role_rule_is_reported_with_its_path() {
        for role in ROLE_NAMES {
            let at = format!(".agents.roles.{role}");
            let pointer = format!("/agents/roles/{role}");
            let models: Vec<String> = look(&ranges(), &format!("{pointer}/models"))
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap();
            let first = models.first().unwrap().clone();
            let outside = ["haiku", "fable"]
                .into_iter()
                .find(|name| !models.iter().any(|model| model == name))
                .unwrap();
            let key = |name: &str| format!("{pointer}/{name}");
            assert_eq!(
                alone_at(&key("models"), strings(&[])),
                [format!(
                    "{at}.models: must be a non-empty array of model names"
                )]
            );
            assert_eq!(
                alone_at(&key("models"), strings(&["gpt"])),
                [format!("{at}.models[0]: must be a model in agents.order")]
            );
            assert_eq!(
                alone_at(&key("models"), strings(&[&first, &first])),
                [format!("{at}.models[1]: must not repeat an earlier model")]
            );
            assert_eq!(
                alone_at(&key("default"), text("opus")),
                [format!(
                    "{at}.default: must be written model:effort, like sonnet:medium"
                )]
            );
            assert_eq!(
                alone_at(&key("default"), text(&format!("{outside}:low"))),
                [format!(
                    "{at}.default: must name a model in agents.roles.{role}.models"
                )]
            );
            assert_eq!(
                alone(|value| remove(value, &pointer)),
                [format!("{at}: missing")]
            );
        }
    }

    #[test]
    fn only_the_four_reviewer_roles_have_a_risky_choice() {
        for role in ROLE_NAMES {
            let at = format!(".agents.roles.{role}");
            let risky = format!("/agents/roles/{role}/risky");
            if RISKY_ROLES.contains(&role) {
                assert_eq!(
                    alone_at(&risky, text("gpt:high")),
                    [format!(
                        "{at}.risky: must name a model in agents.roles.{role}.models"
                    )]
                );
                assert_eq!(
                    alone_at(&risky, text("fable")),
                    [format!(
                        "{at}.risky: must be written model:effort, like fable:high"
                    )]
                );
            } else if role != "scout" {
                assert_eq!(
                    alone_at(&risky, text("fable:high")),
                    [format!("{at}.risky: unknown key")]
                );
            }
        }
        let mut value = ranges();
        put(
            &mut value,
            "/agents/roles/second_opinion/models",
            strings(&["opus", "fable"]),
        );
        put(
            &mut value,
            "/agents/roles/second_opinion/risky",
            text("fable:high"),
        );
        assert_eq!(lines_of(&value), Vec::<String>::new());
    }

    #[test]
    fn the_scouts_list_is_lowest_first_too() {
        let mut value = ranges();
        put(
            &mut value,
            "/agents/roles/scout/models",
            strings(&["sonnet", "haiku"]),
        );
        assert_eq!(
            lines_of(&value),
            [
                ".agents.roles.scout.models[1]: must come later in agents.order than the model before it"
            ]
        );
    }

    #[test]
    fn the_scouts_next_choice_is_one_of_its_models_and_above_its_default() {
        let scout = |key: &str, new: Value| alone_at(&format!("/agents/roles/scout/{key}"), new);
        assert_eq!(
            scout("escalate_to", text("haiku:low")),
            [
                ".agents.roles.scout.escalate_to: must name a model above the default's in agents.order"
            ]
        );
        assert_eq!(
            scout("escalate_to", text("opus:low")),
            [".agents.roles.scout.escalate_to: must name a model in agents.roles.scout.models"]
        );
        assert_eq!(
            scout("escalate_to", text("sonnet")),
            [".agents.roles.scout.escalate_to: must be written model:effort, like sonnet:medium"]
        );
        assert_eq!(
            scout("retries", int(-1)),
            [".agents.roles.scout.retries: must be an integer of at least 0"]
        );
    }

    #[test]
    fn the_0_1_0_shape_is_read_when_agents_has_tiers_or_effort_cap_and_no_order() {
        assert_eq!(lines_of(&fixture()), Vec::<String>::new());
        let mut capped = ranges();
        put(&mut capped, "/agents/effort_cap", text("high"));
        assert_eq!(lines_of(&capped), [".agents.effort_cap: unknown key"]);
        let mut cap_alone = fixture();
        remove(&mut cap_alone, "/agents/tiers");
        assert_eq!(lines_of(&cap_alone), [".agents.tiers: missing"]);
        let mut ordered = fixture();
        put(
            &mut ordered,
            "/agents/order",
            Value::Array(vec![text("haiku")]),
        );
        let lines = lines_of(&ordered);
        assert!(
            lines.contains(&".agents.effort_cap: unknown key".to_owned()),
            "{lines:?}"
        );
        assert!(
            lines.contains(&".agents.tiers: unknown key".to_owned()),
            "{lines:?}"
        );
    }

    #[test]
    fn a_tier_model_is_a_model_name_and_never_repeats() {
        let with = |model: &str| {
            let mut value = fixture();
            put(&mut value, "/agents/tiers/3/model", text(model));
            lines_of(&value)
        };
        assert_eq!(
            with("opus"),
            [".agents.tiers[3].model: must not repeat an earlier tier's model"]
        );
        assert_eq!(
            with("my model"),
            [".agents.tiers[3].model: must be a model name, written like sonnet"]
        );
        assert_eq!(
            with(""),
            [".agents.tiers[3].model: must be a non-empty string"]
        );
    }

    // The roles of a 0.1.0 [agents] table: each role's tier and optional effort, the scout's tier,
    // how far above it its next tier is, its effort and its retries.
    type RoleSpec = (u64, Option<&'static str>);
    type TierSpec = (
        Vec<&'static str>,
        Vec<bool>,
        (RoleSpec, RoleSpec, RoleSpec, RoleSpec),
        (u64, u64, Option<&'static str>, u64),
    );

    fn arb_tier_agents() -> impl Strategy<Value = TierSpec> {
        proptest::sample::subsequence(POOL.to_vec(), 2..=5)
            .prop_shuffle()
            .prop_flat_map(|names| {
                let n = u64::try_from(names.len()).unwrap();
                let effort = || proptest::option::of(proptest::sample::select(SCALE.to_vec()));
                let role = move || (1..=n, effort());
                (
                    Just(names.clone()),
                    proptest::collection::vec(any::<bool>(), names.len()),
                    (role(), role(), role(), role()),
                    (1..n, 0..n, effort(), 0_u64..3),
                )
            })
    }

    fn tier_json(spec: &TierSpec) -> serde_json::Value {
        let (names, stand_ins, (planner, maker, tester, reader), (scout, extra, effort, retries)) =
            spec;
        let n = u64::try_from(names.len()).unwrap();
        let role = |(tier, effort): &RoleSpec| match effort {
            Some(effort) => serde_json::json!({"tier": tier, "effort": effort}),
            None => serde_json::json!({"tier": tier}),
        };
        let mut scout_role = serde_json::json!({
            "tier": scout,
            "retries": retries,
            "escalate_to": {"tier": scout + 1 + extra % (n - scout)},
        });
        if let Some(effort) = effort {
            scout_role["effort"] = serde_json::json!(effort);
        }
        let tiers: Vec<serde_json::Value> = names
            .iter()
            .zip(stand_ins)
            .zip(1_u64..)
            .map(|((name, stand_in), number)| {
                let mut tier = serde_json::json!({"tier": number, "model": name});
                if *stand_in {
                    tier["stand_in"] = serde_json::json!({"model": "opus", "effort": "high"});
                }
                tier
            })
            .collect();
        serde_json::json!({
            "max_fix_rounds": 2,
            "effort_cap": "max",
            "tiers": tiers,
            "roles": {
                "scout": scout_role,
                "planner": role(planner),
                "maker": role(maker),
                "tester": role(tester),
                "reader": role(reader),
            },
        })
    }

    // The table of docs/setup.md, worked out from the plain numbers.
    fn derived_json(spec: &TierSpec) -> serde_json::Value {
        let (names, _stand_ins, (planner, maker, tester, reader), (scout, extra, effort, retries)) =
            spec;
        let n = u64::try_from(names.len()).unwrap();
        let name_at = |tier: u64| names[usize::try_from(tier - 1).unwrap()];
        let role = |(tier, effort): &RoleSpec| {
            let name = name_at(*tier);
            serde_json::json!({
                "models": [name],
                "default": format!("{name}:{}", effort.unwrap_or("medium")),
            })
        };
        let above = |(tier, effort): &RoleSpec| role(&((tier + 1).min(n), *effort));
        let then = scout + 1 + extra % (n - scout);
        let scout_effort = effort.unwrap_or("medium");
        serde_json::json!({
            "max_fix_rounds": 2,
            "order": names,
            "other_vendors": [],
            "roles": {
                "lead": role(planner),
                "slice_lead": role(maker),
                "planner": role(planner),
                "build_plan_reviewer": above(planner),
                "maker": role(maker),
                "informed_review": above(maker),
                "second_opinion": above(maker),
                "reader": role(reader),
                "tester": role(tester),
                "scout": {
                    "models": [name_at(*scout), name_at(then)],
                    "default": format!("{}:{scout_effort}", name_at(*scout)),
                    "retries": retries,
                    "escalate_to": format!("{}:{scout_effort}", name_at(then)),
                },
                "model_scout": role(planner),
            },
            "parallel": {"slices": 3, "agents": 4},
            "maker_context_limit": 300_000,
        })
    }

    proptest! {
        #![proptest_config(config())]

        #[test]
        fn a_0_1_0_setup_derives_each_role_from_its_tiers(spec in arb_tier_agents()) {
            let mut value = fixture();
            put(&mut value, "/agents", Value::try_from(tier_json(&spec)).unwrap());
            let setup = parse_setup(value.as_table().unwrap()).unwrap();
            prop_assert_eq!(serde_json::to_value(&setup.agents).unwrap(), derived_json(&spec));
        }
    }

    // The setup file with its [agents] tables replaced by the given lines.
    fn with_agents_lines(setup_file: &Value, lines: &str) -> Table {
        let mut rest = setup_file.as_table().unwrap().clone();
        rest.remove("agents");
        let written = format!("{}\n{lines}", toml::to_string(&rest).unwrap());
        toml_table(written.as_bytes()).unwrap()
    }

    proptest! {
        #![proptest_config(config())]

        #[test]
        fn the_packs_table_holds_domain_and_addons_only(
            key in proptest::sample::select(vec!["skill", "model"]),
            value in "[a-z]{1,8}",
        ) {
            let mut old = ranges();
            put(&mut old, &format!("/packs/{key}"), text(&value));
            prop_assert_eq!(lines_of(&old), [format!(".packs.{key}: unknown key")]);
            let setup = parse_setup(ranges().as_table().unwrap()).unwrap();
            let packs = serde_json::to_value(&setup.packs).unwrap();
            let keys: Vec<&str> = packs.as_object().unwrap().keys().map(String::as_str).collect();
            // serde_json's map is sorted by key.
            prop_assert_eq!(keys, ["addons", "domain"]);
        }

        #[test]
        fn the_lines_of_a_model_order_setup_read_back_as_itself(setup in arb_setup()) {
            let mut rest = Table::try_from(&setup).unwrap();
            rest.remove("agents");
            let written = format!("{}\n{}", toml::to_string(&rest).unwrap(), agents_lines(&setup.agents));
            let table = toml_table(written.as_bytes()).unwrap();
            prop_assert_eq!(parse_setup(&table), Ok(setup));
        }

        #[test]
        fn the_replacement_lines_read_back_as_the_setup_the_0_1_0_tables_mean(
            spec in arb_tier_agents(),
            cap in proptest::sample::select(vec!["high", "max"]),
        ) {
            let mut value = fixture();
            put(&mut value, "/agents", Value::try_from(tier_json(&spec)).unwrap());
            put(&mut value, "/agents/effort_cap", text(cap));
            prop_assume!(parse_setup(value.as_table().unwrap()).is_ok());
            let setup = parse_setup(value.as_table().unwrap()).unwrap();
            let replaced = with_agents_lines(&value, &agents_lines(&setup.agents));
            prop_assert_eq!(parse_setup(&replaced), Ok(setup));
        }
    }

    #[test]
    fn the_shared_fixture_is_the_setup_its_0_1_0_tables_mean() {
        assert_eq!(
            crate::pure::testing::setup_with(&[]),
            parse_setup(fixture().as_table().unwrap()).unwrap()
        );
    }

    #[test]
    fn the_notice_names_the_file_and_holds_the_lines() {
        let table = toml_table(TIER_FIXTURE.as_bytes()).unwrap();
        let setup = parse_setup(&table).unwrap();
        let first = |label: &str| {
            format!(
                "shipit: {label} has the 0.1.0 [agents] tables (tiers and effort_cap); they read as the shape below, and rank is by model only. Replace every [agents...] table with these lines (docs/upgrade.md):\n"
            )
        };
        let lines = r#"[agents]
max_fix_rounds = 2
order = ["haiku", "sonnet", "opus", "fable"]
other_vendors = []

[agents.roles.lead]
models = ["opus"]
default = "opus:high"

[agents.roles.slice_lead]
models = ["sonnet"]
default = "sonnet:high"

[agents.roles.planner]
models = ["opus"]
default = "opus:high"

[agents.roles.build_plan_reviewer]
models = ["fable"]
default = "fable:high"

[agents.roles.maker]
models = ["sonnet"]
default = "sonnet:high"

[agents.roles.informed_review]
models = ["opus"]
default = "opus:high"

[agents.roles.second_opinion]
models = ["opus"]
default = "opus:high"

[agents.roles.reader]
models = ["haiku"]
default = "haiku:medium"

[agents.roles.tester]
models = ["opus"]
default = "opus:medium"

[agents.roles.scout]
models = ["haiku", "sonnet"]
default = "haiku:medium"
retries = 1
escalate_to = "sonnet:medium"

[agents.roles.model_scout]
models = ["opus"]
default = "opus:high"

[agents.parallel]
slices = 3
agents = 4
"#;
        assert_eq!(
            upgrade_notice(SETUP_PATH, &table, &setup),
            Some(format!("{}{lines}", first(SETUP_PATH)))
        );
        let named = upgrade_notice("main:.config/shipit.toml", &table, &setup).unwrap();
        assert!(
            named.starts_with("shipit: main:.config/shipit.toml has the 0.1.0"),
            "{named}"
        );
        let ranges_table = toml_table(RANGES.as_bytes()).unwrap();
        let ranges_setup = parse_setup(&ranges_table).unwrap();
        assert_eq!(
            upgrade_notice(SETUP_PATH, &ranges_table, &ranges_setup),
            None
        );
    }

    fn arb_effort() -> impl Strategy<Value = Effort> {
        proptest::sample::select(vec![
            Effort::Low,
            Effort::Medium,
            Effort::High,
            Effort::Xhigh,
            Effort::Max,
        ])
    }

    fn arb_text() -> impl Strategy<Value = String> {
        "[a-z]{1,8}"
    }

    fn arb_repo_path() -> impl Strategy<Value = RepoPath> {
        proptest::collection::vec("[a-z][a-z0-9._-]{0,5}", 1..4)
            .prop_map(|segments| RepoPath::parse(&segments.join("/")).unwrap())
    }

    const POOL: [&str; 6] = ["haiku", "sonnet", "opus", "fable", "gpt", "mini"];

    fn model(name: &str) -> Model {
        Model::parse(name).unwrap()
    }

    fn choice(name: &str, effort: Effort) -> Choice {
        Choice {
            model: model(name),
            effort,
        }
    }

    // A non-empty subset of the order, lowest first like the order, its default and its risky
    // choice among them.
    fn arb_role(order: Vec<&'static str>, risky: bool) -> impl Strategy<Value = Role> {
        let count = order.len();
        (
            proptest::sample::subsequence(order, 1..=count),
            any::<usize>(),
            arb_effort(),
            proptest::option::of((any::<usize>(), arb_effort())),
        )
            .prop_map(move |(models, pick, effort, risk)| Role {
                default: choice(models[pick % models.len()], effort),
                models: models.iter().map(|name| model(name)).collect(),
                risky: risk
                    .filter(|_| risky)
                    .map(|(index, effort)| choice(models[index % models.len()], effort)),
            })
    }

    // At least two models, lowest first; the default is not the highest of them and the next one is
    // above it.
    fn arb_scout(order: Vec<&'static str>) -> impl Strategy<Value = Scout> {
        let count = order.len().max(2);
        (
            proptest::sample::subsequence(order, 2..=count),
            (any::<usize>(), any::<usize>()),
            (arb_effort(), arb_effort(), 0_u64..5),
        )
            .prop_map(|(sorted, (first, then), (low, high, retries))| {
                let first = first % (sorted.len() - 1);
                let then = first + 1 + then % (sorted.len() - 1 - first);
                let models: Vec<Model> = sorted.iter().map(|name| model(name)).collect();
                let default = choice(sorted[first], low);
                let escalate_to = choice(sorted[then], high);
                Scout {
                    models,
                    default,
                    retries,
                    escalate_to,
                }
            })
    }

    fn arb_roles(order: &[&'static str]) -> impl Strategy<Value = Roles> + use<> {
        let role = |risky: bool| arb_role(order.to_vec(), risky);
        (
            (role(false), role(false), role(false), role(true)),
            (role(false), role(true), role(true), role(true)),
            (role(false), arb_scout(order.to_vec()), role(false)),
        )
            .prop_map(
                |(
                    (lead, slice_lead, planner, build_plan_reviewer),
                    (maker, informed_review, second_opinion, reader),
                    (tester, scout, model_scout),
                )| Roles {
                    lead,
                    slice_lead,
                    planner,
                    build_plan_reviewer,
                    maker,
                    informed_review,
                    second_opinion,
                    reader,
                    tester,
                    scout,
                    model_scout,
                },
            )
    }

    // Two or more models, so the scout has a next one; vendors come from names the order lacks.
    fn arb_agents_parts() -> impl Strategy<Value = (Order, Vec<Model>, Roles)> {
        proptest::sample::subsequence(POOL.to_vec(), 2..=5)
            .prop_shuffle()
            .prop_flat_map(|names| {
                let others: Vec<&'static str> = POOL
                    .iter()
                    .filter(|name| !names.contains(name))
                    .copied()
                    .collect();
                let count = others.len();
                (
                    Just(names.clone()),
                    proptest::sample::subsequence(others, 0..=count).prop_shuffle(),
                    arb_roles(&names),
                )
            })
            .prop_map(|(names, vendors, roles)| {
                let order = Order::new(names.iter().map(|name| model(name)).collect()).unwrap();
                (
                    order,
                    vendors.iter().map(|name| model(name)).collect(),
                    roles,
                )
            })
    }

    // TOML integers stop at i64::MAX, so a cap never goes above it.
    fn arb_setup() -> impl Strategy<Value = Setup> {
        let scalars = (
            arb_text(),
            prop_oneof![1_u64..1000, 1_u64..=i64::MAX.unsigned_abs()],
            0_u64..10,
            proptest::collection::vec(arb_text(), 0..3),
            proptest::collection::vec(arb_text(), 0..3),
            proptest::collection::vec(arb_repo_path(), 0..3),
        );
        let optional_keys = (
            any::<bool>(),
            proptest::option::of(arb_repo_path()),
            any::<bool>(),
            proptest::sample::subsequence(Addon::all(), 0..=Addon::all().len()).prop_shuffle(),
        );
        let strings = arb_text();
        let limits = (
            1_u64..50,
            0_u64..50,
            1_u64..=i64::MAX.unsigned_abs(),
            1_u64..=i64::MAX.unsigned_abs(),
            1_u64..=i64::MAX.unsigned_abs(),
        );
        (scalars, strings, limits, arb_agents_parts(), optional_keys).prop_map(
            |(
                (base, cap_value, fix_rounds, check, run, setup_files),
                domain,
                limits,
                (order, other_vendors, roles),
                (recheck, decisions, keep, addons),
            )| {
                let (max_lines, update_offset, slices, agents, example) = limits;
                Setup {
                    version: Version,
                    gate: Gate {
                        base: BranchName::parse(&base).unwrap(),
                        max_files: Cap(cap_value),
                        check: check.into_iter().map(CheckCommand).collect(),
                        environment: Environment {
                            prefix: run.into_iter().map(NonEmpty).collect(),
                        },
                        setup_files,
                        recheck,
                    },
                    agents: Agents {
                        max_fix_rounds: fix_rounds,
                        order,
                        other_vendors,
                        roles,
                        parallel: Parallel {
                            slices: SliceCap(slices),
                            agents: AgentCap(agents),
                        },
                        maker_context_limit: ContextLimit(DEFAULT_MAKER_CONTEXT),
                    },
                    packs: Packs {
                        domain: NonEmpty(domain),
                        addons,
                    },
                    owner: Owner {
                        max_lines: Lines(max_lines),
                        status_update_max_lines: Lines(1 + update_offset % max_lines),
                        example_max_lines: Lines(example),
                        decisions,
                    },
                    review: Review::default(),
                    metrics: Metrics { keep },
                }
            },
        )
    }

    proptest! {
        #![proptest_config(config())]

        #[test]
        fn a_role_list_parses_iff_it_is_lowest_first_and_its_risky_choice_is_one_of_its_models(
            role in proptest::sample::select(RISKY_ROLES.to_vec()),
            models in proptest::sample::subsequence(RANGES_ORDER.to_vec(), 1..=4).prop_shuffle(),
            pick in any::<usize>(),
            risky in proptest::sample::select(RANGES_ORDER.to_vec()),
        ) {
            let at = format!(".agents.roles.{role}");
            let pointer = format!("/agents/roles/{role}");
            let place = |name: &str| RANGES_ORDER.iter().position(|model| *model == name);
            let mut value = ranges();
            put(&mut value, &format!("{pointer}/models"), strings(&models));
            put(
                &mut value,
                &format!("{pointer}/default"),
                text(&format!("{}:low", models[pick % models.len()])),
            );
            put(&mut value, &format!("{pointer}/risky"), text(&format!("{risky}:high")));
            let mut expected: Vec<String> = models
                .iter()
                .enumerate()
                .skip(1)
                .filter(|(index, name)| place(name) < place(models[index - 1]))
                .map(|(index, _)| {
                    format!("{at}.models[{index}]: must come later in agents.order than the model before it")
                })
                .collect();
            if !models.contains(&risky) {
                expected.push(format!(
                    "{at}.risky: must name a model in agents.roles.{role}.models"
                ));
            }
            prop_assert_eq!(lines_of(&value), expected);
        }

        #[test]
        fn whole_accepts_every_non_negative_integer(n in 0_i64..=i64::MAX) {
            prop_assert_eq!(whole(&int(n)), u64::try_from(n).ok());
        }

        #[test]
        fn whole_refuses_a_negative_integer(n in i64::MIN..0) {
            prop_assert_eq!(whole(&int(n)), None);
        }

        #[test]
        fn a_text_off_the_scale_is_not_an_effort(word in "[a-zA-Z ]{0,7}") {
            prop_assume!(!SCALE.contains(&word.as_str()));
            prop_assert_eq!(Effort::parse(&word), None);
        }

        #[test]
        fn a_text_that_is_not_toml_is_an_error(
            bad in proptest::sample::select(vec![
                "{\"version\": 1}",
                "cap =",
                "cap = 1\ncap = 2",
                "[a",
                "a = 'b",
                "a = 1 b = 2",
            ]),
        ) {
            prop_assert!(toml_table(bad.as_bytes()).is_err());
        }

        // The bad byte sits inside an otherwise valid file, so a lossy read would accept it.
        #[test]
        fn bytes_that_are_not_utf8_are_an_error(byte in 0x80_u8..=0xff) {
            let mut bytes = b"base = \"".to_vec();
            bytes.push(byte);
            bytes.extend_from_slice(b"\"");
            prop_assert!(toml_table(&bytes).is_err());
        }

        // TOML tells floats from integers: a whole float is not an integer either.
        #[test]
        fn whole_refuses_a_float(x in proptest::num::f64::NORMAL | proptest::num::f64::ZERO) {
            prop_assert_eq!(whole(&Value::Float(x)), None);
        }

        // Kept by the toml crate's preserve_order feature; without it the keys come out sorted.
        #[test]
        fn unknown_keys_are_reported_in_file_order(
            keys in proptest::collection::btree_set("x_[a-z]{1,6}", 2..6)
                .prop_map(|keys| keys.into_iter().collect::<Vec<_>>())
                .prop_shuffle(),
        ) {
            let mut unknown = keys.join(" = 1\n");
            unknown.push_str(" = 1\n");
            let expected: Vec<String> =
                keys.iter().map(|key| format!(".{key}: unknown key")).collect();
            prop_assert_eq!(lines_of_text(&format!("{unknown}{TIER_FIXTURE}")), expected);
        }

        // The integers of the file are i64: a bigger one is not a TOML value at all.
        #[test]
        fn an_integer_above_i64_is_not_toml(n in (i64::MAX.unsigned_abs() + 1)..=u64::MAX) {
            let written = format!("cap = {n}");
            prop_assert!(toml_table(written.as_bytes()).is_err());
        }

        #[test]
        fn a_value_of_the_wrong_kind_is_reported_at_its_place(
            ((path, pointer), wrong) in proptest::sample::select(places_of_another_kind()),
        ) {
            let mut value = fixture();
            put(&mut value, &pointer, wrong);
            let lines = lines_of(&value);
            let prefix = format!("{path}: ");
            prop_assert!(lines.iter().any(|line| line.starts_with(&prefix)), "{:?}", lines);
        }

        #[test]
        fn a_missing_required_key_is_the_only_problem_and_a_missing_optional_one_is_none(
            (path, pointer) in proptest::sample::select(places_in_a_table()),
        ) {
            let mut value = fixture();
            let Some((_parent, key)) = pointer.rsplit_once('/') else {
                return Err(TestCaseError::fail("a pointer below the top"));
            };
            remove(&mut value, &pointer);
            let optional = key == "stand_in"
                || (key == "effort" && !path.contains("stand_in"));
            let expected = if optional {
                Vec::new()
            } else {
                vec![format!("{path}: missing")]
            };
            prop_assert_eq!(lines_of(&value), expected);
        }

        #[test]
        fn an_unknown_key_is_the_only_problem_in_any_table(
            (path, pointer) in proptest::sample::select(
                [(String::new(), String::new())]
                    .into_iter()
                    .chain(places_where(|_, v| v.is_table()))
                    .collect::<Vec<_>>()
            ),
            key in "[a-z_]{1,10}",
        ) {
            prop_assume!(
                ![
                    "effort", "stand_in", "parallel", "order", "recheck", "decisions", "metrics",
                    "addons",
                ]
                    .contains(&key.as_str())
            );
            let mut value = fixture();
            prop_assume!(look(&value, &pointer).and_then(Value::as_table)
                .is_some_and(|table| !table.contains_key(&key)));
            put(&mut value, &format!("{pointer}/{key}"), int(1));
            prop_assert_eq!(lines_of(&value), vec![format!("{path}.{key}: unknown key")]);
        }

        #[test]
        fn an_empty_text_is_refused_where_a_non_empty_one_is_needed(
            (path, pointer) in proptest::sample::select(places_where(|path, v| {
                v.is_str()
                    && path != ".gate.base"
                    && path != ".agents.effort_cap"
                    && !path.ends_with(".effort")
            })),
        ) {
            let mut value = fixture();
            put(&mut value, &pointer, text(""));
            prop_assert_eq!(
                lines_of(&value),
                vec![format!("{path}: must be a non-empty string")]
            );
        }

        #[test]
        fn command_lists_hold_only_non_empty_strings(
            (path, pointer) in proptest::sample::select(vec![
                (".gate.check", "/gate/check"),
                (".gate.environment.prefix", "/gate/environment/prefix"),
            ]),
            entries in proptest::collection::vec(
                prop_oneof![
                    Just(text("")),
                    Just(int(3)),
                    "[a-z]{1,4}".prop_map(|word| text(&word)),
                ],
                0..5,
            ),
        ) {
            let expected: Vec<String> = entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.as_str().is_none_or(str::is_empty))
                .map(|(index, _)| format!("{path}[{index}]: must be a non-empty string"))
                .collect();
            let mut value = fixture();
            put(&mut value, pointer, Value::Array(entries));
            prop_assert_eq!(lines_of(&value), expected);
        }

        #[test]
        fn the_base_is_a_branch_name(word in prop_oneof!["\\PC{0,12}", "[a-z.~^/ -]{0,6}"]) {
            let mut value = fixture();
            put(&mut value, "/gate/base", text(&word));
            let expected = if BranchName::parse(&word).is_some() {
                Vec::new()
            } else {
                vec![".gate.base: must be a branch name (see git check-ref-format --branch)".to_owned()]
            };
            prop_assert_eq!(lines_of(&value), expected);
        }

        #[test]
        fn the_version_is_the_integer_1(n in integer()) {
            let mut value = fixture();
            put(&mut value, "/version", int(n));
            let expected = if n == 1 {
                Vec::new()
            } else {
                vec![".version: must be the integer 1".to_owned()]
            };
            prop_assert_eq!(lines_of(&value), expected);
        }

        #[test]
        fn a_count_is_accepted_from_its_minimum(
            (path, pointer, min) in proptest::sample::select(vec![
                (".gate.max_files", "/gate/max_files", 1_i64),
                (".agents.max_fix_rounds", "/agents/max_fix_rounds", 0),
                (".agents.roles.scout.retries", "/agents/roles/scout/retries", 0),
                (".owner.max_lines", "/owner/max_lines", 1),
                (
                    ".owner.status_update_max_lines",
                    "/owner/status_update_max_lines",
                    1,
                ),
            ]),
            n in integer(),
        ) {
            let mut value = fixture();
            put(&mut value, "/owner/max_lines", int(i64::MAX));
            put(&mut value, "/owner/status_update_max_lines", int(1));
            let expected = if n >= min {
                Vec::new()
            } else {
                vec![format!("{path}: must be an integer of at least {min}")]
            };
            put(&mut value, pointer, int(n));
            prop_assert_eq!(lines_of(&value), expected);
        }

        #[test]
        fn the_status_limit_is_not_above_the_max_lines(max in 1_i64..40, status in 1_i64..40) {
            let mut value = fixture();
            put(&mut value, "/owner/max_lines", int(max));
            put(&mut value, "/owner/status_update_max_lines", int(status));
            let expected = if status <= max {
                Vec::new()
            } else {
                vec![
                    ".owner.status_update_max_lines: must not be above max_lines"
                        .to_owned(),
                ]
            };
            prop_assert_eq!(lines_of(&value), expected);
        }

        #[test]
        fn an_effort_off_the_scale_is_refused_wherever_one_is_written(
            (path, pointer) in proptest::sample::select(vec![
                (".agents.effort_cap", "/agents/effort_cap"),
                (".agents.tiers[3].stand_in.effort", "/agents/tiers/3/stand_in/effort"),
                (".agents.roles.scout.effort", "/agents/roles/scout/effort"),
                (".agents.roles.planner.effort", "/agents/roles/planner/effort"),
                (".agents.roles.maker.effort", "/agents/roles/maker/effort"),
                (".agents.roles.tester.effort", "/agents/roles/tester/effort"),
                (".agents.roles.reader.effort", "/agents/roles/reader/effort"),
            ]),
            word in "[a-zA-Z ]{0,7}",
        ) {
            prop_assume!(!SCALE.contains(&word.as_str()));
            let mut value = fixture();
            put(&mut value, pointer, text(&word));
            prop_assert_eq!(
                lines_of(&value),
                vec![format!("{path}: must be one of low, medium, high, xhigh, max")]
            );
        }

        #[test]
        fn an_effort_is_accepted_when_it_is_not_above_the_cap(
            (path, pointer) in proptest::sample::select(vec![
                (".agents.tiers[3].stand_in.effort", "/agents/tiers/3/stand_in/effort"),
                (".agents.roles.scout.effort", "/agents/roles/scout/effort"),
                (".agents.roles.planner.effort", "/agents/roles/planner/effort"),
                (".agents.roles.maker.effort", "/agents/roles/maker/effort"),
                (".agents.roles.tester.effort", "/agents/roles/tester/effort"),
                (".agents.roles.reader.effort", "/agents/roles/reader/effort"),
            ]),
            effort in arb_effort(),
            cap in arb_effort(),
        ) {
            let mut value = fixture();
            put(&mut value, "/agents/effort_cap", Value::try_from(cap).unwrap());
            put(&mut value, "/agents/tiers/3/stand_in/effort", text("low"));
            remove(&mut value, "/agents/roles/planner/effort");
            remove(&mut value, "/agents/roles/maker/effort");
            remove(&mut value, "/agents/roles/tester/effort");
            put(&mut value, pointer, Value::try_from(effort).unwrap());
            let expected = if effort <= cap {
                Vec::new()
            } else {
                vec![format!("{path}: must not be above agents.effort_cap")]
            };
            prop_assert_eq!(lines_of(&value), expected);
        }

        #[test]
        fn a_role_names_an_existing_tier(
            (path, pointer) in proptest::sample::select(vec![
                (".agents.roles.planner.tier", "/agents/roles/planner/tier"),
                (".agents.roles.maker.tier", "/agents/roles/maker/tier"),
                (".agents.roles.tester.tier", "/agents/roles/tester/tier"),
                (".agents.roles.reader.tier", "/agents/roles/reader/tier"),
            ]),
            n in -1_i64..8,
        ) {
            let mut value = fixture();
            put(&mut value, pointer, int(n));
            let expected = if (1..=4).contains(&n) {
                Vec::new()
            } else {
                vec![format!("{path}: must be the number of an existing tier")]
            };
            prop_assert_eq!(lines_of(&value), expected);
        }

        #[test]
        fn the_scouts_next_tier_exists_and_is_above_the_scouts_own(
            scout in -1_i64..8,
            then in -1_i64..8,
        ) {
            let mut value = fixture();
            put(&mut value, "/agents/roles/scout/tier", int(scout));
            put(&mut value, "/agents/roles/scout/escalate_to/tier", int(then));
            let exists = |n: i64| (1..=4).contains(&n);
            let mut expected = Vec::new();
            if !exists(scout) {
                expected.push(".agents.roles.scout.tier: must be the number of an existing tier");
            }
            if !exists(then) {
                expected.push(".agents.roles.scout.escalate_to.tier: must be the number of an existing tier");
            }
            if then <= scout {
                expected.push(".agents.roles.scout.escalate_to.tier: must be above agents.roles.scout.tier");
            }
            prop_assert_eq!(lines_of(&value), expected);
        }

        #[test]
        fn the_tiers_are_numbered_one_to_n_in_order(
            numbers in proptest::collection::vec(0_i64..7, 4),
        ) {
            let mut value = fixture();
            let mut expected = Vec::new();
            for (index, (number, want)) in numbers.iter().zip(1_i64..).enumerate() {
                put(&mut value, &format!("/agents/tiers/{index}/tier"), int(*number));
                if *number != want {
                    expected.push(format!(
                        ".agents.tiers[{index}].tier: must be {want} (tiers are numbered 1..n in order)"
                    ));
                }
            }
            prop_assert_eq!(lines_of(&value), expected);
        }

        #[test]
        fn parallel_caps_accepted_iff_whole_at_least_1(
            key in proptest::sample::select(vec!["slices", "agents"]),
            cap in prop_oneof![integer().prop_map(int), proptest::sample::select(kinds())],
        ) {
            let mut value = fixture();
            put(&mut value, "/agents/parallel", Value::Table(Table::new()));
            put(&mut value, &format!("/agents/parallel/{key}"), cap.clone());
            let accepted = whole(&cap).is_some_and(|n| n >= 1);
            let expected = if accepted {
                Vec::new()
            } else {
                vec![format!(".agents.parallel.{key}: must be an integer of at least 1")]
            };
            prop_assert_eq!(lines_of(&value), expected);
        }

        #[test]
        fn the_example_cap_is_accepted_iff_whole_at_least_1_and_is_not_bound_by_max_lines(
            cap in prop_oneof![integer().prop_map(int), proptest::sample::select(kinds())],
        ) {
            let mut value = fixture();
            put(&mut value, "/owner/example_max_lines", cap.clone());
            let expected = if whole(&cap).is_some_and(|n| n >= 1) {
                Vec::new()
            } else {
                vec![".owner.example_max_lines: must be an integer of at least 1".to_owned()]
            };
            prop_assert_eq!(lines_of(&value), expected);
        }

        #[test]
        fn the_maker_context_limit_is_accepted_iff_whole_at_least_1_and_defaults_to_300000(
            limit in proptest::option::of(
                prop_oneof![integer().prop_map(int), proptest::sample::select(kinds())],
            ),
        ) {
            let mut value = ranges();
            if let Some(limit) = &limit {
                put(&mut value, "/agents/maker_context_limit", limit.clone());
            }
            let accepted = limit.as_ref().is_none_or(|n| whole(n).is_some_and(|n| n >= 1));
            let expected = if accepted {
                Vec::new()
            } else {
                vec![".agents.maker_context_limit: must be an integer of at least 1".to_owned()]
            };
            prop_assert_eq!(lines_of(&value), expected);
            if accepted {
                let setup = parse_setup(value.as_table().unwrap()).unwrap();
                let json = serde_json::to_value(&setup).unwrap();
                let want = limit.as_ref().and_then(whole).unwrap_or(300_000);
                prop_assert_eq!(
                    json.pointer("/agents/maker_context_limit").and_then(serde_json::Value::as_u64),
                    Some(want)
                );
            }
        }

        #[test]
        fn no_parallel_table_means_3_and_4(
            table in proptest::option::of((
                proptest::option::of(1_i64..1000),
                proptest::option::of(1_i64..1000),
            )),
        ) {
            let mut value = fixture();
            if let Some((slices, agents)) = table {
                put(&mut value, "/agents/parallel", Value::Table(Table::new()));
                if let Some(n) = slices {
                    put(&mut value, "/agents/parallel/slices", int(n));
                }
                if let Some(n) = agents {
                    put(&mut value, "/agents/parallel/agents", int(n));
                }
            }
            let setup = parse_setup(value.as_table().unwrap()).unwrap();
            let (slices, agents) = table.unwrap_or((None, None));
            prop_assert_eq!(u64::from(&setup.agents.parallel.slices), slices.map_or(3, i64::unsigned_abs));
            prop_assert_eq!(u64::from(&setup.agents.parallel.agents), agents.map_or(4, i64::unsigned_abs));
        }

        #[test]
        fn unknown_key_in_parallel_refused(key in "[a-z_]{1,10}") {
            prop_assume!(!["slices", "agents"].contains(&key.as_str()));
            let mut value = fixture();
            put(&mut value, "/agents/parallel", Value::Table(Table::new()));
            put(&mut value, &format!("/agents/parallel/{key}"), int(1));
            prop_assert_eq!(
                lines_of(&value),
                vec![format!(".agents.parallel.{key}: unknown key")]
            );
        }

        #[test]
        fn setup_numbers_read_back_as_u64(setup in arb_setup()) {
            let json = serde_json::to_value(&setup).unwrap();
            let number = |pointer: &str| json.pointer(pointer).and_then(serde_json::Value::as_u64);
            prop_assert_eq!(number("/agents/max_fix_rounds"), Some(setup.agents.max_fix_rounds));
            prop_assert_eq!(number("/agents/roles/scout/retries"), Some(setup.agents.roles.scout.retries));
            prop_assert_eq!(number("/owner/max_lines"), Some(u64::from(&setup.owner.max_lines)));
            prop_assert_eq!(
                number("/owner/status_update_max_lines"),
                Some(u64::from(&setup.owner.status_update_max_lines))
            );
            prop_assert_eq!(
                number("/owner/example_max_lines"),
                Some(u64::from(&setup.owner.example_max_lines))
            );
            prop_assert_eq!(number("/agents/parallel/slices"), Some(u64::from(&setup.agents.parallel.slices)));
            prop_assert_eq!(number("/agents/parallel/agents"), Some(u64::from(&setup.agents.parallel.agents)));
        }

        #[test]
        fn setup_files_is_optional_and_empty_by_default(written in any::<bool>()) {
            let mut value = fixture();
            if written {
                put(&mut value, "/gate/setup_files", Value::Array(Vec::new()));
            }
            let parsed = value.as_table().map(parse_setup);
            prop_assert_eq!(parsed.map(|setup| setup.map(|s| s.gate.setup_files)), Some(Ok(Vec::new())));
        }

        #[test]
        fn setup_files_is_a_list_of_paths_and_any_other_kind_or_item_is_reported(
            items in proptest::collection::vec(
                prop_oneof![
                    arb_repo_path().prop_map(|path| text(path.as_str())),
                    proptest::sample::select(vec!["", "/a", "../a", "a/../b", "*.toml", "a//b", " a"]).prop_map(text),
                    proptest::sample::select(kinds()),
                ],
                0..4,
            ),
            wrong in proptest::sample::select(kinds()),
            whole_wrong in any::<bool>(),
        ) {
            let mut value = fixture();
            let chosen = if whole_wrong && !wrong.is_array() { wrong } else { Value::Array(items.clone()) };
            put(&mut value, "/gate/setup_files", chosen.clone());
            let expected: Vec<String> = match &chosen {
                Value::Array(listed) => listed
                    .iter()
                    .enumerate()
                    .filter(|(_, item)| item.as_str().and_then(RepoPath::parse).is_none())
                    .map(|(index, _)| format!(
                        ".gate.setup_files[{index}]: must be a path inside the repository, written like deny.toml or .config/"
                    ))
                    .collect(),
                Value::String(_) | Value::Integer(_) | Value::Float(_) | Value::Boolean(_)
                | Value::Datetime(_) | Value::Table(_) => {
                    vec![".gate.setup_files: must be an array of paths".to_owned()]
                }
            };
            prop_assert_eq!(lines_of(&value), expected);
        }

        #[test]
        fn the_optional_setup_keys_parse_and_default_when_absent(
            recheck in proptest::option::of(any::<bool>()),
            decisions in proptest::option::of("[a-z]{1,5}(/[a-z]{1,5}){0,2}\\.md"),
            metrics in proptest::option::of(proptest::option::of(any::<bool>())),
        ) {
            let mut edits = Vec::new();
            if let Some(on) = recheck {
                edits.push(("gate.recheck", Value::Boolean(on)));
            }
            if let Some(file) = &decisions {
                edits.push(("owner.decisions", text(file)));
            }
            if let Some(keep) = metrics {
                let mut table = Table::new();
                if let Some(keep) = keep {
                    table.insert("keep".to_owned(), Value::Boolean(keep));
                }
                edits.push(("metrics", Value::Table(table)));
            }
            let setup = crate::pure::testing::ranges_with(&edits);
            prop_assert_eq!(setup.gate.recheck, recheck.unwrap_or(true));
            prop_assert_eq!(
                setup.owner.decisions.as_ref().map(ToString::to_string),
                decisions
            );
            prop_assert_eq!(setup.metrics.keep, metrics.flatten().unwrap_or(true));
        }

        #[test]
        fn a_valid_setup_survives_being_written_as_toml_and_parsed(setup in arb_setup()) {
            let written = toml::to_string(&setup).unwrap();
            let table = toml_table(written.as_bytes()).unwrap();
            prop_assert_eq!(parse_setup(&table), Ok(setup));
        }

        #[test]
        fn the_addons_parse_iff_each_is_known_and_none_repeats(
            names in proptest::collection::vec(
                prop_oneof![
                    Just("functional".to_owned()),
                    Just("property-tests".to_owned()),
                    "[a-z-]{1,8}",
                    (
                        prop_oneof![Just("functional"), Just("property-tests")],
                        any::<proptest::sample::Index>(),
                    )
                        .prop_map(|(name, pick)| {
                            let letters = name.chars().filter(char::is_ascii_lowercase).count();
                            let at = name
                                .char_indices()
                                .filter(|(_, letter)| letter.is_ascii_lowercase())
                                .map(|(index, _)| index)
                                .nth(pick.index(letters));
                            name.char_indices()
                                .map(|(index, letter)| {
                                    if Some(index) == at {
                                        letter.to_ascii_uppercase()
                                    } else {
                                        letter
                                    }
                                })
                                .collect::<String>()
                        }),
                    prop_oneof![Just("functional.md"), Just("property-tests.md")]
                        .prop_map(str::to_owned),
                ],
                0..5,
            ),
        ) {
            let known = ["functional", "property-tests"];
            let expected: Vec<String> = names
                .iter()
                .enumerate()
                .filter_map(|(index, name)| {
                    let earlier = names.iter().take(index).any(|other| other == name);
                    if !known.contains(&name.as_str()) {
                        Some(format!(
                            ".packs.addons[{index}]: must be an add-on of this binary: functional, property-tests"
                        ))
                    } else if earlier {
                        Some(format!(".packs.addons[{index}]: must not repeat an earlier add-on"))
                    } else {
                        None
                    }
                })
                .collect();
            let mut value = fixture();
            put(
                &mut value,
                "/packs/addons",
                Value::Array(names.iter().map(|name| text(name)).collect()),
            );
            prop_assert_eq!(lines_of(&value), expected.clone());
            if expected.is_empty() {
                let setup = value.as_table().map(parse_setup);
                let parsed: Vec<&str> = setup
                    .iter()
                    .filter_map(|result| result.as_ref().ok())
                    .flat_map(|setup| setup.packs.addons.iter().map(|addon| addon.name()))
                    .collect();
                prop_assert_eq!(parsed, names.iter().map(String::as_str).collect::<Vec<_>>());
            }
        }
    }
}
