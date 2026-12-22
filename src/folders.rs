use super::*;
use crate::backup::Archive;
use std::{fs, path::Path, sync::mpsc};

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Folder {
    id: String,
    managed: bool,
    bookmark: Option<String>,
    cloud: bool,
}
impl Config {
    pub(super) fn home() -> PathBuf {
        #[cfg(test)]
        let home = {
            static HOME: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
            HOME.get_or_init(|| {
                std::env::temp_dir().join(format!("vt-home-{}", tasks::new_block_id()))
            })
            .clone()
        };
        #[cfg(not(test))]
        let home = dirs::config_dir().expect("macOS Application Support folder unavailable");
        home.join(if cfg!(feature = "preview") {
            "vault-tasks-preview"
        } else {
            "vault-tasks"
        })
    }
    pub(super) fn local() -> PathBuf {
        Self::home().join("On My Mac")
    }
    pub(super) fn path() -> PathBuf {
        Self::home().join("config.json")
    }
    pub(super) fn load() -> Result<Self, String> {
        let mut cfg = Self::read_at(&Self::path())?;
        cfg.resolve_folders();
        Ok(cfg)
    }
    /// Reopens saved folder access, following a folder that was renamed or moved.
    fn resolve_folders(&mut self) {
        for path in self.vaults.clone() {
            let info = self.folders.entry(path.clone()).or_insert_with(|| Folder {
                id: tasks::new_block_id(),
                ..Default::default()
            });
            if let Some(bookmark) = &info.bookmark
                && let Some(resolved) = storage::resolve(bookmark)
            {
                // Bookmarks follow a deleted folder into the Trash. Keep the original path and
                // bookmark, so it shows as missing and reconnects if it's put back.
                if storage::trashed(&resolved) {
                    storage::release(&resolved);
                    continue;
                }
                info.bookmark = storage::bookmark(&resolved).or_else(|| Some(bookmark.clone()));
                if resolved != path && !self.vaults.contains(&resolved) {
                    self.replace_path(&path, &resolved);
                }
            }
        }
    }
    fn read_at(path: &Path) -> Result<Self, String> {
        if path.is_symlink() {
            return Err("Settings cannot be a symbolic link.".into());
        }
        let Some(bytes) = storage::read(path)? else {
            return Ok(Self::default());
        };
        let mut cfg: Self = serde_json::from_slice(&bytes)
            .map_err(|e| format!("Settings could not be read. Your files are unchanged. {e}"))?;
        cfg.original = Some(bytes);
        Ok(cfg)
    }
    fn save_at(&mut self, p: &Path) -> Result<(), String> {
        let root = p.parent().ok_or("Invalid settings path")?;
        storage::private_dir(root)?;
        let _lock = storage::lock(root)?;
        let data = serde_json::to_vec_pretty(&self).map_err(|e| e.to_string())?;
        if let Some(previous) = &self.original
            && previous != &data
        {
            if storage::read(p)?.as_ref() != Some(previous) {
                return Err("Settings changed in another copy. Reopen Checkmarkdown first.".into());
            }
            let recovery = root.join("config.previous.json");
            storage::check(root, &recovery)?;
            let old = storage::read(&recovery)?;
            storage::commit(root, &recovery, old.as_deref(), Some(previous))?;
        }
        storage::commit(root, p, self.original.as_deref(), Some(&data))?;
        self.original = Some(data);
        Ok(())
    }
    fn recover_at(path: &Path) -> Result<Self, String> {
        let root = path.parent().ok_or("No settings directory")?;
        let _lock = storage::lock(root)?;
        let Some(current) = storage::read(path)? else {
            return Err("No settings to repair.".into());
        };
        if serde_json::from_slice::<Self>(&current).is_ok() {
            return Self::read_at(path);
        }
        let previous = Self::read_at(&root.join("config.previous.json"))?
            .original
            .ok_or("No previous settings saved.")?;
        let damaged = root.join(format!("config-damaged-{}.json", tasks::new_block_id()));
        storage::create(&damaged, &current)?;
        storage::commit(root, path, Some(&current), Some(&previous))?;
        Self::read_at(path)
    }
    fn save(&mut self) -> Result<(), String> {
        self.save_at(&Self::path())
    }
    fn replace_path(&mut self, old: &Path, new: &Path) {
        for p in self
            .vaults
            .iter_mut()
            .chain(self.vault_for.values_mut())
            .chain(self.capture_vault.iter_mut())
        {
            if p == old {
                *p = new.to_owned()
            }
        }
        if let Some(info) = self.folders.remove(old) {
            self.folders.insert(new.to_owned(), info);
        }
    }
    fn validate_root(&self, p: &Path) -> Result<(), String> {
        if !p.is_absolute() || !p.is_dir() || p.is_symlink() || p.parent().is_none() {
            return Err("Select a task folder, without symbolic links.".into());
        }
        let candidate = p.canonicalize().map_err(|e| e.to_string())?;
        if storage::trashed(&candidate) {
            return Err("This folder is in the Trash. Put it back first.".into());
        }
        if dirs::home_dir().is_some_and(|home| home.starts_with(&candidate))
            || Config::home().starts_with(&candidate)
            || candidate.starts_with(backup::directory())
        {
            return Err("Choose a dedicated task folder.".into());
        }
        for existing in &self.vaults {
            let root = existing.canonicalize().unwrap_or_else(|_| existing.clone());
            if root.starts_with(&candidate) || candidate.starts_with(&root) {
                return Err("This folder overlaps a folder already in Checkmarkdown.".into());
            }
        }
        Ok(())
    }
    pub(super) fn label(&self, root: &Path) -> String {
        label(&self.vaults, root)
    }
}
pub(super) fn label(roots: &[PathBuf], root: &Path) -> String {
    let name = vault_name(root);
    if roots.iter().filter(|v| vault_name(v) == name).count() > 1 {
        return format!(
            "{} · {}",
            name,
            roots.iter().position(|v| v == root).unwrap_or(0) + 1
        );
    }
    name
}

const ADD_FOLDER_HINT: &str = "Use your Obsidian vault, an iCloud Drive folder or any folder on this Mac. Checkmarkdown finds tasks in its .md files and saves new tasks and their details there.";
enum Request {
    Connect(PathBuf, bool),
    Transfer(PathBuf, PathBuf),
    Restore(Archive),
    Export(PathBuf),
    Detach(PathBuf),
    Clear,
}
#[derive(Default)]
pub(super) struct State {
    pending: Option<Request>,
    pub startup_error: Option<String>,
    pub warning: Option<String>,
    pub notice: Option<String>,
    pub draft: Option<String>,
    backup_job: Option<mpsc::Receiver<Result<(), String>>>,
    last_backup: HashMap<PathBuf, NaiveDate>,
}
impl App {
    pub(super) fn persist(&mut self) {
        self.folders.warning = self.cfg.save().err();
    }
    pub(super) fn backups(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.folders.backup_job {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_secs(1));
                    return;
                }
                Ok(Ok(())) => {}
                _ => {
                    self.folders.warning = Some(
                        "Local snapshot failed. Check storage and export a backup in Settings."
                            .into(),
                    )
                }
            }
            self.folders.backup_job = None;
        }
        let today = Local::now().date_naive();
        let roots: Vec<_> = self
            .cfg
            .vaults
            .iter()
            .filter(|v| {
                self.cfg.folders.get(*v).is_some_and(|f| f.managed)
                    && self.folders.last_backup.get(*v) != Some(&today)
                    && self.scanner.ready(v)
                    && self.tasks.iter().any(|t| &t.vault_root == *v)
            })
            .map(|root| (root.clone(), self.cfg.folders[root].id.clone()))
            .collect();
        if roots.is_empty() {
            return;
        }
        let lists = self.cfg.lists.clone();
        let (send, rx) = mpsc::channel();
        self.folders.backup_job = Some(rx);
        for (root, _) in &roots {
            self.folders.last_backup.insert(root.clone(), today);
        }
        std::thread::spawn(move || {
            let result = roots
                .iter()
                .try_for_each(|(r, id)| backup::snapshot(r, &lists, Some(id)).map(|_| ()));
            let _ = send.send(result);
        });
    }
    fn apply_config(&mut self, mut next: Config) -> Result<(), String> {
        next.save()?;
        self.cfg = next;
        self.folders.last_backup.clear();
        self.folders.warning = None;
        self.error = None;
        self.rescan();
        Ok(())
    }
    fn connect(
        &mut self,
        path: PathBuf,
        managed: bool,
        old: Option<&Path>,
        lists: &[String],
    ) -> Result<(), String> {
        self.cfg.validate_root(&path)?;
        let mut next = self.cfg.clone();
        let cloud = storage::cloud(&path);
        let bookmark = if path.starts_with(Config::home()) {
            None
        } else {
            storage::bookmark(&path)
        };
        if let Some(prev) = old {
            next.replace_path(prev, &path);
        } else {
            next.vaults.push(path.clone());
        }
        for list in lists {
            if !next.lists.contains(list) {
                next.lists.push(list.clone());
            }
        }
        let info = next.folders.entry(path.clone()).or_default();
        if info.id.is_empty() {
            info.id = tasks::new_block_id()
        }
        info.managed = managed;
        info.bookmark = bookmark;
        info.cloud = cloud;
        let first = self.cfg.vaults.is_empty();
        if first {
            next.capture_vault = Some(path.clone());
        }
        self.apply_config(next)?;
        if let Some(prev) = old {
            storage::release(prev)
        }
        if first {
            self.view = View::All;
            self.focus_new = true;
            self.draft.vault = 0;
        }
        self.folders.notice = Some(format!("Connected {}", path.display()));
        Ok(())
    }
    fn pick(&mut self, cloud: bool, from: Option<PathBuf>) -> Result<(), String> {
        let mut dialog = rfd::FileDialog::new().set_title(if cloud {
            "Choose a task folder in iCloud Drive"
        } else {
            "Choose a folder for your tasks"
        });
        if cloud && let Some(home) = dirs::home_dir() {
            let drive = home.join("Library/Mobile Documents/com~apple~CloudDocs");
            if drive.is_dir() {
                dialog = dialog.set_directory(drive)
            }
        }
        if let Some(p) = dialog.pick_folder() {
            self.cfg.validate_root(&p)?;
            if cloud && !storage::cloud(&p) {
                return Err(
                    "Choose a folder inside iCloud Drive.".into(),
                );
            }
            self.folders.pending = Some(match from {
                Some(old) => Request::Transfer(old, p),
                // iCloud is decided by where the folder is, not which button chose it.
                None => Request::Connect(p.clone(), storage::cloud(&p)),
            });
        }
        Ok(())
    }
    pub(super) fn save_local(&mut self, title: &str, due: Option<NaiveDate>) -> Result<(), String> {
        let local = Config::local();
        if !self.cfg.vaults.contains(&local) {
            self.on_mac()?;
        }
        tasks::add_task(&local, title, due, None, None)
    }
    fn on_mac(&mut self) -> Result<(), String> {
        let root = Config::local();
        storage::private_dir(&root)?;
        self.connect(root, true, None, &[])
    }
    fn confirm(&mut self, request: Request) -> Result<(), String> {
        match request {
            Request::Connect(p, cloud) => {
                let empty = fs::read_dir(&p)
                    .map_err(|e| e.to_string())?
                    .all(|e| e.is_ok_and(|e| e.file_name() == ".DS_Store"));
                self.connect(p, cloud && empty, None, &[])
            }
            Request::Detach(path) => {
                if !self.draft.text.is_empty() || self.capture.is_some() {
                    return Err("Finish the current draft before disconnecting.".into());
                }
                let mut next = self.cfg.clone();
                next.vaults.retain(|p| p != &path);
                next.folders.remove(&path);
                next.vault_for.retain(|_, p| p != &path);
                if self.capture_root().as_ref() == Some(&path) {
                    next.capture_vault = Some(path.clone())
                }
                self.apply_config(next)?;
                storage::release(&path);
                self.folders.notice = Some("Disconnected. Files were left in place.".into());
                self.draft.vault = 0;
                Ok(())
            }
            Request::Export(path) => {
                if let Some(file) = rfd::FileDialog::new()
                    .set_file_name("Checkmarkdown.vtbackup")
                    .save_file()
                {
                    let archive = Archive::capture(&path, &self.cfg.lists, &self.cfg.excluded)?;
                    archive.save(&file)?;
                    self.folders.notice = Some(format!("Verified backup · {}", file.display()));
                }
                Ok(())
            }
            Request::Restore(archive) => {
                if let Some(p) = rfd::FileDialog::new()
                    .set_title("Restore to an empty folder")
                    .pick_folder()
                {
                    self.cfg.validate_root(&p)?;
                    archive.restore(&p)?;
                    self.connect(p, true, None, &archive.lists)?;
                }
                Ok(())
            }
            Request::Transfer(old, dest) => {
                if !dest.exists() && dest.starts_with(Config::home()) {
                    storage::private_dir(&dest)?;
                }
                self.cfg.validate_root(&dest)?;
                let file = backup::snapshot(&old, &self.cfg.lists, None)?;
                let archive = Archive::load(&file)?;
                archive.restore(&dest)?;
                if Archive::capture(&old, &self.cfg.lists, &[])? != archive {
                    return Err("The original folder changed while copying. It remains active. Review the duplicate before retrying.".into());
                }
                self.connect(dest, true, Some(&old), &[])?;
                self.folders.notice = Some(format!(
                    "Copy verified. The original remains in {}.",
                    old.display()
                ));
                Ok(())
            }
            Request::Clear => {
                let dir = backup::directory();
                if dir.is_symlink() {
                    return Err("Cannot clear a linked directory.".into());
                }
                for e in fs::read_dir(dir).map_err(|e| e.to_string())? {
                    let p = e.map_err(|e| e.to_string())?.path();
                    if p.is_file() && p.extension().is_some_and(|s| s == "vtbackup") {
                        fs::remove_file(p).map_err(|e| e.to_string())?
                    }
                }
                self.folders.notice = Some("Local backups deleted.".into());
                Ok(())
            }
        }
    }
    fn ask_restore(&mut self) -> Result<(), String> {
        let mut picker = rfd::FileDialog::new().add_filter("Checkmarkdown backup", &["vtbackup"]);
        if backup::directory().is_dir() {
            picker = picker.set_directory(backup::directory());
        }
        if let Some(p) = picker.pick_file() {
            self.folders.pending = Some(Request::Restore(Archive::load(&p)?))
        }
        Ok(())
    }
    fn confirm_ui(&mut self, ui: &mut egui::Ui) -> Result<(), String> {
        let Some(req) = &self.folders.pending else {
            return Ok(());
        };
        let (title, detail, button) = match req {
            Request::Connect(path, cloud) => (
                "Connect this folder?",
                format!(
                    "{}\nCheckmarkdown reads Markdown here and edits task lines in place. Notes and lists use .vault-tasks.json. {}",
                    path.display(),
                    if *cloud {
                        "Apple syncs this folder. Multi-device editing is experimental. Keep a backup."
                    } else {
                        ""
                    }
                ),
                "Connect",
            ),
            Request::Transfer(old, new) => (
                "Switch storage?",
                format!(
                    "Copy all Markdown and task details from {} to {}. The destination must be empty. We’ll verify the copy and keep the original. Multi-device editing is experimental.",
                    old.display(),
                    new.display()
                ),
                "Back up and switch",
            ),
            Request::Restore(a) => (
                "Restore a copy?",
                format!(
                    "{} files · {} checkboxes · {} lists. Choose an empty folder. Existing folders stay connected.",
                    a.files.len(),
                    a.count(),
                    a.lists.len()
                ),
                "Choose folder…",
            ),
            Request::Export(p) => (
                "Export a full backup?",
                format!(
                    "Includes entire Markdown files from {}, including unrelated text, plus task details and list names. Excluded files are skipped. This file is unencrypted.",
                    p.display()
                ),
                "Choose new file…",
            ),
            Request::Detach(path) => (
                "Disconnect this folder?",
                format!(
                    "{} stays on disk. Review your Quick Capture destination afterward.",
                    path.display()
                ),
                "Disconnect",
            ),
            Request::Clear => (
                "Delete local backups?",
                "This permanently removes local recovery archives. Task folders stay intact."
                    .into(),
                "Delete backups",
            ),
        };
        Frame::new()
            .fill(field_bg())
            .inner_margin(14)
            .corner_radius(8)
            .show(ui, |ui| {
                ui.label(RichText::new(title).strong());
                ui.label(detail);
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button(button).clicked() {
                        let pending = self.folders.pending.take().unwrap();
                        self.confirm(pending)?;
                    }
                    if ui.button("Cancel").clicked() {
                        self.folders.pending = None;
                    }
                    Ok(())
                })
                .inner
            })
            .inner
    }
    pub(super) fn welcome(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default()
            .frame(Frame::new().fill(main_bg()).inner_margin(24))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.set_max_width(470.);
                        ui.add_space((ui.available_height() * 0.08).clamp(4., 46.));
                        glyph(ui, 44., Glyph::Logo);
                        ui.add_space(8.);
                        ui.label(
                            RichText::new("Checkmarkdown")
                                .family(fonts::heading())
                                .size(34.)
                                .color(text()),
                        );
                        ui.label(
                            RichText::new("Where would you like to keep your tasks?").size(16.),
                        );
                        ui.add_space(24.);
                        if let Some(e) = &self.folders.startup_error {
                            ui.colored_label(red(), e);
                            if ui.button("Show settings in Finder").clicked() {
                                reveal(&Config::path())
                            }
                            if Config::home().join("config.previous.json").is_file()
                                && ui.button("Restore previous settings").clicked()
                            {
                                match Config::recover_at(&Config::path())
                                    .and_then(|_| Config::load())
                                {
                                    Ok(c) => {
                                        self.cfg = c;
                                        self.folders.startup_error = None;
                                        self.rescan();
                                    }
                                    Err(err) => self.folders.startup_error = Some(err),
                                }
                            }
                            if ui.button("Try again").clicked() {
                                match Config::load() {
                                    Ok(c) => {
                                        self.cfg = c;
                                        self.folders.startup_error = None;
                                        self.rescan()
                                    }
                                    Err(e) => self.folders.startup_error = Some(e),
                                }
                            }
                            return;
                        }
                        if let Some(e) = &self.error {
                            ui.colored_label(red(), e);
                        }
                        if self.folders.pending.is_some() {
                            if let Err(e) = self.confirm_ui(ui) {
                                self.error = Some(e);
                            }
                            return;
                        }
                        let choices = [
                            (
                                "On My Mac",
                                "Start here for private, offline tasks. No sign-in.",
                            ),
                            ("Add a folder", ADD_FOLDER_HINT),
                        ];
                        for (i, (title, hint)) in choices.iter().enumerate() {
                            let mut button = egui::Button::new(
                                RichText::new(*title).size(15.).strong().color(if i == 0 {
                                    Color32::WHITE
                                } else {
                                    text()
                                }),
                            )
                            .corner_radius(9);
                            button = button.fill(if i == 0 {
                                Color32::from_rgb(26, 99, 202)
                            } else {
                                field_bg()
                            });
                            if ui.add_sized([ui.available_width(), 42.], button).clicked() {
                                self.error = None;
                                if let Err(e) = match i {
                                    0 => self.on_mac(),
                                    _ => self.pick(false, None),
                                } {
                                    self.error = Some(e);
                                }
                            }
                            ui.label(RichText::new(*hint).size(12.5).color(subtle()));
                            ui.add_space(14.);
                        }
                        if ui.link("Restore a backup…").clicked()
                            && let Err(e) = self.ask_restore()
                        {
                            self.error = Some(e)
                        }
                    });
                });
            });
    }
    pub(super) fn folder_settings(&mut self, ui: &mut egui::Ui) -> Result<(), String> {
        section(
            ui,
            "Task folders",
            &format!("{ADD_FOLDER_HINT} Disconnecting a folder leaves its files untouched."),
        );
        if let Some(s) = &self.folders.notice {
            ui.colored_label(green(), s);
        }
        if self.folders.pending.is_some() {
            return self.confirm_ui(ui);
        }
        for root in self.cfg.vaults.clone() {
            let info = self.cfg.folders.get(&root).cloned().unwrap_or_default();
            let kind = if info.cloud {
                "iCloud Drive · experimental"
            } else if info.managed {
                "On My Mac"
            } else {
                "Linked folder"
            };
            ui.add_space(6.);
            ui.horizontal_wrapped(|ui| {
                ui.strong(self.cfg.label(&root))
                    .on_hover_text(root.display().to_string());
                ui.label(RichText::new(kind).color(subtle()).size(12.));
                if !self.scanner.ready(&root)
                    && ui.small_button("Reconnect…").clicked()
                    && let Some(p) = rfd::FileDialog::new()
                        .set_title("Select the same task folder to restore access")
                        .pick_folder()
                {
                    if p == root {
                        let mut next = self.cfg.clone();
                        if let Some(folder) = next.folders.get_mut(&root) {
                            folder.bookmark = storage::bookmark(&root);
                        }
                        if let Err(e) = self.apply_config(next) {
                            self.error = Some(e)
                        }
                    } else {
                        self.error = Some(
                            "Choose the same folder, or connect a different folder separately."
                                .into(),
                        );
                    }
                }
                if ui.small_button("Finder").clicked() {
                    reveal(&root)
                }
                if ui.small_button("Back up…").clicked() {
                    self.folders.pending = Some(Request::Export(root.clone()));
                }
                if info.managed {
                    if info.cloud {
                        if ui.small_button("Copy to Mac…").clicked() {
                            let mut local = Config::local();
                            if local.exists() {
                                local = Config::home()
                                    .join(format!("On My Mac {}", tasks::new_block_id()))
                            }
                            self.folders.pending = Some(Request::Transfer(root.clone(), local));
                        }
                    } else if ui.small_button("Use iCloud…").clicked()
                        && let Err(e) = self.pick(true, Some(root.clone()))
                    {
                        self.error = Some(e)
                    }
                }
                if ui.small_button("Disconnect…").clicked() {
                    self.folders.pending = Some(Request::Detach(root.clone()))
                }
            });
            ui.label(
                RichText::new(root.display().to_string())
                    .size(11.5)
                    .color(subtle()),
            );
        }
        ui.add_space(8.);
        ui.horizontal_wrapped(|ui| {
            if !self.cfg.vaults.contains(&Config::local()) && ui.button("+ On My Mac").clicked() {
                self.on_mac()?
            }
            if ui.button("+ Add folder…").clicked() {
                self.pick(false, None)?
            }
            Ok::<_, String>(())
        })
        .inner?;
        ui.add_space(16.);
        section(
            ui,
            "Backup & recovery",
            if outlook::ENABLED {
                "Managed folders keep seven daily backups on this Mac. Linked folders use manual backups. Exports never include Outlook."
            } else {
                "Managed folders keep seven daily backups on this Mac. Linked folders use manual backups."
            },
        );
        ui.horizontal_wrapped(|ui| {
            if ui.button("Restore…").clicked() {
                self.ask_restore()?;
            }
            if ui.button("Export task list…").clicked()
                && let Some(p) = rfd::FileDialog::new().set_file_name("Tasks.md").save_file()
            {
                if self.scanner.incomplete(&self.cfg.vaults) {
                    return Err("Wait for every folder to load before exporting.".to_string());
                }
                if self.cfg.vaults.iter().any(|root| p.starts_with(root)) {
                    return Err("Save outside your task folders to avoid duplicates.".into());
                }
                let mut s = String::from("# Tasks\n\n");
                for t in &self.tasks {
                    s.push_str(t.raw_line.trim_start());
                    s.push('\n');
                }
                storage::create(&p, s.as_bytes())?;
                self.folders.notice = Some(
                    "Exported task lines only. Use Back up to also keep notes and lists.".into(),
                );
            }
            if backup::directory().exists() {
                if ui.button("Show backups").clicked() {
                    reveal(&backup::directory())
                }
                if ui.small_button("Delete backups…").clicked() {
                    self.folders.pending = Some(Request::Clear)
                }
            }
            Ok(())
        })
        .inner
    }
}
pub(super) fn reveal(p: &Path) {
    let _ = std::process::Command::new("open").arg("-R").arg(p).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_config_and_stale_config() {
        let root = std::env::temp_dir().join(tasks::new_block_id());
        fs::create_dir(&root).unwrap();
        let path = root.join("config.json");
        fs::write(&path,r#"{"vaults":["/A","/B"],"capture_vault":"/B","capture_note":"Drafts","vault_for":{"All":"/A"},"excluded":["Journal"]}"#).unwrap();
        let mut a = Config::read_at(&path).unwrap();
        let mut b = Config::read_at(&path).unwrap();
        a.replace_path(Path::new("/B"), Path::new("/C"));
        a.save_at(&path).unwrap();
        assert!(b.save_at(&path).is_err());
        let c = Config::read_at(&path).unwrap();
        assert_eq!(c.capture_vault, Some("/C".into()));
        assert_eq!(c.vault_for["All"], PathBuf::from("/A"));
        assert_eq!(c.excluded, ["Journal"]);
        assert_eq!(c.capture_note, "Drafts");
        fs::write(&path, "{").unwrap();
        assert!(Config::read_at(&path).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{");
        assert_eq!(
            Config::recover_at(&path).unwrap().capture_vault,
            Some("/B".into())
        );
    }
    #[test]
    fn trashed_folder_is_not_followed() {
        let base = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(tasks::new_block_id());
        let notes = base.join("Notes");
        let trash = base.join(".Trash");
        let renamed = base.join("Renamed");
        fs::create_dir_all(&notes).unwrap();
        fs::create_dir(&trash).unwrap();
        fs::write(notes.join("a.md"), "- [ ] One\n").unwrap();
        let mut cfg = Config::default();
        cfg.vaults.push(notes.clone());
        cfg.capture_vault = Some(notes.clone());
        cfg.folders.insert(
            notes.clone(),
            Folder {
                id: "vt-a".into(),
                bookmark: Some(storage::bookmark(&notes).unwrap()),
                ..Default::default()
            },
        );
        let load = || {
            let mut c = cfg.clone();
            c.resolve_folders();
            c
        };
        fs::rename(&notes, trash.join("Notes")).unwrap();
        let c = load();
        assert_eq!(c.vaults, std::slice::from_ref(&notes));
        assert_eq!(c.capture_vault, Some(notes.clone()));
        assert_eq!(c.folders[&notes].bookmark, cfg.folders[&notes].bookmark);
        assert!(tasks::add_task(&notes, "Lost?", None, None, None).is_err());
        // Settings saved by an earlier preview may already point into the Trash.
        assert!(tasks::add_task(&trash.join("Notes"), "Lost?", None, None, None).is_err());
        assert!(Config::default().validate_root(&trash.join("Notes")).is_err());
        // Putting it back reconnects, and an ordinary rename is still followed.
        fs::rename(trash.join("Notes"), &notes).unwrap();
        assert_eq!(load().vaults, std::slice::from_ref(&notes));
        tasks::add_task(&notes, "Kept", None, None, None).unwrap();
        fs::rename(&notes, &renamed).unwrap();
        assert_eq!(load().vaults, [renamed]);
    }
    #[test]
    fn same_name_different_roots() {
        let base = std::env::temp_dir().join(tasks::new_block_id());
        let a = base.join("a/Notes");
        let b = base.join("b/Notes");
        fs::create_dir_all(a.join("subfolder")).unwrap();
        fs::create_dir_all(&b).unwrap();
        let mut cfg = Config::default();
        cfg.vaults.push(a.clone());
        assert!(cfg.validate_root(&a).is_err());
        assert!(cfg.validate_root(a.parent().unwrap()).is_err());
        assert!(cfg.validate_root(&a.join("subfolder")).is_err());
        assert!(cfg.validate_root(&b).is_ok());
        cfg.vaults.push(b.clone());
        assert_ne!(cfg.label(&a), cfg.label(&b));
    }
}
