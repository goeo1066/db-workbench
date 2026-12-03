//! SQL file IO runs off the UI thread. Cooperating writers reserve the original
//! file, and compare its contents again immediately before atomic replacement.
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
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
// Canonicalize an existing file so replacing its contents leaves symbolic links intact.
fn destination(path: &Path, expected: Option<Version>) -> Result<PathBuf, Error> {
    match fs::symlink_metadata(path) {
        Ok(_) if expected.is_none() => Err(Error::Changed),
        Ok(_) => {
            let target = path.canonicalize().map_err(|_| Error::Changed)?;
            let metadata = fs::metadata(&target).map_err(|_| Error::Changed)?;
            if !metadata.is_file() || metadata.permissions().readonly() {
                return Err(Error::Io("SQL file is not writable. Save to another file."));
            }
            if Some(version(&bytes(&target)?)) != expected {
                return Err(Error::Changed);
            }
            Ok(target)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && expected.is_none() => Ok(path.into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(Error::Changed),
        Err(_) => Err(Error::Io("Cannot inspect this SQL file")),
    }
}

// Reserve the original file until its verified replacement has completed. The
// operating system releases the reservation if this process exits mid-save.
#[cfg(unix)]
fn reserve(file: &fs::File) -> std::io::Result<()> {
    file.try_lock().map_err(Into::into)
}

#[cfg(windows)]
fn reserve(file: &fs::File) -> std::io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::LockFile;
    // A byte beyond our maximum document size lets other handles read every SQL byte.
    if unsafe { LockFile(file.as_raw_handle(), MAX_SQL_BYTES as u32 + 1, 0, 1, 0) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(unix)]
fn preserve_metadata(original: &fs::File, replacement: &fs::File) -> Result<(), Error> {
    use std::os::{fd::AsRawFd, unix::fs::MetadataExt};
    let metadata = original
        .metadata()
        .map_err(|_| Error::Io("Cannot read SQL file permissions"))?;
    if metadata.nlink() > 1 {
        return Err(Error::Io(
            "SQL file has multiple hard links. Save to another file.",
        ));
    }
    let created = replacement
        .metadata()
        .map_err(|_| Error::Io("Cannot inspect temporary SQL file"))?;
    if (created.uid(), created.gid()) != (metadata.uid(), metadata.gid()) {
        // The OS checks whether the current user may keep the original owner and group.
        if unsafe { libc::fchown(replacement.as_raw_fd(), metadata.uid(), metadata.gid()) } != 0 {
            return Err(Error::Io(
                "Cannot preserve the SQL file's owner or group. Save to another file.",
            ));
        }
    }
    #[cfg(target_os = "macos")]
    {
        // Both descriptors refer to open regular files. Copy access controls and extended
        // attributes without copying the document data or its old modification time.
        let rc = unsafe {
            libc::fcopyfile(
                original.as_raw_fd(),
                replacement.as_raw_fd(),
                std::ptr::null_mut(),
                libc::COPYFILE_ACL | libc::COPYFILE_XATTR,
            )
        };
        if rc != 0 {
            return Err(Error::Io(
                "Cannot preserve the SQL file's ACL or extended attributes",
            ));
        }
    }
    replacement
        .set_permissions(metadata.permissions())
        .map_err(|_| Error::Io("Cannot preserve SQL file permissions"))
}

#[cfg(windows)]
fn preserve_metadata(original: &fs::File, _: &fs::File) -> Result<(), Error> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let mut info = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
    // The OS initializes the buffer on success while the original handle remains live.
    if unsafe { GetFileInformationByHandle(original.as_raw_handle(), info.as_mut_ptr()) } == 0 {
        return Err(Error::Io("Cannot inspect SQL file links"));
    }
    if unsafe { info.assume_init() }.nNumberOfLinks > 1 {
        return Err(Error::Io(
            "SQL file has multiple hard links. Save to another file.",
        ));
    }
    Ok(())
}

#[cfg(not(windows))]
fn replace_existing(temp: tempfile::TempPath, target: &Path) -> Result<(), Error> {
    temp.persist(target)
        .map_err(|_| Error::Io("Cannot replace SQL file"))
}

#[cfg(windows)]
fn replace_existing(temp: tempfile::TempPath, target: &Path) -> Result<(), Error> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_NORMAL, ReplaceFileW, SetFileAttributesW,
    };
    let wide = |path: &Path| {
        path.as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>()
    };
    let source = wide(&temp);
    let target = wide(target);
    // Both names are NUL-terminated wide paths. Flags=0 requires preserving the
    // original DACL and streams. TempPath owns cleanup if replacement fails.
    unsafe {
        if SetFileAttributesW(source.as_ptr(), FILE_ATTRIBUTE_NORMAL) == 0
            || ReplaceFileW(
                target.as_ptr(),
                source.as_ptr(),
                std::ptr::null(),
                0,
                std::ptr::null(),
                std::ptr::null(),
            ) == 0
        {
            return Err(Error::Io(
                "Cannot replace SQL file while preserving its permissions",
            ));
        }
    }
    Ok(())
}

pub fn save(path: &Path, sql: &str, expected: Option<Version>) -> Result<Version, Error> {
    if sql.len() as u64 > MAX_SQL_BYTES {
        return Err(Error::Io("SQL files are limited to 20 MiB"));
    }
    let _guard = WRITES
        .lock()
        .map_err(|_| Error::Io("SQL file writer is unavailable"))?;
    let target = destination(path, expected)?;
    let parent = target.parent().ok_or(Error::Io("Invalid SQL file path"))?;
    // Keep the descriptor (and its OS reservation) live until the rename finishes.
    let original = if expected.is_some() {
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&target)
            .map_err(|_| Error::Io("SQL file is not writable. Save to another file."))?;
        reserve(&file).map_err(|_| {
            Error::Io("Cannot reserve the SQL file for saving. Retry or save to another file.")
        })?;
        Some(file)
    } else {
        None
    };
    let mut temp = tempfile::Builder::new()
        .prefix(".db-workbench-save-")
        .tempfile_in(parent)
        .map_err(|_| Error::Io("Cannot create temporary SQL file"))?;
    temp.write_all(sql.as_bytes())
        .map_err(|_| Error::Io("Cannot write SQL file"))?;
    if let Some(file) = &original {
        preserve_metadata(file, temp.as_file())?;
    }
    temp.as_file()
        .sync_all()
        .map_err(|_| Error::Io("Cannot flush SQL file"))?;
    if destination(path, expected)? != target {
        return Err(Error::Changed);
    }
    let temp = temp.into_temp_path();
    if expected.is_some() {
        replace_existing(temp, &target)?;
    } else {
        temp.persist_noclobber(&target).map_err(|error| {
            if error.error.kind() == std::io::ErrorKind::AlreadyExists {
                Error::Changed
            } else {
                Error::Io("Cannot create SQL file")
            }
        })?;
    }
    #[cfg(unix)]
    fs::File::open(parent).and_then(|dir| dir.sync_all())
        .map_err(|_| Error::Io("SQL file was replaced but its directory could not be flushed. Verify the saved file."))?;
    Ok(version(sql.as_bytes()))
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
    fn another_process_cannot_replace_a_reserved_worksheet() {
        use std::io::{BufRead, BufReader, Write};
        use std::process::{Command, Stdio};
        const FIXTURE: &str = "DB_WORKBENCH_TEST_RESERVED_SQL";
        if let Some(path) = std::env::var_os(FIXTURE) {
            let file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(path)
                .unwrap();
            super::reserve(&file).unwrap();
            println!("WORKSHEET RESERVED");
            std::io::stdout().flush().unwrap();
            let mut release = String::new();
            std::io::stdin().read_line(&mut release).unwrap();
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shared.sql");
        let version = save(&path, "SELECT original", None).unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "sql_file::tests::another_process_cannot_replace_a_reserved_worksheet",
                "--nocapture",
            ])
            .env(FIXTURE, &path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        loop {
            line.clear();
            assert_ne!(
                output.read_line(&mut line).unwrap(),
                0,
                "fixture exited before reserving the file"
            );
            if line.contains("WORKSHEET RESERVED") {
                break;
            }
        }
        let blocked = save(&path, "SELECT racing", Some(version));
        let disk = load(&path).unwrap().0;
        drop(child.stdin.take());
        assert!(child.wait().unwrap().success());
        assert!(
            blocked.is_err(),
            "A concurrent process silently replaced the reserved original"
        );
        assert_eq!(disk, "SELECT original");
        save(&path, "SELECT after_release", Some(version)).unwrap();
        assert_eq!(load(&path).unwrap().0, "SELECT after_release");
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

#[cfg(test)]
mod linked_file_tests {
    #[cfg(unix)]
    use super::Error;
    use super::{load, save};
    use std::fs;

    #[test]
    fn hard_link_and_readonly_file_require_a_copy() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("인원.sql");
        let alias = dir.path().join("공유.sql");
        let version = save(&target, "SELECT 1", None).unwrap();
        fs::hard_link(&target, &alias).unwrap();
        assert!(save(&target, "SELECT 2", Some(version)).is_err());
        assert_eq!(load(&alias).unwrap().0, "SELECT 1");
        fs::remove_file(alias).unwrap();
        let writable = fs::metadata(&target).unwrap().permissions();
        let mut readonly = writable.clone();
        readonly.set_readonly(true);
        fs::set_permissions(&target, readonly).unwrap();
        assert!(save(&target, "SELECT 3", Some(version)).is_err());
        assert_eq!(load(&target).unwrap().0, "SELECT 1");
        fs::set_permissions(&target, writable).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn symlink_preserves_target_permissions_and_rejects_dangling_links() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("실제.sql");
        let link = dir.path().join("별칭.sql");
        let version = save(&target, "SELECT 1", None).unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o640)).unwrap();
        symlink("실제.sql", &link).unwrap();
        save(&link, "SELECT 2", Some(version)).unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(load(&target).unwrap().0, "SELECT 2");
        assert_eq!(
            fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o640
        );
        fs::remove_file(&target).unwrap();
        assert_eq!(save(&link, "SELECT 3", None), Err(Error::Changed));
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn macos_keeps_extended_attributes() {
        use std::process::Command;
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("tagged.sql");
        let version = save(&target, "SELECT 1", None).unwrap();
        let tag = "com.goeo.db-workbench.test";
        assert!(
            Command::new("/usr/bin/xattr")
                .args(["-w", tag, "retained"])
                .arg(&target)
                .status()
                .unwrap()
                .success()
        );
        save(&target, "SELECT 2", Some(version)).unwrap();
        let result = Command::new("/usr/bin/xattr")
            .args(["-p", tag])
            .arg(&target)
            .output()
            .unwrap();
        assert!(result.status.success());
        assert_eq!(result.stdout, b"retained\n");
    }

    #[cfg(windows)]
    #[test]
    fn windows_keeps_protected_dacl_and_alternate_stream() {
        use std::process::Command;
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("권한.sql");
        let version = save(&target, "SELECT 1", None).unwrap();
        let snapshot = dir.path().join("dacl.txt");
        let icacls = |arguments: &[&std::ffi::OsStr]| {
            let result = Command::new("icacls.exe")
                .arg(&target)
                .args(arguments)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "Fixture icacls {arguments:?} failed: {:?} {}",
                result.status.code(),
                String::from_utf8_lossy(&result.stderr)
            );
        };
        icacls(&["/inheritancelevel:d".as_ref()]);
        let read_dacl = || {
            icacls(&["/save".as_ref(), snapshot.as_os_str(), "/q".as_ref()]);
            let bytes = fs::read(&snapshot).unwrap();
            fs::remove_file(&snapshot).unwrap();
            let (pairs, remainder) = bytes.as_chunks::<2>();
            assert!(
                remainder.is_empty(),
                "Fixture DACL must contain complete UTF-16 units"
            );
            let units: Vec<_> = pairs.iter().copied().map(u16::from_le_bytes).collect();
            let descriptor = String::from_utf16_lossy(&units);
            assert!(
                descriptor.contains("D:P"),
                "Fixture DACL must have protected inheritance"
            );
            descriptor
        };
        let before = read_dacl();
        let mut stream = target.as_os_str().to_owned();
        stream.push(":worksheet-meta");
        fs::write(&stream, "retained").unwrap();
        save(&target, "SELECT 2", Some(version)).unwrap();
        assert_eq!(read_dacl(), before);
        assert_eq!(fs::read_to_string(stream).unwrap(), "retained");
    }
}
