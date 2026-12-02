//! Each running workbench owns its drafts until its operating-system file lock
//! is released. SQLite changes ownership atomically when an abandoned tab is restored.
use super::{Draft, Store, prune, read_drafts, read_preferences, storage};
use crate::CoreResult;
use rusqlite::TransactionBehavior;
use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions, TryLockError},
    io::ErrorKind,
    path::{Path, PathBuf},
};
use uuid::Uuid;

/// Keep this handle alive for as long as its restored or new tabs are in use.
pub struct RecoverySession {
    owner: Uuid,
    lock: Option<File>,
    lock_path: PathBuf,
}

impl RecoverySession {
    fn start(directory: &Path) -> CoreResult<Self> {
        fs::create_dir_all(directory).map_err(storage)?;
        let owner = Uuid::new_v4();
        let lock_path = directory.join(format!("{owner}.lock"));
        let mut options = OpenOptions::new();
        options.read(true).write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(&lock_path).map_err(storage)?;
        file.try_lock().map_err(storage)?;
        Ok(Self {
            owner,
            lock: Some(file),
            lock_path,
        })
    }

    pub fn new_tab_id(&self) -> String {
        format!("wb:{}:{}", self.owner, Uuid::new_v4())
    }
}

impl Drop for RecoverySession {
    fn drop(&mut self) {
        drop(self.lock.take());
        let _ = fs::remove_file(&self.lock_path);
    }
}

fn tab_owner(tab_id: &str) -> Option<Uuid> {
    let (owner, tab) = tab_id.strip_prefix("wb:")?.split_once(':')?;
    Uuid::parse_str(tab).ok()?;
    Uuid::parse_str(owner).ok()
}

impl Store {
    /// Restore only abandoned drafts. A different live instance keeps its own work.
    /// Older draft IDs have no owner and are claimed on the first successful restore.
    pub fn claim_recovery(&mut self) -> CoreResult<(RecoverySession, Vec<Draft>)> {
        let directory = self.path.with_added_extension("sessions");
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage)?;
        let session = RecoverySession::start(&directory)?;
        let mut live = BTreeSet::new();
        for entry in fs::read_dir(&directory).map_err(storage)? {
            let entry = entry.map_err(storage)?;
            let path = entry.path();
            let Some(owner) = path
                .file_stem()
                .and_then(|name| name.to_str())
                .and_then(|name| Uuid::parse_str(name).ok())
            else {
                continue;
            };
            if owner == session.owner
                || path.extension().is_none_or(|ext| ext != "lock")
                || !entry.file_type().map_err(storage)?.is_file()
            {
                continue;
            }
            let file = match OpenOptions::new().read(true).write(true).open(&path) {
                Ok(file) => file,
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                Err(error) => return Err(storage(error)),
            };
            match file.try_lock() {
                Err(TryLockError::WouldBlock) => {
                    live.insert(owner);
                }
                Err(TryLockError::Error(error)) => return Err(storage(error)),
                Ok(()) => {
                    // The global transaction prevents a new instance claiming an ID
                    // between file creation and taking its lock. IDs are never reused.
                    drop(file);
                    let _ = fs::remove_file(path);
                }
            }
        }
        prune(&tx, &read_preferences(&tx)?)?;
        let mut restored = Vec::new();
        for mut draft in read_drafts(&tx)? {
            if tab_owner(&draft.tab_id).is_some_and(|owner| live.contains(&owner)) {
                continue;
            }
            let next_id = session.new_tab_id();
            tx.execute(
                "UPDATE drafts SET tab_id=?1 WHERE tab_id=?2",
                [&next_id, &draft.tab_id],
            )
            .map_err(storage)?;
            draft.tab_id = next_id;
            restored.push(draft);
        }
        tx.commit().map_err(storage)?;
        Ok((session, restored))
    }
}
