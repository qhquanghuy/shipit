use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::edge::store::{read_json, write_json_atomic};
use crate::pure::failure::Failure;
use crate::pure::receipt::Oid;
use crate::pure::red_memo::Passed;

fn memo_path(common_dir: &Path, commit: &Oid) -> PathBuf {
    common_dir
        .join("shipit")
        .join("red-green")
        .join(format!("{commit}.json"))
}

// A missing or broken file remembers nothing: the run is made again.
pub(crate) fn recall(common_dir: &Path, commit: &Oid) -> BTreeSet<Passed> {
    read_json(&memo_path(common_dir, commit))
        .and_then(|values| values.into_iter().next())
        .and_then(|value| serde_json::from_value::<Vec<Passed>>(value).ok())
        .unwrap_or_default()
        .into_iter()
        .collect()
}

pub(crate) fn remember(
    common_dir: &Path,
    commit: &Oid,
    passed: impl IntoIterator<Item = Passed>,
) -> Result<(), Failure> {
    let mut all = recall(common_dir, commit);
    all.extend(passed);
    write_json_atomic(
        &memo_path(common_dir, commit),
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
        let at = Oid::parse(&"a".repeat(40)).expect("40 hex digits");
        let other = Oid::parse(&"b".repeat(40)).expect("40 hex digits");
        assert!(recall(&dir, &at).is_empty());
        remember(&dir, &at, passed(&at, "one")).expect("writes");
        remember(&dir, &at, passed(&at, "two")).expect("writes");
        let both: BTreeSet<Passed> = [passed(&at, "one"), passed(&at, "two")]
            .concat()
            .into_iter()
            .collect();
        assert_eq!(recall(&dir, &at), both);
        assert!(recall(&dir, &other).is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }
}
