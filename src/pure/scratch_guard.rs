// The scratch guard's decision, by who runs a call, where it runs and what it changes (DW4:
// never by a command's form). A maker or a work reviewer works in its own worktree or outside the
// project, never in the owner's main working copy or another worktree, and never makes a worktree.

use std::path::{Component, Path, PathBuf};

use crate::pure::claude_hook::{Answer, MAKER, WORK_REVIEWER};
use crate::pure::shell_words::{
    Parse, Segment, leading_program, parse, program, raw_words_unquoted,
};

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

// Where the shell takes a path word of a readable command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Reach {
    At(PathBuf),
    // A glob, a brace or a `~user` makes it some path under this folder.
    Under(PathBuf),
}

impl Reach {
    pub(crate) fn map(self, real: impl Fn(&Path) -> PathBuf) -> Self {
        match self {
            Self::At(path) => Self::At(real(&path)),
            Self::Under(folder) => Self::Under(real(&folder)),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Call<'a> {
    // The command, and the files its redirects write (`write_targets`, made real by the edge).
    Run(&'a str, &'a [Reach]),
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

const GLOB: [char; 3] = ['*', '?', '['];

// The `..` a word climbs after its first expanded part. A brace sequence such as `{a..z}` makes
// names, never a step up; a brace list may (`{..,x}`).
fn steps_up(rest: &str) -> usize {
    rest.split('{')
        .enumerate()
        .map(|(index, piece)| {
            let counted = match piece.split_once('}') {
                Some((inside, tail)) if index > 0 && !inside.contains([',', '/']) => tail,
                Some(_) | None => piece,
            };
            counted.matches("..").count()
        })
        .sum()
}

// Past a glob (and, in a redirect target the reader does not check, a brace) the shell may take a
// word to any path under the folder its fixed part names, less one folder for each `..` after it.
// A word that starts with a brace and holds a `/` may be made absolute.
fn reach(base: Option<&Path>, text: &str, home: Option<&Path>, braces: bool) -> Option<Reach> {
    let expands = |part: &str| part.contains(GLOB) || (braces && part.contains('{'));
    if braces && text.starts_with('{') && text.contains('/') {
        return Some(Reach::Under(PathBuf::from("/")));
    }
    let parts: Vec<&str> = text.split('/').collect();
    let Some(first) = parts.iter().position(|part| expands(part)) else {
        return locate(base, text, home).map(Reach::At);
    };
    let (fixed, rest) = parts.split_at(first);
    let folder = if fixed.is_empty() {
        base?.to_path_buf()
    } else {
        locate(base, &format!("{}/", fixed.join("/")), home)?
    };
    let steps = if braces {
        steps_up(&rest.join("/"))
    } else {
        rest.iter().filter(|part| **part == "..").count()
    };
    Some(Reach::Under((0..steps).fold(folder, |folder, _step| {
        folder
            .parent()
            .map_or_else(|| PathBuf::from("/"), Path::to_path_buf)
    })))
}

// The paths a word may name: the word itself (a quoted `~/` is a folder called `~`), the value after
// each `=` or `:` (`of=<path>`, a list such as `PATH`, where the shell takes `~/` as the home
// folder) and a value glued to a one-letter option (`-o<path>`). An option, or a word whose first
// part holds the `=` or `:`, is not read whole: its `..` would climb out of a folder no one
// named. A word with a line break is a message, not a path.
fn path_pieces(word: &str) -> Vec<String> {
    if word.contains('\n') {
        return Vec::new();
    }
    let first = word.split('/').next().unwrap_or_default();
    let mut pieces = Vec::new();
    if !word.starts_with('-') && !first.contains(['=', ':']) {
        pieces.push(literal(word));
    }
    pieces.extend(word.split(['=', ':']).skip(1).map(str::to_owned));
    let glued = word
        .strip_prefix('-')
        .filter(|rest| !rest.starts_with('-'))
        .and_then(|rest| {
            let mut chars = rest.chars();
            chars.next()?;
            Some(chars.as_str())
        });
    pieces.extend(glued.map(literal));
    pieces.retain(|piece| !piece.is_empty());
    pieces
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

// The shell looks a `cd` folder whose first part is a name (not `/`, `.` or `..`) up in CDPATH, and
// a command that names CDPATH may set it: where such a `cd` goes cannot be told. An inherited
// CDPATH is not seen (a known gap).
fn cd_through_cdpath(segments: &[Segment]) -> Option<&str> {
    if !segments
        .iter()
        .flat_map(|segment| &segment.words)
        .any(|word| word.contains("CDPATH"))
    {
        return None;
    }
    segments
        .iter()
        .filter(|segment| changes_folder(segment))
        .flat_map(|segment| {
            segment
                .words
                .iter()
                .skip_while(|word| program(word) != "cd")
                .skip(1)
        })
        .find(|dir| {
            matches!(
                Path::new(dir.as_str()).components().next(),
                Some(Component::Normal(_))
            )
        })
        .map(String::as_str)
}

// Where a git segment runs. `git -C <dir>`, `--work-tree <dir>` and `--git-dir <dir>`, and a
// `GIT_WORK_TREE=` or `GIT_DIR=` before git, run git in that folder, as a `cd` would; each `-C` is
// taken from the one before, and git reads a relative `GIT_DIR` after it has gone there. Only
// git's own options count, not those after its subcommand, whose paths git takes from the folder
// of the last `-C`. The shell takes `~/` as the home folder in a `NAME=value` word only.
struct GitRun {
    folders: Vec<PathBuf>,
    folder: Option<PathBuf>,
    subcommand: usize,
    // The words judged as folders, so not again as paths.
    values: Vec<usize>,
}

fn git_run(words: &[String], base: Option<&Path>, home: Option<&Path>) -> Option<GitRun> {
    let mut rest = words.iter().map(String::as_str);
    if leading_program(&mut rest) != Some("git") {
        return None;
    }
    let start = words.len().saturating_sub(rest.len());
    let mut values = Vec::new();
    let mut set = Vec::new();
    for (index, word) in words.iter().enumerate().take(start.saturating_sub(1)) {
        if let Some(dir) = word
            .strip_prefix("GIT_WORK_TREE=")
            .or_else(|| word.strip_prefix("GIT_DIR="))
        {
            set.push(dir);
            values.push(index);
        }
    }
    let mut folder = base.map(Path::to_path_buf);
    let mut bases = vec![folder.clone()];
    let mut folders = Vec::new();
    let mut at = start;
    while let Some(word) = words.get(at).map(String::as_str) {
        let next = words.get(at + 1).map(String::as_str);
        if word == "-C" {
            folder = next.and_then(|dir| locate(folder.as_deref(), &literal(dir), home));
            folders.extend(folder.clone());
            bases.push(folder.clone());
            values.push(at + 1);
            at += 2;
        } else if let Some(tree) = word
            .strip_prefix("--work-tree=")
            .or_else(|| word.strip_prefix("--git-dir="))
        {
            folders.extend(locate(folder.as_deref(), &literal(tree), home));
            values.push(at);
            at += 1;
        } else if matches!(word, "--work-tree" | "--git-dir") {
            folders.extend(next.and_then(|tree| locate(folder.as_deref(), &literal(tree), home)));
            values.push(at + 1);
            at += 2;
        } else if VALUED.contains(&word) {
            at += 2;
        } else if word.starts_with('-') {
            at += 1;
        } else {
            break;
        }
    }
    for dir in set {
        folders.extend(
            bases
                .iter()
                .filter_map(|base| locate(base.as_deref(), dir, home)),
        );
    }
    Some(GitRun {
        folders,
        folder,
        subcommand: at,
        values,
    })
}

fn git_folders(words: &[String], base: Option<&Path>, home: Option<&Path>) -> Vec<PathBuf> {
    git_run(words, base, home).map_or_else(Vec::new, |git| git.folders)
}

// A `cd` the reader follows is judged as a folder; every other word as a path, from the folder its
// segment runs in, or for git's subcommand from the folder git runs in.
fn named_path(segment: &Segment, here: Option<&Path>, ground: &Ground) -> Option<PathBuf> {
    let home = ground.home.as_deref();
    let git = git_run(&segment.words, here, home);
    segment
        .words
        .iter()
        .enumerate()
        .filter(|(index, _word)| !git.as_ref().is_some_and(|git| git.values.contains(index)))
        .flat_map(|(index, word)| {
            let base = match &git {
                Some(git) if index >= git.subcommand => git.folder.clone(),
                Some(_) | None => here.map(Path::to_path_buf),
            };
            path_pieces(word)
                .into_iter()
                .map(move |piece| (base.clone(), piece))
        })
        .find_map(|(base, piece)| {
            let reached = reach(base.as_deref(), &piece, home, false)?;
            foreign(&reached, ground, false)
        })
}

// The path a refusal names. A redirect may also land in the main working copy from a folder above
// it (`/p/shipi?`); a word only from a folder inside the project, so a regular expression such as
// `/a.*/` is not refused (a known gap).
fn foreign(reach: &Reach, ground: &Ground, from_above: bool) -> Option<PathBuf> {
    match reach {
        Reach::At(path) | Reach::Under(path) if region(path, ground) == Region::Foreign => {
            Some(path.clone())
        }
        Reach::Under(folder) if from_above && ground.main.starts_with(folder) => {
            Some(ground.main.clone())
        }
        Reach::At(_) | Reach::Under(_) => None,
    }
}

fn writes_in(who: Guarded, path: &Path) -> Answer {
    Answer::Deny(format!(
        "ShipIt: {} never writes in the owner's main working copy or another worktree ({}); write in its own worktree, or outside the project (docs/claude-code.md, Scratch guard).",
        who.name(),
        path.display()
    ))
}

fn names(who: Guarded, path: &Path) -> Answer {
    Answer::Deny(format!(
        "ShipIt: {} never reads or changes the owner's main working copy or another worktree, and this command names {}; work in its own worktree, or outside the project (docs/claude-code.md, Scratch guard).",
        who.name(),
        path.display()
    ))
}

fn cd_by_cdpath(who: Guarded, dir: &str) -> Answer {
    Answer::Deny(format!(
        "ShipIt: {} never runs cd {dir} in a command that names CDPATH: the shell may look the folder up there, so ShipIt cannot tell where it runs; write cd ./{dir} or a full path (docs/claude-code.md, Scratch guard).",
        who.name()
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
fn judge_run(who: Guarded, command: &str, writes: &[Reach], ground: &Ground) -> Answer {
    if region(&ground.cwd, ground) == Region::Foreign {
        return runs_in(who, &ground.cwd);
    }
    let ran = judge_command(who, command, ground);
    match ran {
        Answer::Deny(_) => ran,
        Answer::Pass | Answer::Warn(_) => writes
            .iter()
            .find_map(|reach| foreign(reach, ground, true))
            .map_or(ran, |path| writes_in(who, &path)),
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
            if let Some(dir) = cd_through_cdpath(&segments) {
                return cd_by_cdpath(who, dir);
            }
            let here = |segment: &Segment| match segment.dir.as_deref() {
                Some(dir) => resolve(&ground.cwd, dir, home),
                None => Some(ground.cwd.clone()),
            };
            let ran = segments
                .iter()
                .filter(|segment| !changes_folder(segment))
                .flat_map(|segment| {
                    let here = here(segment);
                    let git = git_folders(&segment.words, here.as_deref(), home);
                    segment.dir.as_ref().and(here).into_iter().chain(git)
                })
                .find(|folder| region(folder, ground) == Region::Foreign);
            if let Some(folder) = ran {
                return runs_in(who, &folder);
            }
            segments
                .iter()
                .filter(|segment| segment.words.first().map(String::as_str) != Some("cd"))
                .find_map(|segment| named_path(segment, here(segment).as_deref(), ground))
                .map_or(Answer::Pass, |path| names(who, &path))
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
// no `$` expansion and no group, a `cd` only where it can be followed); the reader does not check a
// target for a glob, a brace or a tilde, so `reach` does. An unreadable command has no target read
// with certainty (a known gap).
pub(crate) fn write_targets(command: &str, cwd: &Path, home: Option<&Path>) -> Vec<Reach> {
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
    found: Vec<Reach>,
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

    fn run(mut self) -> Vec<Reach> {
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

    // `>&` writes a file unless its word names a descriptor (`2>&1`, `>&-`). A bare `~` or `~/` is
    // the home folder; another bare tilde (`~user`, `~+`, `~-`) names a folder ShipIt does not
    // read, so the target may be anywhere.
    fn target(&mut self, op: Op) {
        self.skip_blanks();
        let piece = self.read_word();
        let descriptor = piece.text == "-" || piece.text.chars().all(|c| c.is_ascii_digit());
        let writes = match op {
            Op::Write => true,
            Op::Duplicate => !descriptor,
            Op::Read => false,
        };
        if !writes || piece.text.is_empty() {
            return;
        }
        let reached = if !piece.tilde {
            reach(
                self.folder.as_deref(),
                &literal(&piece.text),
                self.home,
                true,
            )
        } else if piece.text == "~" {
            self.home.map(|home| Reach::At(home.to_path_buf()))
        } else if piece.text.starts_with("~/") {
            reach(self.folder.as_deref(), &piece.text, self.home, true)
        } else {
            Some(Reach::Under(PathBuf::from("/")))
        };
        self.found.extend(reached);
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
            let runs = |folder: &[String]| format!("runs in {}.", at(folder).display());
            let (command, needle) = match (form, own.as_ref().and_then(|own| own.last())) {
                (1, _) => (format!("cd {dir} && printf x > f"), dir_refused.map(|dir| runs(&dir))),
                (2, _) => (format!("cd {dir}; ls"), dir_refused.map(|dir| runs(&dir))),
                (3, Some(last)) => {
                    cwd = own.clone().unwrap_or_default();
                    cwd_foreign = false;
                    (format!("cd .. && cd {last} && ls"), None)
                }
                (4, _) => (String::new(), None),
                // A cd that is not the first word is not followed; its folder is a word the
                // command names. With a tilde it is not read at all: the known issue.
                (5, _) => (
                    format!("X=1 cd {dir} && ls"),
                    dir_refused
                        .filter(|_| how != 2)
                        .map(|dir| format!("names {};", at(&dir).display())),
                ),
                (_, _) => ("printf x > f".to_owned(), None),
            };
            let needle = if cwd_foreign { Some(runs(&cwd)) } else { needle };
            let ground = ground(own.as_deref(), &cwd, home.as_deref());
            let answer = bash(Guarded::WorkReviewer, &command, &ground);
            if let Some(needle) = needle {
                prop_assert!(denies_naming(&answer, &needle), "{}", command);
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
                vec![Reach::At(at(&path))],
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
                "-C ", "--work-tree ", "--work-tree=", "-c x=y -C ", "--no-pager -C ", "--git-dir ",
                "--git-dir=",
            ]),
            set in proptest::sample::select(vec!["GIT_WORK_TREE=", "GIT_DIR=", "X=1 GIT_DIR="]),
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
            let commands = [format!("git {flag}{dir} status"), format!("{set}{dir} git status"), chained];
            for command in commands {
                let answer = bash(Guarded::Maker, &command, &ground);
                if foreign {
                    let needle = format!("runs in {}.", at(&path).display());
                    prop_assert!(denies_naming(&answer, &needle), "{}", command);
                } else {
                    prop_assert_eq!(answer, Answer::Pass, "{}", command);
                }
            }
            // After the subcommand, -C is the subcommand's own option; its folder is a word the
            // command names.
            let answer = bash(Guarded::Maker, &format!("git log -C {dir}"), &ground);
            if foreign {
                let needle = format!("names {};", at(&path).display());
                prop_assert!(denies_naming(&answer, &needle));
            } else {
                prop_assert_eq!(answer, Answer::Pass);
            }
            // A relative GIT_DIR is read after git has gone to its -C folder.
            let relative_dir = spelled(&path, &noise, &junk);
            let answer = bash(Guarded::Maker, &format!("GIT_DIR={relative_dir} git -C / status"), &ground);
            if foreign {
                let needle = format!("runs in {}.", at(&path).display());
                prop_assert!(denies_naming(&answer, &needle));
            }
        }

        #[test]
        fn a_readable_word_that_names_a_path_in_the_project_outside_its_own_worktree_is_refused(
            own in own(),
            at_path in spot(),
            program in proptest::sample::select(vec![
                "cat", "rm -rf", "sed -i s/a/b/", "cp x", "tee -a", "X=1 cd", "env git -C", "ls -C",
            ]),
            glue in proptest::sample::select(vec!["", "of=", "--file=", "-o", "a:", "X=y:"]),
            relative in any::<bool>(),
            extra in 0usize..3,
            noise in vec(any::<u8>(), 0..8),
            junk in name(),
        ) {
            let cwd = own.clone().unwrap_or_else(|| strings(&["tmp", "w"]));
            let (path, foreign) = place(&at_path, own.as_deref());
            let word = from_folder(&cwd, &path, relative, extra, &noise, &junk);
            let ground = ground(own.as_deref(), &cwd, None);
            // A glob is judged by the folder before it.
            for command in [format!("{program} {glue}{word}"), format!("{program} {word}/*.md")] {
                let answer = bash(Guarded::Maker, &command, &ground);
                if foreign {
                    let needle = format!("names {};", at(&path).display());
                    prop_assert!(denies_naming(&answer, &needle), "{}", command);
                } else {
                    prop_assert_eq!(answer, Answer::Pass, "{}", command);
                }
            }
            // A glob whose folder is above the project, as in a regular expression, and a long
            // message are not judged: the known issue.
            let passing = [
                "sed -n '/a.*/p' f".to_owned(),
                format!("cat /*/{}", path.join("/")),
                format!("git commit -m \"$(cat <<'EOF'\nx\n{}\nEOF\n)\"", at(&path).display()),
            ];
            for command in passing {
                prop_assert_eq!(bash(Guarded::Maker, &command, &ground), Answer::Pass, "{}", command);
            }
        }

        #[test]
        fn a_redirect_target_the_shell_expands_is_refused_where_it_may_land_in_the_project(
            own in own(),
            at_path in spot(),
            cut in any::<proptest::sample::Index>(),
            how in 0u8..5,
            relative in any::<bool>(),
            extra in 0usize..3,
            user in name(),
        ) {
            let cwd = own.clone().unwrap_or_else(|| strings(&["tmp", "w"]));
            let (path, _) = place(&at_path, own.as_deref());
            let cut = cut.index(path.len());
            // The part at the cut, as a pattern the shell expands back to it.
            let mut parts = path.clone();
            if let Some(part) = parts.get_mut(cut) {
                let mut chars = part.chars();
                let first = chars.next().unwrap_or('x');
                let rest = chars.as_str().to_owned();
                *part = match how {
                    0 => format!("{part}*"),
                    1 => format!("[{first}]{rest}"),
                    2 => format!("{{{first}..{first}}}{rest}"),
                    3 => format!("{{{first},{first}}}{rest}"),
                    _ => format!("?{rest}"),
                };
            }
            let target = from_folder(&cwd, &parts, relative, extra, &[], "");
            let ground = ground(own.as_deref(), &cwd, None);
            let command = format!("printf x > {target}");
            let fixed = path.get(..cut).unwrap_or_default().to_vec();
            prop_assert_eq!(
                write_targets(&command, &ground.cwd, None),
                vec![Reach::Under(at(&fixed))],
                "{}",
                command
            );
            // Refused when the fixed folder is in the rest of the project, or holds the main
            // working copy ("/" here), which it then names.
            let main = strings(&["r"]);
            let inside = fixed.starts_with(&main)
                && !own.as_ref().is_some_and(|own| fixed.starts_with(own));
            let answer = bash(Guarded::Maker, &command, &ground);
            if inside {
                let needle = format!("({});", at(&fixed).display());
                prop_assert!(denies_naming(&answer, &needle));
            } else if fixed.is_empty() {
                prop_assert!(denies_naming(&answer, "(/r);"));
            } else {
                prop_assert_eq!(answer, Answer::Pass);
            }
            // A tilde with a user name may be any home folder.
            let tilde = bash(Guarded::Maker, &format!("printf x > ~{user}/f"), &ground);
            prop_assert!(denies_naming(&tilde, "(/r);"));
        }

        #[test]
        fn a_cd_to_a_bare_name_is_refused_in_a_command_that_names_cdpath(
            a in name(),
            b in name(),
            mention in proptest::sample::select(vec![
                "export CDPATH=/x; ", "CDPATH=/x ", "unset CDPATH; ", "printf -v CDPATH /x; ",
            ]),
            form in 0u8..3,
        ) {
            let own = strings(&["r", ".claude", "worktrees", "agent-a1"]);
            let ground = ground(Some(&own), &own, None);
            let run = |command: &str| bash(Guarded::Maker, command, &ground);
            let bare = match form {
                0 => a.clone(),
                1 => format!("{a}/{b}"),
                _ => format!(".{a}"),
            };
            let needle = format!("never runs cd {bare} in a command that names CDPATH");
            let refused = run(&format!("{mention}cd {bare} && ls"));
            prop_assert!(denies_naming(&refused, &needle));
            prop_assert_eq!(run(&format!("cd {bare} && ls")), Answer::Pass);
            for dir in [format!("./{a}"), format!("/tmp/{a}")] {
                prop_assert_eq!(run(&format!("{mention}cd {dir} && ls")), Answer::Pass);
            }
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
