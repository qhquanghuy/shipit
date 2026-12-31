use std::fmt::Display;

// Every message of the formats is declared here once, so that a test can hold `docs/formats.md`
// against the code in both directions. A message that is not declared here has no way into the code.
macro_rules! messages {
    ($($name:ident = $text:expr;)*) => {
        $(pub(crate) const $name: &str = $text;)*

        pub(crate) const ALL: &[&str] = &[$($name),*];
    };
}

messages! {
    NO_FILE = "no file at <path>";
    NOT_UTF8 = "<path> is not UTF-8 text";

    FENCE_UNCLOSED = "a fence opened at line <line> is never closed";
    HEADING_TWICE = "\"<heading>\" appears twice";
    BLOCK_TWICE = "more than one toml block under \"<heading>\"";
    HTML = "raw HTML opens at line <line>, which hides text from the reader";
    NO_BLOCK = "<file> has no toml block under \"<heading>\"";
    FILE_PROBLEM = "<file>: <why>";
    NOT_TOML = "<file> is not valid TOML: <why>";

    GOAL_TWICE = "goal: DW<n> is numbered twice";
    GOAL_NONE = "goal: no numbered items under \"## Done-when\"";
    GOAL_PROBLEM = "goal: <why>";
    NOT_AN_ITEM = "\"<id>\" is not a done-when item of the goal";
    NO_SLICE = "no slice";

    GOAL_NAME = "must be lowercase letters, digits and \"-\", starting with a letter";
    SLICE_NAME = "must be lowercase letters, digits and \"-\", starting with a letter, and not \"roadmap\"";
    OBJECTS = "must be an array of objects";
    OBJECTS_NON_EMPTY = "must be a non-empty array of objects";
    USED_TWICE = "\"<name>\" is used twice";
    LISTED_TWICE = "\"<item>\" is listed twice";
    AFTER_ARRAY = "must be an array of slice or proof step names";
    AFTER_ITEM = "must be a slice or proof step name";
    SELF_AFTER = "\"<name>\" cannot come after itself";
    MEETS_ARRAY = "must be an array of done-when ids";
    MEETS_ITEM = "must be a done-when id of this goal, written DW4 or <goal>:DW4";
    OWNS_ARRAY = "must be an array of paths";
    OWNS_ITEM = "must be a path inside the repository, written like src/a.rs or docs/";
    OWNS_NONE = "must list at least one path";
    TRUE_OR_FALSE = "must be true or false";
    NOT_EMPTY = "must be a non-empty string";
    UNKNOWN_AFTER = "no slice or proof step named \"<name>\"";
    CYCLE = "after makes a cycle: <names>";
    OVERLAP = "\"<path>\" is also owned by <name>, which runs in parallel";
    SPLIT_ARRAY = "must be a non-empty array of slice names";
    SPLIT_ITEM = "must be a slice name";
    SELF_SPLIT = "\"<name>\" cannot be split into itself";
    UNKNOWN_SPLIT = "no slice named \"<name>\"";
    SPLIT_UNHELD = "\"<path>\" is not owned by a slice it is split into";
    REPO_NAME = "must be a repository name: letters, digits, \"-\", \"_\" and \".\", starting with a letter or digit";
    REPO_UNKNOWN = "the goal has no repository \"<name>\": <names>";
    REPO_MISSING = "must name the repository of the slice: <names>";
    REPO_ONE = "leave it out: the goal is in one repository";

    ENTRY_SHIPPED = "<what> <name> has shipped: its entry cannot change";
    ENTRY_SPLIT_ONLY = "<what> <name> has started: its entry may only gain split_into";
    ENTRY_REMOVED = "<what> <name> has <state>: its entry cannot be removed";
    ENTRY_REPO = "<what> <name> has started: its repo cannot change";
    ENTRIES_APART = "<file>: cannot tell the entries of the Slices block apart; write each header as a plain [[slice]] or [[proof]] line";
    SPLIT_REFUSED = "slice <name> cannot gain split_into: only a started slice that has not shipped splits, into slices the stored roadmap does not have";

    MAP_KEY = "must be a done-when id such as \"DW4\"";
    MAP_ARRAY = "must be an array of non-empty strings";
    MAP_NONE = "must list at least one test name";
    NAME_HAS_ID = "a test name must not carry a done-when id";

    FULL_COMMIT = "must be a full commit id";
    BRANCH_BELOW = "must be the branch of another slice of this goal";

    FINDING_REFUSED = "finding \"<finding>\": <why>";
    ONE_LINE = "a finding is one line, without control characters";
    BAD_START = "must start with issue, suggestion, question or nitpick, then \": \"";
    NOT_DECORATION = "\"<word>\" is not a decoration";
    NEED_BLOCKING = "issue and suggestion need (blocking) or (non-blocking)";
    NITPICK_BLOCKING = "a nitpick is never blocking";
    QUESTION_FLAG = "a question is neither blocking nor non-blocking";
    TWO_PROOFS = "a finding names at most one proof level: shown, traced or opinion";
    OPINION_BLOCKING = "an opinion is never blocking";
    EMPTY_TEXT = "the text after \": \" is empty";

    IS_TEST_DRIVE = "<result> is a test-drive result";
    IS_REVIEW = "<result> is a review result";
    NEEDS_MUST_FIX = "<result> needs a must-fix finding";
    ALLOWS_NO_MUST_FIX = "<result> allows no must-fix finding";
    NOT_A_RESULT = "\"<word>\" is not a result: approve, approve-after-fixes, rework, pass or findings";

    USAGE = "usage: shipit format <roadmap|map|findings|messages|branch> …";
    ROADMAP_USAGE = "usage: shipit format roadmap <file> [<goal file>]";
    MAP_USAGE = "usage: shipit format map <file>";
    BRANCH_USAGE = "usage: shipit format branch <branch>";
    FINDINGS_USAGE = "usage: shipit format findings <review|test-drive> <result> [<finding>…]";
}

// One pass, so a value that looks like `<key>` is never filled in again.
pub(crate) fn say(template: &str, fills: &[(&str, &dyn Display)]) -> String {
    let mut said = String::new();
    let mut rest = template;
    while let Some((before, after)) = rest.split_once('<') {
        said.push_str(before);
        let fill = after.split_once('>').and_then(|(key, tail)| {
            fills
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| (value, tail))
        });
        if let Some((value, tail)) = fill {
            said.push_str(&value.to_string());
            rest = tail;
        } else {
            said.push('<');
            rest = after;
        }
    }
    said.push_str(rest);
    said
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_that_looks_like_a_key_is_not_filled_in_again() {
        let said = say("<a> and <b> and <c>", &[("a", &"<b>"), ("b", &2)]);
        assert_eq!(said, "<b> and 2 and <c>");
    }
}
