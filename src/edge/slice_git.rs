use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::io::Write;
use std::path::Path;

use serde_json::Value;

use crate::edge::base::settle_base;
use crate::edge::git::Git;
use crate::edge::places::{Goals, Repo};
use crate::edge::private_map::map_hash;
use crate::edge::records::build_plan_path;
use crate::edge::stands_on::read_below;
use crate::edge::store::{check_receipt_path, read_json};
use crate::pure::base::BaseRef;
use crate::pure::branch::slice_branch;
use crate::pure::failure::Failure;
use crate::pure::goal::GoalName;
use crate::pure::messages::{NO_FILE, say};
use crate::pure::receipt::{Counted, Oid, SetupUsed, Stale, judged_receipt, recorded_map};
use crate::pure::review::{ReceiptKind, check_base};
use crate::pure::roadmap::SliceName;
use crate::pure::setup::{Setup, read_setup, setup_label};
use crate::pure::state::Listed;
use crate::pure::tree_listing::{kind_of, tree_oid, with_entry};
use crate::pure::work::{UNCOMMITTED, hidden_paths, hidden_refusal};

// The hash git gives the bytes of the file as they are, so a plan or a roadmap is keyed by what
// the reviewer read and not by any filter of the project.
pub(crate) fn file_hash(git: &Git, path: &Path) -> Result<Oid, Failure> {
    git.output(&[
        OsStr::new("hash-object"),
        OsStr::new("--no-filters"),
        OsStr::new("--"),
        path.as_os_str(),
    ])
    .ok()
    .and_then(|bytes| Oid::parse(String::from_utf8_lossy(&bytes).trim()))
    .ok_or_else(|| Failure::usage(say(NO_FILE, &[("path", &path.display())])))
}

// Fed on stdin, which git hashes as the bytes are, as `file_hash` does.
pub(crate) fn bytes_hash(git: &Git, bytes: &[u8]) -> Result<Oid, Failure> {
    written(git, &["hash-object", "--stdin"], bytes)
        .ok_or_else(|| Failure::usage("cannot hash the bytes given to git hash-object"))
}

// The ranks and limits are the base branch's word: a branch never judges itself with its own.
// A base with no setup file is the adoption, and the branch's own setup is the policy.
pub(crate) fn load_policy(
    git: &Git,
    head: Setup,
    err: &mut dyn Write,
) -> Result<(Setup, BaseRef), Failure> {
    let (_base, base_ref, flow) = settle_base(git, head.gate.base.clone(), false, err)?;
    let Some(flow) = flow else {
        writeln!(
            err,
            "shipit: the policy is this branch's own setup (adoption)"
        )
        .ok();
        return Ok((head, base_ref));
    };
    let policy =
        read_setup(&setup_label(&base_ref.to_string()), flow.table()).map_err(Failure::usage)?;
    Ok((policy, base_ref))
}

// The local branch, else origin's: a slice another clone pushed can be reviewed here.
pub(crate) fn branch_tip(git: &Git, branch: &str) -> Option<Oid> {
    ["refs/heads/", "refs/remotes/origin/"]
        .iter()
        .find_map(|prefix| git.commit_of(OsStr::new(&format!("{prefix}{branch}"))))
}

pub(crate) fn merge_base(git: &Git, a: &Oid, b: &Oid) -> Option<Oid> {
    let bytes = git
        .output(&[
            OsStr::new("merge-base"),
            OsStr::new("--end-of-options"),
            OsStr::new(a.as_str()),
            OsStr::new(b.as_str()),
        ])
        .ok()?;
    Oid::parse(String::from_utf8_lossy(&bytes).trim())
}

// The commit, then its parents.
pub(crate) fn parents(git: &Git, commit: &Oid) -> Result<Vec<Oid>, Failure> {
    let bytes = git
        .output(&[
            OsStr::new("rev-list"),
            OsStr::new("--parents"),
            OsStr::new("-n"),
            OsStr::new("1"),
            OsStr::new(commit.as_str()),
        ])
        .map_err(|_why| Failure::usage(format!("cannot read the parents of {commit}")))?;
    Ok(String::from_utf8_lossy(&bytes)
        .split_whitespace()
        .skip(1)
        .filter_map(Oid::parse)
        .collect())
}

// Every option is given, so that no setting of the user's (prefixes, renames, an external
// diff program, colour, a relative path) changes the bytes the id is made from.
const PATCH_OPTIONS: [&str; 15] = [
    "--no-ext-diff",
    "--no-textconv",
    "--no-color",
    "--no-relative",
    "--no-renames",
    "--ignore-submodules=none",
    "--submodule=short",
    "--binary",
    "--full-index",
    "-U3",
    "--inter-hunk-context=0",
    "--diff-algorithm=myers",
    "--indent-heuristic",
    "--src-prefix=a/",
    "--dst-prefix=b/",
];

// `git <command> <options> <rest>`, for `diff` or for `log -p`: the ids of both agree.
pub(crate) fn patch_args<'a, const N: usize>(
    command: &'a str,
    rest: [&'a str; N],
) -> Vec<&'a OsStr> {
    ["-c", "core.quotePath=true", command]
        .into_iter()
        .chain(PATCH_OPTIONS)
        .chain(rest)
        .map(OsStr::new)
        .collect()
}

// None for no change at all.
pub(crate) fn patch_id(git: &Git, from: &Oid, to: &Oid) -> Result<Option<Oid>, Failure> {
    let cannot = || Failure::usage(format!("cannot read the change from {from} to {to}"));
    let diff = git
        .output(&patch_args("diff", [from.as_str(), to.as_str()]))
        .map_err(|_why| cannot())?;
    if diff.is_empty() {
        return Ok(None);
    }
    let ids = git
        .output_fed(
            &[OsStr::new("patch-id"), OsStr::new("--stable")],
            Some(&diff),
        )
        .map_err(|_why| cannot())?;
    let text = String::from_utf8_lossy(&ids);
    Ok(text.split_whitespace().next().and_then(Oid::parse))
}

// A fast-forward leaves the commit on the first-parent line of the base; a commit that a merge
// brought in as its second parent is not on it.
pub(crate) fn on_first_parent_line(git: &Git, commit: &Oid, tip: &Oid) -> bool {
    git.output(&[
        OsStr::new("rev-list"),
        OsStr::new("--first-parent"),
        OsStr::new(tip.as_str()),
    ])
    .is_ok_and(|bytes| {
        String::from_utf8_lossy(&bytes)
            .lines()
            .any(|line| line == commit.as_str())
    })
}

pub(crate) enum Merged {
    Tree(Oid),
    Conflict,
    NoMergeBase,
    LocalAttributes,
}

// Lines in .git/info/attributes are the one source of attributes that git cannot be told to
// ignore, and a merge driver set there (merge=union) could turn a conflict into a clean merge.
fn local_attributes(git: &Git) -> bool {
    let Some(empty) = written(git, &["hash-object", "--stdin"], b"") else {
        return true;
    };
    let Ok(path) = git.output(&[
        OsStr::new("rev-parse"),
        OsStr::new("--path-format=absolute"),
        OsStr::new("--git-path"),
        OsStr::new("info/attributes"),
    ]) else {
        return true;
    };
    let path = String::from_utf8_lossy(&path);
    file_hash(git, Path::new(path.trim_end())).is_ok_and(|hash| hash != empty)
}

// Only committed attributes count: the first parent's tree stands in for the work tree
// (--attr-source), and the user's attributes file is emptied, so that no merge driver the commit
// does not carry can settle a conflict. The three merge settings are git's defaults, pinned so
// that the owner's config cannot change the answer. A conflict is no tree: the owner's hand
// resolution goes through --unmatched --note. --write-tree leaves the merged blobs and trees as
// loose objects that nothing references, so git gc removes them. With `from` the change is the one
// since that commit, not since the newest one that both share.
pub(crate) fn merged_tree(git: &Git, onto: &Oid, tip: &Oid, from: Option<&Oid>) -> Merged {
    if merge_base(git, onto, tip).is_none() {
        return Merged::NoMergeBase;
    }
    if local_attributes(git) {
        return Merged::LocalAttributes;
    }
    let attr_source = format!("--attr-source={onto}");
    let from = from.map(|from| format!("--merge-base={from}"));
    let args: Vec<&OsStr> = [
        OsStr::new(&attr_source),
        OsStr::new("-c"),
        OsStr::new("core.attributesFile=/dev/null"),
        OsStr::new("-c"),
        OsStr::new("merge.renames=true"),
        OsStr::new("-c"),
        OsStr::new("merge.directoryRenames=conflict"),
        OsStr::new("-c"),
        OsStr::new("merge.renormalize=false"),
        OsStr::new("merge-tree"),
        OsStr::new("--write-tree"),
        OsStr::new("--no-messages"),
    ]
    .into_iter()
    .chain(from.as_deref().map(OsStr::new))
    .chain([OsStr::new(onto.as_str()), OsStr::new(tip.as_str())])
    .collect();
    let merged = git.output(&args).ok().and_then(|bytes| {
        String::from_utf8_lossy(&bytes)
            .lines()
            .next()
            .and_then(Oid::parse)
    });
    merged.map_or(Merged::Conflict, Merged::Tree)
}

// How many commits the tip has that the other one does not.
pub(crate) fn commits_beyond(git: &Git, tip: &Oid, from: &Oid) -> Option<u64> {
    let range = format!("{from}..{tip}");
    let bytes = git
        .output(&[
            OsStr::new("rev-list"),
            OsStr::new("--count"),
            OsStr::new(&range),
        ])
        .ok()?;
    String::from_utf8_lossy(&bytes).trim().parse().ok()
}

// The branches under `slice/`, local or on origin (no network), each once, sorted by name.
pub(crate) fn slice_branches(git: &Git) -> Result<Vec<Listed>, Failure> {
    let bytes = git
        .output(&[
            OsStr::new("for-each-ref"),
            OsStr::new("--format=%(refname)"),
            OsStr::new("refs/heads/slice"),
            OsStr::new("refs/remotes/origin/slice"),
        ])
        .map_err(|_why| Failure::usage("cannot list the slice branches"))?;
    let mut found: BTreeMap<String, bool> = BTreeMap::new();
    for name in String::from_utf8_lossy(&bytes).lines() {
        if let Some(branch) = name.strip_prefix("refs/heads/") {
            found.insert(branch.to_owned(), true);
        } else if let Some(branch) = name.strip_prefix("refs/remotes/origin/") {
            found.entry(branch.to_owned()).or_insert(false);
        }
    }
    Ok(found
        .into_iter()
        .map(|(branch, local)| Listed { branch, local })
        .collect())
}

fn written(git: &Git, args: &[&str], input: &[u8]) -> Option<Oid> {
    let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    let bytes = git.output_fed(&args, Some(input)).ok()?;
    Oid::parse(String::from_utf8_lossy(&bytes).trim())
}

fn listing_of(git: &Git, tree: &str) -> Option<Vec<u8>> {
    git.output(&[OsStr::new("ls-tree"), OsStr::new("-z"), OsStr::new(tree)])
        .ok()
}

// The branch is one commit on the base's tip that adds one file, made with git plumbing: no
// index, no working copy and no HEAD is touched, and no hook runs. No upstream is set, so a push
// never lands on the base. The ref is created only if absent (the empty old value). An entry of
// the base in the file's way (a file where a folder goes, a folder where the file goes) is
// refused, never replaced.
pub(crate) fn create_branch_with_file(
    git: &Git,
    branch: &str,
    base: &BaseRef,
    (path, bytes): (&str, &[u8]),
    message: &str,
) -> Result<(), Failure> {
    let cannot = || Failure::usage(format!("cannot create the branch {branch} at {base}"));
    let in_the_way = |at: &str, kind: &str| {
        Failure::usage(format!(
            "cannot create the branch {branch} at {base}: {at} on {base} is not a {kind}, and the \
             map {path} needs one there; the start never replaces it"
        ))
    };
    let parent = git.commit_of(OsStr::new(&base.full())).ok_or_else(cannot)?;
    let blob = written(git, &["hash-object", "-w", "--stdin"], bytes).ok_or_else(cannot)?;
    let parts: Vec<&str> = path.split('/').collect();
    let mut listings = vec![listing_of(git, parent.as_str()).ok_or_else(cannot)?];
    let mut at = String::new();
    for (depth, name) in parts.iter().enumerate() {
        if !at.is_empty() {
            at.push('/');
        }
        at.push_str(name);
        let (wanted, kind) = if depth + 1 < parts.len() {
            ("tree", "folder")
        } else {
            ("blob", "file")
        };
        let listing = listings.last().ok_or_else(cannot)?;
        if kind_of(listing, name.as_bytes()).is_some_and(|found| found != wanted) {
            return Err(in_the_way(&at, kind));
        }
        if depth + 1 < parts.len() {
            let below = tree_oid(listing, name.as_bytes());
            listings.push(match below {
                Some(oid) => listing_of(git, oid.as_str()).ok_or_else(cannot)?,
                None => Vec::new(),
            });
        }
    }
    let mut tree = None;
    for (listing, name) in listings.iter().zip(&parts).rev() {
        let entry = match &tree {
            Some(oid) => format!("040000 tree {oid}\t{name}"),
            None => format!("100644 blob {blob}\t{name}"),
        };
        let edited = with_entry(listing, entry.as_bytes(), name.as_bytes());
        tree = Some(written(git, &["mktree", "-z"], &edited).ok_or_else(cannot)?);
    }
    let root = tree.ok_or_else(cannot)?;
    // Without an identity commit-tree is the step that fails, and it says so only on stderr.
    let commit = git
        .output(&[
            OsStr::new("commit-tree"),
            OsStr::new("-p"),
            OsStr::new(parent.as_str()),
            OsStr::new("-m"),
            OsStr::new(message),
            OsStr::new(root.as_str()),
        ])
        .ok()
        .and_then(|bytes| Oid::parse(String::from_utf8_lossy(&bytes).trim()))
        .ok_or_else(|| {
            Failure::usage(format!(
                "cannot create the branch {branch} at {base}: git commit-tree failed; it needs \
                 user.name and user.email (git config user.name <name>; git config user.email \
                 <email>)"
            ))
        })?;
    git.output(&[
        OsStr::new("update-ref"),
        OsStr::new(&format!("refs/heads/{branch}")),
        OsStr::new(commit.as_str()),
        OsStr::new(""),
    ])
    .map(|_bytes| ())
    .map_err(|_why| cannot())
}

// A private slice's branch: the base's tip, created only if absent, with no commit of its own.
pub(crate) fn create_branch_at(git: &Git, branch: &str, base: &BaseRef) -> Result<(), Failure> {
    let cannot = || Failure::usage(format!("cannot create the branch {branch} at {base}"));
    let tip = git.commit_of(OsStr::new(&base.full())).ok_or_else(cannot)?;
    git.output(&[
        OsStr::new("update-ref"),
        OsStr::new(&format!("refs/heads/{branch}")),
        OsStr::new(tip.as_str()),
        OsStr::new(""),
    ])
    .map(|_bytes| ())
    .map_err(|_why| cannot())
}

// A remote-tracking branch of the goal (no network: the last fetch decides), if there is one.
pub(crate) fn origin_branch_of(git: &Git, goal: &GoalName) -> Result<Option<String>, Failure> {
    let prefix = format!("refs/remotes/origin/slice/{goal}/");
    let bytes = git
        .output(&[
            OsStr::new("for-each-ref"),
            OsStr::new("--count=1"),
            OsStr::new("--format=%(refname:short)"),
            OsStr::new(&prefix),
        ])
        .map_err(|_why| Failure::usage("cannot list the remote branches"))?;
    let name = String::from_utf8_lossy(&bytes).trim().to_owned();
    Ok((!name.is_empty()).then_some(name))
}

// The paths of the coverage maps committed at the revision.
pub(crate) fn map_paths_at(git: &Git, rev: &OsStr) -> Result<Vec<String>, Failure> {
    let bytes = git
        .output(&[
            OsStr::new("ls-tree"),
            OsStr::new("-r"),
            OsStr::new("-z"),
            OsStr::new("--name-only"),
            OsStr::new("--end-of-options"),
            rev,
            OsStr::new("--"),
            OsStr::new(".shipit/coverage/"),
        ])
        .map_err(|_why| Failure::usage("cannot list the coverage maps"))?;
    Ok(bytes
        .split(|byte| *byte == 0)
        .filter(|name| !name.is_empty())
        .map(|name| String::from_utf8_lossy(name).into_owned())
        .collect())
}

// (status, path) of every file the change touches; a rename is a deletion and an addition.
pub(crate) fn changed_with_status(
    git: &Git,
    from: &Oid,
    to: &OsStr,
) -> Result<Vec<(char, String)>, Failure> {
    let bytes = git
        .output(&[
            OsStr::new("diff"),
            OsStr::new("--name-status"),
            OsStr::new("-z"),
            OsStr::new("--no-renames"),
            OsStr::new("--no-ext-diff"),
            OsStr::new("--ignore-submodules=none"),
            OsStr::new("--end-of-options"),
            OsStr::new(from.as_str()),
            to,
        ])
        .map_err(|_why| Failure::usage(format!("cannot list the changes since {from}")))?;
    let mut fields = bytes
        .split(|byte| *byte == 0)
        .filter(|field| !field.is_empty());
    let mut changes = Vec::new();
    while let (Some(status), Some(path)) = (fields.next(), fields.next()) {
        if let Some(letter) = status.first() {
            changes.push((
                char::from(*letter),
                String::from_utf8_lossy(path).into_owned(),
            ));
        }
    }
    Ok(changes)
}

// A record is of a commit's content, so work that is not committed has none.
pub(crate) fn refuse_unclean_work(git: &Git) -> Result<(), Failure> {
    let hidden = hidden_paths(&git.ls_files_v_z()?);
    if !hidden.is_empty() {
        return Err(Failure::unclean(hidden_refusal(&hidden)));
    }
    if !git.status_porcelain()?.is_empty() {
        return Err(Failure::unclean(UNCOMMITTED));
    }
    Ok(())
}

// What `shipit check` judged: the base it used (its short name), the commit where the work left
// it, and the id of the change since.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Checked {
    pub(crate) base: String,
    pub(crate) merge_base: Oid,
    pub(crate) patch_id: Option<Oid>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Tip {
    pub(crate) commit: Oid,
    pub(crate) tree: Oid,
    pub(crate) checked: Option<Checked>,
    pub(crate) stale: Option<Stale>,
}

// The key a receipt of this kind would have for the slice's current version; None when the
// version has none yet (no plan file, no branch, no checked change). `now` is None for a shipped
// slice, whose check is not judged against a later setup.
pub(crate) fn current_key(
    git: &Git,
    (goals, repo, now): (&Goals, &Repo, Option<&SetupUsed>),
    (goal, slice): (&GoalName, &SliceName),
    kind: ReceiptKind,
) -> Result<Option<Oid>, Failure> {
    match kind {
        ReceiptKind::PlanReview => Ok(file_hash(git, &build_plan_path(goals, goal, slice)).ok()),
        ReceiptKind::InformedReview | ReceiptKind::SecondOpinion | ReceiptKind::TestDrive => {
            let Some(commit) = branch_tip(git, &slice_branch(goal, slice)) else {
                return Ok(None);
            };
            let tip = tip_of(git, (repo, now), commit)?;
            Ok(match kind {
                ReceiptKind::TestDrive => Some(tip.tree),
                ReceiptKind::PlanReview
                | ReceiptKind::InformedReview
                | ReceiptKind::SecondOpinion => tip.checked.and_then(|checked| checked.patch_id),
            })
        }
    }
}

// Every reader of a check receipt asks here, so that none forgets a thing that ends one. A record
// that does not read is not the one the check counted from; `shipit check` then names its file.
pub(crate) fn check_state(
    git: &Git,
    (docs, tree): (Option<&[Value]>, &Oid),
    now: Option<&SetupUsed>,
) -> Counted {
    judged_receipt(
        docs,
        tree,
        now,
        |goal, slice| map_hash(git, goal, slice),
        |goal, slice| read_below(git, goal, slice).ok().flatten(),
    )
}

// A review is keyed by the change `check` judged, so a version with no counting check receipt
// has no key. `now` is None where the setup is not judged.
pub(crate) fn tip_of(
    git: &Git,
    (repo, now): (&Repo, Option<&SetupUsed>),
    commit: Oid,
) -> Result<Tip, Failure> {
    let tree = git.tree_of(OsStr::new(commit.as_str()))?;
    let docs = read_json(&check_receipt_path(repo, &tree));
    let doc = docs.as_deref().and_then(<[_]>::first);
    let (base, stale) = match check_state(git, (docs.as_deref(), &tree), now) {
        Counted::Valid(_) => (doc.and_then(check_base), None),
        Counted::Stale(stale) => (None, Some(stale)),
        Counted::Missing => (None, None),
    };
    let checked = match base {
        None => None,
        Some(base) => {
            let fork = merge_base(git, &base.commit, &commit)
                .ok_or_else(|| Failure::usage(format!("no shared history with {}", base.name)))?;
            // The map is not in the diff: a review counts for the change and the map it was
            // checked with.
            let map = doc
                .and_then(|doc| recorded_map(doc).ok().flatten())
                .and_then(|map| map.hash);
            let key = patch_id(git, &fork, &commit)?
                .map(|patch| match &map {
                    Some(map) => bytes_hash(git, format!("{patch} {map}\n").as_bytes()),
                    None => Ok(patch),
                })
                .transpose()?;
            Some(Checked {
                patch_id: key,
                base: base.name,
                merge_base: fork,
            })
        }
    };
    Ok(Tip {
        commit,
        tree,
        checked,
        stale,
    })
}
