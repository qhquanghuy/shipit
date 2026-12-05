// The scratch guard's decision, by who runs a call, where it runs and what it changes (DW4:
// never by a command's form). A maker or a work reviewer works in its own worktree or outside the
// project, never in the owner's main working copy or another worktree, and never makes a worktree.

use std::path::{Component, Path, PathBuf};

use crate::pure::claude_hook::{Answer, MAKER, WORK_REVIEWER};
use crate::pure::shell_words::{Parse, Segment, leading_program, parse, raw_words_unquoted};

// Every other agent type and the session itself pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Guarded {
    Maker,
    WorkReviewer,
}

impl Guarded {
    pub(crate) fn of(agent_type: Option<&str>) -> Option<Self> {
        match agent_type? {
            MAKER => Some(Self::Maker),
            WORK_REVIEWER => Some(Self::WorkReviewer),
            _ => None,
        }
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Maker => MAKER,
            Self::WorkReviewer => WORK_REVIEWER,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Call<'a> {
    // The command, and the files its redirects write (`write_targets`, made real by the edge).
    Run(&'a str, &'a [PathBuf]),
    // Absolute, normalized and real: the edge resolves it once.
    Write(&'a Path),
}

// Read once at the edge; every path is real.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ground {
    pub(crate) main: PathBuf,
    pub(crate) own: Option<PathBuf>,
    pub(crate) cwd: PathBuf,
    pub(crate) home: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Region {
    Own,
    Foreign,
    Outside,
}

// Lexical: no file is read, so a link inside the path is not followed (a known gap).
pub(crate) fn normalize(path: &Path) -> PathBuf {
    let mut normal = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                normal.pop();
            }
            Component::CurDir => {}
            Component::Prefix(_) | Component::RootDir | Component::Normal(_) => {
                normal.push(component);
            }
        }
    }
    normal
}

// A folder the shell reader keeps; a home folder that is not known leaves it unjudged.
pub(crate) fn resolve(base: &Path, dir: &str, home: Option<&Path>) -> Option<PathBuf> {
    let joined = match dir.strip_prefix("~/") {
        Some(rest) => home?.join(rest),
        None => base.join(dir),
    };
    Some(normalize(&joined))
}

// A word of a readable command names a folder or file: absolute and `~/` ones need no base; a
// relative one in a folder that is not known is not judged.
fn locate(base: Option<&Path>, text: &str, home: Option<&Path>) -> Option<PathBuf> {
    if text.starts_with("~/") || Path::new(text).is_absolute() {
        resolve(Path::new("/"), text, home)
    } else {
        resolve(base?, text, home)
    }
}

// A word that reached a readable command with `~/` was quoted (the reader refuses a bare one
// anywhere but after `cd`), so it names a folder called `~`.
fn literal(word: &str) -> String {
    if word.starts_with("~/") {
        format!("./{word}")
    } else {
        word.to_owned()
    }
}

// Whole components: "/r/ab" is not under "/r/a".
fn region(path: &Path, ground: &Ground) -> Region {
    if ground
        .own
        .as_deref()
        .is_some_and(|own| path.starts_with(own))
    {
        Region::Own
    } else if path.starts_with(&ground.main) {
        Region::Foreign
    } else {
        Region::Outside
    }
}

// git's own options that take the next word as their value.
const VALUED: [&str; 4] = ["-C", "-c", "--git-dir", "--work-tree"];

// Only a segment whose program is git counts; one run through env or another program is not
// seen (a known gap).
fn makes_worktree(words: &[String]) -> bool {
    let mut rest = words.iter().map(String::as_str);
    if leading_program(&mut rest) != Some("git") {
        return false;
    }
    while let Some(word) = rest.next() {
        if VALUED.contains(&word) {
            rest.next();
        } else if !word.starts_with('-') {
            return word == "worktree" && rest.next() == Some("add");
        }
    }
    false
}

fn changes_folder(segment: &Segment) -> bool {
    leading_program(segment.words.iter().map(String::as_str)) == Some("cd")
}

// `git -C <dir>` and `--work-tree <dir>` run git in that folder, as a `cd` would; each `-C` is
// taken from the one before. Only git's own options count, not those after its subcommand.
fn git_folders(words: &[String], base: Option<&Path>, home: Option<&Path>) -> Vec<PathBuf> {
    let mut rest = words.iter().map(String::as_str);
    if leading_program(&mut rest) != Some("git") {
        return Vec::new();
    }
    let mut folder = base.map(Path::to_path_buf);
    let mut folders = Vec::new();
    while let Some(word) = rest.next() {
        if word == "-C" {
            folder = rest
                .next()
                .and_then(|dir| locate(folder.as_deref(), &literal(dir), home));
            folders.extend(folder.clone());
        } else if let Some(tree) = word
            .strip_prefix("--work-tree=")
            .or_else(|| (word == "--work-tree").then(|| rest.next()).flatten())
        {
            folders.extend(locate(folder.as_deref(), &literal(tree), home));
        } else if VALUED.contains(&word) {
            rest.next();
        } else if !word.starts_with('-') {
            break;
        }
    }
    folders
}

fn writes_in(who: Guarded, path: &Path) -> Answer {
    Answer::Deny(format!(
        "ShipIt: {} never writes in the owner's main working copy or another worktree ({}); write in its own worktree, or outside the project (docs/claude-code.md, Scratch guard).",
        who.name(),
        path.display()
    ))
}

fn runs_in(who: Guarded, folder: &Path) -> Answer {
    Answer::Deny(format!(
        "ShipIt: {} works only in its own worktree or outside the project, and this call runs in {}. Never cd out of its own worktree; an agent that was resumed stops and tells the lead to start a new one (docs/claude-code.md, Scratch guard).",
        who.name(),
        folder.display()
    ))
}

// A command ShipIt cannot read is never refused for its words; it can only be warned. A redirect
// writes as a file tool does, so its target is judged as a Write.
fn judge_run(who: Guarded, command: &str, writes: &[PathBuf], ground: &Ground) -> Answer {
    if region(&ground.cwd, ground) == Region::Foreign {
        return runs_in(who, &ground.cwd);
    }
    let ran = judge_command(who, command, ground);
    match ran {
        Answer::Deny(_) => ran,
        Answer::Pass | Answer::Warn(_) => writes
            .iter()
            .find(|path| region(path, ground) == Region::Foreign)
            .map_or(ran, |path| writes_in(who, path)),
    }
}

fn judge_command(who: Guarded, command: &str, ground: &Ground) -> Answer {
    let home = ground.home.as_deref();
    match parse(command) {
        Parse::Plain { segments, .. } => {
            if segments
                .iter()
                .any(|segment| makes_worktree(&segment.words))
            {
                return Answer::Deny(format!(
                    "ShipIt: {} never makes a worktree: it works in its own; take the change there with git switch (docs/claude-code.md, Scratch guard).",
                    who.name()
                ));
            }
            segments
                .iter()
                .filter(|segment| !changes_folder(segment))
                .flat_map(|segment| {
                    let here = match segment.dir.as_deref() {
                        Some(dir) => resolve(&ground.cwd, dir, home),
                        None => Some(ground.cwd.clone()),
                    };
                    let git = git_folders(&segment.words, here.as_deref(), home);
                    segment.dir.as_ref().and(here).into_iter().chain(git)
                })
                .find(|folder| region(folder, ground) == Region::Foreign)
                .map_or(Answer::Pass, |folder| runs_in(who, &folder))
        }
        Parse::Complex(_why) => {
            let words = raw_words_unquoted(command);
            let mut rest = words.iter();
            if ["git", "worktree", "add"]
                .iter()
                .all(|wanted| rest.any(|word| word == wanted))
            {
                Answer::Warn(format!(
                    "ShipIt: this command may make a worktree; ShipIt cannot read it as plain commands, so it does not refuse it. {} never makes a worktree (docs/claude-code.md, Scratch guard).",
                    who.name()
                ))
            } else {
                Answer::Pass
            }
        }
    }
}

// What the shell reader drops: each redirect's target, in the folder its segment runs in. It reads
// only a command the reader has read as plain, so it relies on the reader's checks (closed quotes,
// no expansion and no group, a `cd` only where it can be followed). An unreadable command has no
// target read with certainty (a known gap).
pub(crate) fn write_targets(command: &str, cwd: &Path, home: Option<&Path>) -> Vec<PathBuf> {
    match parse(command) {
        Parse::Plain { .. } => Targets::new(command, cwd, home).run(),
        Parse::Complex(_why) => Vec::new(),
    }
}

// The start of the one form with `$(` a plain command can hold: a long message (shell_words).
const MESSAGE_OPEN: &str = "\"$(cat <<'";

#[derive(Clone, Copy)]
enum Op {
    Write,
    Duplicate,
    Read,
}

struct Piece {
    text: String,
    quoted: bool,
    tilde: bool,
}

struct Targets<'a> {
    chars: Vec<char>,
    at: usize,
    home: Option<&'a Path>,
    folder: Option<PathBuf>,
    words: Vec<Piece>,
    pending: Vec<(String, bool)>,
    found: Vec<PathBuf>,
}

impl<'a> Targets<'a> {
    fn new(command: &str, cwd: &Path, home: Option<&'a Path>) -> Self {
        Self {
            chars: command.chars().collect(),
            at: 0,
            home,
            folder: Some(cwd.to_path_buf()),
            words: Vec::new(),
            pending: Vec::new(),
            found: Vec::new(),
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    // Consumes the next char when it is the one asked for.
    fn take(&mut self, wanted: char) -> bool {
        let taken = self.peek() == Some(wanted);
        if taken {
            self.at += 1;
        }
        taken
    }

    fn skip_blanks(&mut self) {
        loop {
            match (self.peek(), self.chars.get(self.at + 1)) {
                (Some(' ' | '\t'), _) => self.at += 1,
                (Some('\\'), Some('\n')) => self.at += 2,
                _ => return,
            }
        }
    }

    fn run(mut self) -> Vec<PathBuf> {
        loop {
            self.skip_blanks();
            let Some(c) = self.peek() else { break };
            if !matches!(c, '\n' | ';' | '&' | '|' | '>' | '<') {
                self.word();
                continue;
            }
            self.at += 1;
            match c {
                '\n' => {
                    self.end_segment();
                    self.skip_bodies();
                }
                ';' => self.end_segment(),
                '&' => {
                    if self.take('>') {
                        self.take('>');
                        self.target(Op::Write);
                    } else {
                        self.take('&');
                        self.end_segment();
                    }
                }
                '|' => {
                    if !self.take('|') {
                        self.take('&');
                    }
                    self.end_segment();
                }
                '>' => {
                    let duplicate = !self.take('>') && self.take('&');
                    self.target(if duplicate { Op::Duplicate } else { Op::Write });
                }
                '<' => {
                    if self.take('<') {
                        self.heredoc();
                    } else {
                        self.take('&');
                        self.target(Op::Read);
                    }
                }
                _ => {}
            }
        }
        self.end_segment();
        self.found
    }

    // `>&` writes a file unless its word names a descriptor (`2>&1`, `>&-`). A bare `~/` is the
    // home folder; another bare tilde (`~user`) is not followed.
    fn target(&mut self, op: Op) {
        self.skip_blanks();
        let piece = self.read_word();
        let descriptor = piece.text == "-" || piece.text.chars().all(|c| c.is_ascii_digit());
        let writes = match op {
            Op::Write => true,
            Op::Duplicate => !descriptor,
            Op::Read => false,
        };
        let text = match (piece.tilde, piece.text.starts_with("~/")) {
            (true, true) => Some(piece.text),
            (true, false) => None,
            (false, _) => Some(literal(&piece.text)),
        };
        if let Some(text) = text.filter(|text| writes && !text.is_empty()) {
            self.found
                .extend(locate(self.folder.as_deref(), &text, self.home));
        }
    }

    fn heredoc(&mut self) {
        let strip_tabs = self.take('-');
        self.skip_blanks();
        let delimiter = self.read_word();
        self.pending.push((delimiter.text, strip_tabs));
    }

    fn skip_bodies(&mut self) {
        for (delimiter, strip_tabs) in std::mem::take(&mut self.pending) {
            while self.peek().is_some() {
                let mut line = String::new();
                while let Some(c) = self.peek() {
                    self.at += 1;
                    if c == '\n' {
                        break;
                    }
                    line.push(c);
                }
                let compared = if strip_tabs {
                    line.trim_start_matches('\t')
                } else {
                    line.as_str()
                };
                if compared == delimiter {
                    break;
                }
            }
        }
    }

    fn word(&mut self) {
        let piece = self.read_word();
        let descriptor = !piece.quoted
            && !piece.text.is_empty()
            && piece.text.chars().all(|c| c.is_ascii_digit())
            && matches!(self.peek(), Some('>' | '<'));
        if !descriptor && (piece.quoted || !piece.text.is_empty()) {
            self.words.push(piece);
        }
    }

    // A `cd` the reader read sets the folder of the later segments; a redirect of the `cd` itself
    // is opened before it runs.
    fn end_segment(&mut self) {
        let words = std::mem::take(&mut self.words);
        if let [cd, dir] = words.as_slice()
            && cd.text == "cd"
        {
            let text = if dir.tilde {
                dir.text.clone()
            } else {
                literal(&dir.text)
            };
            self.folder = locate(self.folder.as_deref(), &text, self.home);
        }
    }

    fn read_word(&mut self) -> Piece {
        let mut piece = Piece {
            text: String::new(),
            quoted: false,
            tilde: false,
        };
        while let Some(c) = self.peek() {
            match c {
                ' ' | '\t' | '\n' | ';' | '&' | '|' | '<' | '>' => break,
                '\'' => {
                    self.at += 1;
                    piece.quoted = true;
                    while let Some(inside) = self.peek() {
                        self.at += 1;
                        if inside == '\'' {
                            break;
                        }
                        piece.text.push(inside);
                    }
                }
                '"' => {
                    piece.quoted = true;
                    if !self.skip_message() {
                        self.double_quoted(&mut piece.text);
                    }
                }
                '\\' => self.at += 2,
                plain => {
                    self.at += 1;
                    if piece.text.is_empty() && plain == '~' {
                        piece.tilde = true;
                    }
                    piece.text.push(plain);
                }
            }
        }
        piece
    }

    fn double_quoted(&mut self, text: &mut String) {
        self.at += 1;
        while let Some(c) = self.peek() {
            self.at += 1;
            match c {
                '"' => return,
                '\\' => match self.peek() {
                    Some(escaped @ ('"' | '\\' | '$' | '`')) => {
                        self.at += 1;
                        text.push(escaped);
                    }
                    Some('\n') => self.at += 1,
                    Some(_) | None => text.push('\\'),
                },
                other => text.push(other),
            }
        }
    }

    // The long message's body is text, whatever quotes or `>` it holds.
    fn skip_message(&mut self) -> bool {
        let rest: String = self
            .chars
            .get(self.at..)
            .unwrap_or_default()
            .iter()
            .collect();
        let Some((delimiter, body)) = rest
            .strip_prefix(MESSAGE_OPEN)
            .and_then(|open| open.split_once("'\n"))
        else {
            return false;
        };
        let close = format!("{delimiter}\n)\"");
        let after = body.strip_prefix(&close).or_else(|| {
            body.split_once(&format!("\n{close}"))
                .map(|(_body, after)| after)
        });
        let Some(after) = after else {
            return false;
        };
        self.at += rest.chars().count() - after.chars().count();
        true
    }
}

// The cwd is not judged for a file tool: the path is what the call changes.
pub(crate) fn judge(who: Guarded, call: &Call<'_>, ground: &Ground) -> Answer {
    match call {
        Call::Run(command, writes) => judge_run(who, command, writes, ground),
        Call::Write(path) => match region(path, ground) {
            Region::Foreign => writes_in(who, path),
            Region::Own | Region::Outside => Answer::Pass,
        },
    }
}

#[cfg(test)]
mod tests {
    use proptest::collection::vec;
    use proptest::prelude::*;

    use super::*;

    fn name() -> impl Strategy<Value = String> {
        "[a-z]{1,6}".prop_filter("a word the shell reader reads", |word| {
            !["pushd", "popd", "function"].contains(&word.as_str())
        })
    }

    fn strings(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|part| (*part).to_owned()).collect()
    }

    fn at(parts: &[String]) -> PathBuf {
        let mut path = PathBuf::from("/");
        path.extend(parts);
        path
    }

    // The own worktree, as the Agent tool or a slice session makes it, or none.
    fn own() -> impl Strategy<Value = Option<Vec<String>>> {
        prop_oneof![
            "a[0-9]{1,3}".prop_map(|id| Some(strings(&[
                "r",
                ".claude",
                "worktrees",
                &format!("agent-{id}")
            ]))),
            name().prop_map(|slice| Some(strings(&["r", ".shipit", "wt", &slice]))),
            Just(None),
        ]
    }

    #[derive(Debug, Clone, Copy)]
    enum Spot {
        Main,
        Git,
        Other,
        Sibling,
        Own,
        Outside(&'static str),
    }

    fn spot() -> impl Strategy<Value = (Spot, String, bool)> {
        (
            prop_oneof![
                1 => Just(Spot::Main),
                1 => Just(Spot::Git),
                1 => Just(Spot::Other),
                1 => Just(Spot::Sibling),
                3 => Just(Spot::Own),
                2 => proptest::sample::select(vec!["tmp", "home", "ra"]).prop_map(Spot::Outside),
            ],
            name(),
            any::<bool>(),
        )
    }

    // The folder a spot names, and whether the guard refuses it: built from the spot, never by
    // the guard's own region. "ra" shares a prefix with "r"; a sibling, with the own worktree.
    fn place(spot: &(Spot, String, bool), own: Option<&[String]>) -> (Vec<String>, bool) {
        let (spot, name, deeper) = spot;
        let tail = |mut parts: Vec<String>| {
            if *deeper {
                parts.push(name.clone());
            }
            parts
        };
        match spot {
            Spot::Main => (tail(strings(&["r"])), true),
            Spot::Git => (strings(&["r", ".git", name]), true),
            Spot::Other => (
                tail(strings(&[
                    "r",
                    ".claude",
                    "worktrees",
                    &format!("agent-b{name}"),
                ])),
                true,
            ),
            Spot::Sibling => match own {
                Some(own) => {
                    let mut parts = own.to_vec();
                    if let Some(last) = parts.last_mut() {
                        last.push('x');
                    }
                    (tail(parts), true)
                }
                None => (tail(strings(&["r", ".shipit", "wt", name])), true),
            },
            Spot::Own => match own {
                Some(own) => (tail(own.to_vec()), false),
                None => (
                    tail(strings(&["r", ".claude", "worktrees", "agent-a1"])),
                    true,
                ),
            },
            Spot::Outside(top) => (strings(&[top, name]), false),
        }
    }

    fn ground(own: Option<&[String]>, cwd: &[String], home: Option<&[String]>) -> Ground {
        Ground {
            main: PathBuf::from("/r"),
            own: own.map(at),
            cwd: at(cwd),
            home: home.map(at),
        }
    }

    // The parts as a path with noise a lexical resolve removes: "./" or "<junk>/../" before a part.
    fn spelled(parts: &[String], noise: &[u8], junk: &str) -> String {
        let mut text = String::new();
        for (index, part) in parts.iter().enumerate() {
            if index > 0 {
                text.push('/');
            }
            match noise.get(index).map(|draw| draw % 3) {
                Some(1) => text.push_str("./"),
                Some(2) => {
                    text.push_str(junk);
                    text.push_str("/../");
                }
                Some(_) | None => {}
            }
            text.push_str(part);
        }
        text
    }

    // Absolute, or relative to the folder: up to the root first, and past it `extra` times.
    fn from_folder(
        folder: &[String],
        parts: &[String],
        relative: bool,
        extra: usize,
        noise: &[u8],
        junk: &str,
    ) -> String {
        let tail = spelled(parts, noise, junk);
        if relative {
            format!("{}{tail}", "../".repeat(folder.len() + extra))
        } else {
            format!("/{tail}")
        }
    }

    // A Bash call as the hook makes it: the targets of its redirects next to the command.
    fn bash(who: Guarded, command: &str, ground: &Ground) -> Answer {
        let writes = write_targets(command, &ground.cwd, ground.home.as_deref());
        judge(who, &Call::Run(command, &writes), ground)
    }

    fn denies_naming(answer: &Answer, needle: &str) -> bool {
        matches!(answer, Answer::Deny(text) if text.contains(needle))
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn only_the_maker_and_the_work_reviewer_are_guarded(
            agent_type in proptest::option::of(prop_oneof![
                proptest::sample::select(vec![
                    "shipit:maker", "shipit:work-reviewer", "shipit:plan-reviewer", "shipit:reader",
                    "shipit:scout", "shipit:model-scout", "shipit:slice", "shipit:tester",
                    "general-purpose", "Explore",
                ]).prop_map(str::to_owned),
                "[a-z:-]{0,16}",
            ]),
        ) {
            let guarded = Guarded::of(agent_type.as_deref());
            let expected = match agent_type.as_deref() {
                Some("shipit:maker") => Some(Guarded::Maker),
                Some("shipit:work-reviewer") => Some(Guarded::WorkReviewer),
                Some(_) | None => None,
            };
            prop_assert_eq!(guarded, expected);
            prop_assert_eq!(
                guarded.map(Guarded::name),
                agent_type.as_deref().filter(|_| guarded.is_some())
            );
        }

        #[test]
        fn a_path_resolves_lexically_from_the_folder_and_home(
            base in vec(name(), 0..4),
            parts in vec(name(), 1..5),
            home in vec(name(), 0..3),
            noise in vec(any::<u8>(), 0..8),
            junk in name(),
            extra in 0usize..3,
        ) {
            prop_assert_eq!(normalize(Path::new("/r/w/a/./b/../c")), PathBuf::from("/r/w/a/c"));
            prop_assert_eq!(normalize(Path::new("/../..")), PathBuf::from("/"));
            prop_assert_eq!(
                resolve(Path::new("/r/w"), "a/./b/../c", None),
                Some(PathBuf::from("/r/w/a/c"))
            );
            let tail = spelled(&parts, &noise, &junk);
            prop_assert_eq!(normalize(Path::new(&format!("/{tail}"))), at(&parts));
            prop_assert_eq!(resolve(&at(&base), &format!("/{tail}"), None), Some(at(&parts)));
            let mut below = base.clone();
            below.extend(parts.iter().cloned());
            prop_assert_eq!(resolve(&at(&base), &tail, None), Some(at(&below)));
            let climbed = from_folder(&base, &parts, true, extra, &noise, &junk);
            prop_assert_eq!(resolve(&at(&base), &climbed, None), Some(at(&parts)));
            let mut in_home = home.clone();
            in_home.extend(parts.iter().cloned());
            let tilde = format!("~/{tail}");
            prop_assert_eq!(resolve(&at(&base), &tilde, Some(&at(&home))), Some(at(&in_home)));
            prop_assert_eq!(resolve(&at(&base), &tilde, None), None);
        }

        #[test]
        fn a_write_is_refused_iff_its_region_is_inside_the_project_and_outside_its_own_worktree(
            own in own(),
            at_cwd in spot(),
            at_path in spot(),
            relative in any::<bool>(),
            extra in 0usize..3,
            noise in vec(any::<u8>(), 0..8),
            junk in name(),
        ) {
            let (cwd, _) = place(&at_cwd, own.as_deref());
            let (path, foreign) = place(&at_path, own.as_deref());
            let ground = ground(own.as_deref(), &cwd, None);
            let given = from_folder(&cwd, &path, relative, extra, &noise, &junk);
            let written = normalize(&ground.cwd.join(given));
            let answer = judge(Guarded::Maker, &Call::Write(&written), &ground);
            if foreign {
                let needle = format!("({});", at(&path).display());
                prop_assert!(denies_naming(&answer, &needle));
            } else {
                prop_assert_eq!(answer, Answer::Pass);
            }
        }

        #[test]
        fn a_run_is_refused_iff_its_folder_or_a_cd_is_inside_the_project_and_outside_its_own_worktree(
            own in own(),
            at_cwd in spot(),
            at_dir in spot(),
            form in 0u8..6,
            how in 0u8..3,
            home_at in 0u8..3,
            extra in 0usize..3,
            noise in vec(any::<u8>(), 0..8),
            junk in name(),
        ) {
            let (mut cwd, mut cwd_foreign) = place(&at_cwd, own.as_deref());
            let home = match home_at {
                0 => None,
                1 => Some(strings(&["r"])),
                _ => Some(strings(&["home", "u"])),
            };
            // The folder a cd sets, as the command spells it, and the folder refused for it.
            let (dir, dir_refused) = if how == 2 {
                let name = at_dir.1.clone();
                let refused = home.as_ref().filter(|_| home_at == 1).map(|home| {
                    let mut parts = home.clone();
                    parts.push(name.clone());
                    parts
                });
                (format!("~/{name}"), refused)
            } else {
                let (path, foreign) = place(&at_dir, own.as_deref());
                let dir = from_folder(&cwd, &path, how == 1, extra, &noise, &junk);
                (dir, foreign.then_some(path))
            };
            let (command, refused) = match (form, own.as_ref().and_then(|own| own.last())) {
                (1, _) => (format!("cd {dir} && printf x > f"), dir_refused),
                (2, _) => (format!("cd {dir}; ls"), dir_refused),
                (3, Some(last)) => {
                    cwd = own.clone().unwrap_or_default();
                    cwd_foreign = false;
                    (format!("cd .. && cd {last} && ls"), None)
                }
                (4, _) => (String::new(), None),
                // A cd that is not the first word is not followed: the known issue.
                (5, _) => (format!("X=1 cd {dir} && ls"), None),
                (_, _) => ("printf x > f".to_owned(), None),
            };
            let refused = if cwd_foreign { Some(cwd.clone()) } else { refused };
            let ground = ground(own.as_deref(), &cwd, home.as_deref());
            let answer = bash(Guarded::WorkReviewer, &command, &ground);
            if let Some(folder) = refused {
                let needle = format!("runs in {}.", at(&folder).display());
                prop_assert!(denies_naming(&answer, &needle));
            } else {
                prop_assert_eq!(answer, Answer::Pass);
            }
        }

        #[test]
        fn a_redirect_writes_the_path_its_target_names_and_is_judged_as_a_write_of_it(
            own in own(),
            at_cd in proptest::option::of(spot()),
            at_path in spot(),
            op in proptest::sample::select(vec![">", ">>", "1>", "2>", "&>", "&>>", ">&", "2>>"]),
            form in 0u8..3,
            quote in 0u8..3,
            relative in any::<bool>(),
            extra in 0usize..3,
            noise in vec(any::<u8>(), 0..8),
            junk in name(),
        ) {
            let cwd = own.clone().unwrap_or_else(|| strings(&["tmp", "w"]));
            // A cd first, to a folder that is not refused for itself, and the target from there.
            let (folder, cd) = match at_cd.map(|at| place(&at, own.as_deref())) {
                Some((dir, false)) => {
                    let spelled = from_folder(&cwd, &dir, relative, extra, &noise, &junk);
                    (dir, format!("cd {spelled} && "))
                }
                Some((_, true)) | None => (cwd.clone(), String::new()),
            };
            let (path, foreign) = place(&at_path, own.as_deref());
            let target = from_folder(&folder, &path, relative, extra, &noise, &junk);
            let target = match quote {
                0 => target,
                1 => format!("'{target}'"),
                _ => format!("\"{target}\""),
            };
            // A descriptor, a read and a heredoc's body write nothing.
            let command = match form {
                0 => format!("{cd}printf x {op} {target}"),
                1 => format!("{cd}printf x {op}{target} 2>&1 < in"),
                _ => format!("{cd}cat {op} {target} <<'EOF'\nx\ny > /r/README.md\nEOF\nls"),
            };
            let ground = ground(own.as_deref(), &cwd, None);
            prop_assert_eq!(
                write_targets(&command, &ground.cwd, None),
                vec![at(&path)],
                "{}",
                command
            );
            let answer = bash(Guarded::Maker, &command, &ground);
            prop_assert_eq!(&answer, &judge(Guarded::Maker, &Call::Write(&at(&path)), &ground));
            if foreign {
                let needle = format!("({});", at(&path).display());
                prop_assert!(denies_naming(&answer, &needle));
            } else {
                prop_assert_eq!(answer, Answer::Pass);
            }
            // A target the reader cannot read is not judged: the known issue.
            let unread = format!("printf x > \"$D\"/{}", at(&path).display());
            prop_assert!(write_targets(&unread, &ground.cwd, None).is_empty());
        }

        #[test]
        fn git_dash_c_and_work_tree_run_git_in_the_folder_they_name(
            own in own(),
            at_dir in spot(),
            flag in proptest::sample::select(vec![
                "-C ", "--work-tree ", "--work-tree=", "-c x=y -C ", "--no-pager -C ",
            ]),
            relative in any::<bool>(),
            extra in 0usize..3,
            noise in vec(any::<u8>(), 0..8),
            junk in name(),
        ) {
            let cwd = own.clone().unwrap_or_else(|| strings(&["tmp", "w"]));
            let (path, foreign) = place(&at_dir, own.as_deref());
            let dir = from_folder(&cwd, &path, relative, extra, &noise, &junk);
            let ground = ground(own.as_deref(), &cwd, None);
            // A second -C is taken from the folder of the first.
            let chained = format!("git -C / -C {} status", spelled(&path, &noise, &junk));
            for command in [format!("git {flag}{dir} status"), chained] {
                let answer = bash(Guarded::Maker, &command, &ground);
                if foreign {
                    let needle = format!("runs in {}.", at(&path).display());
                    prop_assert!(denies_naming(&answer, &needle), "{}", command);
                } else {
                    prop_assert_eq!(answer, Answer::Pass, "{}", command);
                }
            }
            // After the subcommand, -C is the subcommand's own option.
            prop_assert_eq!(bash(Guarded::Maker, &format!("git log -C {dir}"), &ground), Answer::Pass);
        }

        #[test]
        fn a_readable_git_worktree_add_is_refused_and_an_unreadable_one_warns(
            before in proptest::option::of(prop_oneof![Just("ls"), Just("printf x")]),
            assign in any::<bool>(),
            folder in proptest::option::of(name()),
            target in name(),
            spot in any::<proptest::sample::Index>(),
        ) {
            let own = strings(&["r", ".claude", "worktrees", "agent-a1"]);
            let ground = ground(Some(&own), &own, None);
            let run = |command: &str| bash(Guarded::WorkReviewer, command, &ground);
            let mut words = Vec::new();
            if let Some(before) = before {
                words.extend(strings(&[before, "&&"]));
            }
            if assign {
                words.push("X=1".to_owned());
            }
            words.push("git".to_owned());
            if let Some(folder) = &folder {
                words.extend(strings(&["-C", folder]));
            }
            words.extend(strings(&["worktree", "add", &target]));
            prop_assert!(denies_naming(&run(&words.join(" ")), "never makes a worktree:"));
            words.insert(spot.index(words.len() + 1), "$X".to_owned());
            prop_assert!(matches!(run(&words.join(" ")), Answer::Warn(_)));
            let passing = [
                "git worktree list".to_owned(),
                format!("git worktree remove {target}"),
                format!("git -C worktree add {target}"),
                "git log --grep worktree add".to_owned(),
                "echo git worktree add x".to_owned(),
                "echo 'git worktree add'".to_owned(),
                format!("git switch --detach {target}"),
                // Run through another program, git is not seen: the known issue.
                format!("env git worktree add {target}"),
            ];
            for command in passing {
                prop_assert_eq!(run(&command), Answer::Pass);
            }
        }
    }
}
