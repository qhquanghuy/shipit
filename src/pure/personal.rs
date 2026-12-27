use std::path::{Path, PathBuf};

use toml::{Table, Value};

use crate::pure::model_order::{Choice, Model, Order, parse_choice};
use crate::pure::rules::{Parsed, Problem, Problems, object_at, optional, shape};
use crate::pure::setup::{
    AgentCap, Lines, PARALLEL_OPTIONAL, ROLE_NAMES, Role, Roles, Setup, SliceCap, parse_agent_cap,
    parse_lines, parse_slice_cap,
};
use crate::pure::text::comma_list;

const LAYER_KEYS: [&str; 3] = ["models", "agents", "owner"];
const TOP_KEYS: [&str; 4] = ["models", "agents", "owner", "project"];

// Made only from the role names of a setup, so a personal model names a role that exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RoleKey(&'static str);

impl RoleKey {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        ROLE_NAMES
            .into_iter()
            .find(|known| *known == name)
            .map(Self)
    }

    pub(crate) const fn as_str(self) -> &'static str {
        self.0
    }
}

// What one part of the file sets; no file is an empty layer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Layer {
    pub(crate) models: Vec<(RoleKey, Choice)>,
    pub(crate) slices: Option<SliceCap>,
    pub(crate) agents: Option<AgentCap>,
    pub(crate) max_lines: Option<Lines>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProjectPart {
    // As written in the file, for the messages; `path` is what is compared.
    pub(crate) name: String,
    pub(crate) path: PathBuf,
    pub(crate) layer: Layer,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Personal {
    pub(crate) general: Layer,
    pub(crate) projects: Vec<ProjectPart>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Picked {
    pub(crate) layer: Layer,
    pub(crate) skipped: Vec<(RoleKey, Choice)>,
}

#[derive(Debug)]
pub(crate) struct Applied {
    pub(crate) setup: Setup,
    pub(crate) keys: Vec<String>,
}

// A part of the file: the top, or one project's, which holds no other project.
fn parse_part(object: &Table, path: &str, keys: &[&str]) -> Parsed<Layer> {
    let mut problems = Problems::default();
    problems.add(shape(path, object, &[], keys));
    let models = problems.take(optional(object, "models", |value| {
        parse_models_part(value, &format!("{path}.models"))
    }));
    let caps = problems.take(optional(object, "agents", |value| {
        parse_agents_part(value, &format!("{path}.agents"))
    }));
    let max_lines = problems.take(optional(object, "owner", |value| {
        parse_owner_part(value, &format!("{path}.owner"))
    }));
    problems.finish(|| {
        let (slices, agents) = caps?.unwrap_or_default();
        Some(Layer {
            models: models?.unwrap_or_default(),
            slices,
            agents,
            max_lines: max_lines?.flatten(),
        })
    })
}

fn parse_models_part(value: &Value, path: &str) -> Parsed<Vec<(RoleKey, Choice)>> {
    let object = object_at(value, path)?;
    let mut problems = Problems::default();
    problems.add(shape(path, object, &[], &ROLE_NAMES));
    let models: Vec<Option<(RoleKey, Choice)>> = object
        .iter()
        .filter_map(|(name, value)| {
            let role = RoleKey::parse(name)?;
            let choice = parse_choice(value, &format!("{path}.{name}"), "sonnet:medium");
            Some(problems.take(choice).map(|choice| (role, choice)))
        })
        .collect();
    problems.finish(|| models.into_iter().collect())
}

fn parse_agents_part(value: &Value, path: &str) -> Parsed<(Option<SliceCap>, Option<AgentCap>)> {
    let object = object_at(value, path)?;
    let mut problems = Problems::default();
    problems.add(shape(path, object, &[], &["parallel"]));
    let parallel = problems.take(optional(object, "parallel", |value| {
        let path = format!("{path}.parallel");
        let object = object_at(value, &path)?;
        let mut problems = Problems::default();
        problems.add(shape(&path, object, &[], &PARALLEL_OPTIONAL));
        let slices = problems.take(optional(object, "slices", |value| {
            parse_slice_cap(value, &format!("{path}.slices"))
        }));
        let agents = problems.take(optional(object, "agents", |value| {
            parse_agent_cap(value, &format!("{path}.agents"))
        }));
        problems.finish(|| Some((slices?, agents?)))
    }));
    problems.finish(|| Some(parallel?.unwrap_or_default()))
}

fn parse_owner_part(value: &Value, path: &str) -> Parsed<Option<Lines>> {
    let object = object_at(value, path)?;
    let mut problems = Problems::default();
    problems.add(shape(path, object, &[], &["max_lines"]));
    let max_lines = problems.take(optional(object, "max_lines", |value| {
        parse_lines(value, &format!("{path}.max_lines"))
    }));
    problems.finish(|| max_lines)
}

fn parse_projects(value: &Value) -> Parsed<Vec<ProjectPart>> {
    let object = object_at(value, ".project")?;
    let mut problems = Problems::default();
    let parts: Vec<Option<ProjectPart>> = object
        .iter()
        .map(|(name, value)| {
            let path = format!(".project.\"{name}\"");
            if !Path::new(name).is_absolute() {
                problems.push(Problem::new(&path, "must be an absolute path"));
                return None;
            }
            let layer =
                object_at(value, &path).and_then(|object| parse_part(object, &path, &LAYER_KEYS));
            Some(ProjectPart {
                name: name.clone(),
                path: PathBuf::from(name),
                layer: problems.take(layer)?,
            })
        })
        .collect();
    problems.finish(|| parts.into_iter().collect())
}

pub(crate) fn parse_personal(table: &Table) -> Parsed<Personal> {
    let mut problems = Problems::default();
    let general = problems.take(parse_part(table, "", &TOP_KEYS));
    let projects = problems.take(optional(table, "project", parse_projects));
    problems.finish(|| {
        Some(Personal {
            general: general?,
            projects: projects?.unwrap_or_default(),
        })
    })
}

fn model_of(layer: &Layer, name: &str) -> Option<(RoleKey, Choice)> {
    layer
        .models
        .iter()
        .find(|(role, _)| role.as_str() == name)
        .cloned()
}

// A role's model is one of agents.order, as a setup reads it (`parse_models`); the skip of a
// general model is the owner's exception to the order project, general, team.
pub(crate) fn layer_for(
    personal: &Personal,
    file: &Path,
    project: &Path,
    setup: &Setup,
) -> Result<Picked, String> {
    let file = file.display();
    let own = match personal
        .projects
        .iter()
        .filter(|part| part.path == project)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [] => None,
        [one] => Some(*one),
        [first, second, ..] => {
            return Err(format!(
                r#"{file}: project."{}" and project."{}" both name this project: keep one"#,
                first.name, second.name
            ));
        }
    };
    let known = |choice: &Choice| setup.agents.order.place(choice.model.as_str()).is_some();
    if let Some(part) = own
        && let Some((role, choice)) = part.layer.models.iter().find(|(_, choice)| !known(choice))
    {
        return Err(format!(
            r#"{file}: project."{}".models.{} is {choice}, which this project does not know (not in agents.order): set a model it knows"#,
            part.name,
            role.as_str()
        ));
    }
    let own = own.map(|part| &part.layer);
    let general = &personal.general;
    let mut skipped = Vec::new();
    let models = ROLE_NAMES
        .into_iter()
        .filter_map(|name| {
            if let Some(found) = own.and_then(|layer| model_of(layer, name)) {
                return Some(found);
            }
            let found = model_of(general, name)?;
            if known(&found.1) {
                Some(found)
            } else {
                skipped.push(found);
                None
            }
        })
        .collect();
    Ok(Picked {
        layer: Layer {
            models,
            slices: own.and_then(|layer| layer.slices).or(general.slices),
            agents: own.and_then(|layer| layer.agents).or(general.agents),
            max_lines: own.and_then(|layer| layer.max_lines).or(general.max_lines),
        },
        skipped,
    })
}

// Each writer and the reviewers of its work, as the receipts pair them.
const PAIRS: [(&str, &[&str]); 2] = [
    ("planner", &["build_plan_reviewer"]),
    ("maker", &["informed_review", "second_opinion", "tester"]),
];

// One role's choices; `above` is the risky choice, or the scout's escalate_to: each runs only
// after the default asked for more, so it is never raised above it but never left below it.
struct Slot<'a> {
    key: &'static str,
    models: &'a mut Vec<Model>,
    default: &'a mut Choice,
    above: Option<&'a mut Choice>,
}

#[derive(PartialEq)]
struct State {
    models: Vec<Model>,
    default: Choice,
    above: Option<Choice>,
}

impl State {
    fn of(slot: &Slot<'_>) -> Self {
        Self {
            models: slot.models.clone(),
            default: slot.default.clone(),
            above: slot.above.as_deref().cloned(),
        }
    }
}

fn plain<'a>(key: &'static str, role: &'a mut Role) -> Slot<'a> {
    Slot {
        key,
        models: &mut role.models,
        default: &mut role.default,
        above: role.risky.as_mut(),
    }
}

fn slots(roles: &mut Roles) -> [Slot<'_>; 11] {
    let Roles {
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
    } = roles;
    [
        plain("lead", lead),
        plain("slice_lead", slice_lead),
        plain("planner", planner),
        plain("build_plan_reviewer", build_plan_reviewer),
        plain("maker", maker),
        plain("informed_review", informed_review),
        plain("second_opinion", second_opinion),
        plain("reader", reader),
        plain("tester", tester),
        Slot {
            key: "scout",
            models: &mut scout.models,
            default: &mut scout.default,
            above: Some(&mut scout.escalate_to),
        },
        plain("model_scout", model_scout),
    ]
}

// Rank is by model only: the effort stays the choice's own.
fn raise(choice: &mut Choice, to: &Model, order: &Order) {
    if order.place(choice.model.as_str()) < order.place(to.as_str()) {
        choice.model = to.clone();
    }
}

// Total: `layer_for` lets only models of agents.order into the layer.
pub(crate) fn apply(setup: Setup, layer: &Layer) -> Applied {
    let mut setup = setup;
    let order = setup.agents.order.clone();
    let set = |key: &str| model_of(layer, key).is_some();
    let mut slots = slots(&mut setup.agents.roles);
    let team: Vec<State> = slots.iter().map(State::of).collect();
    for slot in &mut slots {
        if let Some((_, choice)) = model_of(layer, slot.key) {
            *slot.default = choice;
            if let Some(above) = slot.above.as_deref_mut() {
                raise(above, &slot.default.model, &order);
            }
        }
    }
    for (writer, reviewers) in PAIRS {
        let Some(model) = slots
            .iter()
            .find(|slot| slot.key == writer)
            .map(|slot| slot.default.model.clone())
        else {
            continue;
        };
        for slot in slots
            .iter_mut()
            .filter(|slot| reviewers.contains(&slot.key) && (set(writer) || set(slot.key)))
        {
            raise(slot.default, &model, &order);
            if let Some(above) = slot.above.as_deref_mut() {
                raise(above, &model, &order);
            }
        }
    }
    // A model raised away is not added: only what runs joins the role's list.
    for slot in &mut slots {
        let runs = [
            Some(&slot.default.model),
            slot.above.as_deref().map(|above| &above.model),
        ];
        *slot.models = order
            .models()
            .iter()
            .filter(|model| slot.models.contains(model) || runs.contains(&Some(model)))
            .cloned()
            .collect();
    }
    let mut keys: Vec<String> = slots
        .iter()
        .zip(&team)
        .filter(|(slot, before)| State::of(slot) != **before)
        .map(|(slot, _)| format!("agents.roles.{}", slot.key))
        .collect();
    let parallel = &mut setup.agents.parallel;
    if let Some(slices) = layer.slices
        && slices != parallel.slices
    {
        parallel.slices = slices;
        keys.push("agents.parallel.slices".to_owned());
    }
    if let Some(agents) = layer.agents
        && agents != parallel.agents
    {
        parallel.agents = agents;
        keys.push("agents.parallel.agents".to_owned());
    }
    if let Some(lines) = layer.max_lines {
        let owner = &mut setup.owner;
        if lines != owner.max_lines {
            owner.max_lines = lines;
            keys.push("owner.max_lines".to_owned());
        }
        // A status update is never longer than a message (the design).
        if u64::from(&lines) < u64::from(&owner.status_update_max_lines) {
            owner.status_update_max_lines = lines;
            keys.push("owner.status_update_max_lines".to_owned());
        }
    }
    Applied { setup, keys }
}

pub(crate) fn skipped_line(file: &Path, role: RoleKey, model: &Choice) -> String {
    format!(
        "{}: models.{} is {model}, which this project does not know (not in agents.order): skipped, the project's setting is used",
        file.display(),
        role.as_str()
    )
}

// So that the lead never writes a personal value into the team's setup.
pub(crate) fn personal_line(file: &Path, keys: &[String], team: &str) -> Option<String> {
    (!keys.is_empty()).then(|| {
        format!(
            "{} sets {}; the team's values are in {team}",
            file.display(),
            comma_list(keys)
        )
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use proptest::collection::btree_map;
    use proptest::option;
    use proptest::prelude::*;
    use proptest::sample::select;
    use toml::Value;

    use super::*;
    use crate::pure::model_order::Model;
    use crate::pure::setup::{Role, parse_agent_cap, parse_lines, parse_slice_cap};
    use crate::pure::testing::{ranges_with, setup_with};

    const KNOWN: [&str; 4] = ["haiku", "sonnet", "opus", "fable"];
    const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
    // Keys that no place of the file knows.
    const STRAY: [&str; 6] = [
        "gate",
        "wizard",
        "status_update_max_lines",
        "max_files",
        "order",
        "risky",
    ];
    const FILE: &str = "/home/u/.config/shipit/user.toml";

    fn config() -> ProptestConfig {
        ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        }
    }

    fn choice(text: &str) -> Choice {
        Choice::parse(text).expect("a choice")
    }

    fn int(n: u64) -> Value {
        Value::Integer(i64::try_from(n).expect("a small number"))
    }

    fn table(pairs: Vec<(&str, Value)>) -> Value {
        Value::Table(
            pairs
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value))
                .collect(),
        )
    }

    // A part of the file as drawn: each role by its index in ROLE_NAMES.
    #[derive(Debug, Clone, Default)]
    struct Spec {
        models: BTreeMap<usize, String>,
        slices: Option<u64>,
        agents: Option<u64>,
        max_lines: Option<u64>,
    }

    impl Spec {
        fn model(&self, name: &str) -> Option<Choice> {
            let index = ROLE_NAMES.iter().position(|role| *role == name)?;
            self.models.get(&index).map(|text| choice(text))
        }
    }

    fn known_choice() -> impl Strategy<Value = String> {
        (select(KNOWN.to_vec()), select(EFFORTS.to_vec()))
            .prop_map(|(model, effort)| format!("{model}:{effort}"))
    }

    fn spec() -> impl Strategy<Value = Spec> {
        (
            btree_map(0..ROLE_NAMES.len(), known_choice(), 0..4),
            option::of(1..20_u64),
            option::of(1..20_u64),
            option::of(1..40_u64),
        )
            .prop_map(|(models, slices, agents, max_lines)| Spec {
                models,
                slices,
                agents,
                max_lines,
            })
    }

    fn table_of(spec: &Spec) -> Table {
        let mut part = Table::new();
        if !spec.models.is_empty() {
            let models = spec
                .models
                .iter()
                .map(|(index, text)| (ROLE_NAMES[*index], Value::String(text.clone())))
                .collect();
            part.insert("models".to_owned(), table(models));
        }
        let caps: Vec<(&str, Value)> = [("slices", spec.slices), ("agents", spec.agents)]
            .into_iter()
            .filter_map(|(key, n)| Some((key, int(n?))))
            .collect();
        if !caps.is_empty() {
            part.insert("agents".to_owned(), table(vec![("parallel", table(caps))]));
        }
        if let Some(n) = spec.max_lines {
            part.insert("owner".to_owned(), table(vec![("max_lines", int(n))]));
        }
        part
    }

    fn layer_of(spec: &Spec) -> Layer {
        Layer {
            models: spec
                .models
                .iter()
                .map(|(index, text)| {
                    (
                        RoleKey::parse(ROLE_NAMES[*index]).expect("a role"),
                        choice(text),
                    )
                })
                .collect(),
            slices: spec
                .slices
                .map(|n| parse_slice_cap(&int(n), "").expect("a cap")),
            agents: spec
                .agents
                .map(|n| parse_agent_cap(&int(n), "").expect("a cap")),
            max_lines: spec
                .max_lines
                .map(|n| parse_lines(&int(n), "").expect("lines")),
        }
    }

    fn part(name: &str, spec: &Spec) -> ProjectPart {
        ProjectPart {
            name: name.to_owned(),
            path: PathBuf::from(name),
            layer: layer_of(spec),
        }
    }

    fn problems_of(text: &str) -> Vec<String> {
        let table: Table = toml::from_str(text).expect("TOML");
        match parse_personal(&table) {
            Ok(_) => Vec::new(),
            Err(problems) => problems.iter().map(ToString::to_string).collect(),
        }
    }

    // A role's models, default, and risky choice (the scout's escalate_to), read field by field.
    fn view(setup: &Setup, name: &str) -> (Vec<Model>, Choice, Option<Choice>) {
        let roles = &setup.agents.roles;
        let role = |role: &Role| {
            (
                role.models.clone(),
                role.default.clone(),
                role.risky.clone(),
            )
        };
        match name {
            "lead" => role(&roles.lead),
            "slice_lead" => role(&roles.slice_lead),
            "planner" => role(&roles.planner),
            "build_plan_reviewer" => role(&roles.build_plan_reviewer),
            "maker" => role(&roles.maker),
            "informed_review" => role(&roles.informed_review),
            "second_opinion" => role(&roles.second_opinion),
            "reader" => role(&roles.reader),
            "tester" => role(&roles.tester),
            "scout" => (
                roles.scout.models.clone(),
                roles.scout.default.clone(),
                Some(roles.scout.escalate_to.clone()),
            ),
            "model_scout" => role(&roles.model_scout),
            other => panic!("no role {other}"),
        }
    }

    fn place(setup: &Setup, model: &Model) -> u64 {
        setup
            .agents
            .order
            .place(model.as_str())
            .expect("a model of the order")
    }

    fn names(models: &[Model]) -> Vec<&str> {
        models.iter().map(Model::as_str).collect()
    }

    fn lines(setup: &Setup) -> (u64, u64) {
        (
            u64::from(&setup.owner.max_lines),
            u64::from(&setup.owner.status_update_max_lines),
        )
    }

    // Every settable key whose value differs between the two setups, in the setup's order.
    fn changed(team: &Setup, used: &Setup) -> Vec<String> {
        let mut keys: Vec<String> = ROLE_NAMES
            .into_iter()
            .filter(|name| view(team, name) != view(used, name))
            .map(|name| format!("agents.roles.{name}"))
            .collect();
        let pairs = [
            (
                "agents.parallel.slices",
                u64::from(&team.agents.parallel.slices),
                u64::from(&used.agents.parallel.slices),
            ),
            (
                "agents.parallel.agents",
                u64::from(&team.agents.parallel.agents),
                u64::from(&used.agents.parallel.agents),
            ),
            ("owner.max_lines", lines(team).0, lines(used).0),
            (
                "owner.status_update_max_lines",
                lines(team).1,
                lines(used).1,
            ),
        ];
        keys.extend(
            pairs
                .into_iter()
                .filter(|(_, before, after)| before != after)
                .map(|(key, _, _)| key.to_owned()),
        );
        keys
    }

    fn applied(
        setup: Setup,
        general: &str,
        projects: &[(&str, &str)],
        project: &str,
    ) -> Result<Applied, String> {
        let parse = |text: &str| {
            let table: Table = toml::from_str(text).expect("TOML");
            let spec = parse_personal(&table).expect("a personal file");
            spec.general
        };
        let personal = Personal {
            general: parse(general),
            projects: projects
                .iter()
                .map(|(name, text)| ProjectPart {
                    name: (*name).to_owned(),
                    path: PathBuf::from(name),
                    layer: parse(text),
                })
                .collect(),
        };
        let picked = layer_for(&personal, Path::new(FILE), Path::new(project), &setup)?;
        Ok(apply(setup, &picked.layer))
    }

    proptest! {
        #![proptest_config(config())]

        #[test]
        fn only_the_personal_keys_parse_and_any_other_is_refused_by_name(
            general in spec(),
            projects in btree_map("/[a-z]{1,3}", spec(), 0..3),
            stray in option::of((0..7_usize, select(STRAY.to_vec()))),
        ) {
            prop_assert_eq!(
                problems_of("[owner]\nstatus_update_max_lines = 5"),
                [".owner.status_update_max_lines: unknown key"]
            );
            prop_assert_eq!(problems_of("[models]\nwizard = \"opus:high\""), [".models.wizard: unknown key"]);
            prop_assert_eq!(
                problems_of("[project.\"rel/p\".owner]\nmax_lines = 9"),
                [".project.\"rel/p\": must be an absolute path"]
            );
            prop_assert_eq!(
                problems_of("[agents.parallel]\nagents = 0"),
                [".agents.parallel.agents: must be an integer of at least 1"]
            );

            let mut file = table_of(&general);
            let mut parts = Table::new();
            for (name, spec) in &projects {
                parts.insert(name.clone(), Value::Table(table_of(spec)));
            }
            // A place inside a project part needs one; without one the stray goes to the top.
            let first = projects.keys().next().cloned();
            let stray_path = stray.as_ref().map(|(place, key)| {
                let (inside, tables, path): (Option<&String>, &[&str], String) = match (place, &first) {
                    (5, Some(name)) => (Some(name), &[], format!(".project.\"{name}\"")),
                    (6, Some(name)) => (Some(name), &["models"], format!(".project.\"{name}\".models")),
                    (1, _) => (None, &["models"], ".models".to_owned()),
                    (2, _) => (None, &["agents"], ".agents".to_owned()),
                    (3, _) => (None, &["agents", "parallel"], ".agents.parallel".to_owned()),
                    (4, _) => (None, &["owner"], ".owner".to_owned()),
                    _ => (None, &[], String::new()),
                };
                let mut at = match inside {
                    Some(name) => parts.get_mut(name).and_then(Value::as_table_mut).expect("the part"),
                    None => &mut file,
                };
                for name in tables {
                    at = at
                        .entry((*name).to_owned())
                        .or_insert_with(|| Value::Table(Table::new()))
                        .as_table_mut()
                        .expect("a table");
                }
                at.insert((*key).to_owned(), int(1));
                format!("{path}.{key}: unknown key")
            });
            if !parts.is_empty() {
                file.insert("project".to_owned(), Value::Table(parts));
            }
            let found = parse_personal(&file)
                .map_err(|problems| problems.iter().map(ToString::to_string).collect::<Vec<_>>());
            match stray_path {
                None => {
                    let wanted = Personal {
                        general: layer_of(&general),
                        projects: projects.iter().map(|(name, spec)| part(name, spec)).collect(),
                    };
                    prop_assert_eq!(found, Ok(wanted));
                }
                Some(line) => prop_assert_eq!(found, Err(vec![line])),
            }
        }

        #[test]
        fn the_project_part_wins_then_the_general_part_then_the_team(
            general in spec(),
            own in spec(),
            path in select(vec!["/p", "/q"]),
            twin in any::<bool>(),
        ) {
            let maker = |setup: Result<Applied, String>| {
                let used = setup.expect("applied").setup;
                let (models, default, _) = view(&used, "maker");
                (names(&models).join(","), default.to_string())
            };
            let general_maker = "[models]\nmaker = \"opus:medium\"";
            let own_maker = [("/p", "[models]\nmaker = \"fable:high\"")];
            prop_assert_eq!(
                maker(applied(setup_with(&[]), general_maker, &own_maker, "/p")),
                ("sonnet,fable".to_owned(), "fable:high".to_owned())
            );
            prop_assert_eq!(
                maker(applied(setup_with(&[]), general_maker, &own_maker, "/q")),
                ("sonnet,opus".to_owned(), "opus:medium".to_owned())
            );
            let eight = applied(setup_with(&[]), "[owner]\nmax_lines = 8", &[], "/p").expect("applied");
            prop_assert_eq!(lines(&eight.setup), (8, 8));
            prop_assert_eq!(eight.keys, ["owner.max_lines", "owner.status_update_max_lines"]);
            let scout = |text: &str| {
                let used = applied(setup_with(&[]), text, &[], "/p").expect("applied").setup;
                let (models, default, then) = view(&used, "scout");
                (names(&models).join(","), default.to_string(), then.map(|then| then.to_string()))
            };
            prop_assert_eq!(
                scout("[models]\nscout = \"opus:low\""),
                ("haiku,sonnet,opus".to_owned(), "opus:low".to_owned(), Some("opus:medium".to_owned()))
            );
            prop_assert_eq!(
                scout("[models]\nscout = \"haiku:low\""),
                ("haiku,sonnet".to_owned(), "haiku:low".to_owned(), Some("sonnet:medium".to_owned()))
            );
            let twins = applied(setup_with(&[]), "", &[("/p", "[owner]\nmax_lines = 9"), ("/p/", "[owner]\nmax_lines = 9")], "/p");
            prop_assert_eq!(
                twins.map(|_| ()),
                Err(format!("{FILE}: project.\"/p\" and project.\"/p/\" both name this project: keep one"))
            );

            let mut projects = vec![part(path, &own)];
            if twin {
                projects.push(part("/p/", &Spec::default()));
            }
            let personal = Personal { general: layer_of(&general), projects };
            let setup = ranges_with(&[]);
            let team = ranges_with(&[]);
            let picked = layer_for(&personal, Path::new(FILE), Path::new("/p"), &setup);
            let own = if path == "/p" { own } else { Spec::default() };
            if twin && path == "/p" {
                let refusal = picked.expect_err("two parts name /p");
                prop_assert!(refusal.contains("project.\"/p\" and project.\"/p/\""), "{refusal}");
                return Ok(());
            }
            let picked = picked.expect("a layer");
            let mut models = general.models.clone();
            models.extend(own.models.clone());
            let merged = Spec {
                models,
                slices: own.slices.or(general.slices),
                agents: own.agents.or(general.agents),
                max_lines: own.max_lines.or(general.max_lines),
            };
            prop_assert_eq!(&picked.layer, &layer_of(&merged));
            prop_assert!(picked.skipped.is_empty());

            let Applied { setup: used, keys } = apply(setup, &picked.layer);
            for name in ["lead", "slice_lead", "planner", "maker", "reader", "model_scout", "scout"] {
                let wanted = merged.model(name).unwrap_or_else(|| view(&team, name).1);
                prop_assert_eq!(view(&used, name).1, wanted, "{}", name);
            }
            for name in ROLE_NAMES {
                let (models, default, above) = view(&used, name);
                let places: Vec<u64> = models.iter().map(|model| place(&used, model)).collect();
                prop_assert!(places.windows(2).all(|pair| pair[0] < pair[1]), "{}", name);
                prop_assert!(view(&team, name).0.iter().all(|model| models.contains(model)), "{}", name);
                prop_assert!(models.contains(&default.model), "{}", name);
                prop_assert!(above.is_none_or(|above| models.contains(&above.model)), "{}", name);
            }
            let (_, scout, then) = view(&used, "scout");
            let team_then = view(&team, "scout").2.expect("escalate_to");
            let wanted_then = if place(&team, &team_then.model) > place(&used, &scout.model) || merged.model("scout").is_none() {
                team_then
            } else {
                Choice { model: scout.model.clone(), effort: team_then.effort }
            };
            prop_assert_eq!(then, Some(wanted_then));
            prop_assert_eq!(u64::from(&used.agents.parallel.slices), merged.slices.unwrap_or_else(|| u64::from(&team.agents.parallel.slices)));
            prop_assert_eq!(u64::from(&used.agents.parallel.agents), merged.agents.unwrap_or_else(|| u64::from(&team.agents.parallel.agents)));
            let (team_max, team_update) = lines(&team);
            let wanted_lines = merged.max_lines.map_or((team_max, team_update), |max| (max, max.min(team_update)));
            prop_assert_eq!(lines(&used), wanted_lines);
            prop_assert_eq!(&keys, &changed(&team, &used));
            if picked.layer == Layer::default() {
                prop_assert_eq!(&used, &team);
                prop_assert!(keys.is_empty());
            }
        }

        #[test]
        fn a_reviewer_is_raised_to_match_its_writer(drawn in spec()) {
            let fixture = |text: &str| {
                applied(setup_with(&[]), text, &[], "/p").expect("applied")
            };
            let raised = fixture("[models]\nmaker = \"fable:medium\"").setup;
            let defaults: Vec<String> = ["informed_review", "second_opinion", "tester"]
                .into_iter()
                .map(|name| view(&raised, name).1.to_string())
                .collect();
            prop_assert_eq!(defaults, ["fable:high", "fable:high", "fable:medium"]);
            let low = fixture("[models]\ninformed_review = \"haiku:low\"").setup;
            let (models, default, _) = view(&low, "informed_review");
            prop_assert_eq!((names(&models), default.to_string()), (vec!["sonnet", "opus"], "sonnet:low".to_owned()));

            let layer = layer_of(&drawn);
            let team = ranges_with(&[]);
            let Applied { setup: used, keys } = apply(ranges_with(&[]), &layer);
            let set = |name: &str| drawn.model(name).is_some();
            let raise = |choice: &mut Choice, model: &Model| {
                if place(&team, &choice.model) < place(&team, model) {
                    choice.model = model.clone();
                }
            };
            let pairs = [
                ("planner", "build_plan_reviewer"),
                ("maker", "informed_review"),
                ("maker", "second_opinion"),
                ("maker", "tester"),
                ("lead", "reader"),
            ];
            for (writer, reviewer) in pairs {
                let (_, team_default, team_risky) = view(&team, reviewer);
                let mut default = drawn.model(reviewer).unwrap_or(team_default);
                let mut risky = team_risky;
                // A risky choice never runs below the default the person set.
                if set(reviewer) && let Some(risky) = risky.as_mut() {
                    raise(risky, &default.model.clone());
                }
                // The reader has no writer here: the gate keeps it below the maker.
                if writer != "lead" && (set(writer) || set(reviewer)) {
                    let model = drawn.model(writer).unwrap_or_else(|| view(&team, writer).1).model;
                    raise(&mut default, &model);
                    if let Some(risky) = risky.as_mut() {
                        raise(risky, &model);
                    }
                }
                let (models, found_default, found_risky) = view(&used, reviewer);
                prop_assert_eq!(&found_default, &default, "{}", reviewer);
                prop_assert_eq!(&found_risky, &risky, "{}", reviewer);
                prop_assert!(models.contains(&default.model), "{}", reviewer);
                prop_assert!(risky.is_none_or(|risky| models.contains(&risky.model)), "{}", reviewer);
                let key = format!("agents.roles.{reviewer}");
                prop_assert_eq!(keys.contains(&key), view(&team, reviewer) != view(&used, reviewer), "{}", reviewer);
                if !set(writer) && !set(reviewer) {
                    prop_assert_eq!(view(&used, reviewer), view(&team, reviewer), "{}", reviewer);
                }
            }
        }

        #[test]
        fn a_model_the_project_does_not_know_is_skipped_from_the_general_part_and_refused_from_the_project_part(
            role in 0..ROLE_NAMES.len(),
            outside in select(vec!["gpt", "mini"]),
            effort in select(EFFORTS.to_vec()),
            vendors in any::<bool>(),
            place in 0..4_u8,
            known in known_choice(),
        ) {
            let maker = applied(setup_with(&[]), "[models]\nmaker = \"gpt:high\"", &[], "/p").expect("applied");
            prop_assert_eq!(view(&maker.setup, "maker").1.to_string(), "sonnet:high");
            let vendor = applied(
                ranges_with(&[("agents.other_vendors", Value::Array(vec![Value::String("gpt".to_owned())]))]),
                "[models]\nmaker = \"gpt:high\"",
                &[],
                "/p",
            )
            .expect("applied");
            prop_assert_eq!(view(&vendor.setup, "maker").1.to_string(), "sonnet:medium");
            let refused = applied(setup_with(&[]), "", &[("/p", "[models]\nmaker = \"gpt:high\"")], "/p");
            let refusal = refused.map(|_| ()).expect_err("refused");
            prop_assert!(refusal.contains("project.\"/p\".models.maker") && refusal.contains("gpt:high"), "{refusal}");

            let name = ROLE_NAMES[role];
            let key = RoleKey::parse(name).expect("a role");
            let unknown = choice(&format!("{outside}:{effort}"));
            let edits = if vendors {
                vec![("agents.other_vendors", Value::Array(vec![Value::String("gpt".to_owned())]))]
            } else {
                Vec::new()
            };
            let setup = ranges_with(&edits);
            let team = ranges_with(&edits);
            let only = |choice: &Choice| Layer { models: vec![(key, choice.clone())], ..Layer::default() };
            let (general, own) = match place {
                0 => (only(&unknown), Layer::default()),
                1 => (Layer::default(), only(&unknown)),
                2 => (only(&unknown), only(&unknown)),
                _ => (only(&unknown), only(&choice(&known))),
            };
            let personal = Personal {
                general,
                projects: vec![ProjectPart { name: "/p".to_owned(), path: PathBuf::from("/p"), layer: own }],
            };
            let picked = layer_for(&personal, Path::new(FILE), Path::new("/p"), &setup);
            match place {
                0 => {
                    let picked = picked.expect("a layer");
                    prop_assert_eq!(&picked.skipped, &vec![(key, unknown)]);
                    prop_assert!(picked.layer.models.is_empty());
                    let used = apply(setup, &picked.layer).setup;
                    prop_assert_eq!(view(&used, name), view(&team, name));
                }
                1 | 2 => {
                    let refusal = picked.expect_err("refused");
                    let wanted = format!("project.\"/p\".models.{name} is {unknown}");
                    prop_assert!(refusal.contains(&wanted), "{refusal}");
                }
                _ => {
                    let picked = picked.expect("a layer");
                    prop_assert!(picked.skipped.is_empty());
                    prop_assert_eq!(picked.layer.models, vec![(key, choice(&known))]);
                }
            }
        }
    }
}
