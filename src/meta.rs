//! App-only task data (notes and lists) that doesn't belong in the Markdown line.
//! Stored per vault in `.vault-tasks.json` at the vault root, so it syncs with the vault.
//! Tasks are matched by their Obsidian block ID (`^vt-abc123`).
use crate::storage;
use crate::tasks::Task;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
#[cfg(test)]
use std::fs;
use std::path::{Path, PathBuf};

pub const META_FILE: &str = ".vault-tasks.json";

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct TaskMeta {
    /// Markdown notes.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// Names of the app lists this task belongs to.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lists: Vec<String>,
    /// Position set by dragging the task within its group (lower is higher up).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<i64>,
    /// Position set by dragging the card in a Kanban column (lower is higher up).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board_rank: Option<i64>,
    #[serde(flatten)]
    extra: BTreeMap<String, serde_json::Value>,
}

impl TaskMeta {
    fn is_empty(&self) -> bool {
        self.notes.trim().is_empty()
            && self.lists.is_empty()
            && self.rank.is_none()
            && self.board_rank.is_none()
            && self.extra.is_empty()
    }
}

#[derive(Serialize, Deserialize, Default, Debug)]
struct VaultMeta {
    #[serde(default)]
    tasks: BTreeMap<String, TaskMeta>,
    #[serde(flatten)]
    extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Serialize, Deserialize, Default)]
pub struct MetaStore {
    vaults: HashMap<PathBuf, VaultMeta>,
}

impl MetaStore {
    pub fn read(root: &Path) -> Result<Self, String> {
        let path = root.join(META_FILE);
        if path.is_symlink() {
            return Err("Cannot use a linked metadata file.".into());
        }
        if path.is_file() {
            storage::readable(&path)?;
        }
        if root.join("..vault-tasks.json.icloud").exists() {
            return Err("Waiting for download of task notes.".into());
        }
        let vm = match storage::read(&path)? {
            Some(s) => {
                serde_json::from_slice(&s).map_err(|e| format!("{}: {e}", path.display()))?
            }
            None => VaultMeta::default(),
        };
        Ok(Self {
            vaults: HashMap::from([(root.to_owned(), vm)]),
        })
    }

    pub fn merge(&mut self, other: Self) {
        self.vaults.extend(other.vaults);
    }

    pub fn retain(&mut self, roots: &[PathBuf]) {
        self.vaults.retain(|r, _| roots.contains(r));
    }

    #[cfg(test)]
    fn load(roots: &[PathBuf]) -> Self {
        let mut store = Self::default();
        for root in roots {
            store.merge(Self::read(root).unwrap());
        }
        store
    }

    pub fn get(&self, t: &Task) -> Option<&TaskMeta> {
        let id = t.block_id.as_ref()?;
        self.vaults.get(&t.vault_root)?.tasks.get(id)
    }

    pub fn in_list(&self, t: &Task, list: &str) -> bool {
        self.get(t)
            .is_some_and(|m| m.lists.iter().any(|l| l == list))
    }

    /// Every list name used by any task.
    pub fn list_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .vaults
            .values()
            .flat_map(|m| m.tasks.values().flat_map(|t| t.lists.iter().cloned()))
            .collect();
        v.sort();
        v.dedup();
        v
    }

    // Always edit a fresh copy. Do not publish any changes to the UI before they reach disk.
    fn modify(
        &mut self,
        root: &Path,
        edit: impl FnOnce(&VaultMeta, &mut VaultMeta) -> Result<(), String>,
    ) -> Result<(), String> {
        let base = self
            .vaults
            .get(root)
            .ok_or("Wait for this folder to finish loading.")?;
        let _lock = storage::lock(root)?;
        let path = root.join(META_FILE);
        storage::check(root, &path)?;
        let bytes = storage::read(&path)?;
        let mut latest: VaultMeta = match bytes.as_deref() {
            None if !base.tasks.is_empty() => {
                return Err("Task notes file disappeared. Refresh before editing.".into());
            }
            None => VaultMeta::default(),
            Some(b) => {
                serde_json::from_slice(b).map_err(|e| format!("Unable to read task notes: {e}"))?
            }
        };
        edit(base, &mut latest)?;
        if bytes.is_some() || !latest.tasks.is_empty() {
            let out = serde_json::to_string_pretty(&latest).map_err(|e| e.to_string())? + "\n";
            storage::commit(root, &path, bytes.as_deref(), Some(out.as_bytes()))?;
        }
        self.vaults.insert(root.to_owned(), latest);
        Ok(())
    }

    pub fn update(
        &mut self,
        root: &Path,
        id: &str,
        f: impl FnOnce(&mut TaskMeta),
    ) -> Result<(), String> {
        self.modify(root,|base,latest|{
            let before=base.tasks.get(id).cloned().unwrap_or_default();
            let mut wanted=before.clone();
            f(&mut wanted);
            let now=latest.tasks.entry(id.to_string()).or_default();
            if now.is_empty() && !before.is_empty() && !wanted.is_empty() {
                return Err("The task details were removed elsewhere. Refresh before editing.".into())
            }
            macro_rules! merge {
                ($field:ident) => {
                    if wanted.$field != before.$field {
                        if now.$field != before.$field && now.$field != wanted.$field {
                            return Err("This task changed elsewhere. Review the current version before retrying.".into())
                        }
                        now.$field = wanted.$field;
                    }
                }
            }
            merge!(notes); merge!(lists); merge!(rank); merge!(board_rank);
            if now.is_empty(){latest.tasks.remove(id);}
            Ok(())
        })
    }

    /// Saves Kanban positions for several tasks in one write. The latest drag wins.
    pub fn set_board_ranks(&mut self, root: &Path, ranks: &[(String, i64)]) -> Result<(), String> {
        self.modify(root, |_, latest| {
            for (id, rank) in ranks {
                latest.tasks.entry(id.clone()).or_default().board_rank = Some(*rank);
            }
            Ok(())
        })
    }

    pub fn check_current(&self, t: &Task) -> Result<(), String> {
        if t.block_id.is_some() && Self::read(&t.vault_root)?.get(t) != self.get(t) {
            return Err(
                "The task details changed. Refresh before moving or deleting this task.".into(),
            );
        }
        Ok(())
    }

    // Stage the details before moving the line. A failed write to the target
    // must not separate the task from its notes in the source folder.
    pub fn move_to(&mut self, t: &Task, dest: &Path) -> Result<(), String> {
        use crate::tasks;
        self.check_current(t)?;
        let Some(id) = &t.block_id else {
            return tasks::move_task(t, dest, tasks::INBOX_FILE);
        };
        let details = self.get(t).cloned();
        self.modify(dest, |_, latest| {
            if latest.tasks.contains_key(id) {
                return Err(
                    "Destination already uses this task ID. The original is unchanged.".into(),
                );
            }
            if let Some(m) = &details {
                latest.tasks.insert(id.clone(), m.clone());
            }
            Ok(())
        })?;
        if let Err(e) = tasks::move_task(t, dest, tasks::INBOX_FILE) {
            if details.is_some() {
                self.modify(dest, |_, latest| {
                    if latest.tasks.get(id) == details.as_ref() {
                        latest.tasks.remove(id);
                    }
                    Ok(())
                })
                .map_err(|_| format!("{e} Check the destination for a copy of the notes."))?;
            }
            return Err(e);
        }
        if details.is_some() {
            self.modify(&t.vault_root, |_, latest| {
                if latest.tasks.get(id) != details.as_ref() {
                    return Err(
                        "Task moved. A newer copy of the notes remains in the source folder."
                            .into(),
                    );
                }
                latest.tasks.remove(id);
                Ok(())
            })?;
        }
        Ok(())
    }

    pub fn rename_list(&mut self, from: &str, to: Option<&str>) -> Result<(), String> {
        for root in self.vaults.keys().cloned().collect::<Vec<_>>() {
            self.modify(&root, |_, latest| {
                for m in latest.tasks.values_mut() {
                    if let Some(i) = m.lists.iter().position(|l| l == from) {
                        match to {
                            Some(n) if !m.lists.iter().any(|l| l == n) => {
                                m.lists[i] = n.to_string()
                            }
                            _ => {
                                m.lists.remove(i);
                            }
                        }
                    }
                }
                latest.tasks.retain(|_, m| !m.is_empty());
                Ok(())
            })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_and_notes() {
        let dir = std::env::temp_dir().join("vt-meta-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let roots = vec![dir.clone()];
        let mut m = MetaStore::load(&roots);
        m.update(&dir, "a", |t| t.lists.push("Errands".into()))
            .unwrap();
        m.update(&dir, "b", |t| t.notes = "- one\n- two".into())
            .unwrap();
        let m2 = MetaStore::load(&roots);
        assert_eq!(m2.list_names(), vec!["Errands".to_string()]);
        let mut m = m2;
        m.rename_list("Errands", Some("Home")).unwrap();
        assert_eq!(m.list_names(), vec!["Home".to_string()]);
        m.rename_list("Home", None).unwrap();
        let m = MetaStore::load(&roots);
        assert!(m.list_names().is_empty());
        assert_eq!(m.vaults[&dir].tasks.len(), 1);
    }
}

#[cfg(test)]
mod regression {
    use super::*;
    use crate::tasks;
    fn fresh() -> PathBuf {
        let path = std::env::temp_dir().join(tasks::new_block_id());
        fs::create_dir(&path).unwrap();
        path
    }
    #[test]
    fn independent_writers_keep_both_edits() {
        let dir = fresh();
        let mut a = MetaStore::read(&dir).unwrap();
        let mut b = MetaStore::read(&dir).unwrap();
        a.update(&dir, "first", |m| m.notes = "Blue".into())
            .unwrap();
        b.update(&dir, "second", |m| m.notes = "Green".into())
            .unwrap();
        let loaded = MetaStore::read(&dir).unwrap();
        assert_eq!(loaded.vaults[&dir].tasks.len(), 2);
    }
    #[test]
    fn conflicting_notes_leave_disk_and_editor_intact() {
        let dir = fresh();
        let mut a = MetaStore::read(&dir).unwrap();
        let mut b = MetaStore::read(&dir).unwrap();
        a.update(&dir, "a", |m| m.notes = "Blue".into()).unwrap();
        assert!(b.update(&dir, "a", |m| m.notes = "Green".into()).is_err());
        assert_eq!(
            MetaStore::read(&dir).unwrap().vaults[&dir].tasks["a"].notes,
            "Blue"
        );
        assert!(b.vaults[&dir].tasks.is_empty());
    }
    #[test]
    fn standalone_round_trip() {
        let dir = fresh();
        tasks::add_task(&dir, "Pack", None, None, None).unwrap();
        let scan = || tasks::scan_vault(&dir, &[]).pop().unwrap();
        let id = tasks::ensure_block_id(&scan()).unwrap();
        MetaStore::read(&dir)
            .unwrap()
            .update(&dir, &id, |m| {
                m.notes = "Blue".into();
                m.lists.push("Travel".into());
                m.rank = Some(42);
            })
            .unwrap();
        tasks::complete_task(&scan()).unwrap();
        assert!(scan().completed);
        tasks::uncomplete_task(&scan()).unwrap();
        let t = scan();
        let m = MetaStore::read(&dir).unwrap();
        assert!(!t.completed && m.in_list(&t, "Travel"));
        assert_eq!(m.get(&t).unwrap().notes, "Blue");
        assert_eq!(m.get(&t).unwrap().rank, Some(42));
        assert!(!dir.join(".obsidian").exists());
    }
}

pub fn validate(s: &str) -> Result<(), String> {
    serde_json::from_str::<VaultMeta>(s)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod transfers {
    use super::*;
    use crate::tasks;
    #[test]
    fn move_keeps_details_and_refuses_id_collision_or_stale_data() {
        let base = std::env::temp_dir().join(tasks::new_block_id());
        let (a, b) = (base.join("A"), base.join("B"));
        for root in [&a, &b] {
            fs::create_dir_all(root).unwrap();
        }
        let mut meta = MetaStore::load(&[a.clone(), b.clone()]);
        tasks::add_task(&a, "A", None, None, Some("one")).unwrap();
        let t = tasks::scan_vault(&a, &[]).pop().unwrap();
        meta.update(&a, "one", |m| m.notes = "Original".into())
            .unwrap();
        meta.update(&b, "one", |m| m.notes = "Unrelated".into())
            .unwrap();
        assert!(meta.move_to(&t, &b).is_err());
        assert_eq!(tasks::scan_vault(&a, &[]).len(), 1);
        assert!(tasks::scan_vault(&b, &[]).is_empty());
        meta.update(&b, "one", |m| m.notes.clear()).unwrap();
        MetaStore::read(&a)
            .unwrap()
            .update(&a, "one", |m| m.notes = "New".into())
            .unwrap();
        assert!(meta.move_to(&t, &b).is_err());
        meta.merge(MetaStore::read(&a).unwrap());
        meta.move_to(&t, &b).unwrap();
        let moved = tasks::scan_vault(&b, &[]).pop().unwrap();
        assert_eq!(
            MetaStore::read(&b).unwrap().get(&moved).unwrap().notes,
            "New"
        );
        assert!(tasks::scan_vault(&a, &[]).is_empty());
    }
}
