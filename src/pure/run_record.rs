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
use crate::pure::branch::parse_slice_branch;
use crate::pure::goal::GoalName;
use crate::pure::init::embedded;
use crate::pure::metric::{MetricName, MetricValue};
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

// The full model id of a transcript (`claude-sonnet-5-5`, or a provider's form with `:`, `@` or `/`);
// anything else is no model.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub(crate) struct ModelId(String);

// 1 to 64 letters, digits, `.`, `-`, `_` and the extra characters: no space, line break or escape.
fn short_word(text: &str, extra: &[char]) -> bool {
    (1..=64).contains(&text.len())
        && text.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') || extra.contains(&c)
        })
}

impl ModelId {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        short_word(text, &[':', '@', '/']).then(|| Self(text.to_owned()))
    }
}

// The value of a price field of a transcript (`fast`, `priority`, `us`); anything else is no value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Word(String);

impl Word {
    fn parse(text: &str) -> Option<Self> {
        short_word(text, &[]).then(|| Self(text.to_owned()))
    }
}

// Why a message has no price: its id is not in the prices, or these price fields are not the
// standard ones. Only parsed text goes in, so no other text of a transcript reaches a run line.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Unpriced {
    pub(crate) model: ModelId,
    pub(crate) off: Vec<Word>,
}

impl fmt::Display for Unpriced {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.model)?;
        let words: Vec<&str> = self.off.iter().map(|word| word.0.as_str()).collect();
        if words.is_empty() {
            Ok(())
        } else {
            write!(f, " ({})", words.join(", "))
        }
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
    Unpriced(Unpriced),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Turn {
    pub(crate) model: ModelId,
    pub(crate) tokens: Tokens,
    pub(crate) cost: Cost,
    pub(crate) minutes: f64,
    // The first time a line of the message was written.
    pub(crate) at: Option<i64>,
    // The slice branch the message was written on; any other branch, or none, is no slice's.
    pub(crate) branch: Option<(GoalName, SliceName)>,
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
    // A session's files: an agent that ran across a continuation is linked into both sessions'
    // folders, and each session counts only the lines that carry its own id (or none).
    Session,
}

fn other(id: Option<&str>, session: &str) -> bool {
    id.is_some_and(|found| found != session)
}

impl Scope {
    fn skips(self, session: &str, head: &Head) -> bool {
        match self {
            Self::Agent => false,
            Self::Session => other(head.session_id.as_deref(), session),
        }
    }
}

impl Head {
    // A line copied from the session this one continues.
    fn marked_copy(&self, session: &str) -> bool {
        other(self.request_session.as_deref(), session)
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
    #[serde(rename = "sessionId", default, deserialize_with = "lenient")]
    session_id: Option<String>,
    #[serde(rename = "gitBranch", default, deserialize_with = "lenient")]
    git_branch: Option<String>,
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
    #[serde(default)]
    iterations: Option<Value>,
}

const ITERATION_KEYS: [&str; 4] = [
    "input_tokens",
    "output_tokens",
    "cache_creation_input_tokens",
    "cache_read_input_tokens",
];

// Whether an iteration of the message holds a token count.
fn counted_in_iterations(iterations: Option<&Value>) -> bool {
    iterations.and_then(Value::as_array).is_some_and(|all| {
        all.iter().any(|each| {
            ITERATION_KEYS
                .iter()
                .any(|key| each.get(key).and_then(Value::as_u64).is_some_and(|n| n > 0))
        })
    })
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
    Counted(String, Box<Turn>),
    // Claude Code's own messages (a model id that starts with `<`) cost nothing.
    Synthetic,
    Unread,
}

// What is not the standard price of a message: a speed, a tier or a region of another kind. None
// when a value is not a short word: the line is then not read.
fn off_standard(usage: &RawUsage) -> Option<Vec<Word>> {
    [
        (usage.speed.as_deref(), STANDARD_SPEED),
        (usage.service_tier.as_deref(), STANDARD_TIER),
        (usage.inference_geo.as_deref(), STANDARD_GEO),
    ]
    .into_iter()
    .filter_map(|(value, standard)| value.filter(|found| *found != standard))
    .map(Word::parse)
    .collect()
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
    // Without the cache counts the cache reads, most of the tokens, would be lost unsaid.
    let (Some(input), Some(output), Some(written), Some(read)) = (
        usage.input_tokens,
        usage.output_tokens,
        usage.cache_creation_input_tokens,
        usage.cache_read_input_tokens,
    ) else {
        return Read::Unread;
    };
    let part = |pick: fn(&Creation) -> Option<u64>| {
        usage.cache_creation.as_ref().and_then(pick).unwrap_or(0)
    };
    let one_hour = part(|creation| creation.ephemeral_1h_input_tokens);
    let five_minutes = part(|creation| creation.ephemeral_5m_input_tokens);
    // A total above its two parts counts whole; the rest takes the 5-minute price, the lower one.
    let rest = written.saturating_sub(five_minutes.saturating_add(one_hour));
    let tokens = Tokens {
        input,
        output,
        cache_write_5m: five_minutes.saturating_add(rest),
        cache_write_1h: one_hour,
        cache_read: read,
        searches: usage
            .server_tool_use
            .as_ref()
            .and_then(|tools| tools.web_search_requests)
            .unwrap_or(0),
    };
    // A message whose counts are only in its iterations would count as nothing.
    if tokens.total() == 0 && counted_in_iterations(usage.iterations.as_ref()) {
        return Read::Unread;
    }
    let Some(off) = off_standard(&usage) else {
        return Read::Unread;
    };
    let cost = match prices.models.get(&model) {
        Some(price) if off.is_empty() => Cost::Priced(dollars_of(price, &tokens, prices.search)),
        Some(_) | None => Cost::Unpriced(Unpriced {
            model: model.clone(),
            off,
        }),
    };
    Read::Counted(
        id,
        Box::new(Turn {
            model,
            tokens,
            cost,
            minutes: 0.0,
            at: None,
            branch: None,
        }),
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
pub(crate) fn usage(session: &str, scope: Scope, transcript: &[u8], prices: &Prices) -> Usage {
    let mut fold = Fold::new(session, scope, prices);
    fold.feed(transcript);
    fold.finish()
}

// The same fold over several files, one text at a time, so that a session's files need not all
// be in memory together.
pub(crate) struct Fold<'p> {
    session: &'p str,
    scope: Scope,
    prices: &'p Prices,
    turns: BTreeMap<String, Turn>,
    times: Vec<(i64, Option<String>)>,
    unread: u64,
    seen: u64,
}

impl<'p> Fold<'p> {
    pub(crate) const fn new(session: &'p str, scope: Scope, prices: &'p Prices) -> Self {
        Self {
            session,
            scope,
            prices,
            turns: BTreeMap::new(),
            times: Vec::new(),
            unread: 0,
            seen: 0,
        }
    }

    // One file. A continued session's file starts with copies of the old session, and only the
    // assistant copies are marked: every line up to the last marked copy is a copy, and its time
    // counts no minutes. A line that is not UTF-8 is one line not read, not the whole file.
    pub(crate) fn feed(&mut self, transcript: &[u8]) {
        let mut times = Vec::new();
        for raw in transcript.split(|byte| *byte == b'\n') {
            let text = std::str::from_utf8(raw);
            if text.is_ok_and(|line| line.trim().is_empty()) {
                continue;
            }
            self.seen += 1;
            let Ok(line) = text else {
                self.unread += 1;
                continue;
            };
            let Ok(head) = serde_json::from_str::<Head>(line) else {
                self.unread += 1;
                continue;
            };
            if head.marked_copy(self.session) {
                times.clear();
                continue;
            }
            if self.scope.skips(self.session, &head) {
                continue;
            }
            let at = head.timestamp.as_deref().and_then(transcript_millis);
            let mut own_id = None;
            if head.kind.as_deref() == Some("assistant") {
                match read_message(line, self.prices) {
                    Read::Counted(id, turn) => {
                        own_id = Some(id.clone());
                        self.count(id, *turn, at, head.git_branch.as_deref());
                    }
                    Read::Synthetic => {}
                    Read::Unread => self.unread += 1,
                }
            }
            if let Some(at) = at {
                times.push((at, own_id));
            }
        }
        self.times.extend(times);
    }

    // A later copy of a message replaces an earlier one, but the message keeps its first time.
    fn count(&mut self, id: String, turn: Turn, at: Option<i64>, branch: Option<&str>) {
        let first = self.turns.get(&id).and_then(|earlier| earlier.at);
        let at = match (first, at) {
            (Some(early), Some(late)) => Some(early.min(late)),
            (early, late) => early.or(late),
        };
        let branch = branch.and_then(parse_slice_branch);
        self.turns.insert(id, Turn { at, branch, ..turn });
    }

    // A file of the run that cannot be read: its tokens are missing, so it counts as a line not
    // read.
    pub(crate) const fn lost_file(&mut self) {
        self.seen += 1;
        self.unread += 1;
    }

    pub(crate) fn finish(self) -> Usage {
        let minutes = credit_minutes(self.times);
        let turns = self
            .turns
            .into_iter()
            .map(|(id, turn)| Turn {
                minutes: minutes.get(&id).copied().unwrap_or(0.0),
                ..turn
            })
            .collect();
        Usage {
            turns,
            unread: self.unread,
            lines: self.seen,
        }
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
                Cost::Unpriced(entry) => Some(entry.to_string()),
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

// A float sum that starts at 0.0: `Sum` of no values is -0.0, which a run line would write.
fn plus_sum(values: impl Iterator<Item = f64>) -> f64 {
    values.fold(0.0, |total, value| total + value)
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
        minutes: round_minutes(plus_sum(usage.turns.iter().map(|turn| turn.minutes))),
        dollars: usage.dollars(&sums).map(round_dollars),
    }
}

// The time a slice was open: from its first `started` entry to the first `shipped` one after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) from: i64,
    pub(crate) to: Option<i64>,
}

impl Span {
    fn open_at(&self, at: i64) -> bool {
        self.from <= at && self.to.is_none_or(|end| at < end)
    }
}

#[derive(Deserialize)]
struct Logged {
    #[serde(default, deserialize_with = "lenient")]
    slice: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    event: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    time: Option<String>,
}

// Only the slice, the event and the time of each line are read; a line that cannot be read, and
// a slice that was never started (a proof step, a slice started by hand), have no span.
pub(crate) fn open_spans(logbook: &str) -> BTreeMap<SliceName, Span> {
    let mut started: BTreeMap<SliceName, i64> = BTreeMap::new();
    let mut shipped: BTreeMap<SliceName, Vec<i64>> = BTreeMap::new();
    for line in logbook.lines() {
        let Ok(Logged {
            slice: Some(slice),
            event: Some(event),
            time: Some(time),
        }) = serde_json::from_str(line)
        else {
            continue;
        };
        let (Some(slice), Some(at)) = (SliceName::parse(&slice), seconds(&time)) else {
            continue;
        };
        let at = at * 1000;
        match event.as_str() {
            "started" => {
                let first = started.entry(slice).or_insert(at);
                *first = (*first).min(at);
            }
            "shipped" => shipped.entry(slice).or_default().push(at),
            _ => {}
        }
    }
    started
        .into_iter()
        .map(|(slice, from)| {
            let to = shipped
                .get(&slice)
                .and_then(|times| times.iter().copied().filter(|at| *at >= from).min());
            (slice, Span { from, to })
        })
        .collect()
}

#[derive(Default)]
struct Part {
    tokens: u64,
    turns: f64,
    minutes: f64,
    dollars: f64,
}

impl Part {
    fn add(&mut self, tokens: u64, weight: f64, turn: &Turn, dollars: f64) {
        self.tokens = self.tokens.saturating_add(tokens);
        self.turns += weight;
        self.minutes += turn.minutes * weight;
        self.dollars += dollars * weight;
    }
}

// Rounded down, so that the parts never add up to more than the whole; the small push keeps a
// sum that a float wrote as 0.9999999999999999 from losing its last place.
fn round_down(value: f64, scale: f64) -> f64 {
    (value * scale + 1e-6).floor() / scale
}

fn amounts(part: &Part, priced: bool) -> Amounts {
    Amounts {
        tokens: part.tokens,
        turns: round_down(part.turns, 10_000.0),
        minutes: round_down(part.minutes, 10_000.0),
        dollars: priced.then(|| round_down(part.dollars, PER_MILLION)),
    }
}

// What one goal of a run takes of it, and what each of that goal's slices takes of that. A turn on
// a slice branch of one of the run's goals goes wholly to that slice. Every other turn is split
// equally among the run's goals that have a slice open at its time (among all of them when none
// has), and a goal's piece equally among its open slices; what no open slice takes stays on the
// goal. Whole tokens never get lost: an integer split gives its remainder to the goals in name
// order, then to the goal's rest.
pub(crate) fn split(
    usage: &Usage,
    goal: &GoalName,
    goals: &BTreeSet<GoalName>,
    spans: &BTreeMap<GoalName, BTreeMap<SliceName, Span>>,
) -> (Amounts, BTreeMap<SliceName, Amounts>) {
    let priced = usage.dollars(&usage.model_sums()).is_some();
    let open = |of: &GoalName, at: Option<i64>| -> Vec<SliceName> {
        at.zip(spans.get(of))
            .map(|(at, slices)| {
                slices
                    .iter()
                    .filter(|(_slice, span)| span.open_at(at))
                    .map(|(slice, _span)| slice.clone())
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut take = Part::default();
    let mut shares: BTreeMap<SliceName, Part> = BTreeMap::new();
    for turn in &usage.turns {
        let tokens = turn.tokens.total();
        let dollars = match &turn.cost {
            Cost::Priced(found) => *found,
            Cost::Unpriced(_entry) => 0.0,
        };
        if let Some((on, slice)) = turn
            .branch
            .as_ref()
            .filter(|(on, _slice)| goals.contains(on))
        {
            if on == goal {
                take.add(tokens, 1.0, turn, dollars);
                shares
                    .entry(slice.clone())
                    .or_default()
                    .add(tokens, 1.0, turn, dollars);
            }
            continue;
        }
        let with_open: Vec<&GoalName> = goals
            .iter()
            .filter(|of| !open(of, turn.at).is_empty())
            .collect();
        let named: Vec<&GoalName> = if with_open.is_empty() {
            goals.iter().collect()
        } else {
            with_open
        };
        let Some(rank) = named.iter().position(|of| *of == goal) else {
            continue;
        };
        let count = u64::try_from(named.len()).unwrap_or(u64::MAX);
        let first = u64::try_from(rank).unwrap_or(u64::MAX) < tokens % count;
        let piece = tokens / count + u64::from(first);
        let weight = 1.0 / count_to_f64(count);
        take.add(piece, weight, turn, dollars);
        let slices = open(goal, turn.at);
        let each = u64::try_from(slices.len()).unwrap_or(u64::MAX);
        for slice in slices {
            shares.entry(slice).or_default().add(
                piece / each,
                weight / count_to_f64(each),
                turn,
                dollars,
            );
        }
    }
    let shares: BTreeMap<SliceName, Amounts> = shares
        .iter()
        .map(|(slice, part)| (slice.clone(), amounts(part, priced)))
        .collect();
    let mut whole = amounts(&take, priced);
    // The sums of floats may differ in the last place: the take is never below its shares.
    let added = |pick: fn(&Amounts) -> f64| plus_sum(shares.values().map(pick));
    whole.turns = whole.turns.max(added(|got| got.turns));
    whole.minutes = whole.minutes.max(added(|got| got.minutes));
    whole.dollars = whole
        .dollars
        .map(|dollars| dollars.max(added(|got| got.dollars.unwrap_or(0.0))));
    (whole, shares)
}

// The goals a session names that are in the store: the goals of its own admitted lines and the
// goals of the slice branches its turns ran on.
pub(crate) fn session_goals_of(
    admitted: &BTreeSet<String>,
    turns: &[Turn],
    in_store: &BTreeSet<GoalName>,
) -> BTreeSet<GoalName> {
    admitted
        .iter()
        .filter_map(|name| GoalName::parse(name))
        .chain(
            turns
                .iter()
                .filter_map(|turn| turn.branch.as_ref().map(|(on, _slice)| on.clone())),
        )
        .filter(|goal| in_store.contains(goal))
        .collect()
}

pub(crate) const SLICE_LEAD: &str = "slice_lead";
pub(crate) const LEAD: &str = "lead";

// A session whose every turn is on one slice branch of the goal is that slice's lead.
pub(crate) fn session_role(turns: &[Turn], goal: &GoalName) -> (&'static str, Option<SliceName>) {
    let mut slices = turns.iter().map(|turn| {
        turn.branch
            .as_ref()
            .filter(|(on, _slice)| on == goal)
            .map(|(_on, slice)| slice)
    });
    match slices.next() {
        Some(Some(first)) if slices.all(|slice| slice == Some(first)) => {
            (SLICE_LEAD, Some(first.clone()))
        }
        Some(_) | None => (LEAD, None),
    }
}

// One line of `sessions.jsonl`: where a session's transcript is, so that a session that has not
// ended can still be counted.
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

pub(crate) fn read_runs(text: &str) -> Vec<RunLine> {
    text.lines().filter_map(read_run).collect()
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum RunKey {
    Session(String),
    Agent(String),
}

// A run is keyed by its goal and, for an agent, its agent id (an agent id is unique, and an agent
// can outlive its session), else its session id. The newest line of a key wins, on the same time
// the later line; the result is in key order, so a float sum is the same on every run.
pub(crate) fn newest(runs: &[RunLine]) -> Vec<RunLine> {
    let mut held: BTreeMap<(String, RunKey), &RunLine> = BTreeMap::new();
    for run in runs {
        let key = match &run.agent {
            Some(agent) => RunKey::Agent(agent.clone()),
            None => RunKey::Session(run.session.clone()),
        };
        let key = (run.goal.clone(), key);
        if held.get(&key).is_none_or(|older| older.time <= run.time) {
            held.insert(key, run);
        }
    }
    held.into_values().cloned().collect()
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

// The sessions to fold for a goal: those that name it (an admitted line, or a branch of the goal
// seen at a start) whose transcript is there and changed after the session's newest line of the
// goal, or that have none. A session that has not ended, or whose end hook was killed, counts so.
pub(crate) fn to_fold(
    sessions: &BTreeMap<String, SessionLine>,
    names_goal: impl Fn(&str) -> bool,
    lines: &[RunLine],
    changed: impl Fn(&Path) -> Option<i64>,
    goal: &GoalName,
) -> Vec<(String, PathBuf)> {
    sessions
        .iter()
        .filter(|(id, seen)| {
            let on_branch = seen
                .branch
                .as_deref()
                .and_then(parse_slice_branch)
                .is_some_and(|(on, _slice)| on == *goal);
            on_branch || names_goal(id)
        })
        .filter_map(|(id, seen)| {
            let changed = changed(&seen.transcript)?;
            let written = lines
                .iter()
                .filter(|line| line.agent.is_none() && line.session == *id)
                .filter_map(|line| seconds(&line.time))
                .max();
            written
                .is_none_or(|at| changed > at)
                .then(|| (id.clone(), seen.transcript.clone()))
        })
        .collect()
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Numbers {
    pub(crate) runs: u64,
    pub(crate) tokens: u64,
    pub(crate) turns: f64,
    pub(crate) minutes: f64,
    pub(crate) dollars: f64,
    // Runs that count here and have no dollars.
    pub(crate) unpriced: u64,
}

impl Numbers {
    fn add(&mut self, tokens: u64, turns: f64, minutes: f64, dollars: Option<f64>) {
        self.tokens = self.tokens.saturating_add(tokens);
        self.turns += turns;
        self.minutes += minutes;
        match dollars {
            Some(found) => self.dollars += found,
            None => self.unpriced += 1,
        }
    }

    // The numbers as `shipit complete` keeps them; tokens are exact up to 2^53.
    pub(crate) fn metrics(&self) -> BTreeMap<MetricName, MetricValue> {
        [
            ("run-count", count_to_f64(self.runs)),
            ("run-tokens", count_to_f64(self.tokens)),
            ("run-turns", round_minutes(self.turns)),
            ("run-minutes", round_minutes(self.minutes)),
            ("run-dollars", round_dollars(self.dollars)),
            ("run-unpriced", count_to_f64(self.unpriced)),
        ]
        .into_iter()
        .filter_map(|(name, value)| MetricName::parse(name).zip(MetricValue::from_number(value)))
        .collect()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Sums {
    pub(crate) slices: BTreeMap<SliceName, Numbers>,
    // What the runs took that no slice took.
    pub(crate) goal: Numbers,
    // The models of each role on each slice.
    pub(crate) models: BTreeMap<SliceName, BTreeMap<String, BTreeSet<ModelId>>>,
    pub(crate) unpriced: BTreeSet<String>,
    pub(crate) unread: u64,
}

// What each slice's runs come to. A run on a slice counts whole; a run shared among slices counts
// each slice's share, and what no slice took stays on the goal.
pub(crate) fn slice_sums(runs: &[RunLine]) -> Sums {
    let mut sums = Sums::default();
    for run in runs {
        sums.unread = sums.unread.saturating_add(run.unread);
        sums.unpriced.extend(run.unpriced.iter().cloned());
        let ids: BTreeSet<ModelId> = run.models.keys().cloned().collect();
        let mut counts_on = |slice: &SliceName| {
            sums.models
                .entry(slice.clone())
                .or_default()
                .entry(run.role.clone())
                .or_default()
                .extend(ids.iter().cloned());
        };
        if let Some(slice) = run.slice.as_deref().and_then(SliceName::parse) {
            counts_on(&slice);
            let numbers = sums.slices.entry(slice).or_default();
            numbers.runs += 1;
            numbers.add(
                run.tokens,
                count_to_f64(run.turns),
                run.minutes,
                run.dollars,
            );
        } else if let Some(take) = &run.take {
            let mut rest = take.clone();
            for (name, share) in &run.shares {
                let Some(slice) = SliceName::parse(name) else {
                    continue;
                };
                counts_on(&slice);
                sums.slices.entry(slice).or_default().add(
                    share.tokens,
                    share.turns,
                    share.minutes,
                    share.dollars,
                );
                rest.tokens = rest.tokens.saturating_sub(share.tokens);
                rest.turns -= share.turns;
                rest.minutes -= share.minutes;
                rest.dollars = rest
                    .dollars
                    .zip(share.dollars)
                    .map(|(left, taken)| left - taken);
            }
            let dollars_left = rest.dollars.is_some_and(|found| found > 0.0);
            if rest.tokens > 0 || rest.turns > 0.0 || rest.minutes > 0.0 || dollars_left {
                sums.goal.add(
                    rest.tokens,
                    rest.turns.max(0.0),
                    rest.minutes.max(0.0),
                    rest.dollars.map(|found| found.max(0.0)),
                );
            }
        }
    }
    sums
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
        // Cache writes in the total and in neither part, as some real lines have.
        cache_rest: u32,
        read: u32,
        searches: u32,
        off: Option<(&'static str, String)>,
        time: i64,
        marked: bool,
        session: Option<&'static str>,
    }

    fn message(id: &str, model: &str, input: u32, output: u32) -> Message {
        Message {
            id: id.to_owned(),
            model: model.to_owned(),
            input,
            output,
            cache_5m: 0,
            cache_1h: 0,
            cache_rest: 0,
            read: 0,
            searches: 0,
            off: None,
            time: 1_000_000,
            marked: false,
            session: None,
        }
    }

    fn line_of(message: &Message) -> String {
        let mut usage = json!({
            "input_tokens": message.input,
            "output_tokens": message.output,
            "cache_creation_input_tokens": u64::from(message.cache_5m)
                + u64::from(message.cache_1h)
                + u64::from(message.cache_rest),
            "cache_read_input_tokens": message.read,
            "cache_creation": {
                "ephemeral_5m_input_tokens": message.cache_5m,
                "ephemeral_1h_input_tokens": message.cache_1h,
            },
            "server_tool_use": {"web_search_requests": message.searches},
        });
        if let Some((key, value)) = &message.off {
            usage[*key] = json!(value);
        }
        let mut line = json!({
            "type": "assistant",
            "timestamp": stamp(message.time),
            "message": {"id": message.id, "model": message.model, "usage": usage},
        });
        if message.marked {
            line["requestSessionId"] = json!("old");
        }
        if let Some(session) = message.session {
            line["sessionId"] = json!(session);
        }
        line.to_string()
    }

    fn user_line(time: i64) -> String {
        json!({"type": "user", "timestamp": stamp(time)}).to_string()
    }

    fn bytes_of(lines: &[String]) -> Vec<u8> {
        lines.join("\n").into_bytes()
    }

    fn fold(lines: &[String]) -> Usage {
        usage("s1", Scope::Agent, &bytes_of(lines), &prices())
    }

    fn tokens_of(usage: &Usage, model: &str) -> u64 {
        usage
            .turns
            .iter()
            .filter(|turn| turn.model.to_string() == model)
            .map(|turn| turn.tokens.total())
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

    fn copy() -> impl Strategy<Value = (u8, bool, (u32, u32, u32), bool)> {
        (
            0_u8..6,
            any::<bool>(),
            (
                0_u32..1_000_000,
                0_u32..1_000_000,
                prop_oneof![Just(0_u32), 0_u32..1_000_000],
            ),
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
            // A turn's tokens: input, output and the cache-write total, which can be larger than
            // its two parts.
            let mut wanted: BTreeMap<u8, (&str, u64)> = BTreeMap::new();
            for (id, other_model, (input, output, rest), marked) in &copies {
                let model = models[usize::from(*other_model)];
                let mut next = message(&format!("m{id}"), model, *input, *output);
                next.cache_rest = *rest;
                next.marked = *marked;
                lines.push(line_of(&next));
                lines.push(user_line(next.time));
                if !*marked {
                    let total = u64::from(*input) + u64::from(*output) + u64::from(*rest);
                    wanted.insert(*id, (model, total));
                }
            }
            let got = fold(&lines);
            prop_assert_eq!(got.turns.len(), wanted.len());
            prop_assert_eq!(got.unread, 0);
            for model in models {
                let sum: u64 = wanted
                    .values()
                    .filter(|(found, _total)| *found == model)
                    .map(|(_found, total)| total)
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
                next.off = Some(("speed", "fast".to_owned()));
                (next, Some("claude-a (fast)".to_owned()))
            }
            3 => {
                next.off = Some(("service_tier", "priority".to_owned()));
                (next, Some("claude-a (priority)".to_owned()))
            }
            4 => {
                next.off = Some(("inference_geo", "us".to_owned()));
                (next, Some("claude-a (us)".to_owned()))
            }
            // A model id of another provider's form keeps its tokens.
            _ => {
                next.model = "us.anthropic.claude-a-v1:0@2026/x".to_owned();
                (next, Some("us.anthropic.claude-a-v1:0@2026/x".to_owned()))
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
                (proptest::array::uniform6(0_u32..1_000_000), 0_u32..5, 0_u8..6),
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
                // Cache writes in the total and in neither part take the 5-minute price.
                next.cache_rest = kinds[5];
                let (next, entry) = kind_of(*kind, next);
                let prompt = u64::from(next.input)
                    + u64::from(next.cache_5m)
                    + u64::from(next.cache_1h)
                    + u64::from(next.cache_rest)
                    + u64::from(next.read);
                let used = match above {
                    Some((limit, higher)) if prompt > limit => higher,
                    Some(_) | None => base,
                };
                let tokens = f64::from(next.input) * used.input
                    + f64::from(next.output) * used.output
                    + (f64::from(next.cache_5m) + f64::from(next.cache_rest)) * used.cache_write_5m
                    + f64::from(next.cache_1h) * used.cache_write_1h
                    + f64::from(next.read) * used.cache_read;
                wanted_dollars.push(match &entry {
                    None => Some(tokens / 1e6 + f64::from(next.searches) * search / 1000.0),
                    Some(_) => None,
                });
                wanted_entries.extend(entry);
                lines.push(line_of(&next));
            }
            let got = usage("s1", Scope::Agent, &bytes_of(&lines), &table);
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

        #[test]
        fn a_speed_tier_or_region_is_a_short_word_or_the_line_is_not_read(
            field in 0_usize..3,
            text in prop_oneof![
                "[A-Za-z0-9._-]{1,64}",
                "[a-z \n\u{1b}\\[;(),:]{0,70}",
                any::<String>(),
            ],
        ) {
            let key = ["speed", "service_tier", "inference_geo"][field];
            let mut next = message("m1", "claude-sonnet-5-5", 1, 1);
            next.off = Some((key, text.clone()));
            let got = fold(&[line_of(&next)]);
            let word = |found: &str| {
                (1..=64).contains(&found.len())
                    && found.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
            };
            prop_assert_eq!(got.unread == 1, !word(&text));
            prop_assert_eq!(got.turns.is_empty(), !word(&text));
            // An entry is a model id, then the words that are not standard in one pair of brackets.
            for entry in got.unpriced() {
                let (id, rest) = entry.split_once(" (").unwrap_or((&entry, ""));
                prop_assert!(ModelId::parse(id).is_some(), "{entry:?}");
                let words = rest.strip_suffix(')').unwrap_or(rest);
                prop_assert!(words.split(", ").all(word), "{entry:?}");
            }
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
            4 => json!({"type": "assistant", "message": {"model": "claude-sonnet-5-5",
                "usage": {"input_tokens": 1, "output_tokens": 1, "cache_read_input_tokens": 0,
                    "cache_creation_input_tokens": 0}}})
            .to_string(),
            // The cache counts under other names: the reads, most of the tokens, would be lost.
            5 => json!({"type": "assistant", "message": {"id": "b",
                "model": "claude-sonnet-5-5", "usage": {"input_tokens": 1, "output_tokens": 1,
                    "cache_read": 9000}}})
            .to_string(),
            // The counts only under the iterations of the message.
            _ => json!({"type": "assistant", "message": {"id": "b",
                "model": "claude-sonnet-5-5", "usage": {"input_tokens": 0, "output_tokens": 0,
                    "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0,
                    "iterations": [{"input_tokens": 2, "output_tokens": 1339,
                        "cache_read_input_tokens": 391_619}]}}})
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
            bad in proptest::collection::vec((0_u8..8, 0_usize..8), 0..5),
        ) {
            let clean: Vec<Vec<u8>> = (0..good)
                .map(|at| line_of(&message(&format!("m{at}"), "claude-sonnet-5-5", 10, 20)).into_bytes())
                .collect();
            let mut mixed = clean.clone();
            for (kind, at) in &bad {
                // A byte that is not UTF-8 loses its one line, not the file.
                let line = match kind {
                    7 => b"{\"type\":\"user\",\"text\":\"\xff\"}".to_vec(),
                    other => bad_line(*other).into_bytes(),
                };
                mixed.insert(at % (mixed.len() + 1), line);
            }
            let table = prices();
            let fold_of = |lines: &[Vec<u8>]| usage("s1", Scope::Agent, &lines.join(&b'\n'), &table);
            let (plain, got) = (fold_of(&clean), fold_of(&mixed));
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

    fn line_in(session: &str, kind: &str, time: i64) -> String {
        json!({"type": kind, "timestamp": stamp(time), "sessionId": session}).to_string()
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_continued_session_counts_nothing_of_the_lines_it_copied(
            copied in proptest::collection::vec((0_usize..4, 0_i64..100_000_000), 0..10),
            last in 0_i64..100_000_000,
            own in proptest::collection::vec((any::<bool>(), 0_i64..100_000_000), 1..10),
        ) {
            // The copies come first: only the assistant copies name the old session; the copied
            // lines of other types carry the new session's id.
            let marked = |id: String, time: i64| {
                let mut next = message(&id, "claude-sonnet-5-5", 7, 3);
                (next.time, next.marked, next.session) = (time, true, Some("s1"));
                line_of(&next)
            };
            let mut prefix: Vec<String> = copied
                .iter()
                .enumerate()
                .map(|(at, (kind, time))| match kind {
                    0 => marked(format!("c{at}"), *time),
                    other => line_in("s1", ["user", "system", "attachment"][other % 3], *time),
                })
                .collect();
            prefix.push(marked("c-last".to_owned(), last));
            let mine: Vec<String> = own
                .iter()
                .enumerate()
                .map(|(at, (is_turn, time))| {
                    if *is_turn {
                        let mut next = message(&format!("m{at}"), "claude-sonnet-5-5", 1, 1);
                        (next.time, next.session) = (*time, Some("s1"));
                        line_of(&next)
                    } else {
                        line_in("s1", "user", *time)
                    }
                })
                .collect();
            let table = prices();
            let fold_of = |lines: &[String]| {
                usage("s1", Scope::Session, &bytes_of(lines), &table)
            };
            let alone = fold_of(&mine);
            prefix.extend(mine);
            prop_assert_eq!(fold_of(&prefix).turns, alone.turns);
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
                    || {
                        Cost::Unpriced(Unpriced {
                            model: ModelId::parse("claude-zz-9").expect("a model id"),
                            off: Vec::new(),
                        })
                    },
                    |k| Cost::Priced(f64::from(k) / 1e6),
                ),
                minutes: f64::from(minutes) / 1e3,
                at: None,
                branch: None,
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
    fn a_session_folds_only_its_own_lines_of_an_agent_that_ran_across_a_continuation() {
        let mut lines = Vec::new();
        for (id, input, session) in [
            ("m4", 3, Some("s1")),
            ("m5", 4, Some("s2")),
            ("m6", 1, None),
        ] {
            let mut next = message(id, "claude-sonnet-5-5", input, 0);
            next.session = session;
            lines.push(line_of(&next));
        }
        let table = prices();
        let input_of = |session: &str, scope: Scope| {
            let got = usage(session, scope, &bytes_of(&lines), &table);
            (
                got.turns.len(),
                got.turns.iter().map(|turn| turn.tokens.input).sum::<u64>(),
            )
        };
        assert_eq!(input_of("s2", Scope::Session), (2, 5));
        assert_eq!(input_of("s1", Scope::Session), (2, 4));
        assert_eq!(input_of("s1", Scope::Agent), (3, 8));
    }

    fn day(clock: &str) -> i64 {
        seconds(&format!("2026-11-29T{clock}Z")).expect("a time") * 1000
    }

    fn turn_on(tokens: u64, at: Option<i64>, branch: Option<&str>) -> Turn {
        Turn {
            model: ModelId::parse("claude-a").expect("a model id"),
            tokens: Tokens {
                input: tokens,
                ..Tokens::default()
            },
            cost: Cost::Priced(count_to_f64(tokens) / 1e6),
            minutes: 1.0,
            at,
            branch: branch.and_then(parse_slice_branch),
        }
    }

    fn used(turns: Vec<Turn>) -> Usage {
        Usage {
            turns,
            unread: 0,
            lines: 1,
        }
    }

    fn goal(name: &str) -> GoalName {
        GoalName::parse(name).expect("a goal name")
    }

    fn slice(name: &str) -> SliceName {
        SliceName::parse(name).expect("a slice name")
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_slice_is_open_from_its_start_to_its_shipped_entry(
            lines in proptest::collection::vec(
                (0_usize..3, 0_usize..4, 0_i64..40_000),
                0..14,
            ),
            broken in proptest::collection::vec(("[a-z ]{0,8}", 0_usize..16), 0..3),
        ) {
            let names = ["alpha", "beta", "gamma"];
            let events = ["started", "shipped", "note", "receipt"];
            let mut book: Vec<String> = lines
                .iter()
                .map(|(at, event, time)| {
                    json!({"slice": names[*at], "event": events[*event], "time": utc_text(*time)})
                        .to_string()
                })
                .collect();
            for (text, at) in &broken {
                book.insert(at % (book.len() + 1), text.clone());
            }
            let got = open_spans(&book.join("\n"));
            for (at, name) in names.iter().enumerate() {
                let times = |event: usize| -> Vec<i64> {
                    lines
                        .iter()
                        .filter(|(slice, found, _time)| *slice == at && *found == event)
                        .map(|(_slice, _found, time)| time * 1000)
                        .collect()
                };
                let from = times(0).into_iter().min();
                let wanted = from.map(|from| Span {
                    from,
                    to: times(1).into_iter().filter(|time| *time >= from).min(),
                });
                prop_assert_eq!(got.get(&slice(name)).copied(), wanted);
            }
            prop_assert_eq!(got.len(), got.keys().count());
        }
    }

    #[test]
    fn a_slice_with_only_a_shipped_line_has_no_span() {
        let book = [
            r#"{"slice":"alpha","event":"started","time":"2026-11-29T09:00:00Z"}"#,
            r#"{"slice":"alpha","event":"shipped","time":"2026-11-29T10:30:00Z"}"#,
            r#"{"slice":"beta","event":"shipped","time":"2026-11-29T11:00:00Z"}"#,
            r#"{"slice":"gamma","event":"started","time":"2026-11-29T10:00:00Z"}"#,
            "not json",
        ]
        .join("\n");
        assert_eq!(
            open_spans(&book),
            BTreeMap::from([
                (
                    slice("alpha"),
                    Span {
                        from: day("09:00:00"),
                        to: Some(day("10:30:00"))
                    }
                ),
                (
                    slice("gamma"),
                    Span {
                        from: day("10:00:00"),
                        to: None
                    }
                ),
            ])
        );
    }

    fn spans_of_goal(
        alpha: Option<(i64, Option<i64>)>,
        beta: Option<(i64, Option<i64>)>,
    ) -> BTreeMap<SliceName, Span> {
        [("alpha", alpha), ("beta", beta)]
            .into_iter()
            .filter_map(|(name, span)| {
                span.map(|(from, to)| {
                    (
                        slice(name),
                        Span {
                            from: from * 60_000,
                            to: to.map(|to| to * 60_000),
                        },
                    )
                })
            })
            .collect()
    }

    fn some_span() -> impl Strategy<Value = Option<(i64, Option<i64>)>> {
        proptest::option::of((0_i64..720, proptest::option::of(0_i64..800)))
            .prop_map(|span| span.map(|(from, to)| (from, to.map(|to| to.max(from)))))
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn each_turn_goes_to_its_slice_branch_or_is_shared_among_the_slices_open_then(
            sent in proptest::collection::vec(
                (0_u64..5_000, proptest::option::of(0_i64..800), 0_usize..5),
                0..12,
            ),
            both in any::<bool>(),
            unpriced in any::<bool>(),
            spans in proptest::array::uniform4(some_span()),
        ) {
            let branches = [
                None,
                Some("slice/demo/alpha"),
                Some("slice/demo/gamma"),
                Some("slice/w2/alpha"),
                Some("slice/other/y"),
            ];
            let mut turns: Vec<Turn> = sent
                .iter()
                .map(|(tokens, at, branch)| {
                    turn_on(*tokens, at.map(|at| at * 60_000), branches[*branch])
                })
                .collect();
            if unpriced {
                for turn in turns.iter_mut().take(1) {
                    turn.cost = Cost::Unpriced(Unpriced { model: turn.model.clone(), off: vec![Word::parse("fast").expect("a word")] });
                }
            }
            let run = used(turns);
            let goals: BTreeSet<GoalName> = if both {
                BTreeSet::from([goal("demo"), goal("w2")])
            } else {
                BTreeSet::from([goal("demo")])
            };
            let all = BTreeMap::from([
                (goal("demo"), spans_of_goal(spans[0], spans[1])),
                (goal("w2"), spans_of_goal(spans[2], spans[3])),
            ]);
            let sent_tokens: u64 = sent.iter().map(|(tokens, _at, _branch)| tokens).sum();
            let mut taken = 0;
            for name in &goals {
                let (take, shares) = split(&run, name, &goals, &all);
                taken += take.tokens;
                let shared: u64 = shares.values().map(|got| got.tokens).sum();
                prop_assert!(shared <= take.tokens, "{shared} {take:?}");
                // Read back from the text a line is written as.
                let line = run_line(&run, who(), Some(take.clone()), shares.clone(), "t", "shipit");
                let text = run_text(&line).expect("serializes");
                prop_assert!(!text.contains(":-"), "no number is written below 0: {text}");
                let back = read_run(text.trim_end()).expect("reads");
                let (take, shares) = (back.take.expect("a take"), back.shares);
                for pick in [
                    (|got: &Amounts| got.turns) as fn(&Amounts) -> f64,
                    |got| got.minutes,
                    |got| got.dollars.unwrap_or(0.0),
                ] {
                    let added: f64 = shares.values().map(pick).sum();
                    prop_assert!(added <= pick(&take) + 1e-9, "{added} {take:?}");
                }
                prop_assert_eq!(take.dollars.is_some(), !unpriced && !sent.is_empty());
                prop_assert!(shares.values().all(|got| got.dollars.is_some() == take.dollars.is_some()));
                // A turn on a slice branch of this goal is wholly in that slice's share.
                for branch in ["alpha", "gamma"] {
                    let wanted: u64 = sent
                        .iter()
                        .filter(|(_tokens, _at, found)| {
                            branches[*found] == Some(format!("slice/{name}/{branch}").as_str())
                        })
                        .map(|(tokens, _at, _found)| tokens)
                        .sum();
                    let share = shares.get(branch).map_or(0, |got| got.tokens);
                    prop_assert!(share >= wanted, "{branch} {share} {wanted}");
                }
            }
            prop_assert_eq!(taken, sent_tokens);
        }

        #[test]
        fn a_branch_turn_and_a_slice_open_for_every_turn_take_the_whole_turn(
            sent in proptest::collection::vec((0_u64..5_000, 0_i64..700), 1..10),
            on_branch in any::<bool>(),
        ) {
            let branch = on_branch.then_some("slice/demo/alpha");
            let turns: Vec<Turn> = sent
                .iter()
                .map(|(tokens, at)| turn_on(*tokens, Some(at * 60_000), branch))
                .collect();
            let run = used(turns);
            let goals = BTreeSet::from([goal("demo")]);
            let all = BTreeMap::from([(goal("demo"), spans_of_goal(Some((0, None)), None))]);
            let (take, shares) = split(&run, &goal("demo"), &goals, &all);
            let share = shares.get(&slice("alpha")).expect("alpha has a share");
            prop_assert_eq!(share.tokens, take.tokens);
            prop_assert!(close(share.turns, take.turns));
            prop_assert_eq!(shares.len(), 1);
        }
    }

    #[test]
    fn the_turns_of_a_goal_are_split_as_the_slices_were_open() {
        let alpha = (day("09:00:00"), Some(day("10:30:00")));
        let beta = (day("10:00:00"), None);
        let spans = |extra: Option<BTreeMap<SliceName, Span>>| {
            let mut all = BTreeMap::from([(
                goal("demo"),
                BTreeMap::from([
                    (
                        slice("alpha"),
                        Span {
                            from: alpha.0,
                            to: alpha.1,
                        },
                    ),
                    (
                        slice("beta"),
                        Span {
                            from: beta.0,
                            to: beta.1,
                        },
                    ),
                ]),
            )]);
            all.extend(extra.map(|found| (goal("w2"), found)));
            all
        };
        let run = used(vec![
            turn_on(100, Some(day("08:00:00")), Some("main")),
            turn_on(200, Some(day("09:30:00")), Some("main")),
            turn_on(301, Some(day("10:15:00")), Some("main")),
            turn_on(400, Some(day("11:00:00")), Some("main")),
            turn_on(50, Some(day("11:30:00")), Some("slice/demo/gamma")),
        ]);
        let demo = goal("demo");
        let one = BTreeSet::from([demo.clone()]);
        let (take, shares) = split(&run, &demo, &one, &spans(None));
        assert_eq!((take.tokens, take.turns), (1051, 5.0));
        let part = |name: &str| shares.get(&slice(name)).map(|got| (got.tokens, got.turns));
        assert_eq!(part("alpha"), Some((350, 1.5)));
        assert_eq!(part("beta"), Some((550, 1.5)));
        assert_eq!(part("gamma"), Some((50, 1.0)));
        assert_eq!(shares.len(), 3);
        assert!(close(take.dollars.expect("priced"), 0.001_051));

        // A second goal with no slice open takes only the turn when no goal has a slice open.
        let two = BTreeSet::from([demo.clone(), goal("w2")]);
        let tokens_of = |all: &BTreeMap<GoalName, BTreeMap<SliceName, Span>>, name: &GoalName| {
            let (take, shares) = split(&run, name, &two, all);
            (
                take.tokens,
                shares.values().map(|got| got.tokens).sum::<u64>(),
            )
        };
        assert_eq!(tokens_of(&spans(None), &demo), (1001, 950));
        assert_eq!(tokens_of(&spans(None), &goal("w2")), (50, 0));
        // With a slice of w2 open from 09:00 on, every turn from 09:30 is split between the goals.
        let open = BTreeMap::from([(
            slice("x"),
            Span {
                from: day("09:00:00"),
                to: None,
            },
        )]);
        assert_eq!(
            tokens_of(&spans(Some(open.clone())), &goal("w2")),
            (500, 450)
        );
        assert_eq!(tokens_of(&spans(Some(open)), &demo), (551, 500));
    }

    fn some_branch() -> impl Strategy<Value = Option<(usize, usize)>> {
        proptest::option::of((0_usize..3, 0_usize..2))
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_session_belongs_to_the_goals_in_the_store_that_it_names(
            named in proptest::collection::btree_set(0_usize..5, 0..4),
            branches in proptest::collection::vec(some_branch(), 0..6),
            stored in proptest::collection::btree_set(0_usize..3, 0..4),
        ) {
            let goals = ["demo", "w2", "x", "old", "Bad name"];
            let slices = ["gamma", "delta"];
            let admitted: BTreeSet<String> = named.iter().map(|at| goals[*at].to_owned()).collect();
            let turns: Vec<Turn> = branches
                .iter()
                .map(|branch| {
                    let text = branch.map(|(on, at)| format!("slice/{}/{}", goals[on], slices[at]));
                    turn_on(1, Some(0), text.as_deref())
                })
                .collect();
            let in_store: BTreeSet<GoalName> = stored.iter().map(|at| goal(goals[*at])).collect();
            let wanted: BTreeSet<GoalName> = named
                .iter()
                .map(|at| goals[*at])
                .chain(branches.iter().flatten().map(|(on, _slice)| goals[*on]))
                .filter_map(GoalName::parse)
                .filter(|found| in_store.contains(found))
                .collect();
            prop_assert_eq!(session_goals_of(&admitted, &turns, &in_store), wanted);
            // The slice lead: every turn on one slice branch of the goal.
            let demo = goal("demo");
            let first = branches.first().copied().flatten();
            let alone = first.is_some_and(|(_on, at)| {
                branches.iter().all(|branch| *branch == Some((0, at)))
            });
            let (role, on) = session_role(&turns, &demo);
            if let (true, Some((_on, at))) = (alone, first) {
                prop_assert_eq!((role, on), (SLICE_LEAD, Some(slice(slices[at]))));
            } else {
                prop_assert_eq!((role, on), (LEAD, None));
            }
        }
    }

    #[test]
    fn a_session_on_one_slice_branch_is_its_lead_and_another_turn_ends_that() {
        let on_gamma = turn_on(1, Some(0), Some("slice/demo/gamma"));
        let on_main = turn_on(1, Some(0), Some("main"));
        let demo = goal("demo");
        assert_eq!(
            session_role(std::slice::from_ref(&on_gamma), &demo),
            (SLICE_LEAD, Some(slice("gamma")))
        );
        assert_eq!(session_role(&[on_gamma, on_main], &demo), (LEAD, None));
    }

    fn bare_run(goal: &str, session: &str, agent: Option<&str>, time: i64) -> RunLine {
        RunLine {
            kind: RUN_KIND.to_owned(),
            version: RUN_VERSION,
            session: session.to_owned(),
            agent: agent.map(str::to_owned),
            role: "maker".to_owned(),
            label: None,
            goal: goal.to_owned(),
            slice: None,
            models: BTreeMap::new(),
            tokens: 0,
            turns: 0,
            minutes: 0.0,
            dollars: Some(0.0),
            unpriced: Vec::new(),
            unread: 0,
            take: None,
            shares: BTreeMap::new(),
            time: utc_text(time),
            tool: "shipit".to_owned(),
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn the_newest_line_of_a_run_wins(
            sent in proptest::collection::vec(
                (0_usize..2, 0_usize..3, proptest::option::of(0_usize..3), 0_i64..6, 0_u64..1000),
                0..14,
            ),
        ) {
            let goals = ["demo", "w2"];
            let lines: Vec<RunLine> = sent
                .iter()
                .map(|(goal, session, agent, time, tokens)| {
                    let mut line = bare_run(
                        goals[*goal],
                        &format!("s{session}"),
                        agent.map(|at| format!("a{at}")).as_deref(),
                        time * 3600,
                    );
                    line.tokens = *tokens;
                    line
                })
                .collect();
            // A key is its goal and its agent, else its session; the newest time wins, on a tie
            // the later line, and a session comes before an agent.
            let mut held: BTreeMap<(usize, Option<usize>, usize), (i64, u64)> = BTreeMap::new();
            for (goal, session, agent, time, tokens) in &sent {
                let key = (
                    *goal,
                    agent.map(|at| at + 1),
                    if agent.is_some() { 0 } else { *session },
                );
                if held.get(&key).is_none_or(|(older, _tokens)| older <= time) {
                    held.insert(key, (*time, *tokens));
                }
            }
            let got: Vec<u64> = newest(&lines).iter().map(|line| line.tokens).collect();
            let mut wanted: Vec<((usize, u8, usize, usize), u64)> = held
                .iter()
                .map(|((goal, agent, session), (_time, tokens))| {
                    ((*goal, u8::from(agent.is_some()), agent.unwrap_or(0), *session), *tokens)
                })
                .collect();
            wanted.sort_by_key(|(order, _tokens)| *order);
            prop_assert_eq!(got, wanted.iter().map(|(_order, tokens)| *tokens).collect::<Vec<_>>());
        }
    }

    #[test]
    fn a_session_line_comes_before_an_agent_line_of_the_same_session() {
        let mut older = bare_run("demo", "s1", Some("a1"), 9 * 3600);
        older.tokens = 10;
        let mut newer = bare_run("demo", "s1", Some("a1"), 10 * 3600);
        newer.tokens = 20;
        let session = bare_run("demo", "s1", None, 9 * 3600 + 1800);
        let got = newest(&[older, newer, session]);
        assert_eq!(
            got.iter()
                .map(|line| (line.agent.clone(), line.tokens))
                .collect::<Vec<_>>(),
            [(None, 0), (Some("a1".to_owned()), 20)]
        );
    }

    fn seen(id: &str, branch: Option<&str>) -> (String, SessionLine) {
        (
            id.to_owned(),
            SessionLine {
                session: id.to_owned(),
                transcript: PathBuf::from(format!("/t/{id}.jsonl")),
                branch: branch.map(str::to_owned),
                time: utc_text(0),
            },
        )
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_session_is_folded_when_it_names_the_goal_and_changed_after_its_line(
            sent in proptest::collection::vec(
                (
                    any::<bool>(),
                    0_usize..3,
                    proptest::option::of(0_i64..20),
                    proptest::option::of(0_i64..20),
                ),
                0..6,
            ),
        ) {
            let branches = [None, Some("slice/demo/beta"), Some("slice/w2/x")];
            let sessions: BTreeMap<String, SessionLine> = sent
                .iter()
                .enumerate()
                .map(|(at, (_named, branch, _line, _changed))| seen(&format!("s{at}"), branches[*branch]))
                .collect();
            let lines: Vec<RunLine> = sent
                .iter()
                .enumerate()
                .filter_map(|(at, (_named, _branch, line, _changed))| {
                    line.map(|time| bare_run("demo", &format!("s{at}"), None, time))
                })
                .collect();
            let named = |id: &str| {
                sent.iter().enumerate().any(|(at, (named, _b, _l, _c))| *named && format!("s{at}") == id)
            };
            let changed = |path: &Path| {
                let name = path.file_stem()?.to_str()?;
                let at: usize = name.strip_prefix('s')?.parse().ok()?;
                sent.get(at)?.3
            };
            let got: Vec<String> = to_fold(&sessions, named, &lines, changed, &goal("demo"))
                .into_iter()
                .map(|(id, _path)| id)
                .collect();
            let wanted: Vec<String> = sent
                .iter()
                .enumerate()
                .filter(|(_at, (named, branch, line, changed))| {
                    (*named || *branch == 1)
                        && changed.is_some_and(|changed| line.is_none_or(|line| changed > line))
                })
                .map(|(at, _sent)| format!("s{at}"))
                .collect();
            prop_assert_eq!(got, wanted);
        }
    }

    #[test]
    fn a_session_that_has_not_ended_is_folded() {
        let sessions: BTreeMap<String, SessionLine> = [
            seen("s3", Some("slice/demo/beta")),
            seen("s4", Some("slice/demo/beta")),
            seen("s5", Some("slice/w2/x")),
        ]
        .into_iter()
        .collect();
        let lines = [bare_run("demo", "s4", None, day("10:00:00") / 1000)];
        let changed = |path: &Path| match path.to_str() {
            Some("/t/s4.jsonl") => Some(day("09:00:00") / 1000),
            Some(_other) => Some(day("11:00:00") / 1000),
            None => None,
        };
        let got = to_fold(&sessions, |_id| false, &lines, changed, &goal("demo"));
        assert_eq!(
            got.iter()
                .map(|(id, _path)| id.as_str())
                .collect::<Vec<_>>(),
            ["s3"]
        );
        let named = |id: &str| id == "s5";
        let got = to_fold(&sessions, named, &lines, changed, &goal("demo"));
        assert_eq!(
            got.iter()
                .map(|(id, _path)| id.as_str())
                .collect::<Vec<_>>(),
            ["s3", "s5"]
        );
    }

    // A run on a slice, or one shared among slices: whole numbers add up exactly.
    #[derive(Debug, Clone)]
    enum Sent {
        Direct {
            slice: usize,
            tokens: u64,
            turns: u32,
            quarters: u32,
            cents: Option<u32>,
        },
        Shared {
            shares: [(u64, u32, u32, u32); 2],
            rest: (u64, u32, u32, u32),
            priced: bool,
        },
    }

    fn sent() -> impl Strategy<Value = Sent> {
        let part = (0_u64..1_000_000, 0_u32..40, 0_u32..40, 0_u32..40);
        prop_oneof![
            (
                0_usize..2,
                0_u64..4_000_000_000,
                0_u32..50,
                0_u32..400,
                proptest::option::of(0_u32..100_000)
            )
                .prop_map(|(slice, tokens, turns, quarters, cents)| Sent::Direct {
                    slice,
                    tokens,
                    turns,
                    quarters,
                    cents
                }),
            (proptest::array::uniform2(part.clone()), part, any::<bool>()).prop_map(
                |(shares, rest, priced)| Sent::Shared {
                    shares,
                    rest,
                    priced
                }
            ),
        ]
    }

    fn amount(part: (u64, u32, u32, u32), priced: bool) -> Amounts {
        Amounts {
            tokens: part.0,
            turns: f64::from(part.1) / 4.0,
            minutes: f64::from(part.2) / 4.0,
            dollars: priced.then(|| f64::from(part.3) / 1000.0),
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn slice_sums_give_out_each_run_once(sent in proptest::collection::vec(sent(), 0..8)) {
            let names = ["alpha", "beta"];
            let mut lines = Vec::new();
            let (mut tokens, mut turns, mut minutes, mut dollars, mut unpriced) = (0_u64, 0.0, 0.0, 0.0, 0);
            let mut counted = [0_u64; 2];
            for (at, each) in sent.iter().enumerate() {
                let mut line = bare_run("demo", &format!("s{at}"), Some(&format!("a{at}")), 0);
                match each {
                    Sent::Direct { slice, tokens: size, turns: count, quarters, cents } => {
                        line.slice = Some(names[*slice].to_owned());
                        line.tokens = *size;
                        line.turns = u64::from(*count);
                        line.minutes = f64::from(*quarters) / 4.0;
                        line.dollars = cents.map(|cents| f64::from(cents) / 100.0);
                        counted[*slice] += 1;
                        tokens += size;
                        turns += f64::from(*count);
                        minutes += f64::from(*quarters) / 4.0;
                        dollars += line.dollars.unwrap_or(0.0);
                        unpriced += u64::from(cents.is_none());
                    }
                    Sent::Shared { shares, rest, priced } => {
                        let parts: Vec<(u64, u32, u32, u32)> = shares.iter().copied().chain([*rest]).collect();
                        let total = parts.iter().fold((0, 0, 0, 0), |all, got| {
                            (all.0 + got.0, all.1 + got.1, all.2 + got.2, all.3 + got.3)
                        });
                        line.dollars = priced.then_some(0.0);
                        line.take = Some(amount(total, *priced));
                        for (name, got) in names.iter().zip(shares) {
                            line.shares.insert((*name).to_owned(), amount(*got, *priced));
                        }
                        tokens += total.0;
                        turns += f64::from(total.1) / 4.0;
                        minutes += f64::from(total.2) / 4.0;
                        dollars += if *priced { f64::from(total.3) / 1000.0 } else { 0.0 };
                        // A run with no dollars counts once on each slice it has a share of and
                        // once on the goal when something is left to it.
                        let leftover = rest.0 > 0 || rest.1 > 0 || rest.2 > 0;
                        if !*priced {
                            unpriced += 2 + u64::from(leftover);
                        }
                    }
                }
                lines.push(line);
            }
            let sums = slice_sums(&lines);
            let slices = sums.slices.values().chain([&sums.goal]);
            prop_assert_eq!(slices.clone().map(|got| got.tokens).sum::<u64>(), tokens);
            prop_assert!(close(slices.clone().map(|got| got.turns).sum(), turns));
            prop_assert!(close(slices.clone().map(|got| got.minutes).sum(), minutes));
            prop_assert!(close(slices.clone().map(|got| got.dollars).sum(), dollars));
            prop_assert_eq!(slices.map(|got| got.unpriced).sum::<u64>(), unpriced);
            for (at, name) in names.iter().enumerate() {
                let runs = sums.slices.get(&slice(name)).map_or(0, |got| got.runs);
                prop_assert_eq!(runs, counted[at]);
            }
            prop_assert_eq!(sums.goal.runs, 0);
        }
    }

    #[test]
    fn a_run_on_a_slice_and_a_shared_one_come_to_these_sums() {
        let mut direct = bare_run("demo", "s1", Some("a1"), 0);
        direct.slice = Some("alpha".to_owned());
        (direct.tokens, direct.turns, direct.minutes) = (34_010, 2, 1.0);
        direct.dollars = Some(0.05902);
        let mut shared = bare_run("demo", "s2", None, 0);
        shared.role = "lead".to_owned();
        shared.dollars = None;
        shared.take = Some(Amounts {
            tokens: 1000,
            turns: 4.0,
            minutes: 3.0,
            dollars: None,
        });
        shared.shares.insert(
            "alpha".to_owned(),
            Amounts {
                tokens: 500,
                turns: 2.0,
                minutes: 1.5,
                dollars: None,
            },
        );
        let sums = slice_sums(&[direct, shared]);
        let alpha = sums.slices.get(&slice("alpha")).expect("alpha has numbers");
        assert_eq!((alpha.runs, alpha.tokens, alpha.unpriced), (1, 34_510, 1));
        assert!(close(alpha.turns, 4.0) && close(alpha.minutes, 2.5));
        assert_eq!(
            (
                sums.goal.tokens,
                sums.goal.turns,
                sums.goal.minutes,
                sums.goal.unpriced
            ),
            (500, 2.0, 1.5, 1)
        );
        assert_eq!(
            sums.models.get(&slice("alpha")).map(BTreeMap::len),
            Some(2),
            "the roles maker and lead"
        );
    }

    #[test]
    fn two_runs_of_three_billion_tokens_keep_every_token() {
        let lines: Vec<RunLine> = ["a1", "a2"]
            .iter()
            .map(|agent| {
                let mut line = bare_run("demo", "s1", Some(agent), 0);
                line.slice = Some("alpha".to_owned());
                line.tokens = 3_000_000_000;
                line
            })
            .collect();
        let sums = slice_sums(&lines);
        let alpha = sums.slices.get(&slice("alpha")).expect("alpha has numbers");
        assert_eq!(alpha.tokens, 6_000_000_000);
        let value = alpha
            .metrics()
            .into_iter()
            .find(|(name, _value)| name.to_string() == "run-tokens")
            .map(|(_name, value)| value.to_string());
        assert_eq!(value.as_deref(), Some("6000000000"));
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
