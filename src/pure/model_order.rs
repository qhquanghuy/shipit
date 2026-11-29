use std::fmt;

use serde::{Serialize, Serializer};
use toml::Value;

use crate::pure::rank::effort_name;
use crate::pure::rules::{Parsed, Problem, fail};
use crate::pure::setup::Effort;

pub(crate) const NAME: &str = "must be a model name, written like sonnet";
const REPEAT: &str = "must not repeat an earlier model";

// No `:` and no `@`, so `model:effort` and an old `@<tier>` tag stay unambiguous.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub(crate) struct Model(String);

impl Model {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let plain = !text.is_empty()
            && !text
                .contains(|c: char| c.is_whitespace() || c.is_control() || c == ':' || c == '@');
        plain.then(|| Self(text.to_owned()))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Choice {
    pub(crate) model: Model,
    pub(crate) effort: Effort,
}

impl Choice {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let (model, effort) = text.split_once(':')?;
        Some(Self {
            model: Model::parse(model)?,
            effort: Effort::parse(effort)?,
        })
    }
}

impl fmt::Display for Choice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.model.as_str(), effort_name(self.effort))
    }
}

impl Serialize for Choice {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

// Lowest first. Never empty and never repeating, so a place always names one model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub(crate) struct Order(Vec<Model>);

impl Order {
    pub(crate) fn new(models: Vec<Model>) -> Option<Self> {
        let distinct = models
            .iter()
            .enumerate()
            .all(|(index, model)| !models.iter().take(index).any(|earlier| earlier == model));
        (!models.is_empty() && distinct).then_some(Self(models))
    }

    pub(crate) fn models(&self) -> &[Model] {
        &self.0
    }

    // 1 for the lowest model.
    pub(crate) fn place(&self, name: &str) -> Option<u64> {
        let index = self.0.iter().position(|model| model.as_str() == name)?;
        u64::try_from(index.checked_add(1)?).ok()
    }

    pub(crate) fn top(&self) -> Option<&Model> {
        self.0.last()
    }
}

// Every item is read; each bad one is reported at its index, a repeat as such.
fn scan(
    value: &Value,
    path: &str,
    (array, item): (&str, &str),
    extra: impl Fn(&Model) -> Option<&'static str>,
) -> Parsed<Vec<Model>> {
    let Some(items) = value.as_array() else {
        return fail(path, array);
    };
    let mut problems = Vec::new();
    let mut found: Vec<Model> = Vec::new();
    for (index, entry) in items.iter().enumerate() {
        let at = format!("{path}[{index}]");
        match entry.as_str().and_then(Model::parse) {
            None => problems.push(Problem::new(at, item)),
            Some(model) => {
                if found.contains(&model) {
                    problems.push(Problem::new(&at, REPEAT));
                }
                if let Some(message) = extra(&model) {
                    problems.push(Problem::new(&at, message));
                }
                found.push(model);
            }
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(found)
}

pub(crate) fn parse_order(value: &Value) -> Parsed<Order> {
    let path = ".agents.order";
    let array = "must be a non-empty array of model names";
    let models = scan(value, path, (array, NAME), |_| None)?;
    Order::new(models).ok_or_else(|| vec![Problem::new(path, array)])
}

pub(crate) fn parse_other_vendors(value: &Value, order: Option<&Order>) -> Parsed<Vec<Model>> {
    scan(
        value,
        ".agents.other_vendors",
        ("must be an array of model names", NAME),
        |model| {
            order
                .is_some_and(|order| order.place(model.as_str()).is_some())
                .then_some("must not also be in agents.order")
        },
    )
}

pub(crate) fn parse_models(value: &Value, path: &str, order: Option<&Order>) -> Parsed<Vec<Model>> {
    let item = "must be a model in agents.order";
    let models = scan(
        value,
        path,
        ("must be a non-empty array of model names", item),
        |model| {
            order
                .is_some_and(|order| order.place(model.as_str()).is_none())
                .then_some(item)
        },
    )?;
    if models.is_empty() {
        return fail(path, "must be a non-empty array of model names");
    }
    Ok(models)
}

pub(crate) fn parse_choice(value: &Value, path: &str, example: &str) -> Parsed<Choice> {
    value.as_str().and_then(Choice::parse).ok_or_else(|| {
        vec![Problem::new(
            path,
            format!("must be written model:effort, like {example}"),
        )]
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const NAMES: [&str; 6] = ["haiku", "sonnet", "opus", "fable", "gpt", "mini"];

    fn config() -> ProptestConfig {
        ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        }
    }

    fn list(items: &[&str]) -> Value {
        Value::Array(
            items
                .iter()
                .map(|item| Value::String((*item).to_owned()))
                .collect(),
        )
    }

    fn lines<T>(parsed: Parsed<T>) -> Vec<String> {
        match parsed {
            Ok(_) => Vec::new(),
            Err(problems) => problems.iter().map(ToString::to_string).collect(),
        }
    }

    fn distinct(max: usize) -> impl Strategy<Value = Vec<&'static str>> {
        proptest::sample::subsequence(NAMES.to_vec(), 1..=max).prop_shuffle()
    }

    fn order_of(names: &[&str]) -> Order {
        Order::new(names.iter().filter_map(|name| Model::parse(name)).collect())
            .expect("a valid order")
    }

    proptest! {
        #![proptest_config(config())]

        #[test]
        fn a_model_name_has_no_space_control_colon_or_at(text in "[a-z:@ \t\u{1b}]{0,6}") {
            let wanted = !text.is_empty()
                && !text.chars().any(|c| c == ':' || c == '@' || c.is_whitespace() || c.is_control());
            prop_assert_eq!(Model::parse(&text).is_some(), wanted);
        }

        #[test]
        fn a_choice_is_a_model_and_an_effort_and_prints_back(
            model in "[a-z]{1,6}",
            effort in proptest::sample::select(vec!["low", "medium", "high", "xhigh", "max"]),
        ) {
            let text = format!("{model}:{effort}");
            prop_assert_eq!(Choice::parse(&text).map(|choice| choice.to_string()), Some(text));
        }

        #[test]
        fn the_place_is_the_position_in_the_order_and_the_top_is_last(names in distinct(5)) {
            let order = order_of(&names);
            for (index, name) in names.iter().enumerate() {
                prop_assert_eq!(order.place(name), u64::try_from(index + 1).ok());
            }
            prop_assert_eq!(order.place("absent"), None);
            prop_assert_eq!(order.top().map(Model::as_str), names.last().copied());
        }

        #[test]
        fn a_name_in_both_lists_is_refused_at_each_place(
            names in distinct(5),
            vendors in distinct(5),
        ) {
            let order = order_of(&names);
            let wanted: Vec<String> = vendors
                .iter()
                .enumerate()
                .filter(|(_, name)| names.contains(name))
                .map(|(index, _)| {
                    format!(".agents.other_vendors[{index}]: must not also be in agents.order")
                })
                .collect();
            prop_assert_eq!(lines(parse_other_vendors(&list(&vendors), Some(&order))), wanted);
            prop_assert_eq!(lines(parse_other_vendors(&list(&vendors), None)), Vec::<String>::new());
        }
    }

    #[test]
    fn a_choice_needs_a_plain_model_and_an_effort_on_the_scale() {
        for bad in [
            "sonnet",
            "sonnet:fast",
            ":high",
            "a b:high",
            "a@4:high",
            "a:b:high",
        ] {
            assert_eq!(Choice::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_order_and_vendor_lists_report_each_item() {
        let message = ".agents.order: must be a non-empty array of model names";
        assert_eq!(lines(parse_order(&list(&[]))), [message]);
        assert_eq!(
            lines(parse_order(&Value::String("x".to_owned()))),
            [message]
        );
        assert_eq!(
            lines(parse_order(&list(&["a", "a b", "a"]))),
            [
                ".agents.order[1]: must be a model name, written like sonnet",
                ".agents.order[2]: must not repeat an earlier model"
            ]
        );
        assert_eq!(
            lines(parse_other_vendors(&Value::String("x".to_owned()), None)),
            [".agents.other_vendors: must be an array of model names"]
        );
        assert!(parse_other_vendors(&list(&[]), None).is_ok());
    }

    #[test]
    fn a_role_list_is_read_against_the_order_only_when_the_order_parsed() {
        let order = order_of(&["haiku", "sonnet"]);
        let path = ".agents.roles.maker.models";
        assert_eq!(
            lines(parse_models(
                &list(&["sonnet", "gpt", "sonnet"]),
                path,
                Some(&order)
            )),
            [
                ".agents.roles.maker.models[1]: must be a model in agents.order",
                ".agents.roles.maker.models[2]: must not repeat an earlier model"
            ]
        );
        assert!(parse_models(&list(&["gpt"]), path, None).is_ok());
        assert_eq!(
            lines(parse_models(&list(&[]), path, Some(&order))),
            [".agents.roles.maker.models: must be a non-empty array of model names"]
        );
    }
}
