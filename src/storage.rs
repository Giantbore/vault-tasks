//! All edits use the same lock, fresh read and coordinated compare-and-replace.
//! A directory lock survives atomic replacement and never adds lock files to a vault.
use std::{
    ffi::{CString, c_char},
    fs::{self, File},
    os::unix::ffi::OsStrExt,
    path::{Component, Path},
};

unsafe extern "C" {
    fn vt_cloud_read(path: *const c_char, out: *mut *mut u8, length: *mut usize) -> i32;
    fn vt_status(path: *const c_char) -> i32;
    fn vt_icloud(path: *const c_char) -> bool;
    fn vt_commit(path: *const c_char, old: *const u8, n: usize, next: *const u8, m: usize) -> i32;
}
/// How the error for a file iCloud hasn't put on this Mac yet begins.
pub const WAITING: &str = "Waiting for download";
fn name(p: &Path) -> Result<CString, String> {
    CString::new(p.as_os_str().as_bytes()).map_err(|_| "Invalid file name".into())
}
fn status(code: i32, p: &Path) -> Result<(), String> {
    let msg = match code {
        0 => return Ok(()),
        1 => "Waiting for download. Try again when the file is available",
        2 => "iCloud has two versions of this note, so it can't be changed here yet. Open it in TextEdit to choose which to keep, then try again",
        3 => "File changed during this edit. Refresh and try again",
        _ => "Could not save safely. Check folder access and available space",
    };
    Err(format!("{msg} · {}", p.display()))
}
pub fn cloud(p: &Path) -> bool {
    name(p).is_ok_and(|s| unsafe { vt_icloud(s.as_ptr()) })
}
/// Whether a file is safe to edit: on this Mac, with no other version waiting in iCloud.
pub fn available(p: &Path) -> Result<(), String> {
    status(unsafe { vt_status(name(p)?.as_ptr()) }, p)
}
/// Whether a file can be read. A second iCloud version only holds back edits.
pub fn readable(p: &Path) -> Result<(), String> {
    readable_status(unsafe { vt_status(name(p)?.as_ptr()) }, p)
}
fn readable_status(code: i32, p: &Path) -> Result<(), String> {
    if code == 2 { Ok(()) } else { status(code, p) }
}
/// Covers the user's Trash, iCloud Drive's Trash and the one on external drives.
pub fn trashed(p: &Path) -> bool {
    p.components()
        .any(|c| c.as_os_str() == ".Trash" || c.as_os_str() == ".Trashes")
}
pub fn lock(root: &Path) -> Result<File, String> {
    if trashed(root) {
        return Err("This folder is in the Trash. Put it back before saving.".into());
    }
    if !root.is_dir() || root.is_symlink() {
        return Err("Reconnect the missing task folder before saving.".into());
    }
    let dir = File::open(root).map_err(|e| e.to_string())?;
    // A simultaneous short snapshot or another edit can briefly hold this lock.
    // Bound retries so a stalled cloud folder cannot trap the UI here.
    for delay in [2, 4, 8, 16, 32, 64, 0] {
        match dir.try_lock() {
            Ok(()) => return Ok(dir),
            Err(std::fs::TryLockError::WouldBlock) => {
                std::thread::sleep(std::time::Duration::from_millis(delay))
            }
            Err(std::fs::TryLockError::Error(e)) => {
                return Err(format!("Cannot lock task folder: {e}"));
            }
        }
    }
    Err("Another save is in progress. Please retry.".into())
}
pub fn check(root: &Path, path: &Path) -> Result<(), String> {
    let err = "Choose a file inside the task folder, without shortcuts or symbolic links.";
    let rel = path.strip_prefix(root).map_err(|_| err)?;
    if rel.as_os_str().is_empty() || !root.is_dir() || root.is_symlink() {
        return Err(err.into());
    }
    let mut p = root.to_owned();
    for part in rel.components() {
        let Component::Normal(part) = part else {
            return Err(err.into());
        };
        p.push(part);
        match fs::symlink_metadata(&p) {
            Ok(m) if m.is_symlink() || (!m.is_file() && !m.is_dir()) => return Err(err.into()),
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
            _ => (),
        }
    }
    if let Some(file) = path.file_name().and_then(|v| v.to_str())
        && path
            .with_file_name(format!(".{file}.icloud"))
            .try_exists()
            .map_err(|e| e.to_string())?
    {
        return Err(format!(
            "Waiting for download. Make {file} available in Finder first."
        ));
    }
    available(path)
}
pub fn read(p: &Path) -> Result<Option<Vec<u8>>, String> {
    if p.is_file() && cloud(p) {
        readable(p)?;
        let mut out = std::ptr::null_mut();
        let mut len = 0usize;
        let result = unsafe { vt_cloud_read(name(p)?.as_ptr(), &mut out, &mut len) };
        if result == 4 {
            return Err(format!(
                "iCloud could not open {}. Download the file or reconnect the folder.",
                p.display()
            ));
        }
        status(result, p)?;
        // A successful read returns a malloc allocation (including for an empty file).
        let bytes = unsafe { std::slice::from_raw_parts(out, len).to_vec() };
        unsafe { vt_free(out.cast()) }
        return Ok(Some(bytes));
    }
    match fs::read(p) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", p.display())),
    }
}
pub fn read_text(p: &Path) -> Result<String, String> {
    let bytes = read(p)?.ok_or_else(|| format!("File unavailable: {}", p.display()))?;
    String::from_utf8(bytes).map_err(|e| e.to_string())
}
pub fn commit(
    root: &Path,
    path: &Path,
    before: Option<&[u8]>,
    after: Option<&[u8]>,
) -> Result<(), String> {
    check(root, path)?;
    if before == after {
        return Ok(());
    }
    let ptr = |v: Option<&[u8]>| v.map_or(std::ptr::null(), |b| b.as_ptr());
    let code = unsafe {
        vt_commit(
            name(path)?.as_ptr(),
            ptr(before),
            before.map_or(0, <[u8]>::len),
            ptr(after),
            after.map_or(0, <[u8]>::len),
        )
    };
    status(code, path)
}

unsafe extern "C" {
    fn vt_bookmark(path: *const c_char) -> *mut c_char;
    fn vt_resolve(bookmark: *const c_char) -> *mut c_char;
    fn vt_release(path: *const c_char);
    pub(crate) fn vt_free(ptr: *mut c_char);
}
fn owned(ptr: *mut c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    // The native functions return strdup'd strings and transfer ownership.
    unsafe {
        let value = std::ffi::CStr::from_ptr(ptr)
            .to_str()
            .ok()
            .map(String::from);
        vt_free(ptr);
        value
    }
}
pub fn bookmark(p: &Path) -> Option<String> {
    owned(unsafe { vt_bookmark(name(p).ok()?.as_ptr()) })
}
pub fn resolve(data: &str) -> Option<std::path::PathBuf> {
    owned(unsafe { vt_resolve(CString::new(data).ok()?.as_ptr()) }).map(Into::into)
}
pub fn release(p: &Path) {
    if let Ok(s) = name(p) {
        unsafe { vt_release(s.as_ptr()) }
    }
}
pub fn private_dir(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::DirBuilderExt;
    if path.is_symlink() {
        return Err("Private folder is a symbolic link.".into());
    }
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .map_err(|e| e.to_string())
}
pub fn create(path: &Path, data: &[u8]) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = File::options()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    f.write_all(data)
        .and_then(|_| f.sync_all())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks;
    #[test]
    fn a_second_icloud_version_blocks_edits_but_not_reading() {
        let p = Path::new("/v/a.md");
        assert!(status(2, p).is_err());
        assert!(readable_status(2, p).is_ok());
        for code in [1, 3, 4] {
            assert!(readable_status(code, p).is_err());
        }
    }

    #[test]
    fn missing_folder_is_not_recreated() {
        let root = std::env::temp_dir().join(tasks::new_block_id());
        assert!(tasks::add_task(&root, "test", None, None, None).is_err());
        assert!(!root.exists());
    }
    #[test]
    fn blocked_paths_and_competing_changes() {
        let root = std::env::temp_dir().join(tasks::new_block_id());
        fs::create_dir(&root).unwrap();
        let out = root.with_extension("outside");
        fs::create_dir(&out).unwrap();
        std::os::unix::fs::symlink(&out, root.join("Link")).unwrap();
        for note in ["Link/escape.md", "/outside", "../outside", ".hidden/test"] {
            assert!(tasks::add_task_in(&root, note, "test", None, None, None).is_err());
        }
        assert_eq!(fs::read_dir(&out).unwrap().count(), 0);
        let p = root.join("n.md");
        fs::write(&p, "latest").unwrap();
        assert!(commit(&root, &p, Some(b"stale"), Some(b"replacement")).is_err());
        assert_eq!(fs::read(&p).unwrap(), b"latest");
        fs::write(root.join(".Vault Tasks.md.icloud"), "pending").unwrap();
        assert!(tasks::add_task(&root, "test", None, None, None).is_err());
    }
}

#[cfg(test)]
mod extra {
    use super::*;
    use crate::{
        meta::{META_FILE, MetaStore},
        tasks,
    };
    #[test]
    fn concurrent_fields_preserve_future_metadata() {
        let root = std::env::temp_dir().join(tasks::new_block_id());
        fs::create_dir(&root).unwrap();
        fs::write(
            root.join(META_FILE),
            r#"{"future":{"version":2},"tasks":{"one":{"color":"blue"}}}"#,
        )
        .unwrap();
        let mut a = MetaStore::read(&root).unwrap();
        let mut b = MetaStore::read(&root).unwrap();
        a.update(&root, "one", |m| m.notes = "A".into()).unwrap();
        b.update(&root, "one", |m| m.lists.push("B".into()))
            .unwrap();
        let value: serde_json::Value =
            serde_json::from_slice(&fs::read(root.join(META_FILE)).unwrap()).unwrap();
        assert_eq!(value["tasks"]["one"]["notes"], "A");
        assert_eq!(value["tasks"]["one"]["lists"][0], "B");
        assert_eq!(value["tasks"]["one"]["color"], "blue");
        assert_eq!(value["future"]["version"], 2);
    }
    #[test]
    fn edits_keep_creation_date_permissions_and_attributes() {
        use std::os::unix::fs::PermissionsExt;
        use std::process::Command;
        let root = std::env::temp_dir().join(tasks::new_block_id());
        fs::create_dir(&root).unwrap();
        let p = root.join("n.md");
        fs::write(&p, "- [ ] One\n").unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o640)).unwrap();
        // Backdating the modified time also moves the creation date back.
        for args in [
            &["touch", "-t", "202001010000"][..],
            &["xattr", "-w", "com.example.tag", "keep"],
        ] {
            let ok = Command::new(args[0]).args(&args[1..]).arg(&p).status();
            assert!(ok.unwrap().success());
        }
        let before = fs::metadata(&p).unwrap();
        for title in ["Two", "Three"] {
            let t = tasks::scan_vault(&root, &[]).pop().unwrap();
            tasks::rename_task(&t, title).unwrap();
        }
        assert_eq!(fs::read_to_string(&p).unwrap(), "- [ ] Three\n");
        let after = fs::metadata(&p).unwrap();
        assert_eq!(after.created().unwrap(), before.created().unwrap());
        assert_eq!(after.permissions().mode(), before.permissions().mode());
        assert!(after.modified().unwrap() > before.modified().unwrap());
        let tag = Command::new("xattr")
            .args(["-p", "com.example.tag"])
            .arg(&p)
            .output()
            .unwrap();
        assert_eq!(tag.stdout, b"keep\n");
        // No temporary files left beside the note.
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
    }
    #[test]
    fn refused_write_preserves_data_for_retry() {
        let root = std::env::temp_dir().join(tasks::new_block_id());
        fs::create_dir(&root).unwrap();
        tasks::add_task(&root, "One", None, None, None).unwrap();
        let lock = lock(&root).unwrap();
        assert!(tasks::add_task(&root, "Two", None, None, None).is_err());
        assert_eq!(tasks::scan_vault(&root, &[]).len(), 1);
        drop(lock);
        tasks::add_task(&root, "Two", None, None, None).unwrap();
        assert_eq!(tasks::scan_vault(&root, &[]).len(), 2);
    }
}
