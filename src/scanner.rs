use super::*;
use std::sync::{Arc, Mutex, mpsc};

struct Snapshot {
    cache: tasks::FileCache,
    tasks: Vec<Task>,
    meta: MetaStore,
    errors: Vec<(PathBuf, String)>,
    plugins: [PluginState; 2],
}

struct Job {
    rx: mpsc::Receiver<Result<Snapshot, String>>,
    started: Instant,
    progress: Arc<Mutex<(usize, PathBuf)>>,
    dirty: bool,
}

#[derive(Default)]
pub struct Scanner {
    caches: HashMap<PathBuf, tasks::FileCache>,
    jobs: HashMap<PathBuf, Job>,
    warnings: HashMap<PathBuf, String>,
    /// Notes iCloud hasn't downloaded. The rest of the vault still works without them.
    waiting: HashMap<PathBuf, Vec<PathBuf>>,
    plugins: HashMap<PathBuf, [PluginState; 2]>,
    manual: bool,
}

impl Scanner {
    fn start(&mut self, root: PathBuf, excluded: Vec<String>) {
        let mut cache = self.caches.remove(&root).unwrap_or_default();
        let (tx, rx) = mpsc::channel();
        let progress = Arc::new(Mutex::new((0, root.clone())));
        self.jobs.insert(
            root.clone(),
            Job {
                rx,
                started: Instant::now(),
                progress: progress.clone(),
                dirty: false,
            },
        );
        let result = std::thread::Builder::new()
            .name("vault scan".into())
            .spawn(move || {
                let read = || {
                    let mut errors = Vec::new();
                    let tasks = tasks::scan(
                        &root,
                        &excluded,
                        |path| {
                            let mut state = progress.lock().unwrap();
                            state.0 += 1;
                            state.1 = path.to_owned();
                        },
                        &mut errors,
                        &mut cache,
                    )?;
                    progress.lock().unwrap().1 = root.join(meta::META_FILE);
                    let meta = MetaStore::read(&root)?;
                    progress.lock().unwrap().1 = root.join(".obsidian");
                    let plugins = [TASKS_PLUGIN, ADV_URI_PLUGIN].map(|id| plugin_state(&root, id));
                    Ok(Snapshot {
                        cache,
                        tasks,
                        meta,
                        errors,
                        plugins,
                    })
                };
                let _ = tx.send(read());
            });
        if let Err(e) = result {
            eprintln!("Could not start vault scan: {e}");
        }
    }

    fn schedule(&mut self, root: &PathBuf, excluded: &[String], invalidate: bool) {
        if let Some(job) = self.jobs.get_mut(root) {
            // A write during a scan invalidates its snapshot. Coalesce further edits.
            job.dirty |= invalidate;
        } else {
            self.start(root.clone(), excluded.to_vec());
        }
    }

    pub fn incomplete(&self, roots: &[PathBuf]) -> bool {
        roots.iter().any(|root| !self.ready(root))
    }

    pub fn ready(&self, root: &PathBuf) -> bool {
        self.plugins.contains_key(root) && !self.warnings.contains_key(root)
    }

    pub fn plugin(&self, root: &PathBuf, id: &str) -> Option<&PluginState> {
        self.plugins
            .get(root)
            .map(|p| &p[usize::from(id == ADV_URI_PLUGIN)])
    }
}

impl App {
    pub(super) fn rescan(&mut self) {
        self.schedule_scans(true);
    }

    fn schedule_scans(&mut self, invalidate: bool) {
        let roots = &self.cfg.vaults;
        self.tasks.retain(|t| roots.contains(&t.vault_root));
        self.meta.retain(roots);
        self.scanner.caches.retain(|r, _| roots.contains(r));
        self.scanner.plugins.retain(|r, _| roots.contains(r));
        self.scanner.warnings.retain(|r, _| roots.contains(r));
        self.scanner.waiting.retain(|r, _| roots.contains(r));
        for root in roots {
            self.scanner.schedule(root, &self.cfg.excluded, invalidate);
        }
        self.last_scan = Instant::now();
    }

    pub(super) fn poll_scans(&mut self, ctx: &egui::Context) {
        if self.last_scan.elapsed() >= RESCAN_EVERY {
            self.schedule_scans(false);
        }
        let mut changed = false;
        for root in self.scanner.jobs.keys().cloned().collect::<Vec<_>>() {
            let job = &self.scanner.jobs[&root];
            let result = match job.rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => continue,
                Err(_) => Err("Scan stopped unexpectedly".into()),
                Ok(r) => r,
            };
            let job = self.scanner.jobs.remove(&root).unwrap();
            if !self.cfg.vaults.contains(&root) {
                continue;
            }
            if job.dirty {
                self.scanner.start(root, self.cfg.excluded.clone());
                continue;
            }
            self.scan_ms = job.started.elapsed().as_millis();
            match result {
                Err(e) => {
                    self.scanner.warnings.insert(root, e);
                }
                Ok(snapshot) => {
                    self.scanner.caches.insert(root.clone(), snapshot.cache);
                    let failed: HashSet<_> = snapshot.errors.iter().map(|(p, _)| p).collect();
                    self.tasks
                        .retain(|t| t.vault_root != root || failed.contains(&t.file));
                    self.tasks.extend(snapshot.tasks);
                    self.meta.merge(snapshot.meta);
                    self.scanner.plugins.insert(root.clone(), snapshot.plugins);
                    let (waiting, unreadable): (Vec<_>, Vec<_>) =
                        snapshot.errors.iter().partition(|(_, e)| e.starts_with(storage::WAITING));
                    self.scanner.waiting.insert(root.clone(), waiting.into_iter().map(|(p, _)| p.clone()).collect());
                    if let Some((path, e)) = unreadable.first() {
                        let warning = format!(
                                "{} unreadable file(s), including {}: {}",
                                unreadable.len(),
                                path.strip_prefix(&root).unwrap_or(path).display(),
                                // Storage errors end with the full path, already named here.
                                e.trim_end_matches(&format!(" · {}", path.display()))
                            );
                        self.scanner.warnings.insert(root, warning);
                    } else {
                        self.scanner.warnings.remove(&root);
                    }
                    changed = true;
                }
            }
        }
        if changed {
            self.finish_scan();
        }
        if self.scanner.jobs.is_empty() {
            if std::mem::take(&mut self.scanner.manual) && self.scanner.warnings.is_empty() {
                self.refreshed_at = Some(Instant::now());
            }
        } else {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    pub(super) fn manual_refresh(&mut self) {
        self.outlook.refresh();
        if self.cfg.apple_mail {
            self.mail.refresh(false);
        }
        self.refreshed_at = None;
        self.scanner.caches.clear();
        self.scanner.manual = true;
        self.schedule_scans(true);
    }

    pub(super) fn scan_status(&mut self, ui: &mut egui::Ui) {
        for root in &self.cfg.vaults {
            if let Some(job) = self.scanner.jobs.get(root) {
                let seconds = job.started.elapsed().as_secs();
                if self.scanner.manual || self.tasks.is_empty() || seconds >= 2 {
                    let (count, path) = job.progress.lock().unwrap().clone();
                    ui.horizontal(|ui| {
                        ui.spinner();
                        let status = if seconds >= 10 {
                            "Still waiting for files in"
                        } else {
                            "Scanning"
                        };
                        ui.label(format!(
                            "{status} {} · {count} files · {seconds}s",
                            vault_name(root)
                        ))
                        .on_hover_text(path.display().to_string());
                    });
                }
            } else if let Some(e) = self.scanner.warnings.get(root) {
                let retry = ui
                    .horizontal_wrapped(|ui| {
                        ui.colored_label(
                            red(),
                            format!("{} may be out of date. {e}", vault_name(root)),
                        );
                        ui.button("Retry").clicked()
                    })
                    .inner;
                if retry {
                    self.scanner.start(root.clone(), self.cfg.excluded.clone());
                }
            }
            if let Some(notes) = self.scanner.waiting.get(root).filter(|n| !n.is_empty()) {
                let what = if notes.len() == 1 { "1 note".to_string() } else { format!("{} notes", notes.len()) };
                let names: Vec<_> =
                    notes.iter().take(10).map(|p| p.strip_prefix(root).unwrap_or(p).display().to_string()).collect();
                ui.label(
                    RichText::new(format!("{}: iCloud hasn't downloaded {what} yet.", vault_name(root)))
                        .size(12.)
                        .color(subtle()),
                )
                .on_hover_text(names.join("\n"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Vault(PathBuf);
    impl Vault {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("vt-scan-{}", tasks::new_block_id()));
            fs::create_dir(&root).unwrap();
            Self(root)
        }
    }
    impl Drop for Vault {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn edits_invalidate_in_flight_results_and_coalesce() {
        let vault = Vault::new();
        let mut scans = Scanner::default();
        scans.schedule(&vault.0, &[], false);
        scans.schedule(&vault.0, &[], false);
        assert!(!scans.jobs[&vault.0].dirty);
        scans.schedule(&vault.0, &[], true);
        scans.schedule(&vault.0, &[], true);
        assert!(scans.jobs[&vault.0].dirty);
        assert_eq!(scans.jobs.len(), 1);
        scans.jobs[&vault.0]
            .rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
    }

    #[test]
    fn stalled_read_does_not_block_another_vault() {
        let slow = Vault::new();
        let fast = Vault::new();
        let pipe = slow.0.join(meta::META_FILE);
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&pipe)
                .status()
                .unwrap()
                .success()
        );
        fs::write(fast.0.join("a.md"), "- [ ] Fast").unwrap();
        let mut scans = Scanner::default();
        scans.start(slow.0.clone(), vec![]);
        scans.start(fast.0.clone(), vec![]);
        let wait = Duration::from_secs(5);
        let result = scans.jobs[&fast.0].rx.recv_timeout(wait).unwrap().unwrap();
        assert_eq!(result.tasks[0].description, "Fast");
        assert!(matches!(
            scans.jobs[&slow.0].rx.try_recv(),
            Err(mpsc::TryRecvError::Empty)
        ));
        std::thread::spawn(move || fs::write(pipe, "{}"));
        assert!(scans.jobs[&slow.0].rx.recv_timeout(wait).unwrap().is_ok());
    }

    #[test]
    fn missing_root_and_damaged_metadata_are_errors() {
        let vault = Vault::new();
        fs::write(vault.0.join(meta::META_FILE), "{").unwrap();
        let mut scans = Scanner::default();
        for root in [vault.0.clone(), vault.0.join("missing")] {
            scans.start(root.clone(), vec![]);
            assert!(
                scans.jobs[&root]
                    .rx
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap()
                    .is_err()
            );
        }
    }

    #[test]
    fn unreadable_note_is_reported_and_never_overwritten() {
        let vault = Vault::new();
        let bad = vault.0.join(tasks::INBOX_FILE);
        fs::write(&bad, [255]).unwrap();
        fs::write(vault.0.join("good.md"), "- [ ] Keep").unwrap();
        let mut errors = vec![];
        let tasks = tasks::scan(
            &vault.0,
            &[],
            |_| {},
            &mut errors,
            &mut tasks::FileCache::default(),
        )
        .unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!(errors[0].0, bad);
        assert!(tasks::add_task(&vault.0, "Don't overwrite", None, None, None).is_err());
        assert_eq!(fs::read(bad).unwrap(), [255]);
    }

    #[test]
    fn a_note_still_downloading_does_not_hide_the_others() {
        let vault = Vault::new();
        fs::write(vault.0.join("good.md"), "- [ ] Keep").unwrap();
        fs::write(vault.0.join(".Later.md.icloud"), "").unwrap();
        fs::write(vault.0.join(".photo.png.icloud"), "").unwrap();
        let mut errors = vec![];
        let tasks = tasks::scan(&vault.0, &[], |_| {}, &mut errors, &mut tasks::FileCache::default()).unwrap();
        assert_eq!(tasks.len(), 1);
        let waiting: Vec<_> = errors.iter().map(|(p, _)| p.clone()).collect();
        assert_eq!(waiting, [vault.0.join("Later.md")]);
        assert!(errors[0].1.starts_with(storage::WAITING));
    }

    #[test]
    fn incremental_refresh_tracks_edits_exclusions_and_deletions() {
        let vault = Vault::new();
        let path = vault.0.join("test.md");
        let mut cache = tasks::FileCache::default();
        let mut scan = |excluded: &[String]| {
            tasks::scan(&vault.0, excluded, |_| {}, &mut vec![], &mut cache).unwrap()
        };
        fs::write(&path, "- [ ] First").unwrap();
        assert_eq!(scan(&[])[0].description, "First");
        assert_eq!(scan(&[])[0].description, "First");
        fs::write(&path, "- [ ] Second").unwrap();
        assert_eq!(scan(&[])[0].description, "Second");
        assert!(scan(&["test".into()]).is_empty());
        assert_eq!(scan(&[]).len(), 1);
        fs::remove_file(path).unwrap();
        assert!(scan(&[]).is_empty());
    }
}
