// What an agent run cost, read from the transcript Claude Code keeps of it: the model that ran,
// the tokens, the turns, the minutes and the dollars. Nothing here reads a file or the clock: the
// transcript, the prices and the time come in as text.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use toml::{Table, Value as Toml};

use crate::pure::agent_ledger::seconds;
use crate::pure::goal::GoalName;
use crate::pure::init::embedded;
use crate::pure::roadmap::SliceName;
use crate::pure::setup::toml_table;

pub(crate) const PRICES_KEY: &str = "packs/model/claude/prices.toml";

// A gap between two lines of a transcript longer than this is the owner away, not work.
const IDLE_MILLIS: u64 = 30 * 60 * 1000;
const MILLIS_PER_MINUTE: f64 = 60_000.0;
const TWO_POW_32: f64 = 4_294_967_296.0;
const PER_MILLION: f64 = 1_000_000.0;
const PER_THOUSAND: f64 = 1_000.0;
const STANDARD_SPEED: &str = "standard";
const STANDARD_TIER: &str = "standard";
const STANDARD_GEO: &str = "global";

// The full model id of a transcript (`claude-sonnet-5-5`); anything else is no model.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub(crate) struct ModelId(String);

impl ModelId {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let fits = (1..=64).contains(&text.len())
            && text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
        fits.then(|| Self(text.to_owned()))
    }
}

impl TryFrom<String> for ModelId {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        Self::parse(&text).ok_or_else(|| format!("{text:?} is not a model id"))
    }
}

impl From<ModelId> for String {
    fn from(id: ModelId) -> Self {
        id.0
    }
}

impl fmt::Display for ModelId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

// A token count as a float: exact up to 2^53, built from the two 32-bit halves.
pub(crate) fn count_to_f64(n: u64) -> f64 {
    let high = u32::try_from(n >> 32).unwrap_or(u32::MAX);
    let low = u32::try_from(n & u64::from(u32::MAX)).unwrap_or(u32::MAX);
    f64::from(high).mul_add(TWO_POW_32, f64::from(low))
}

fn round_to(value: f64, scale: f64) -> f64 {
    (value * scale).round() / scale
}

fn round_minutes(value: f64) -> f64 {
    round_to(value, 10_000.0)
}

fn round_dollars(value: f64) -> f64 {
    round_to(value, PER_MILLION)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Price {
    input: f64,
    output: f64,
    cache_write_5m: f64,
    cache_write_1h: f64,
    cache_read: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ModelPrice {
    base: Price,
    // Above this many prompt tokens a message is priced from the second price.
    above: Option<(u64, Price)>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Prices {
    models: BTreeMap<ModelId, ModelPrice>,
    // Dollars per thousand searches.
    search: f64,
}

const PRICE_KEYS: [&str; 5] = [
    "input",
    "output",
    "cache_write_5m",
    "cache_write_1h",
    "cache_read",
];

fn number(value: &Toml) -> Option<f64> {
    match value {
        Toml::Float(found) => Some(*found),
        Toml::Integer(found) => i32::try_from(*found).ok().map(f64::from),
        Toml::String(_)
        | Toml::Boolean(_)
        | Toml::Datetime(_)
        | Toml::Array(_)
        | Toml::Table(_) => None,
    }
    .filter(|found| found.is_finite() && *found >= 0.0)
}

fn table_of<'a>(value: &'a Toml, path: &str) -> Result<&'a Table, String> {
    value
        .as_table()
        .ok_or_else(|| format!("{path} must be a table"))
}

fn only_keys(table: &Table, path: &str, allowed: &[&str]) -> Result<(), String> {
    match table.keys().find(|key| !allowed.contains(&key.as_str())) {
        Some(key) => Err(format!("{path} has an unknown key {key}")),
        None => Ok(()),
    }
}

fn price_of(table: &Table, path: &str, extra: &[&str]) -> Result<Price, String> {
    let allowed: Vec<&str> = PRICE_KEYS.iter().chain(extra).copied().collect();
    only_keys(table, path, &allowed)?;
    let read = |key: &str| {
        table
            .get(key)
            .and_then(number)
            .ok_or_else(|| format!("{path}.{key} must be a number that is not below 0"))
    };
    Ok(Price {
        input: read("input")?,
        output: read("output")?,
        cache_write_5m: read("cache_write_5m")?,
        cache_write_1h: read("cache_write_1h")?,
        cache_read: read("cache_read")?,
    })
}

fn model_price(table: &Table, path: &str) -> Result<ModelPrice, String> {
    let base = price_of(table, path, &["above_tokens", "above"])?;
    let above = match (table.get("above_tokens"), table.get("above")) {
        (None, None) => None,
        (Some(limit), Some(above)) => {
            let limit = limit
                .as_integer()
                .and_then(|found| u64::try_from(found).ok())
                .ok_or_else(|| format!("{path}.above_tokens must be a whole number"))?;
            let above_path = format!("{path}.above");
            Some((
                limit,
                price_of(table_of(above, &above_path)?, &above_path, &[])?,
            ))
        }
        (Some(_), None) | (None, Some(_)) => {
            return Err(format!("{path} needs above_tokens and above together"));
        }
    };
    Ok(ModelPrice { base, above })
}

pub(crate) fn parse_prices(text: &str) -> Result<Prices, String> {
    let table = toml_table(text.as_bytes())?;
    only_keys(&table, "the prices", &["server_tools", "models"])?;
    let tools = table
        .get("server_tools")
        .ok_or("the prices have no server_tools table")?;
    let tools = table_of(tools, "server_tools")?;
    only_keys(tools, "server_tools", &["web_search"])?;
    let search = tools
        .get("web_search")
        .and_then(number)
        .ok_or("server_tools.web_search must be a number that is not below 0")?;
    let models = table
        .get("models")
        .ok_or("the prices have no models table")?;
    let mut found = BTreeMap::new();
    for (name, value) in table_of(models, "models")? {
        let id = ModelId::parse(name).ok_or_else(|| format!("{name:?} is not a model id"))?;
        let path = format!("models.{name}");
        found.insert(id, model_price(table_of(value, &path)?, &path)?);
    }
    Ok(Prices {
        models: found,
        search,
    })
}

// The prices that ship with the tool.
pub(crate) fn embedded_prices() -> Result<Prices, String> {
    let text = embedded(PRICES_KEY).ok_or("the prices are not in this build")?;
    parse_prices(text)
}

// Milliseconds since 1970 of a transcript time, `2026-11-29T10:00:30.500Z`; the fraction is
// optional and only its first three digits count.
pub(crate) fn transcript_millis(text: &str) -> Option<i64> {
    let (whole, fraction) = match text.strip_suffix('Z')?.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (text.strip_suffix('Z')?, None),
    };
    let millis = match fraction {
        None => 0,
        Some(digits) => {
            if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            let first: String = digits.chars().take(3).collect();
            format!("{first:0<3}").parse::<i64>().ok()?
        }
    };
    let at = seconds(&format!("{whole}Z"))?;
    Some(at * 1000 + millis)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Tokens {
    pub(crate) input: u64,
    pub(crate) output: u64,
    pub(crate) cache_write_5m: u64,
    pub(crate) cache_write_1h: u64,
    pub(crate) cache_read: u64,
    pub(crate) searches: u64,
}

impl Tokens {
    // The five kinds of tokens; a search is not a token.
    pub(crate) fn total(&self) -> u64 {
        [
            self.input,
            self.output,
            self.cache_write_5m,
            self.cache_write_1h,
            self.cache_read,
        ]
        .into_iter()
        .fold(0, u64::saturating_add)
    }

    fn prompt(&self) -> u64 {
        [
            self.input,
            self.cache_write_5m,
            self.cache_write_1h,
            self.cache_read,
        ]
        .into_iter()
        .fold(0, u64::saturating_add)
    }

    fn plus(self, other: Self) -> Self {
        Self {
            input: self.input.saturating_add(other.input),
            output: self.output.saturating_add(other.output),
            cache_write_5m: self.cache_write_5m.saturating_add(other.cache_write_5m),
            cache_write_1h: self.cache_write_1h.saturating_add(other.cache_write_1h),
            cache_read: self.cache_read.saturating_add(other.cache_read),
            searches: self.searches.saturating_add(other.searches),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Cost {
    Priced(f64),
    // The entry that says why: an id with no price, or a price that is not the standard one.
    Unpriced(String),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Turn {
    pub(crate) model: ModelId,
    pub(crate) tokens: Tokens,
    pub(crate) cost: Cost,
    pub(crate) minutes: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Usage {
    // One turn per message id, in id order.
    pub(crate) turns: Vec<Turn>,
    // Lines that could not be read; their tokens are missing from the sums.
    pub(crate) unread: u64,
    // Lines that are not blank, read or not.
    pub(crate) lines: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    // A role agent's own file: every line is its own but a copy a continued session marks.
    Agent,
}

impl Scope {
    fn skips(self, session: &str, head: &Head) -> bool {
        match self {
            Self::Agent => head
                .request_session
                .as_deref()
                .is_some_and(|other| other != session),
        }
    }
}

// Only the fields of a line the fold reads; a field of another type is no field.
fn lenient<'de, D: Deserializer<'de>>(de: D) -> Result<Option<String>, D::Error> {
    Ok(match Value::deserialize(de)? {
        Value::String(text) => Some(text),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::Array(_) | Value::Object(_) => {
            None
        }
    })
}

#[derive(Deserialize)]
struct Head {
    #[serde(rename = "type", default, deserialize_with = "lenient")]
    kind: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    timestamp: Option<String>,
    #[serde(rename = "requestSessionId", default, deserialize_with = "lenient")]
    request_session: Option<String>,
}

#[derive(Deserialize)]
struct Assistant {
    message: Option<Message>,
}

#[derive(Deserialize)]
struct Message {
    id: Option<String>,
    model: Option<String>,
    usage: Option<RawUsage>,
}

#[derive(Deserialize)]
struct RawUsage {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    cache_creation_input_tokens: Option<u64>,
    cache_read_input_tokens: Option<u64>,
    cache_creation: Option<Creation>,
    #[serde(default, deserialize_with = "lenient")]
    speed: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    service_tier: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    inference_geo: Option<String>,
    server_tool_use: Option<ServerTools>,
}

#[derive(Deserialize)]
struct Creation {
    ephemeral_5m_input_tokens: Option<u64>,
    ephemeral_1h_input_tokens: Option<u64>,
}

#[derive(Deserialize)]
struct ServerTools {
    web_search_requests: Option<u64>,
}

enum Read {
    Counted(String, Turn),
    // Claude Code's own messages (a model id that starts with `<`) cost nothing.
    Synthetic,
    Unread,
}

// What is not the standard price of a message: a speed, a tier or a region of another kind.
fn off_standard(usage: &RawUsage) -> Option<String> {
    let odd: Vec<&str> = [
        (usage.speed.as_deref(), STANDARD_SPEED),
        (usage.service_tier.as_deref(), STANDARD_TIER),
        (usage.inference_geo.as_deref(), STANDARD_GEO),
    ]
    .into_iter()
    .filter_map(|(value, standard)| value.filter(|found| *found != standard))
    .collect();
    (!odd.is_empty()).then(|| odd.join(", "))
}

fn dollars_of(price: &ModelPrice, tokens: &Tokens, search: f64) -> f64 {
    let rates = match &price.above {
        Some((limit, above)) if tokens.prompt() > *limit => above,
        Some(_) | None => &price.base,
    };
    let kinds = [
        (tokens.input, rates.input),
        (tokens.output, rates.output),
        (tokens.cache_write_5m, rates.cache_write_5m),
        (tokens.cache_write_1h, rates.cache_write_1h),
        (tokens.cache_read, rates.cache_read),
    ];
    let tokens_cost: f64 = kinds
        .iter()
        .map(|(count, per_million)| count_to_f64(*count) * per_million)
        .sum();
    tokens_cost / PER_MILLION + count_to_f64(tokens.searches) * search / PER_THOUSAND
}

fn read_message(line: &str, prices: &Prices) -> Read {
    let Ok(Assistant {
        message: Some(Message { id, model, usage }),
    }) = serde_json::from_str(line)
    else {
        return Read::Unread;
    };
    if model.as_deref().is_some_and(|text| text.starts_with('<')) {
        return Read::Synthetic;
    }
    let (Some(id), Some(model), Some(usage)) =
        (id, model.as_deref().and_then(ModelId::parse), usage)
    else {
        return Read::Unread;
    };
    let (Some(input), Some(output)) = (usage.input_tokens, usage.output_tokens) else {
        return Read::Unread;
    };
    let one_hour = usage
        .cache_creation
        .as_ref()
        .and_then(|creation| creation.ephemeral_1h_input_tokens)
        .unwrap_or(0);
    let five_minutes = usage
        .cache_creation
        .as_ref()
        .and_then(|creation| creation.ephemeral_5m_input_tokens)
        .unwrap_or_else(|| {
            usage
                .cache_creation_input_tokens
                .unwrap_or(0)
                .saturating_sub(one_hour)
        });
    let tokens = Tokens {
        input,
        output,
        cache_write_5m: five_minutes,
        cache_write_1h: one_hour,
        cache_read: usage.cache_read_input_tokens.unwrap_or(0),
        searches: usage
            .server_tool_use
            .as_ref()
            .and_then(|tools| tools.web_search_requests)
            .unwrap_or(0),
    };
    let cost = match (off_standard(&usage), prices.models.get(&model)) {
        (Some(odd), _) => Cost::Unpriced(format!("{model} ({odd})")),
        (None, None) => Cost::Unpriced(model.to_string()),
        (None, Some(price)) => Cost::Priced(dollars_of(price, &tokens, prices.search)),
    };
    Read::Counted(
        id,
        Turn {
            model,
            tokens,
            cost,
            minutes: 0.0,
        },
    )
}

// Each gap between two lines, in time order, is credited to the turn whose line ends it, or to
// the next turn when that line is no turn's; a gap after the last turn goes to the last turn. A
// gap above the idle limit is nobody's work.
fn credit_minutes(mut times: Vec<(i64, Option<String>)>) -> BTreeMap<String, f64> {
    times.sort_by_key(|(at, _id)| *at);
    let mut millis: BTreeMap<String, u64> = BTreeMap::new();
    let mut waiting = 0_u64;
    let mut last: Option<&String> = None;
    let mut before: Option<i64> = None;
    for (at, id) in &times {
        let gap = before
            .and_then(|earlier| u64::try_from(at - earlier).ok())
            .filter(|gap| *gap <= IDLE_MILLIS)
            .unwrap_or(0);
        before = Some(*at);
        if let Some(id) = id {
            *millis.entry(id.clone()).or_default() += waiting + gap;
            waiting = 0;
            last = Some(id);
        } else {
            waiting += gap;
        }
    }
    if let Some(id) = last {
        *millis.entry(id.clone()).or_default() += waiting;
    }
    millis
        .into_iter()
        .map(|(id, millis)| (id, count_to_f64(millis) / MILLIS_PER_MINUTE))
        .collect()
}

// The usage of the lines of one transcript, each message once: a message is written as one line
// per content block, so a message id counts one turn, and when copies differ the last one wins.
pub(crate) fn usage<'a>(
    session: &str,
    scope: Scope,
    lines: impl Iterator<Item = &'a str>,
    prices: &Prices,
) -> Usage {
    let mut turns: BTreeMap<String, Turn> = BTreeMap::new();
    let mut times: Vec<(i64, Option<String>)> = Vec::new();
    let (mut unread, mut seen) = (0_u64, 0_u64);
    for line in lines.filter(|line| !line.trim().is_empty()) {
        seen += 1;
        let Ok(head) = serde_json::from_str::<Head>(line) else {
            unread += 1;
            continue;
        };
        if scope.skips(session, &head) {
            continue;
        }
        let at = head.timestamp.as_deref().and_then(transcript_millis);
        let mut own_id = None;
        if head.kind.as_deref() == Some("assistant") {
            match read_message(line, prices) {
                Read::Counted(id, turn) => {
                    own_id = Some(id.clone());
                    turns.insert(id, turn);
                }
                Read::Synthetic => {}
                Read::Unread => unread += 1,
            }
        }
        if let Some(at) = at {
            times.push((at, own_id));
        }
    }
    let minutes = credit_minutes(times);
    let turns = turns
        .into_iter()
        .map(|(id, turn)| Turn {
            minutes: minutes.get(&id).copied().unwrap_or(0.0),
            ..turn
        })
        .collect();
    Usage {
        turns,
        unread,
        lines: seen,
    }
}

struct ModelSum {
    tokens: Tokens,
    // None when a message of the model has no price.
    dollars: Option<f64>,
}

impl Usage {
    fn model_sums(&self) -> BTreeMap<ModelId, ModelSum> {
        let mut sums: BTreeMap<ModelId, ModelSum> = BTreeMap::new();
        for turn in &self.turns {
            let dollars = match &turn.cost {
                Cost::Priced(found) => Some(*found),
                Cost::Unpriced(_entry) => None,
            };
            let sum = sums.entry(turn.model.clone()).or_insert(ModelSum {
                tokens: Tokens::default(),
                dollars: Some(0.0),
            });
            sum.tokens = sum.tokens.plus(turn.tokens);
            sum.dollars = sum.dollars.zip(dollars).map(|(left, right)| left + right);
        }
        sums
    }

    // The sum of the models' sums; none for a run with no turn, an unread line or a message with
    // no price.
    fn dollars(&self, sums: &BTreeMap<ModelId, ModelSum>) -> Option<f64> {
        if self.turns.is_empty() || self.unread > 0 {
            return None;
        }
        sums.values()
            .try_fold(0.0, |total, sum| sum.dollars.map(|found| total + found))
    }

    fn unpriced(&self) -> BTreeSet<String> {
        self.turns
            .iter()
            .filter_map(|turn| match &turn.cost {
                Cost::Unpriced(entry) => Some(entry.clone()),
                Cost::Priced(_dollars) => None,
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct ModelLine {
    #[serde(flatten)]
    tokens: Tokens,
    dollars: Option<f64>,
}

// What a run, or a slice's part of it, comes to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Amounts {
    pub(crate) tokens: u64,
    pub(crate) turns: f64,
    pub(crate) minutes: f64,
    pub(crate) dollars: Option<f64>,
}

// The whole usage as amounts.
pub(crate) fn whole(usage: &Usage) -> Amounts {
    let sums = usage.model_sums();
    Amounts {
        tokens: usage
            .turns
            .iter()
            .fold(0, |total, turn| total.saturating_add(turn.tokens.total())),
        turns: count_to_f64(u64::try_from(usage.turns.len()).unwrap_or(u64::MAX)),
        minutes: round_minutes(usage.turns.iter().map(|turn| turn.minutes).sum()),
        dollars: usage.dollars(&sums).map(round_dollars),
    }
}

pub(crate) struct Who {
    pub(crate) session: String,
    pub(crate) agent: Option<String>,
    pub(crate) role: String,
    pub(crate) label: Option<String>,
    pub(crate) goal: GoalName,
    pub(crate) slice: Option<SliceName>,
}

// One line of `goals/<goal>/runs.jsonl`; the keys are in this order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct RunLine {
    pub(crate) kind: String,
    pub(crate) version: u32,
    pub(crate) session: String,
    pub(crate) agent: Option<String>,
    pub(crate) role: String,
    pub(crate) label: Option<String>,
    pub(crate) goal: String,
    pub(crate) slice: Option<String>,
    pub(crate) models: BTreeMap<ModelId, ModelLine>,
    pub(crate) tokens: u64,
    pub(crate) turns: u64,
    pub(crate) minutes: f64,
    pub(crate) dollars: Option<f64>,
    pub(crate) unpriced: Vec<String>,
    pub(crate) unread: u64,
    pub(crate) take: Option<Amounts>,
    pub(crate) shares: BTreeMap<String, Amounts>,
    pub(crate) time: String,
    pub(crate) tool: String,
}

const RUN_KIND: &str = "run";
const RUN_VERSION: u32 = 1;

pub(crate) fn run_line(
    usage: &Usage,
    who: Who,
    take: Option<Amounts>,
    shares: BTreeMap<SliceName, Amounts>,
    time: &str,
    tool: &str,
) -> RunLine {
    let sums = usage.model_sums();
    let all = whole(usage);
    RunLine {
        kind: RUN_KIND.to_owned(),
        version: RUN_VERSION,
        session: who.session,
        agent: who.agent,
        role: who.role,
        label: who.label,
        goal: who.goal.to_string(),
        slice: who.slice.map(|slice| slice.to_string()),
        models: sums
            .iter()
            .map(|(id, sum)| {
                (
                    id.clone(),
                    ModelLine {
                        tokens: sum.tokens,
                        dollars: sum.dollars.map(round_dollars),
                    },
                )
            })
            .collect(),
        tokens: all.tokens,
        turns: u64::try_from(usage.turns.len()).unwrap_or(u64::MAX),
        minutes: all.minutes,
        dollars: all.dollars,
        unpriced: usage.unpriced().into_iter().collect(),
        unread: usage.unread,
        take,
        shares: shares
            .into_iter()
            .map(|(slice, amounts)| (slice.to_string(), amounts))
            .collect(),
        time: time.to_owned(),
        tool: tool.to_owned(),
    }
}

pub(crate) fn run_text(line: &RunLine) -> Result<String, String> {
    let mut text = serde_json::to_string(line).map_err(|why| why.to_string())?;
    text.push('\n');
    Ok(text)
}

// A line of another kind, version or form is not a run line.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the sums read the run lines in the next step")
)]
pub(crate) fn read_run(line: &str) -> Option<RunLine> {
    serde_json::from_str::<RunLine>(line)
        .ok()
        .filter(|found| found.kind == RUN_KIND && found.version == RUN_VERSION)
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

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;
    use crate::pure::agent_ledger::utc_text;

    fn prices() -> Prices {
        embedded_prices().expect("the embedded prices are valid")
    }

    fn close(left: f64, right: f64) -> bool {
        (left - right).abs() <= 1e-9 * left.abs().max(right.abs()).max(1.0)
    }

    fn stamp(millis: i64) -> String {
        let whole = utc_text(millis.div_euclid(1000));
        let clock = whole.strip_suffix('Z').expect("a UTC time");
        format!("{clock}.{:03}Z", millis.rem_euclid(1000))
    }

    struct Message {
        id: String,
        model: String,
        input: u32,
        output: u32,
        cache_5m: u32,
        cache_1h: u32,
        read: u32,
        searches: u32,
        off: Option<(&'static str, &'static str)>,
        time: i64,
        marked: bool,
    }

    fn message(id: &str, model: &str, input: u32, output: u32) -> Message {
        Message {
            id: id.to_owned(),
            model: model.to_owned(),
            input,
            output,
            cache_5m: 0,
            cache_1h: 0,
            read: 0,
            searches: 0,
            off: None,
            time: 1_000_000,
            marked: false,
        }
    }

    fn line_of(message: &Message) -> String {
        let mut usage = json!({
            "input_tokens": message.input,
            "output_tokens": message.output,
            "cache_creation_input_tokens": u64::from(message.cache_5m) + u64::from(message.cache_1h),
            "cache_read_input_tokens": message.read,
            "cache_creation": {
                "ephemeral_5m_input_tokens": message.cache_5m,
                "ephemeral_1h_input_tokens": message.cache_1h,
            },
            "server_tool_use": {"web_search_requests": message.searches},
        });
        if let Some((key, value)) = message.off {
            usage[key] = json!(value);
        }
        let mut line = json!({
            "type": "assistant",
            "timestamp": stamp(message.time),
            "message": {"id": message.id, "model": message.model, "usage": usage},
        });
        if message.marked {
            line["requestSessionId"] = json!("old");
        }
        line.to_string()
    }

    fn user_line(time: i64) -> String {
        json!({"type": "user", "timestamp": stamp(time)}).to_string()
    }

    fn fold(lines: &[String]) -> Usage {
        usage(
            "s1",
            Scope::Agent,
            lines.iter().map(String::as_str),
            &prices(),
        )
    }

    fn tokens_of(usage: &Usage, model: &str) -> u64 {
        usage
            .turns
            .iter()
            .filter(|turn| turn.model.to_string() == model)
            .map(|turn| turn.tokens.input + turn.tokens.output)
            .sum()
    }

    #[test]
    fn the_embedded_prices_name_the_current_models() {
        let found = prices();
        for id in [
            "claude-fable-5-2",
            "claude-opus-5-5",
            "claude-sonnet-5-5",
            "claude-haiku-5-5",
        ] {
            assert!(
                found
                    .models
                    .contains_key(&ModelId::parse(id).expect("a model id")),
                "{id}"
            );
        }
        assert!(close(found.search, 10.0));
        let five =
            "input = 1\noutput = 1\ncache_write_5m = 1\ncache_write_1h = 1\ncache_read = 1\n";
        assert!(
            parse_prices(&format!(
                "[server_tools]\nweb_search = 1\n[models.\"x\"]\n{five}"
            ))
            .is_ok()
        );
        let extra = parse_prices(&format!(
            "[server_tools]\nweb_search = 1\n[models.\"x\"]\n{five}extra = 1\n"
        ));
        assert!(extra.expect_err("an extra key").contains("extra"));
        let half = parse_prices(&format!(
            "[server_tools]\nweb_search = 1\n[models.\"x\"]\n{five}above_tokens = 5\n"
        ));
        assert!(half.is_err());
        let negative = parse_prices(&format!(
            "[server_tools]\nweb_search = 1\n[models.\"x\"]\n{}",
            five.replace("cache_read = 1", "cache_read = -1")
        ));
        assert!(negative.is_err());
    }

    fn copy() -> impl Strategy<Value = (u8, bool, u32, u32, bool)> {
        (
            0_u8..6,
            any::<bool>(),
            0_u32..1_000_000,
            0_u32..1_000_000,
            any::<bool>(),
        )
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_message_split_over_lines_counts_once(
            copies in proptest::collection::vec(copy(), 1..16).prop_shuffle(),
        ) {
            let models = ["claude-sonnet-5-5", "claude-opus-5-5"];
            let mut lines = Vec::new();
            let mut wanted: BTreeMap<u8, (&str, u32, u32)> = BTreeMap::new();
            for (id, other_model, input, output, marked) in &copies {
                let model = models[usize::from(*other_model)];
                let mut next = message(&format!("m{id}"), model, *input, *output);
                next.marked = *marked;
                lines.push(line_of(&next));
                lines.push(user_line(next.time));
                if !*marked {
                    wanted.insert(*id, (model, *input, *output));
                }
            }
            let got = fold(&lines);
            prop_assert_eq!(got.turns.len(), wanted.len());
            prop_assert_eq!(got.unread, 0);
            for model in models {
                let sum: u64 = wanted
                    .values()
                    .filter(|(found, _input, _output)| *found == model)
                    .map(|(_found, input, output)| u64::from(*input) + u64::from(*output))
                    .sum();
                prop_assert_eq!(tokens_of(&got, model), sum);
            }
        }
    }

    #[test]
    fn a_message_written_three_times_and_a_copy_of_an_old_session() {
        let first = message("m1", "claude-sonnet-5-5", 5, 7);
        let mut lines = vec![
            line_of(&first),
            user_line(1),
            line_of(&first),
            line_of(&first),
        ];
        lines.push(line_of(&message("m2", "claude-sonnet-5-5", 1, 0)));
        let mut old = message("m3", "claude-sonnet-5-5", 100, 100);
        old.marked = true;
        lines.push(line_of(&old));
        let got = fold(&lines);
        assert_eq!(got.turns.len(), 2);
        assert_eq!(
            got.turns.iter().map(|turn| turn.tokens.input).sum::<u64>(),
            6
        );
        assert_eq!(
            got.turns.iter().map(|turn| turn.tokens.output).sum::<u64>(),
            7
        );
    }

    fn rates() -> impl Strategy<Value = Price> {
        proptest::array::uniform5(0_u32..10_000).prop_map(|k| Price {
            input: f64::from(k[0]) / 100.0,
            output: f64::from(k[1]) / 100.0,
            cache_write_5m: f64::from(k[2]) / 100.0,
            cache_write_1h: f64::from(k[3]) / 100.0,
            cache_read: f64::from(k[4]) / 100.0,
        })
    }

    // A message of one known id; the kind says whether it has a price.
    fn kind_of(kind: u8, mut next: Message) -> (Message, Option<String>) {
        match kind {
            0 => (next, None),
            1 => {
                next.model = "claude-zz-9".to_owned();
                (next, Some("claude-zz-9".to_owned()))
            }
            2 => {
                next.off = Some(("speed", "fast"));
                (next, Some("claude-a (fast)".to_owned()))
            }
            3 => {
                next.off = Some(("service_tier", "priority"));
                (next, Some("claude-a (priority)".to_owned()))
            }
            _ => {
                next.off = Some(("inference_geo", "us"));
                (next, Some("claude-a (us)".to_owned()))
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn dollars_are_tokens_times_prices_and_an_unknown_model_has_none(
            base in rates(),
            above in proptest::option::of((0_u64..2_000_000, rates())),
            search in 0_u32..5_000,
            sent in proptest::collection::vec(
                (proptest::array::uniform5(0_u32..1_000_000), 0_u32..5, 0_u8..5),
                1..8,
            ),
        ) {
            let search = f64::from(search) / 100.0;
            let id = ModelId::parse("claude-a").expect("a model id");
            let table = Prices {
                models: BTreeMap::from([(
                    id,
                    ModelPrice { base, above },
                )]),
                search,
            };
            let mut lines = Vec::new();
            let mut wanted_entries = BTreeSet::new();
            let mut wanted_dollars = Vec::new();
            for (at, (kinds, searches, kind)) in sent.iter().enumerate() {
                let mut next = message(&format!("m{at}"), "claude-a", kinds[0], kinds[1]);
                (next.cache_5m, next.cache_1h, next.read, next.searches) =
                    (kinds[2], kinds[3], kinds[4], *searches);
                let (next, entry) = kind_of(*kind, next);
                let prompt = u64::from(next.input)
                    + u64::from(next.cache_5m)
                    + u64::from(next.cache_1h)
                    + u64::from(next.read);
                let used = match above {
                    Some((limit, higher)) if prompt > limit => higher,
                    Some(_) | None => base,
                };
                let tokens = f64::from(next.input) * used.input
                    + f64::from(next.output) * used.output
                    + f64::from(next.cache_5m) * used.cache_write_5m
                    + f64::from(next.cache_1h) * used.cache_write_1h
                    + f64::from(next.read) * used.cache_read;
                wanted_dollars.push(match &entry {
                    None => Some(tokens / 1e6 + f64::from(next.searches) * search / 1000.0),
                    Some(_) => None,
                });
                wanted_entries.extend(entry);
                lines.push(line_of(&next));
            }
            let got = usage("s1", Scope::Agent, lines.iter().map(String::as_str), &table);
            prop_assert_eq!(got.turns.len(), sent.len());
            prop_assert_eq!(got.unpriced(), wanted_entries);
            for (turn, wanted) in got.turns.iter().zip(&wanted_dollars) {
                match (&turn.cost, wanted) {
                    (Cost::Priced(found), Some(wanted)) => prop_assert!(close(*found, *wanted)),
                    (Cost::Unpriced(_), None) => {}
                    (Cost::Priced(_) | Cost::Unpriced(_), _) => prop_assert!(false, "{turn:?}"),
                }
            }
            let all = got.model_sums();
            prop_assert_eq!(
                got.dollars(&all).is_some(),
                wanted_dollars.iter().all(Option::is_some)
            );
            let counted: u64 = got.turns.iter().map(|turn| turn.tokens.total()).sum();
            let sent_total: u64 = sent
                .iter()
                .map(|(kinds, _searches, _kind)| kinds.iter().map(|n| u64::from(*n)).sum::<u64>())
                .sum();
            prop_assert_eq!(counted, sent_total);
        }
    }

    #[test]
    fn the_embedded_prices_give_these_dollars() {
        let dollars = |next: &Message| {
            let got = fold(&[line_of(next)]);
            match got.turns.first().map(|turn| turn.cost.clone()) {
                Some(Cost::Priced(found)) => found,
                other => panic!("no price: {other:?}"),
            }
        };
        let mut first = message("m1", "claude-sonnet-5-5", 1000, 2000);
        first.cache_5m = 10_000;
        assert!(close(dollars(&first), 0.047));
        let mut second = message("m2", "claude-sonnet-5-5", 10, 1000);
        second.read = 20_000;
        assert!(close(dollars(&second), 0.01202));
        let long = message("m3", "claude-haiku-5-5", 150_000, 0);
        assert!(close(dollars(&long), 0.075));
        let mut searched = message("m4", "claude-sonnet-5-5", 0, 0);
        searched.searches = 2;
        assert!(close(dollars(&searched), 0.02));
    }

    fn who() -> Who {
        Who {
            session: "s1".to_owned(),
            agent: Some("a1".to_owned()),
            role: "maker".to_owned(),
            label: Some("demo·alpha·maker·sonnet:medium".to_owned()),
            goal: GoalName::parse("demo").expect("a goal name"),
            slice: SliceName::parse("alpha"),
        }
    }

    fn bad_line(kind: u8) -> String {
        let model = |text: &str| {
            json!({"type": "assistant", "message": {"id": "b", "model": text,
                "usage": {"input_tokens": 1, "output_tokens": 1}}})
            .to_string()
        };
        match kind {
            0 => "not json {".to_owned(),
            1 => json!({"type": "assistant", "message": {"id": "b",
                "model": "claude-sonnet-5-5", "usage": {"input_tokens": 1}}})
            .to_string(),
            2 => model(&"m".repeat(65)),
            3 => model("a b"),
            _ => json!({"type": "assistant", "message": {"model": "claude-sonnet-5-5",
                "usage": {"input_tokens": 1, "output_tokens": 1}}})
            .to_string(),
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_line_that_cannot_be_read_is_counted_and_drops_the_dollars(
            good in 1_usize..4,
            bad in proptest::collection::vec((0_u8..5, 0_usize..8), 0..5),
        ) {
            let clean: Vec<String> = (0..good)
                .map(|at| line_of(&message(&format!("m{at}"), "claude-sonnet-5-5", 10, 20)))
                .collect();
            let mut mixed = clean.clone();
            for (kind, at) in &bad {
                mixed.insert(at % (mixed.len() + 1), bad_line(*kind));
            }
            let (plain, got) = (fold(&clean), fold(&mixed));
            prop_assert_eq!(got.unread, u64::try_from(bad.len()).expect("a small count"));
            prop_assert_eq!(&got.turns, &plain.turns);
            let line = run_line(&got, who(), None, BTreeMap::new(), "t", "shipit");
            prop_assert_eq!(line.dollars.is_none(), !bad.is_empty());
            prop_assert_eq!(line.unread, got.unread);
            prop_assert_eq!(line.tokens, plain.turns.iter().map(|turn| turn.tokens.total()).sum::<u64>());
        }
    }

    fn turn_times() -> impl Strategy<Value = Vec<(i64, bool)>> {
        proptest::collection::vec(
            (
                prop_oneof![0_i64..3_000_000, 0_i64..100_000_000],
                any::<bool>(),
            ),
            1..12,
        )
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn minutes_skip_gaps_longer_than_thirty_minutes(
            first in 0_i64..100_000_000,
            rest in turn_times(),
        ) {
            let mut sent = vec![(first, true)];
            sent.extend(rest);
            let lines: Vec<String> = sent
                .iter()
                .enumerate()
                .map(|(at, (time, is_turn))| {
                    if *is_turn {
                        let mut next = message(&format!("m{at:02}"), "claude-sonnet-5-5", 1, 1);
                        next.time = *time;
                        line_of(&next)
                    } else {
                        user_line(*time)
                    }
                })
                .collect();
            let mut times: Vec<i64> = sent.iter().map(|(time, _is_turn)| *time).collect();
            times.sort_unstable();
            let wanted: i64 = times
                .windows(2)
                .map(|pair| pair[1] - pair[0])
                .filter(|gap| *gap <= 1_800_000)
                .sum();
            let wanted = f64::from(i32::try_from(wanted).expect("a small sum")) / 60_000.0;
            let got = fold(&lines);
            let added: f64 = got.turns.iter().map(|turn| turn.minutes).sum();
            prop_assert!(close(added, wanted), "{added} {wanted}");
            prop_assert!((whole(&got).minutes - wanted).abs() <= 6e-5);
        }
    }

    #[test]
    fn minutes_of_a_split_message_and_a_user_line_between() {
        let start = seconds("2026-11-29T10:00:00Z").expect("a time") * 1000;
        let mut one = message("m1", "claude-sonnet-5-5", 1, 1);
        one.time = start;
        let mut again = message("m1", "claude-sonnet-5-5", 1, 1);
        again.time = start + 400;
        let mut two = message("m2", "claude-sonnet-5-5", 1, 1);
        two.time = start + 60_000;
        let mut lines = vec![
            line_of(&one),
            line_of(&again),
            user_line(start + 30_500),
            line_of(&two),
        ];
        for extra in [None, Some(start + 3_600_000)] {
            lines.extend(extra.map(user_line));
            let got = fold(&lines);
            let minutes: Vec<f64> = got.turns.iter().map(|turn| turn.minutes).collect();
            assert!(close(minutes[0], 0.4 / 60.0), "{minutes:?}");
            assert!(close(minutes[1], 59.6 / 60.0), "{minutes:?}");
            assert!(close(whole(&got).minutes, 1.0));
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn transcript_times_read_with_or_without_a_fraction(
            at in 0_i64..=253_402_300_799,
            fraction in 0_i64..1000,
            more in "[0-9]{0,6}",
        ) {
            let text = utc_text(at);
            prop_assert_eq!(transcript_millis(&text), Some(at * 1000));
            let clock = text.strip_suffix('Z').expect("a UTC time");
            prop_assert_eq!(
                transcript_millis(&format!("{clock}.{fraction:03}Z")),
                Some(at * 1000 + fraction)
            );
            prop_assert_eq!(
                transcript_millis(&format!("{clock}.{fraction:03}{more}Z")),
                Some(at * 1000 + fraction)
            );
        }
    }

    #[test]
    fn transcript_times_of_one_digit_or_a_date_that_does_not_exist() {
        let start = seconds("2026-11-29T10:00:30Z").expect("a time") * 1000;
        assert_eq!(
            transcript_millis("2026-11-29T10:00:30.500Z"),
            Some(start + 500)
        );
        assert_eq!(
            transcript_millis("2026-11-29T10:00:30.4Z"),
            Some(start + 400)
        );
        assert_eq!(transcript_millis("2026-02-30T00:00:00.5Z"), None);
        assert_eq!(transcript_millis("2026-11-29T10:00:30.Z"), None);
        assert_eq!(transcript_millis("2026-11-29T10:00:30.5"), None);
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

    fn some_turn() -> impl Strategy<Value = Turn> {
        (
            0_usize..3,
            proptest::array::uniform6(0_u32..1_000_000),
            proptest::option::of(0_u32..100_000_000),
            0_u32..10_000_000,
        )
            .prop_map(|(model, kinds, cost, minutes)| Turn {
                model: ModelId::parse(["claude-a", "claude-b", "claude-zz-9"][model])
                    .expect("a model id"),
                tokens: Tokens {
                    input: u64::from(kinds[0]),
                    output: u64::from(kinds[1]),
                    cache_write_5m: u64::from(kinds[2]),
                    cache_write_1h: u64::from(kinds[3]),
                    cache_read: u64::from(kinds[4]),
                    searches: u64::from(kinds[5] % 4),
                },
                cost: cost.map_or_else(
                    || Cost::Unpriced("claude-zz-9".to_owned()),
                    |k| Cost::Priced(f64::from(k) / 1e6),
                ),
                minutes: f64::from(minutes) / 1e3,
            })
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn run_lines_round_trip(
            turns in proptest::collection::vec(some_turn(), 0..6),
            unread in 0_u64..3,
            shared in any::<bool>(),
            share_dollars in proptest::option::of(0_u32..100_000_000),
        ) {
            let used = Usage { turns, unread, lines: 1 };
            let take = shared.then(|| whole(&used));
            let shares = if shared {
                BTreeMap::from([(
                    SliceName::parse("alpha").expect("a slice name"),
                    Amounts {
                        tokens: 5,
                        turns: 1.5,
                        minutes: 0.25,
                        dollars: share_dollars.map(|k| f64::from(k) / 1e6),
                    },
                )])
            } else {
                BTreeMap::new()
            };
            let line = run_line(&used, who(), take, shares, "2026-11-29T10:02:00Z", "shipit 0.1.0");
            let text = run_text(&line).expect("serializes");
            prop_assert!(text.ends_with('\n'));
            prop_assert_eq!(text.lines().count(), 1);
            prop_assert_eq!(read_run(text.trim_end()), Some(line));
            let other = text.replacen("\"kind\":\"run\"", "\"kind\":\"sum\"", 1);
            prop_assert_eq!(read_run(other.trim_end()), None);
        }
    }

    #[test]
    fn the_line_of_a_role_agent_reads_back() {
        let text = r#"{"kind":"run","version":1,"session":"s1","agent":"a1","role":"maker","label":"demo·alpha·maker·sonnet:medium","goal":"demo","slice":"alpha","models":{"claude-sonnet-5-5":{"input":1010,"output":3000,"cache_write_5m":10000,"cache_write_1h":0,"cache_read":20000,"searches":0,"dollars":0.05902}},"tokens":34010,"turns":2,"minutes":1,"dollars":0.05902,"unpriced":[],"unread":0,"take":null,"shares":{},"time":"2026-11-29T10:02:00Z","tool":"shipit 0.1.0"}"#;
        let line = read_run(text).expect("a run line");
        assert_eq!(line.agent.as_deref(), Some("a1"));
        assert_eq!(line.tokens, 34010);
        assert_eq!(line.take, None);
        assert_eq!(line.models.len(), 1);
    }
}
