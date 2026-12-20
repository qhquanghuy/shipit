// `shipit submit` runs the commands it replaces with their own arguments, so each flag goes only
// to the commands that take it: a kind is checked, then put in the store and/or given a receipt.
const PUT_AND_RECEIPT: [&str; 3] = ["plan-review", "informed-review", "second-opinion"];
const PUT_ONLY: [&str; 4] = ["goal", "roadmap", "build-plan", "review"];
const RECEIPT_ONLY: &str = "test-drive";

const RECEIPT_FLAGS: [&str; 4] = ["--author", "--by", "--author-agent", "--commit"];

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Receipt {
    pub(crate) slice: String,
    pub(crate) flags: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    pub(crate) goal: Option<String>,
    pub(crate) put: Option<Vec<String>>,
    pub(crate) receipt: Option<Receipt>,
}

pub(crate) fn plan(kind: &str, flags: &[String]) -> Result<Plan, String> {
    let puts = PUT_ONLY.contains(&kind) || PUT_AND_RECEIPT.contains(&kind);
    let receipts = PUT_AND_RECEIPT.contains(&kind) || kind == RECEIPT_ONLY;
    if !puts && !receipts {
        return Err(format!(
            "shipit submit takes goal, roadmap, build-plan, plan-review, informed-review, second-opinion, review or test-drive, not {kind}"
        ));
    }
    let (mut goal, mut slice) = (None, None);
    let (mut put, mut receipt) = (Vec::new(), Vec::new());
    let mut rest = flags.iter();
    while let Some(flag) = rest.next() {
        let value = rest.next().ok_or_else(|| format!("{flag} needs a value"))?;
        let pair = [flag.clone(), value.clone()];
        match flag.as_str() {
            "--goal" => {
                goal = Some(value.clone());
                put.extend(pair.clone());
                receipt.extend(pair);
            }
            "--slice" => {
                slice = Some(value.clone());
                put.extend(pair);
            }
            "--round" if puts => put.extend(pair),
            known if receipts && RECEIPT_FLAGS.contains(&known) => receipt.extend(pair),
            _ => return Err(format!("{kind} takes no {flag}")),
        }
    }
    let receipt = if receipts {
        let slice = slice.ok_or_else(|| format!("{kind} needs --slice <name>"))?;
        Some(Receipt {
            slice,
            flags: receipt,
        })
    } else {
        None
    };
    Ok(Plan {
        goal,
        put: puts.then_some(put),
        receipt,
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const KINDS: [&str; 8] = [
        "goal",
        "roadmap",
        "build-plan",
        "plan-review",
        "informed-review",
        "second-opinion",
        "review",
        "test-drive",
    ];

    fn pair(flag: &str, value: &str) -> Vec<String> {
        vec![flag.to_owned(), value.to_owned()]
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_flag_goes_only_to_the_commands_that_take_it(
            kind in prop::sample::select(KINDS.to_vec()),
            goal in "[a-z]{1,6}",
            slice in "[a-z]{1,6}",
            by in "[a-z]{1,6}",
        ) {
            let flags: Vec<String> = [
                pair("--goal", &goal),
                pair("--slice", &slice),
                pair("--by", &by),
            ]
            .concat();
            let planned = plan(kind, &flags);
            let receipts = PUT_AND_RECEIPT.contains(&kind) || kind == RECEIPT_ONLY;
            if receipts {
                let planned = planned.expect("a kind with a receipt takes these flags");
                let receipt = planned.receipt.expect("a receipt");
                prop_assert_eq!(&receipt.slice, &slice);
                prop_assert_eq!(receipt.flags, [pair("--goal", &goal), pair("--by", &by)].concat());
                prop_assert_eq!(planned.put.is_some(), kind != RECEIPT_ONLY);
                if let Some(put) = planned.put {
                    prop_assert_eq!(put, [pair("--goal", &goal), pair("--slice", &slice)].concat());
                }
            } else {
                prop_assert_eq!(planned, Err(format!("{kind} takes no --by")));
            }
        }

        #[test]
        fn a_receipt_needs_its_slice_and_a_round_is_for_a_put(
            kind in prop::sample::select(KINDS.to_vec()),
            round in 1_u32..,
        ) {
            let receipts = PUT_AND_RECEIPT.contains(&kind) || kind == RECEIPT_ONLY;
            let planned = plan(kind, &pair("--round", &round.to_string()));
            if kind == RECEIPT_ONLY {
                prop_assert_eq!(planned, Err("test-drive takes no --round".to_owned()));
            } else if receipts {
                prop_assert_eq!(planned, Err(format!("{kind} needs --slice <name>")));
            } else {
                prop_assert_eq!(planned.map(|plan| plan.put), Ok(Some(pair("--round", &round.to_string()))));
            }
        }
    }

    #[test]
    fn an_unknown_kind_and_a_flag_with_no_value_are_refused() {
        assert!(plan("decision-point", &[]).is_err());
        assert_eq!(
            plan("review", &["--goal".to_owned()]),
            Err("--goal needs a value".to_owned())
        );
    }
}
