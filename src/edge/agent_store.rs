#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "this is the only module that keeps the agent ledger: it reads CLAUDE_PLUGIN_DATA and owns the ledger files and their lock"
)]

use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};

use crate::edge::clock::now_utc;
use crate::edge::home::user_folder;
use crate::edge::records::{append_line, makers_path};
use crate::pure::agent_ledger::{
    Change, Entry, ProjectNote, file_name, is_note, is_stale, note_name, note_text, parse_entry,
    parse_note, seconds, utc_text,
};
use crate::pure::user_folder::{NO_USER_FOLDER, sandbox_hint};

const LOCK: &str = "lock";
const STARTED: &str = "started";
const NOT_SET: &str = "CLAUDE_PLUGIN_DATA is not set";

// One folder per session below the plugin's data folder, which an update of the plugin keeps.
fn agents_root() -> Result<PathBuf, String> {
    std::env::var_os("CLAUDE_PLUGIN_DATA")
        .filter(|dir| !dir.is_empty())
        .map(|dir| PathBuf::from(dir).join("agents"))
        .ok_or_else(|| NOT_SET.to_owned())
}

fn cannot(what: &str, why: &std::io::Error) -> String {
    format!("{what}: {why}")
}

#[derive(Debug)]
pub(crate) struct Ledger {
    dir: PathBuf,
}

#[derive(Debug)]
pub(crate) struct Locked<'a> {
    ledger: &'a Ledger,
    _lock: File,
}

impl Ledger {
    // Without `create` a session that has no folder has nothing to count, and gets None.
    pub(crate) fn open(session_id: &str, create: bool) -> Result<Option<Self>, String> {
        Self::at(&agents_root()?, session_id, create)
    }

    fn at(root: &Path, session_id: &str, create: bool) -> Result<Option<Self>, String> {
        let dir = root.join(session_id);
        let ledger = Self { dir };
        if ledger.dir.is_dir() {
            return Ok(Some(ledger));
        }
        if !create {
            return Ok(None);
        }
        fs::create_dir_all(&ledger.dir).map_err(|why| cannot("cannot make the ledger", &why))?;
        // The start time is written once, by whichever process makes the folder first.
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(ledger.dir.join(STARTED))
        {
            Ok(mut file) => file
                .write_all(now_utc().as_bytes())
                .map_err(|why| cannot("cannot write the ledger", &why))?,
            Err(why) if why.kind() == ErrorKind::AlreadyExists => {}
            Err(why) => return Err(cannot("cannot write the ledger", &why)),
        }
        Ok(Some(ledger))
    }

    // The kernel releases the lock when the process ends, so a crashed hook leaves none behind.
    pub(crate) fn locked(&self) -> Result<Locked<'_>, String> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.dir.join(LOCK))
            .map_err(|why| cannot("cannot open the ledger lock", &why))?;
        file.lock()
            .map_err(|why| cannot("cannot lock the ledger", &why))?;
        Ok(Locked {
            ledger: self,
            _lock: file,
        })
    }

    pub(crate) fn clear(&self) {
        fs::remove_dir_all(&self.dir).ok();
    }

    // A resumed session starts again in the folder it was first started in, where a message to an
    // agent of a project would go wrong: the notes stay. The start time is new, as in a new ledger.
    pub(crate) fn clear_agents(&self) -> Result<(), String> {
        let noted = fs::read_dir(&self.dir).is_ok_and(|mut read| {
            read.any(|file| file.is_ok_and(|file| file.file_name().to_str().is_some_and(is_note)))
        });
        if !noted {
            self.clear();
            return Ok(());
        }
        let held = self.locked()?;
        let agents: Vec<Change> = held.entries().into_iter().map(Change::Remove).collect();
        held.apply(&agents)?;
        self.put(STARTED, &now_utc())
    }

    // Read with no lock: a note is moved in whole and is never written again.
    pub(crate) fn note(&self, agent_id: &str) -> Option<ProjectNote> {
        let text = fs::read_to_string(self.dir.join(note_name(agent_id))).ok()?;
        parse_note(&text)
    }

    pub(crate) fn write_note(&self, agent_id: &str, note: &ProjectNote) -> Result<(), String> {
        note_text(note).map_or(Ok(()), |text| self.put(&note_name(agent_id), &text))
    }

    // Written under a temporary name and moved in: no reader sees half a file.
    fn put(&self, name: &str, text: &str) -> Result<(), String> {
        let temporary = self.dir.join(format!(".tmp-{}-{name}", std::process::id()));
        fs::write(&temporary, text)
            .and_then(|()| fs::rename(&temporary, self.dir.join(name)))
            .map_err(|why| {
                fs::remove_file(&temporary).ok();
                cannot("cannot write the ledger", &why)
            })
    }
}

// Every session writes one shared record, and a completion replaces it by a rename: its lock is a
// file beside it, or a writer that waits on the old record would append to a deleted file. The
// kernel releases the lock when the process ends.
#[derive(Debug)]
pub(crate) struct RecordLock {
    record: PathBuf,
    _file: File,
}

// The records are in the user folder, where Claude's sandbox may refuse a write.
fn refused(record: &Path, why: &str) -> String {
    format!("{why}. {}", sandbox_hint(record.parent().unwrap_or(record)))
}

pub(crate) fn lock_record(path: &Path) -> Result<RecordLock, String> {
    let cannot_open = |why| refused(path, &cannot("cannot open the agent record", &why));
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(cannot_open)?;
    }
    let mut lock = path.as_os_str().to_owned();
    lock.push(".lock");
    let file = OpenOptions::new()
        .append(true)
        .create(true)
        .open(lock)
        .map_err(cannot_open)?;
    file.lock()
        .map_err(|why| refused(path, &cannot("cannot lock the agent record", &why)))?;
    Ok(RecordLock {
        record: path.to_path_buf(),
        _file: file,
    })
}

pub(crate) fn append_record(lock: &RecordLock, line: &str) -> Result<(), String> {
    append_line(&lock.record, line).map_err(|failure| refused(&lock.record, &failure.message))
}

// The lock of the agent record, which every session of the machine shares.
pub(crate) fn lock_makers() -> Result<RecordLock, String> {
    let user = user_folder().ok_or_else(|| NO_USER_FOLDER.to_owned())?;
    lock_record(&makers_path(&user))
}

impl Locked<'_> {
    pub(crate) fn entries(&self) -> Vec<Entry> {
        let Ok(read) = fs::read_dir(&self.ledger.dir) else {
            return Vec::new();
        };
        read.filter_map(Result::ok)
            .filter_map(|file| {
                let name = file.file_name().into_string().ok()?;
                let text = fs::read_to_string(file.path()).ok()?;
                parse_entry(&name, &text)
            })
            .collect()
    }

    pub(crate) fn apply(&self, changes: &[Change]) -> Result<(), String> {
        for change in changes {
            match change {
                Change::Write(entry) => self.write(entry)?,
                Change::Remove(entry) => {
                    fs::remove_file(self.ledger.dir.join(file_name(entry))).ok();
                }
            }
        }
        Ok(())
    }

    fn write(&self, entry: &Entry) -> Result<(), String> {
        let at = match entry {
            Entry::Reserved { at, .. } | Entry::Running { at, .. } => *at,
        };
        self.ledger.put(&file_name(entry), &utc_text(at))
    }
}

fn remove_stale_at(root: &Path, own: &str, now: i64) {
    let Ok(read) = fs::read_dir(root) else {
        return;
    };
    for folder in read.filter_map(Result::ok) {
        if folder.file_name().to_str() == Some(own) {
            continue;
        }
        let started = fs::read_to_string(folder.path().join(STARTED)).ok();
        if is_stale(started.as_deref(), now) {
            fs::remove_dir_all(folder.path()).ok();
        }
    }
}

// The ledgers of sessions that ended long ago, which no `startup` of their own will clear.
pub(crate) fn remove_stale(own: &str) -> Result<(), String> {
    let now = seconds(&now_utc()).ok_or("cannot read the clock")?;
    remove_stale_at(&agents_root()?, own, now);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use super::*;
    use crate::edge::records::write_text_atomic;
    use crate::edge::testing::scratch;
    use crate::pure::agent_ledger::Group;

    #[test]
    fn written_entries_are_read_back_and_removed() {
        let root = scratch("ledger-round-trip");
        assert!(Ledger::at(&root, "s1", false).expect("opens").is_none());
        let ledger = Ledger::at(&root, "s1", true)
            .expect("opens")
            .expect("a ledger");
        let held = ledger.locked().expect("locks");
        let reserved = Entry::Reserved {
            group: Group::SliceLead,
            tool_use_id: "t1".to_owned(),
            at: 1_700_000_000,
        };
        let running = Entry::Running {
            group: Group::Other,
            agent_id: "a1".to_owned(),
            at: 1_700_000_005,
        };
        held.apply(&[
            Change::Write(reserved.clone()),
            Change::Write(running.clone()),
        ])
        .expect("writes");
        let mut found = held.entries();
        found.sort_by_key(file_name);
        assert_eq!(found, [running.clone(), reserved.clone()]);
        held.apply(&[Change::Remove(reserved)]).expect("removes");
        assert_eq!(held.entries(), [running]);
        drop(held);
        ledger.clear();
        assert!(Ledger::at(&root, "s1", false).expect("opens").is_none());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn only_the_ledgers_that_are_old_and_not_the_own_are_removed() {
        let root = scratch("ledger-stale");
        let now = 1_800_000_000;
        for (name, started) in [
            ("old", Some(utc_text(now - 8 * 24 * 3600))),
            ("young", Some(utc_text(now - 3600))),
            ("own", Some(utc_text(now - 9 * 24 * 3600))),
            ("blank", None),
        ] {
            let dir = root.join(name);
            fs::create_dir_all(&dir).expect("makes");
            if let Some(started) = started {
                fs::write(dir.join(STARTED), started).expect("writes");
            }
        }
        remove_stale_at(&root, "own", now);
        let mut left: Vec<String> = fs::read_dir(&root)
            .expect("reads")
            .filter_map(|folder| folder.ok()?.file_name().into_string().ok())
            .collect();
        left.sort();
        assert_eq!(left, ["blank", "own", "young"]);
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_record_stays_locked_when_it_is_replaced() {
        let dir = scratch("record-lock");
        let record = dir.join("record.jsonl");
        let held = lock_record(&record).expect("locks");
        write_text_atomic(&record, "").expect("replaces");
        let (locked, waiting) = mpsc::channel();
        let other = thread::spawn(move || {
            let _lock = lock_record(&record).expect("locks");
            locked.send(()).expect("sends");
        });
        assert!(waiting.recv_timeout(Duration::from_millis(200)).is_err());
        drop(held);
        assert!(waiting.recv_timeout(Duration::from_secs(10)).is_ok());
        other.join().expect("joins");
        fs::remove_dir_all(&dir).ok();
    }
}
