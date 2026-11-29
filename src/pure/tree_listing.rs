use crate::pure::receipt::Oid;

// `git ls-tree -z` prints `<mode> <type> <oid>\t<name>`, each entry ended by a NUL.
fn entries(listing: &[u8]) -> impl Iterator<Item = &[u8]> {
    listing
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty())
}

fn split_entry(entry: &[u8]) -> Option<(&[u8], &[u8])> {
    let at = entry.iter().position(|byte| *byte == b'\t')?;
    Some((entry.get(..at)?, entry.get(at + 1..)?))
}

// The type and the oid of the entry of that name.
fn entry_named(listing: &[u8], name: &[u8]) -> Option<(String, String)> {
    entries(listing).find_map(|entry| {
        let (meta, found) = split_entry(entry)?;
        if found != name {
            return None;
        }
        let meta = String::from_utf8_lossy(meta);
        let mut words = meta.split(' ').skip(1);
        Some((words.next()?.to_owned(), words.next()?.to_owned()))
    })
}

pub(crate) fn tree_oid(listing: &[u8], name: &[u8]) -> Option<Oid> {
    let (kind, oid) = entry_named(listing, name)?;
    if kind == "tree" {
        Oid::parse(&oid)
    } else {
        None
    }
}

// `tree`, `blob` (a file or a link) or `commit` (a submodule).
pub(crate) fn kind_of(listing: &[u8], name: &[u8]) -> Option<String> {
    entry_named(listing, name).map(|(kind, _)| kind)
}

// The new line replaces its namesake and goes last: `git mktree` sorts the entries itself.
pub(crate) fn with_entry(listing: &[u8], line: &[u8], name: &[u8]) -> Vec<u8> {
    let mut result: Vec<u8> = entries(listing)
        .filter(|entry| split_entry(entry).is_none_or(|(_, found)| found != name))
        .flat_map(|entry| entry.iter().copied().chain(std::iter::once(0)))
        .collect();
    result.extend_from_slice(line);
    result.push(0);
    result
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn entry(mode: &str, kind: &str, oid: &str, name: &str) -> Vec<u8> {
        format!("{mode} {kind} {oid}\t{name}\0").into_bytes()
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_tree_listing_gains_one_entry_in_place_of_its_namesake(
            names in proptest::collection::btree_set("[a-z.]{1,8}", 0..6),
            kinds in proptest::collection::vec(any::<bool>(), 6),
            oids in proptest::collection::vec("[0-9a-f]{40}", 7),
            new_is_tree in any::<bool>(),
            replace in any::<bool>(),
            fresh in "[A-Z]{1,8}",
        ) {
            let names: Vec<String> = names.into_iter().collect();
            let line_of = |index: usize, name: &str| {
                let tree = kinds.get(index).copied().unwrap_or(false);
                let oid = oids.get(index).map_or("", String::as_str);
                if tree {
                    entry("040000", "tree", oid, name)
                } else {
                    entry("100644", "blob", oid, name)
                }
            };
            let listing: Vec<u8> = names
                .iter()
                .enumerate()
                .flat_map(|(index, name)| line_of(index, name))
                .collect();
            let name = if replace {
                names.first().cloned().unwrap_or(fresh.clone())
            } else {
                fresh
            };
            let new_oid = oids.get(6).map_or("", String::as_str);
            let mut line = if new_is_tree {
                entry("040000", "tree", new_oid, &name)
            } else {
                entry("100644", "blob", new_oid, &name)
            };
            line.pop();
            let result = with_entry(&listing, &line, name.as_bytes());
            let kept: Vec<u8> = names
                .iter()
                .enumerate()
                .filter(|(_, other)| **other != name)
                .flat_map(|(index, other)| line_of(index, other))
                .collect();
            let mut wanted = kept;
            wanted.extend_from_slice(&line);
            wanted.push(0);
            prop_assert_eq!(&result, &wanted);
            prop_assert_eq!(kind_of(&listing, b"NONE"), None);
            let found = tree_oid(&result, name.as_bytes());
            prop_assert_eq!(found, new_is_tree.then(|| Oid::parse(new_oid)).flatten());
            for (index, other) in names.iter().enumerate() {
                let tree = kinds.get(index).copied().unwrap_or(false);
                let oid = oids.get(index).and_then(|oid| Oid::parse(oid));
                prop_assert_eq!(
                    tree_oid(&listing, other.as_bytes()),
                    if tree { oid } else { None }
                );
                prop_assert_eq!(
                    kind_of(&listing, other.as_bytes()),
                    Some(if tree { "tree" } else { "blob" }.to_owned())
                );
            }
        }
    }
}
