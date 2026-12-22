//! Portable, versioned backups never serialize Config, credentials or Outlook data.
use crate::{
    Config,
    meta::{self, MetaStore},
    storage, tasks,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use walkdir::WalkDir;

#[derive(Serialize, Deserialize, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
pub struct Archive {
    version: u32,
    pub files: BTreeMap<String, String>,
    pub lists: Vec<String>,
}
fn io(e: std::io::Error) -> String {
    e.to_string()
}
impl Archive {
    pub fn capture(root: &Path, lists: &[String], excluded: &[String]) -> Result<Self, String> {
        let _lock = storage::lock(root)?;
        let mut files = BTreeMap::new();
        MetaStore::read(root)?;
        let skip: Vec<_> = excluded.iter().map(|x| x.to_lowercase()).collect();
        for entry in WalkDir::new(root)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| {
                e.depth() == 0
                    || !e.file_name().to_string_lossy().starts_with('.')
                    || e.file_name() == meta::META_FILE
                    || e.file_name().to_string_lossy().ends_with(".icloud")
            })
        {
            let e = entry.map_err(|e| e.to_string())?;
            if !e.file_type().is_file() {
                continue;
            }
            let p = e.path();
            let key = p
                .strip_prefix(root)
                .unwrap()
                .to_str()
                .ok_or("Unsupported file name")?;
            if key.ends_with(".icloud") {
                return Err("Download the folder in Finder before copying.".into());
            }
            if key != meta::META_FILE
                && (!key.ends_with(".md") || skip.iter().any(|x| key.to_lowercase().contains(x)))
            {
                continue;
            }
            storage::check(root, p)?;
            files.insert(key.to_owned(), storage::read_text(p)?);
        }
        let archive = Self {
            version: 1,
            files,
            lists: lists.to_vec(),
        };
        archive.validate()?;
        Ok(archive)
    }
    pub fn count(&self) -> usize {
        self.files
            .iter()
            .filter(|(p, _)| p.ends_with(".md"))
            .map(|(_, s)| s.lines().filter(|l| tasks::parse_line(l).is_some()).count())
            .sum()
    }
    fn validate(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err("Unsupported backup version.".into());
        }
        for (key, data) in &self.files {
            if key == meta::META_FILE {
                meta::validate(data)?;
                continue;
            }
            if !key.ends_with(".md")
                || key.contains(['\0', '\\'])
                || key
                    .split('/')
                    .any(|part| part.is_empty() || part.starts_with('.'))
            {
                return Err("Invalid path in backup. No files restored.".into());
            }
        }
        Ok(())
    }
    pub fn load(path: &Path) -> Result<Self, String> {
        let archive: Self = serde_json::from_slice(&fs::read(path).map_err(io)?)
            .map_err(|e| format!("Invalid Checkmarkdown backup: {e}"))?;
        archive.validate()?;
        Ok(archive)
    }
    pub fn save(&self, path: &Path) -> Result<(), String> {
        self.validate()?;
        let data = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        storage::create(path, &data)?;
        if Self::load(path)? != *self {
            return Err("Backup could not be verified.".into());
        }
        Ok(())
    }
    // No deletes or overwrites, even if the restore is interrupted midway.
    pub fn restore(&self, root: &Path) -> Result<(), String> {
        self.validate()?;
        let _lock = storage::lock(root)?;
        if fs::read_dir(root)
            .map_err(io)?
            .any(|e| e.is_err() || e.unwrap().file_name() != ".DS_Store")
        {
            return Err("Choose a new, empty folder. Existing files are left untouched.".into());
        }
        for (key, s) in &self.files {
            let file = root.join(key);
            storage::check(root, &file)?;
            fs::create_dir_all(file.parent().unwrap()).map_err(io)?;
            storage::check(root, &file)?;
            storage::create(&file, s.as_bytes())?;
        }
        self.verify(root)?;
        MetaStore::read(root)?;
        Ok(())
    }
    pub fn verify(&self, root: &Path) -> Result<(), String> {
        for (key, s) in &self.files {
            let p = root.join(key);
            storage::check(root, &p)?;
            if storage::read_text(&p)? != *s {
                return Err("Files changed while copying. Original folder remains active.".into());
            }
        }
        Ok(())
    }
}

pub fn directory() -> PathBuf {
    Config::home().join("Backups")
}
pub fn snapshot(root: &Path, lists: &[String], folder_id: Option<&str>) -> Result<PathBuf, String> {
    let base = directory();
    storage::private_dir(&base)?;
    let stamp = chrono::Local::now().format("%Y-%m-%d").to_string();
    let manual = folder_id.is_none();
    let id = folder_id.unwrap_or("");
    if !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err("Invalid folder ID.".into());
    }
    let path = if manual {
        base.join(format!(
            "Before switch {stamp} {}.vtbackup",
            tasks::new_block_id()
        ))
    } else {
        base.join(format!("{stamp}_{id}.vtbackup"))
    };
    if !manual && path.try_exists().map_err(io)? {
        Archive::load(&path)?;
        return Ok(path);
    }
    let archive = Archive::capture(root, lists, &[])?;
    if !manual && archive.files.is_empty() {
        return Ok(path);
    }
    archive.save(&path)?;
    if !manual {
        prune(&base, id)?;
    }
    Ok(path)
}
fn prune(dir: &Path, id: &str) -> Result<(), String> {
    let mut names = fs::read_dir(dir)
        .map_err(io)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.extension().is_some_and(|e| e == "vtbackup")
                && p.file_stem()
                    .and_then(|s| s.to_str())
                    .and_then(|s| s.strip_suffix(&format!("_{id}")))
                    .is_some_and(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok())
        })
        .collect::<Vec<_>>();
    names.sort();
    for p in names.into_iter().rev().skip(7) {
        fs::remove_file(p).map_err(io)?
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn temp() -> PathBuf {
        let p = std::env::temp_dir().join(tasks::new_block_id());
        fs::create_dir(&p).unwrap();
        p
    }
    #[test]
    fn export_restore_retains_tasks_and_metadata() {
        let root = temp();
        tasks::add_task_in(&root, "Work/Plan", "Discuss", None, None, Some("abc")).unwrap();
        MetaStore::read(&root)
            .unwrap()
            .update(&root, "abc", |m| {
                m.notes = "Memo".into();
                m.lists.push("Home".into());
                m.rank = Some(4)
            })
            .unwrap();
        fs::write(root.join("config.json"), "SECRET").unwrap();
        let archive = Archive::capture(&root, &["Empty".into(), "Home".into()], &[]).unwrap();
        let file = temp().join("backup.vtbackup");
        archive.save(&file).unwrap();
        assert!(!fs::read_to_string(&file).unwrap().contains("SECRET"));
        let copy = Archive::load(&file).unwrap();
        let dest = temp();
        copy.restore(&dest).unwrap();
        assert!(copy.restore(&dest).is_err());
        assert_eq!(Archive::capture(&dest, &copy.lists, &[]).unwrap(), archive);
        assert_eq!(copy.count(), 1);
        fs::write(root.join("Work/Plan.md"), "Changed").unwrap();
        assert!(copy.verify(&root).is_err());
    }
    #[test]
    fn invalid_archive_cannot_escape_or_overwrite() {
        for key in [
            "../a.md",
            "/absolute.md",
            ".secret/x.md",
            "x.json",
            "x//b.md",
        ] {
            let root = temp();
            let archive = Archive {
                version: 1,
                lists: vec![],
                files: BTreeMap::from([(key.into(), "bad".into())]),
            };
            assert!(archive.restore(&root).is_err());
            assert_eq!(fs::read_dir(root).unwrap().count(), 0);
        }
    }
    #[test]
    fn retains_seven_daily_snapshots_only() {
        let base = temp();
        for day in 1..=10 {
            fs::write(base.join(format!("2026-01-{day:02}_alpha.vtbackup")), "").unwrap()
        }
        fs::write(base.join("manual.vtbackup"), "").unwrap();
        fs::write(base.join("2026-01-01_beta.vtbackup"), "").unwrap();
        prune(&base, "alpha").unwrap();
        assert_eq!(fs::read_dir(&base).unwrap().count(), 9);
        assert!(!base.join("2026-01-03_alpha.vtbackup").exists());
        assert!(base.join("2026-01-04_alpha.vtbackup").exists());
    }
}
