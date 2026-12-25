use std::collections::BTreeSet;
use std::path::PathBuf;

use crate::edge::places::Repo;
use crate::edge::store::{read_json, write_json_atomic};
use crate::pure::failure::Failure;
use crate::pure::receipt::Oid;
use crate::pure::red_memo::Passed;

pub(crate) fn memo_dir(repo: &Repo) -> PathBuf {
    repo.dir().join("red-green")
}

fn memo_path(repo: &Repo, commit: &Oid) -> PathBuf {
    memo_dir(repo).join(format!("{commit}.json"))
}

// A missing or broken file remembers nothing: the run is made again.
pub(crate) fn recall(repo: &Repo, commit: &Oid) -> BTreeSet<Passed> {
    read_json(&memo_path(repo, commit))
        .and_then(|values| values.into_iter().next())
        .and_then(|value| serde_json::from_value::<Vec<Passed>>(value).ok())
        .unwrap_or_default()
        .into_iter()
        .collect()
}

pub(crate) fn remember(
    repo: &Repo,
    commit: &Oid,
    passed: impl IntoIterator<Item = Passed>,
) -> Result<(), Failure> {
    let mut all = recall(repo, commit);
    all.extend(passed);
    write_json_atomic(
        &memo_path(repo, commit),
        &all.into_iter().collect::<Vec<_>>(),
    )
}

#[cfg(test)]
#[expect(
    clippy::disallowed_methods,
    reason = "the test removes its scratch folder"
)]
mod tests {
    use super::*;
    use crate::edge::testing::scratch;
    use crate::pure::goal::QualifiedDoneWhen;
    use crate::pure::red_green::{Named, Origin};
    use crate::pure::red_memo::keys;

    fn passed(at: &Oid, test: &str) -> Vec<Passed> {
        let named = Named {
            item: QualifiedDoneWhen::parse("demo:DW1").expect("a qualified id"),
            text: None,
            test: test.to_owned(),
            origin: Origin::AddedAt(at.clone()),
        };
        keys(&[(at.clone(), vec![&named])], (&[], &["cargo test"]))
    }

    #[test]
    fn what_passed_is_recalled_with_what_passed_before_and_nothing_else() {
        let dir = scratch("red-memo");
        let repo = Repo::of(&dir);
        let at = Oid::parse(&"a".repeat(40)).expect("40 hex digits");
        let other = Oid::parse(&"b".repeat(40)).expect("40 hex digits");
        assert!(recall(&repo, &at).is_empty());
        remember(&repo, &at, passed(&at, "one")).expect("writes");
        remember(&repo, &at, passed(&at, "two")).expect("writes");
        let both: BTreeSet<Passed> = [passed(&at, "one"), passed(&at, "two")]
            .concat()
            .into_iter()
            .collect();
        assert_eq!(recall(&repo, &at), both);
        assert!(recall(&repo, &other).is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }
}
