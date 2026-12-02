//! SQL file IO stays off the UI thread. In-process saves are serialized and
//! existing content is checked before replacement; external edits are preserved.
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
    sync::Mutex,
};
const MAX_SQL_BYTES: u64 = 20 * 1024 * 1024;
static WRITES: Mutex<()> = Mutex::new(());
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Version([u8; 32]);
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Changed,
    Io(&'static str),
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Changed => f.write_str(
                "The SQL file changed outside this tab. The current file was preserved.",
            ),
            Self::Io(message) => f.write_str(message),
        }
    }
}
fn bytes(path: &Path) -> Result<Vec<u8>, Error> {
    let file = fs::File::open(path).map_err(|_| Error::Io("Cannot read this SQL file"))?;
    let mut bytes = Vec::new();
    file.take(MAX_SQL_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Io("Cannot read this SQL file"))?;
    if bytes.len() as u64 > MAX_SQL_BYTES {
        return Err(Error::Io("SQL files are limited to 20 MiB"));
    }
    Ok(bytes)
}
fn version(bytes: &[u8]) -> Version {
    Version(Sha256::digest(bytes).into())
}
pub fn load(path: &Path) -> Result<(String, Version), Error> {
    let bytes = bytes(path)?;
    let version = version(&bytes);
    let sql = String::from_utf8(bytes).map_err(|_| Error::Io("SQL file must be readable UTF-8"))?;
    Ok((sql, version))
}
fn unchanged(path: &Path, expected: Option<Version>) -> Result<(), Error> {
    match (path.exists(), expected) {
        (false, None) => Ok(()),
        (true, Some(expected)) if version(&bytes(path)?) == expected => Ok(()),
        _ => Err(Error::Changed),
    }
}
pub fn save(path: &Path, sql: &str, expected: Option<Version>) -> Result<Version, Error> {
    if sql.len() as u64 > MAX_SQL_BYTES {
        return Err(Error::Io("SQL files are limited to 20 MiB"));
    }
    let _guard = WRITES
        .lock()
        .map_err(|_| Error::Io("SQL file writer is unavailable"))?;
    unchanged(path, expected)?;
    let parent = path.parent().ok_or(Error::Io("Invalid SQL file path"))?;
    let temp = parent.join(format!(
        ".db-workbench-save-{}-{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let result = (|| {
        let mut file = options
            .open(&temp)
            .map_err(|_| Error::Io("Cannot create temporary SQL file"))?;
        file.write_all(sql.as_bytes())
            .map_err(|_| Error::Io("Cannot write SQL file"))?;
        file.sync_all()
            .map_err(|_| Error::Io("Cannot flush SQL file"))?;
        // Recheck immediately before rename. This detects edits during the write,
        // but cannot lock out arbitrary external processes atomically on all OSes.
        unchanged(path, expected)?;
        fs::rename(&temp, path)
            .map_err(|_| Error::Io("Cannot replace SQL file; original was preserved"))?;
        Ok(version(sql.as_bytes()))
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}
#[cfg(test)]
mod tests {
    use super::{Error, load, save};
    #[test]
    fn external_and_stale_tab_writes_preserve_current_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("query.sql");
        let first = save(&path, "SELECT 1", None).unwrap();
        let second = save(&path, "SELECT 2", Some(first)).unwrap();
        assert_eq!(
            save(&path, "SELECT stale", Some(first)),
            Err(Error::Changed)
        );
        assert_eq!(load(&path).unwrap().0, "SELECT 2");
        std::fs::write(&path, "SELECT external").unwrap();
        assert_eq!(save(&path, "SELECT 3", Some(second)), Err(Error::Changed));
        assert_eq!(load(&path).unwrap().0, "SELECT external");
        assert_eq!(save(&path, "SELECT overwrite", None), Err(Error::Changed));
    }
    #[test]
    fn failed_save_keeps_original_and_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("query.sql");
        let first = save(&path, "SELECT 1", None).unwrap();
        assert!(save(&path, &"x".repeat(20 * 1024 * 1024 + 1), Some(first)).is_err());
        assert_eq!(load(&path).unwrap().0, "SELECT 1");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
