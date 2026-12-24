use serde::{Serialize, Serializer};

use crate::pure::failure::Failure;
use crate::pure::quote::json_string;
use crate::pure::text::comma_list;

const ADDON_DIR: &str = "packs/addon/";
const DOMAIN_DIR: &str = "packs/domain/";

// A value exists only for an embedded file, so every add-on a setup names has its rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Addon {
    name: &'static str,
    text: &'static str,
}

impl Addon {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        Self::all().into_iter().find(|addon| addon.name == name)
    }

    pub(crate) fn all() -> Vec<Self> {
        embedded(ADDON_DIR)
            .map(|(name, text)| Self { name, text })
            .collect()
    }

    pub(crate) const fn name(self) -> &'static str {
        self.name
    }

    pub(crate) const fn text(self) -> &'static str {
        self.text
    }
}

impl Serialize for Addon {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name)
    }
}

// In the order of `crate::DATA`, which `build.rs` sorts.
fn embedded(dir: &'static str) -> impl Iterator<Item = (&'static str, &'static str)> {
    crate::DATA.iter().filter_map(move |(path, text)| {
        let name = path.strip_prefix(dir)?.strip_suffix(".md")?;
        Some((name, *text))
    })
}

fn domain_packs() -> Vec<(&'static str, &'static str)> {
    embedded(DOMAIN_DIR).collect()
}

// Every embedded file ends with a newline, so one `\n` between the parts leaves one empty line.
pub(crate) fn pack_text(domain: &str, addons: &[Addon]) -> Result<String, Failure> {
    let packs = domain_packs();
    let (_, base) = packs
        .iter()
        .find(|(name, _)| *name == domain)
        .ok_or_else(|| {
            Failure::usage(format!(
                "this binary has no domain pack {} (packs.domain); it has: {}",
                json_string(domain),
                comma_list(packs.iter().map(|(name, _)| name))
            ))
        })?;
    let mut text = (*base).to_owned();
    for addon in addons {
        text.push('\n');
        text.push_str(addon.text());
    }
    Ok(text)
}

#[cfg(test)]
use crate::pure::markdown::{lines, section};
#[cfg(test)]
use crate::pure::markdown_parts::list_item;

#[cfg(test)]
fn pack(key: &str) -> &'static str {
    crate::DATA
        .iter()
        .find(|(path, _)| *path == key)
        .map(|(_, text)| *text)
        .expect("the pack is embedded")
}

#[cfg(test)]
fn items(text: &str, heading: &str) -> Vec<String> {
    let all = lines(text).expect("closed fences");
    section(&all, heading)
        .expect("one such heading")
        .iter()
        .filter_map(|line| list_item(line.text))
        .map(str::to_owned)
        .collect()
}

#[test]
fn coding_pack_covers_each_term() {
    let text = pack("packs/domain/coding.md").to_lowercase();
    for term in [
        "slice",
        "size",
        "a bug fix starts with a test that reproduces the bug, committed failing before the fix",
        "recheck",
        "check commands",
        "correctness",
        "security",
        "performance",
        "test drive",
        "ship",
    ] {
        assert!(text.contains(term), "no mention of {term}");
    }
}

// A check command runs without `-e`: a failed `$(...)` inside the scan's range would leave the
// range empty and the scan clean, so the merge base is taken first and the scan needs it.
#[test]
fn the_secret_scan_needs_the_merge_base_first() {
    let text = pack("packs/domain/coding.md");
    assert!(text.contains(
        "`base=\"$(shipit measure merge-base)\" && gitleaks git --redact --no-banner --log-opts=\"--text $base..HEAD\" .`"
    ));
    assert!(!text.contains("--log-opts=\"$(shipit"));
}

#[cfg(test)]
fn rules(text: &str) -> Vec<String> {
    let all = lines(text).expect("closed fences");
    all.iter()
        .filter_map(|line| list_item(line.text))
        .map(str::to_lowercase)
        .collect()
}

#[test]
fn each_addon_is_a_rule_list_named_by_its_file() {
    let addons = Addon::all();
    let names: Vec<&str> = addons.iter().map(|addon| addon.name()).collect();
    assert_eq!(names, ["functional", "property-tests"]);
    for addon in addons {
        let name = addon.name();
        let text = pack(&format!("packs/addon/{name}.md"));
        assert_eq!(
            text.lines().next(),
            Some(format!("# Add-on: {name}").as_str())
        );
        assert!(text.ends_with('\n'), "{name} does not end with a newline");
        let items = rules(text);
        assert_ne!(items.len(), 0, "{name} has no rule");
        let phrases: &[&str] = match name {
            "functional" => &[
                "pure core with effects at the edge",
                "immutable data first",
                "parse, don't validate",
                "newtypes",
                "total functions",
                "errors as values",
                "every case matched",
            ],
            "property-tests" => &[
                "property tests over examples",
                "an example only for what a property cannot state",
                "each behaviour proven once",
                "at the lowest level that can",
            ],
            other => panic!("no phrases for {other}"),
        };
        for phrase in phrases {
            assert!(
                items.iter().any(|item| item.contains(phrase)),
                "{name} has no rule {phrase}"
            );
        }
    }
}

#[test]
fn the_code_part_comes_first_and_holds_every_rule() {
    let text = pack("packs/domain/coding.md");
    assert_eq!(
        text.lines().find(|line| line.starts_with("## ")),
        Some("## Code")
    );
    let items: Vec<String> = items(text, "## Code")
        .iter()
        .map(|item| item.to_lowercase())
        .collect();
    for phrase in [
        "reuse before adding",
        "no dead code and no duplicate code",
        "the simplest change that meets the done-when",
        "the pull request leads with the changed types and interfaces",
        "code is the source of truth",
        "a comment only for a decision the code cannot show, never for what the code does or a state that will change",
        "a rule a lint can state belongs in the project's lint",
    ] {
        assert!(
            items.iter().any(|item| item.contains(phrase)),
            "the Code part has no rule {phrase}"
        );
    }
}

#[test]
fn the_coding_pack_stays_under_200_lines() {
    assert!(pack("packs/domain/coding.md").lines().count() < 200);
}

#[cfg(test)]
mod pack_text_tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn the_pack_text_is_the_domain_pack_then_each_addon_in_the_given_order(
            addons in proptest::sample::subsequence(Addon::all(), 0..=Addon::all().len())
                .prop_shuffle(),
        ) {
            let mut expected = pack("packs/domain/coding.md").to_owned();
            for addon in &addons {
                expected.push('\n');
                expected.push_str(pack(&format!("packs/addon/{}.md", addon.name())));
            }
            prop_assert_eq!(pack_text("coding", &addons).ok(), Some(expected));
        }

        #[test]
        fn an_unknown_domain_pack_is_refused_naming_it(name in "[a-z]{1,8}") {
            prop_assume!(name != "coding");
            let failure = pack_text(&name, &[]).err();
            prop_assert_eq!(
                failure.as_ref().map(|failure| failure.exit),
                Some(crate::pure::failure::Exit::Usage)
            );
            prop_assert_eq!(
                failure.map(|failure| failure.message),
                Some(format!(
                    "this binary has no domain pack \"{name}\" (packs.domain); it has: coding"
                ))
            );
        }
    }
}

#[test]
fn the_informed_review_checks_the_code_part_the_addons_and_the_guide() {
    let all = lines(pack("templates/informed-review.md")).expect("closed fences");
    let part: String = section(&all, "## Simple code")
        .expect("one such heading")
        .iter()
        .map(|line| line.text)
        .collect::<Vec<&str>>()
        .join("\n");
    for phrase in [
        "`shipit pack`",
        "Code part",
        "add-on",
        "`CLAUDE.md`",
        "name the rule and the line",
    ] {
        assert!(part.contains(phrase), "no {phrase} in: {part}");
    }
}
