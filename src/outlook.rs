//! Outlook is a separate, read-only source. Never create a Markdown task from mail.
mod graph;
mod setup;
use super::*;
use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

struct Mail {
    id: String,
    subject: String,
    link: Option<String>,
    due: Option<NaiveDate>,
}
// Opaque per-connection Keychain reference and locally dismissed message IDs only.
#[derive(Serialize, Deserialize, Clone)]
struct Connection {
    client: String,
    key: String,
    done: BTreeSet<String>,
}
impl Connection {
    fn reconcile(&mut self, rows: &[Mail]) {
        let seen: HashSet<_> = rows.iter().map(|m| m.id.as_str()).collect();
        self.done.retain(|id| seen.contains(id.as_str()));
    }
}
struct Job {
    receiver: mpsc::Receiver<Result<graph::Sync, graph::Failure>>,
    cancel: Arc<AtomicBool>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release)
    }
}
#[derive(Default)]
pub struct Outlook {
    setup: setup::Setup,
    client: String,
    connection: Option<Connection>,
    saved: Option<Vec<u8>>,
    rows: Vec<Mail>,
    job: Option<Job>,
    next: Option<Instant>,
    pause: Option<Instant>,
    status: String,
    error: Option<String>,
}
/// Off unless built with `--features outlook`. When off, nothing is read, shown or requested.
pub const ENABLED: bool = cfg!(feature = "outlook");
impl Outlook {
    fn file() -> PathBuf {
        Config::home().join("outlook.json")
    }
    pub fn load() -> Self {
        if !ENABLED {
            return Self::default();
        }
        let mut app = Self {
            client: option_env!("VAULT_TASKS_MICROSOFT_CLIENT_ID")
                .unwrap_or("")
                .to_string(),
            ..Default::default()
        };
        match storage::read(&Self::file()) {
            Ok(Some(bytes)) => match serde_json::from_slice::<Connection>(&bytes) {
                Ok(conn) if graph::valid_id(&conn.client) && conn.key.len() == 43 => {
                    app.client = conn.client.clone();
                    app.connection = Some(conn);
                    app.saved = Some(bytes);
                    app.next = Some(Instant::now());
                }
                _ => {
                    app.error =
                        Some("Saved Outlook settings are damaged. No connection attempted.".into())
                }
            },
            Err(e) => app.error = Some(e),
            _ => (),
        }
        app
    }
    fn store(&mut self, next: Option<Connection>) -> Result<(), String> {
        let bytes = next
            .as_ref()
            .map(serde_json::to_vec)
            .transpose()
            .map_err(|e| e.to_string())?;
        let root = Config::home();
        storage::private_dir(&root)?;
        let _guard = storage::lock(&root)?;
        storage::commit(
            &root,
            &Self::file(),
            self.saved.as_deref(),
            bytes.as_deref(),
        )?;
        self.saved = bytes;
        self.connection = next;
        Ok(())
    }
    pub fn connected(&self) -> bool {
        self.connection.is_some()
    }
    pub fn refresh(&mut self) {
        if self.connected() {
            self.start()
        }
    }
    fn start(&mut self) {
        if self.job.is_some() || self.pause.is_some_and(|t| t > Instant::now()) {
            return;
        }
        let client = self.client.trim().to_string();
        let saved = self.connection.clone();
        let (send, receiver) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        self.job = Some(Job {
            receiver,
            cancel: cancel.clone(),
        });
        self.error = None;
        self.next = None;
        std::thread::spawn(move || {
            let _ = send.send(graph::run(&client, saved, &cancel));
        });
    }
    fn finish(&mut self, sync: graph::Sync) -> Result<(), String> {
        // A checkbox may have changed while the network request was running.
        let mut conn = self.connection.clone().unwrap_or(sync.connection);
        conn.reconcile(&sync.rows);
        graph::save(&conn.key, &sync.refresh).map_err(|e| e.message)?;
        let id = conn.key.clone();
        if let Err(e) = self.store(Some(conn)) {
            if !self.connected() {
                let _ = graph::forget(&id);
            }
            return Err(e);
        }
        self.rows = sync.rows;
        self.setup = Default::default();
        self.status = Local::now()
            .format("Last refreshed %b %-d at %-I:%M %p")
            .to_string();
        self.next = Some(Instant::now() + Duration::from_secs(300));
        self.pause = None;
        Ok(())
    }
    fn disconnect(&mut self) -> Result<(), String> {
        self.job = None;
        self.next = None;
        self.pause = None;
        if let Some(conn) = &self.connection {
            graph::forget(&conn.key).map_err(|e| e.message)?;
        }
        self.store(None)?;
        self.rows.clear();
        self.status.clear();
        self.error = None;
        Ok(())
    }
    pub fn poll(&mut self, ctx: &egui::Context) {
        if self.next.is_some_and(|t| t <= Instant::now()) {
            self.refresh()
        }
        if let Some(job) = &self.job {
            match job.receiver.try_recv() {
                Ok(result) => {
                    self.job = None;
                    match result {
                        Ok(sync) => self.error = self.finish(sync).err(),
                        Err(e) => {
                            self.error = Some(e.message.into());
                            if self.connected() && e.wait > 0 {
                                self.next = Some(Instant::now() + Duration::from_secs(e.wait));
                                if e.message.starts_with("Microsoft requested") {
                                    self.pause = self.next
                                }
                            }
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(250))
                }
                Err(_) => {
                    self.job = None;
                    self.error = Some("Outlook stopped. Please retry.".into())
                }
            }
        }
    }
    pub fn settings(&mut self, ui: &mut egui::Ui) {
        section(
            ui,
            "Outlook · flagged email",
            "Optional. Microsoft grants basic read access across the mailbox. Checkmarkdown requests flagged messages only, without bodies or attachments.",
        );
        ui.label(RichText::new("Subjects and links stay in memory. Checking off a message only marks it done on this Mac.").size(12.5).color(subtle()));
        if self.connected() {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(self.job.is_none(), egui::Button::new("Refresh flags"))
                    .clicked()
                {
                    self.refresh()
                }
                if ui.button("Disconnect & clear").clicked()
                    && let Err(e) = self.disconnect()
                {
                    self.error = Some(e)
                }
                ui.label(&self.status);
            });
        } else {
            self.setup(ui);
        }
        if self.job.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(if self.connected() {
                    "Refreshing flags…"
                } else {
                    "Finish sign-in in your browser…"
                });
                if ui.button("Cancel").clicked() {
                    self.job = None;
                }
            });
        }
        if let Some(e) = &self.error {
            ui.colored_label(red(), e);
        }
    }
    fn visible(&self, mail: &Mail, q: &str, done: bool) -> bool {
        self.connection
            .as_ref()
            .is_some_and(|c| c.done.contains(&mail.id) == done)
            && (q.is_empty() || mail.subject.to_lowercase().contains(q))
    }
    pub fn count(&self, q: &str) -> usize {
        let q = q.trim().to_lowercase();
        self.rows
            .iter()
            .filter(|m| self.visible(m, &q, false))
            .count()
    }
    pub fn show(&mut self, ui: &mut egui::Ui, q: &str, dedicated: bool) {
        if !self.connected() {
            return;
        }
        let query = q.trim().to_lowercase();
        let mut toggle = None;
        if dedicated {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(self.job.is_none(), egui::Button::new("Refresh"))
                    .clicked()
                {
                    self.refresh()
                }
                if self.job.is_some() {
                    ui.spinner();
                }
                ui.label(&self.status);
            });
            ui.label(
                RichText::new("Checking a message off leaves the Outlook flag unchanged.")
                    .size(12.)
                    .color(subtle()),
            );
        }
        if let Some(e) = &self.error {
            ui.colored_label(red(), e);
        }
        for done in [false, true] {
            if done && !dedicated {
                break;
            }
            let items: Vec<_> = self
                .rows
                .iter()
                .filter(|m| self.visible(m, &query, done))
                .collect();
            if items.is_empty() {
                if !done && dedicated && self.error.is_none() && self.job.is_none() {
                    ui.label("No active flags found.");
                }
                continue;
            }
            ui.add_space(10.);
            ui.label(
                RichText::new(if done {
                    "Done on this Mac"
                } else {
                    "Outlook · Flagged"
                })
                .size(15.)
                .family(fonts::bold())
                .color(blue()),
            );
            ui.separator();
            for mail in items {
                ui.push_id(&mail.id, |ui| {
                    ui.horizontal_top(|ui| {
                        let mut checked = done;
                        if task_checkbox(ui, &mut checked)
                            .on_hover_text(if done {
                                "Reopen on this Mac"
                            } else {
                                "Complete on this Mac"
                            })
                            .clicked()
                        {
                            toggle = Some((mail.id.clone(), checked));
                        }
                        let title = RichText::new(&mail.subject).size(14.5);
                        ui.vertical(|ui| {
                            ui.set_max_width(ui.available_width());
                            ui.label(if done {
                                title.strikethrough().color(subtle())
                            } else {
                                title.color(text())
                            });
                            ui.horizontal_wrapped(|ui| {
                                if let Some(link) = &mail.link
                                    && ui.link("Open in Outlook").clicked()
                                    && let Err(e) = graph::open_mail(link)
                                {
                                    self.error = Some(e.message.into());
                                }
                                if let Some(d) = mail.due {
                                    ui.colored_label(
                                        if d < Local::now().date_naive() {
                                            red()
                                        } else {
                                            subtle()
                                        },
                                        format!("Due {}", d.format("%b %-d, %Y")),
                                    );
                                }
                            });
                        });
                    });
                    ui.separator();
                });
            }
        }
        if let Some((id, checked)) = toggle
            && let Some(mut conn) = self.connection.clone()
        {
            if checked {
                conn.done.insert(id);
            } else {
                conn.done.remove(&id);
            }
            if let Err(e) = self.store(Some(conn)) {
                self.error = Some(e)
            }
        }
    }
}
#[cfg(test)]
impl Outlook {
    pub(crate) fn fixture(&mut self) {
        self.connection = Some(Connection {
            client: "00000000-1111-2222-3333-444444444444".into(),
            key: "x".repeat(43),
            done: Default::default(),
        });
        self.rows = vec![Mail {
            id: "synthetic-flag".into(),
            subject: "Sample follow-up".into(),
            link: Some("https://outlook.office.com/mail/".into()),
            due: Some(Local::now().date_naive()),
        }];
        self.next = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_subjects_in_persistent_data_and_clear_allows_reflag() {
        let mut conn = Connection {
            client: "client".into(),
            key: "account".into(),
            done: BTreeSet::from(["id".into()]),
        };
        let row = Mail {
            id: "id".into(),
            subject: "Confidential".into(),
            link: Some("private".into()),
            due: None,
        };
        conn.reconcile(std::slice::from_ref(&row));
        let bytes = serde_json::to_string(&conn).unwrap();
        assert!(!bytes.contains("Confidential") && !bytes.contains("private"));
        let mut outlook = Outlook {
            connection: Some(serde_json::from_str(&bytes).unwrap()),
            rows: vec![row],
            ..Default::default()
        };
        assert_eq!(outlook.count(""), 0);
        outlook.connection.as_mut().unwrap().reconcile(&[]);
        assert_eq!(outlook.count("confid"), 1);
        assert_eq!(outlook.count("other"), 0);
    }
}
