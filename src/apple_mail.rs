//! Flagged messages from the Mail app, read through Mail's own scripting.
//! Works with any account set up in Mail, so no Microsoft or Google app approval is needed.
//! Checking a message off clears its flag in Mail, now or the next time Mail is open.
//! The list is kept in this Mac's app settings folder, never in task folders or backups.
use super::*;
use std::{io::Read, path::Path, process::Command, sync::mpsc};

// Names here must not be Mail terms or their plurals: `dates` means "every date" to Mail and fails.
const READ: &str = r#"on run argv
	if application "Mail" is not running then return "NOT_RUNNING"
	set skip to {"Trash", "Deleted Items", "Deleted Messages", "Bin", "Junk", "Junk Email", "Junk E-mail", "Spam", "[Gmail]/Trash", "[Gmail]/Spam", "[Gmail]/Bin"}
	set US to character id 31
	set RS to character id 30
	set out to ""
	set now to current date
	tell application "Mail"
		repeat with acct in (every account whose enabled is true)
			set acctName to name of acct
			repeat with mb in (every mailbox of acct)
				set mbName to name of mb
				if skip does not contain mbName then
					set found to a reference to (messages of mb whose flagged status is true and deleted status is false)
					set ids to message id of found
					if ids is not {} then
						set subs to subject of found
						set froms to sender of found
						set receivedList to date received of found
						repeat with i from 1 to count of ids
							try
								set s to item i of subs
								if s is missing value then set s to ""
								set out to out & (item i of ids) & US & acctName & US & mbName & US & s & US & (item i of froms) & US & ((now - (item i of receivedList)) as integer) & RS
							end try
						end repeat
					end if
				end if
			end repeat
		end repeat
	end tell
	return "OK" & RS & out
end run"#;

// Looks through the account's mailboxes, because Mail can't find a nested one (such as Gmail's
// All Mail) by its name alone.
const SET_FLAG: &str = r#"on run argv
	set {acctName, mbName, messageId, wanted} to argv
	if application "Mail" is not running then return "NOT_RUNNING"
	tell application "Mail"
		repeat with mb in (every mailbox of account acctName)
			if name of mb is mbName then
				set found to (messages of mb whose message id is messageId)
				if (count of found) > 0 then
					set flagged status of item 1 of found to (wanted is "on")
					return "OK"
				end if
			end if
		end repeat
	end tell
	return "MISSING"
end run"#;

const NOT_RUNNING: &str = "Open Mail to refresh flagged messages.";
const REFRESH_EVERY: Duration = Duration::from_secs(120);
/// How soon to try again to send changes that Mail hasn't taken yet.
const RETRY_EVERY: Duration = Duration::from_secs(30);
/// Finished messages are forgotten after this, just past the board's longest range.
const KEEP_DONE_DAYS: u64 = 366;
/// Stands in for the folder of a task that is a mail message.
const ROOT: &str = "mail:";

/// Whether a task on the board or in Completed is a mail message.
pub fn is_mail(t: &Task) -> bool {
    t.vault_root == Path::new(ROOT)
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Flag {
    id: String,
    account: String,
    mailbox: String,
    subject: String,
    sender: String,
    received: NaiveDate,
}
impl Flag {
    fn link(&self) -> String {
        let id = self.id.trim_start_matches('<').trim_end_matches('>');
        let mut out = String::from("message://%3C");
        for b in id.bytes() {
            if b.is_ascii_alphanumeric() || b"@.-_~!$&'()*+,;=:".contains(&b) {
                out.push(b as char)
            } else {
                out.push_str(&format!("%{b:02X}"))
            }
        }
        out + "%3E"
    }
    fn matches(&self, q: &str) -> bool {
        q.is_empty() || self.subject.to_lowercase().contains(q) || self.sender.to_lowercase().contains(q)
    }
    fn sender_name(&self) -> &str {
        let name = self.sender.split('<').next().unwrap_or("").trim().trim_matches('"');
        if name.is_empty() { self.sender.trim_matches(['<', '>']) } else { name }
    }
}

enum Answer {
    Rows(Vec<Flag>),
    NotRunning,
}

/// A flagged message, or one checked off here.
#[derive(Serialize, Deserialize, Clone, Debug)]
struct Item {
    flag: Flag,
    /// In the board's In progress column. Mail has no such state, so it's only kept here.
    #[serde(default)]
    doing: bool,
    #[serde(default)]
    board_rank: Option<i64>,
    #[serde(default)]
    done: Option<NaiveDate>,
    /// Mail hasn't been told about the latest check or uncheck yet.
    #[serde(default)]
    unsent: bool,
    /// When it last changed here. A list Mail started before then is out of date for it.
    #[serde(skip)]
    changed: Option<Instant>,
}
impl Item {
    fn task(&self) -> Task {
        Task {
            vault: "Mail".into(),
            vault_root: ROOT.into(),
            file: format!("{ROOT}{}", self.flag.id).into(),
            line: 0,
            // Shown where a note's task shows its folder and file.
            raw_line: format!("Mail · {} · {}", self.flag.sender_name(), self.flag.received.format("%b %-d")),
            description: self.flag.subject.clone(),
            due: None,
            scheduled: None,
            start: None,
            priority: Priority::Normal,
            recurrence: None,
            in_progress: self.doing,
            completed: self.done.is_some(),
            done: self.done,
            block_id: None,
        }
    }
}

/// What Mail said about each flag change sent to it: (message, wanted flag, found or not).
type Sent = Vec<(String, bool, Result<bool, String>)>;

#[derive(Default)]
pub struct AppleMail {
    items: Vec<Item>,
    loaded: bool,
    job: Option<(Instant, mpsc::Receiver<Result<Answer, String>>)>,
    sending: Option<mpsc::Receiver<Sent>>,
    send_after: Option<Instant>,
    next: Option<Instant>,
    /// Mail wasn't running at the last try.
    closed: bool,
    status: String,
    error: Option<String>,
}

/// Runs an AppleScript with osascript, giving up after `limit`.
fn run(script: &str, args: &[&str], limit: Duration) -> Result<String, String> {
    let mut child = Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(script)
        .args(args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not ask Mail for flags. {e}"))?;
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let out = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stdout.read_to_string(&mut s);
        s
    });
    let err = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        s
    });
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Mail took too long to answer. Try again in a moment.".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let out = out.join().unwrap_or_default();
    let err = err.join().unwrap_or_default();
    if status.success() {
        Ok(out.trim_end_matches('\n').to_string())
    } else {
        Err(explain(&err))
    }
}

/// Turns osascript's error text into advice. Never shows Mail's raw text.
fn explain(stderr: &str) -> String {
    if stderr.contains("(-1743)") {
        "Checkmarkdown isn't allowed to control Mail. Turn it on in System Settings → Privacy & Security → Automation → Checkmarkdown → Mail.".into()
    } else if stderr.contains("(-600)") || stderr.contains("(-609)") {
        NOT_RUNNING.into()
    } else if stderr.contains("(-1712)") {
        "Mail took too long to answer. Try again in a moment.".into()
    } else {
        // The number helps find the cause and holds nothing from the message.
        let code = stderr.trim_end().rsplit_once("(-").and_then(|(_, n)| n.strip_suffix(')')).filter(|n| n.parse::<u32>().is_ok());
        let code = code.map(|n| format!(" (error -{n})")).unwrap_or_default();
        format!("Mail couldn't do that{code}. Try again, or reopen Mail.")
    }
}

fn parse(out: &str, today: NaiveDate) -> Result<Answer, String> {
    let mut records = out.split('\x1e');
    match records.next() {
        Some("NOT_RUNNING") => return Ok(Answer::NotRunning),
        Some("OK") => {}
        _ => return Err("Mail sent an answer Checkmarkdown didn't understand.".into()),
    }
    let mut rows: Vec<Flag> = Vec::new();
    for rec in records {
        let f: Vec<&str> = rec.split('\x1f').collect();
        let [id, account, mailbox, subject, sender, age] = f[..] else { continue };
        if id.is_empty() {
            continue;
        }
        let days = age.trim().parse::<i64>().unwrap_or(0).max(0) / 86_400;
        let flag = Flag {
            id: id.into(),
            account: account.into(),
            mailbox: mailbox.into(),
            subject: if subject.trim().is_empty() { "(No subject)".into() } else { subject.trim().into() },
            sender: sender.trim().into(),
            received: today - chrono::Days::new(days as u64),
        };
        // Gmail shows one starred message in several mailboxes. Keep one, preferring not All Mail.
        match rows.iter_mut().find(|r| r.id == flag.id) {
            Some(r) if r.mailbox.ends_with("All Mail") => *r = flag,
            Some(_) => {}
            None => rows.push(flag),
        }
    }
    rows.sort_by(|a, b| b.received.cmp(&a.received).then(a.subject.cmp(&b.subject)));
    Ok(Answer::Rows(rows))
}

fn store() -> PathBuf {
    // Tests run at once in one folder, so each gets its own file.
    let name = if cfg!(test) { format!("mail-{:?}.json", std::thread::current().id()) } else { "mail.json".into() };
    Config::path().with_file_name(name)
}

impl AppleMail {
    /// Asks Mail for its flags. `open` first opens Mail hidden in the background if it's closed.
    pub fn refresh(&mut self, open: bool) {
        if self.job.is_some() || cfg!(test) {
            return;
        }
        let (send, receive) = mpsc::channel();
        self.job = Some((Instant::now(), receive));
        self.next = None;
        std::thread::spawn(move || {
            let read = || run(READ, &[], Duration::from_secs(60)).and_then(|out| parse(&out, Local::now().date_naive()));
            let mut result = read();
            if open && matches!(result, Ok(Answer::NotRunning)) {
                let _ = Command::new("/usr/bin/open").args(["-gj", "-b", "com.apple.mail"]).status();
                // Give it time to start and load its mailboxes.
                for _ in 0..5 {
                    std::thread::sleep(Duration::from_secs(4));
                    result = read();
                    if !matches!(result, Ok(Answer::NotRunning)) {
                        break;
                    }
                }
            }
            let _ = send.send(result);
        });
    }

    fn save(&mut self) {
        let path = store();
        let result = (|| {
            let root = path.parent().ok_or("Invalid settings path")?;
            storage::private_dir(root)?;
            let _lock = storage::lock(root)?;
            let data = serde_json::to_vec_pretty(&self.items).map_err(|e| e.to_string())?;
            storage::commit(root, &path, storage::read(&path)?.as_deref(), Some(&data))
        })();
        if let Err(e) = result {
            self.error = Some(format!("Could not save the mail list. {e}"));
        }
    }

    fn load(&mut self) {
        self.loaded = true;
        let saved = storage::read(&store()).ok().flatten().and_then(|b| serde_json::from_slice(&b).ok());
        self.items = saved.unwrap_or_default();
        self.forget_old(Local::now().date_naive());
    }

    fn forget_old(&mut self, today: NaiveDate) {
        self.items.retain(|i| i.unsent || i.done.is_none_or(|d| d + chrono::Days::new(KEEP_DONE_DAYS) >= today));
    }

    fn item(&mut self, t: &Task) -> Option<&mut Item> {
        let id = t.file.to_str()?.strip_prefix(ROOT)?;
        self.items.iter_mut().find(|i| i.flag.id == id)
    }

    /// Checks a message off or reopens it. Takes effect here at once, and in Mail when it can.
    pub fn set(&mut self, t: &Task, done: Option<NaiveDate>, doing: bool) {
        let Some(i) = self.item(t) else { return };
        i.doing = doing;
        if i.done.is_some() != done.is_some() {
            // Undoing a change Mail never heard about still sends it: harmless, and always right.
            i.unsent = true;
            i.changed = Some(Instant::now());
        }
        i.done = done;
        self.send_after = None;
        self.save();
    }

    pub fn board_rank(&self, t: &Task) -> Option<i64> {
        let id = t.file.to_str()?.strip_prefix(ROOT)?;
        self.items.iter().find(|i| i.flag.id == id)?.board_rank
    }

    pub fn set_board_rank(&mut self, t: &Task, rank: i64) {
        if let Some(i) = self.item(t) {
            i.board_rank = Some(rank);
            self.save();
        }
    }

    pub fn open(&mut self, t: &Task) -> Result<(), String> {
        let link = self.item(t).ok_or("That message is no longer listed.")?.flag.link();
        Command::new("/usr/bin/open").arg(link).status().map(|_| ()).map_err(|e| format!("Could not open Mail. {e}"))
    }

    /// Flagged and finished messages matching a search, as tasks.
    pub fn tasks(&self, q: &str) -> Vec<Task> {
        let q = q.trim().to_lowercase();
        self.items.iter().filter(|i| i.flag.matches(&q)).map(Item::task).collect()
    }

    fn send(&mut self) {
        let changes: Vec<(Flag, bool)> = self.items.iter().filter(|i| i.unsent).map(|i| (i.flag.clone(), i.done.is_none())).collect();
        if changes.is_empty() || cfg!(test) {
            return;
        }
        let (send, receive) = mpsc::channel();
        self.sending = Some(receive);
        std::thread::spawn(move || {
            let mut sent = Sent::new();
            for (f, on) in changes {
                let args = [f.account.as_str(), &f.mailbox, &f.id, if on { "on" } else { "off" }];
                let result = run(SET_FLAG, &args, Duration::from_secs(30)).and_then(|out| match out.as_str() {
                    "OK" => Ok(true),
                    "MISSING" => Ok(false),
                    "NOT_RUNNING" => Err(NOT_RUNNING.to_string()),
                    _ => Err("Mail didn't confirm the change.".to_string()),
                });
                let closed = result.as_ref().is_err_and(|e| e == NOT_RUNNING);
                sent.push((f.id, on, result));
                if closed {
                    break;
                }
            }
            let _ = send.send(sent);
        });
    }

    fn sent(&mut self, results: Sent) {
        for (id, on, result) in results {
            let Some(at) = self.items.iter().position(|i| i.flag.id == id) else { continue };
            // Checked or unchecked again meanwhile: the newer change still has to go out.
            let current = self.items[at].done.is_none() == on;
            match result {
                Ok(found) if current => {
                    self.items[at].unsent = false;
                    self.items[at].changed = Some(Instant::now());
                    if !found && on {
                        self.items.remove(at);
                        self.error = Some("That message moved or was deleted, so it can't be flagged again.".into());
                    }
                }
                Ok(_) => self.send_after = None,
                Err(e) => {
                    self.send_after = Some(Instant::now() + RETRY_EVERY);
                    if e == NOT_RUNNING { self.closed = true } else { self.error = Some(e) }
                }
            }
        }
        self.save();
    }

    /// Takes in Mail's list, asked for at `started`.
    fn merge(&mut self, rows: Vec<Flag>, started: Instant) {
        let newer = |i: &Item| i.unsent || i.changed.is_some_and(|c| c > started);
        // Unflagged, moved to Trash or deleted in Mail.
        self.items.retain(|i| i.done.is_some() || newer(i) || rows.iter().any(|f| f.id == i.flag.id));
        for flag in rows {
            match self.items.iter_mut().find(|i| i.flag.id == flag.id) {
                Some(i) if newer(i) => {}
                Some(i) => {
                    if i.done.take().is_some() {
                        // Flagged again in Mail after being finished: a fresh task.
                        i.doing = false;
                        i.board_rank = None;
                    }
                    i.flag = flag;
                }
                None => self.items.push(Item { flag, doing: false, board_rank: None, done: None, unsent: false, changed: None }),
            }
        }
        self.items.sort_by(|a, b| b.flag.received.cmp(&a.flag.received).then(a.flag.subject.cmp(&b.flag.subject)));
        self.forget_old(Local::now().date_naive());
    }

    /// Call every frame. Does nothing, and forgets everything, while turned off.
    pub fn poll(&mut self, ctx: &egui::Context, enabled: bool) {
        if !enabled {
            if self.loaded {
                *self = Self::default();
                let _ = std::fs::remove_file(store());
            }
            return;
        }
        if !self.loaded {
            self.load();
        }
        if self.job.is_none() && self.next.is_none_or(|t| t <= Instant::now()) {
            self.refresh(false);
        }
        if let Some((started, job)) = &self.job {
            let started = *started;
            match job.try_recv() {
                Ok(result) => {
                    self.job = None;
                    self.next = Some(Instant::now() + REFRESH_EVERY);
                    self.error = None;
                    match result {
                        Ok(Answer::Rows(rows)) => {
                            if self.closed {
                                // Just opened: send waiting changes, and look again once it has fetched new mail.
                                self.send_after = None;
                                self.next = Some(Instant::now() + RETRY_EVERY);
                            }
                            self.closed = false;
                            self.merge(rows, started);
                            self.save();
                            self.status = Local::now().format("Last refreshed %-I:%M %p").to_string();
                        }
                        Ok(Answer::NotRunning) => self.closed = true,
                        Err(e) => self.error = Some(e),
                    }
                }
                Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(250)),
                Err(_) => {
                    self.job = None;
                    self.next = Some(Instant::now() + REFRESH_EVERY);
                    self.error = Some("Mail stopped answering. Try again.".into())
                }
            }
        }
        if let Some(rx) = &self.sending {
            match rx.try_recv() {
                Ok(results) => {
                    self.sending = None;
                    self.sent(results);
                }
                Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(250)),
                Err(_) => {
                    self.sending = None;
                    self.send_after = Some(Instant::now() + RETRY_EVERY);
                }
            }
        } else if self.send_after.is_none_or(|t| t <= Instant::now()) {
            self.send();
        }
    }
    fn open_items(&self, q: &str) -> impl Iterator<Item = &Item> {
        let q = q.trim().to_lowercase();
        self.items.iter().filter(move |i| i.done.is_none() && i.flag.matches(&q))
    }
    pub fn count(&self, q: &str) -> usize {
        self.open_items(q).count()
    }
    /// The Refresh button, with when it last worked and what's waiting for Mail.
    fn status_row(&mut self, ui: &mut egui::Ui, label: &str) {
        ui.horizontal(|ui| {
            let button = ui.add_enabled(self.job.is_none(), egui::Button::new(label));
            if button.on_hover_text("Opens Mail in the background if it's closed").clicked() {
                self.refresh(true)
            }
            if self.job.is_some() {
                ui.spinner();
            }
            ui.label(&self.status);
        });
        // On its own line: a long note can't share a wrapping row with the button.
        if self.closed && self.job.is_none() {
            let mut note = if self.items.is_empty() {
                "Mail is closed. Refresh opens it in the background to load your flags.".to_string()
            } else {
                "Mail is closed, so this is the last list it gave.".to_string()
            };
            match self.items.iter().filter(|i| i.unsent).count() {
                0 => {}
                1 => note += " 1 change will reach Mail when it's open.",
                n => note += &format!(" {n} changes will reach Mail when it's open."),
            }
            ui.label(RichText::new(note).size(12.5).color(subtle()));
        }
        if let Some(e) = &self.error {
            ui.colored_label(red(), e);
        }
    }
    /// Returns true when the setting changed.
    pub fn settings(&mut self, ui: &mut egui::Ui, enabled: &mut bool) -> bool {
        section(
            ui,
            "Apple Mail · flagged messages",
            "Show messages you flag in the Mail app, from any account set up in Mail, including work accounts. Checking one off clears its flag in Mail.",
        );
        ui.label(
            RichText::new("macOS asks once to let Checkmarkdown control Mail. Subjects and senders are kept on this Mac, never in your folders, and are removed when you turn this off. You can check messages off while Mail is closed.")
                .size(12.5)
                .color(subtle()),
        );
        let changed = ui.checkbox(enabled, "Show flagged Mail messages").changed();
        if *enabled {
            self.status_row(ui, "Refresh flags");
        }
        changed
    }
    /// The flagged messages. Returns the task to complete when one is checked off.
    pub fn show(&mut self, ui: &mut egui::Ui, q: &str, dedicated: bool) -> Option<Action> {
        if dedicated {
            self.status_row(ui, "Refresh");
            ui.label(RichText::new("Checking a message off clears its flag in Mail.").size(12.).color(subtle()));
        }
        let items: Vec<Item> = self.open_items(q).cloned().collect();
        if items.is_empty() {
            if dedicated && self.error.is_none() && self.job.is_none() && !self.closed {
                ui.add_space(10.);
                ui.label("No flagged messages in Mail.");
            }
            return None;
        }
        ui.add_space(10.);
        ui.label(RichText::new("Mail · Flagged").size(15.).family(fonts::bold()).color(blue()));
        ui.separator();
        let mut action = None;
        for i in items {
            let f = &i.flag;
            ui.push_id(&f.id, |ui| {
                ui.horizontal_top(|ui| {
                    let mut checked = false;
                    if task_checkbox(ui, &mut checked).on_hover_text("Clear the flag in Mail").clicked() {
                        action = Some(Action::Complete(i.task()));
                    }
                    ui.vertical(|ui| {
                        ui.set_max_width(ui.available_width());
                        ui.label(RichText::new(&f.subject).size(14.5).color(text()));
                        ui.horizontal_wrapped(|ui| {
                            if ui.link("Open in Mail").clicked()
                                && let Err(e) = Command::new("/usr/bin/open").arg(f.link()).status()
                            {
                                self.error = Some(format!("Could not open Mail. {e}"));
                            }
                            ui.label(
                                RichText::new(format!("{} · {}", f.sender_name(), f.received.format("%b %-d")))
                                    .size(12.)
                                    .color(subtle()),
                            );
                        });
                    });
                });
                ui.separator();
            });
        }
        action
    }
}

#[cfg(test)]
impl AppleMail {
    pub(crate) fn fixture(&mut self) {
        let today = Local::now().date_naive();
        let out = "OK\x1e<a1@example.com>\x1fWork\x1fINBOX\x1fSample flagged mail\x1fPat Lee <pat@example.com>\x1f90000\x1e";
        if let Ok(Answer::Rows(rows)) = parse(out, today) {
            self.merge(rows, Instant::now());
        }
        self.loaded = true;
        self.next = Some(Instant::now() + REFRESH_EVERY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }
    #[test]
    fn reads_flags_dedupes_and_skips_bad_records() {
        let today = d("2026-12-20");
        let out = [
            "OK",
            "<g1@mail.gmail.com>\x1fGmail\x1f[Gmail]/All Mail\x1fLunch\x1fAmy <amy@example.com>\x1f0",
            "<g1@mail.gmail.com>\x1fGmail\x1fINBOX\x1fLunch\x1fAmy <amy@example.com>\x1f0",
            "<w2@corp.example>\x1fWork\x1fProjects/Q1\x1f\x1fbob@corp.example\x1f172800",
            "broken\x1frecord",
            "",
        ]
        .join("\x1e");
        let Ok(Answer::Rows(rows)) = parse(&out, today) else { panic!("not parsed") };
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].mailbox, "INBOX", "prefers the real mailbox over All Mail");
        assert_eq!(rows[0].sender_name(), "Amy");
        assert_eq!(rows[1].subject, "(No subject)");
        assert_eq!(rows[1].sender_name(), "bob@corp.example");
        assert_eq!(rows[1].received, d("2026-12-18"));
        assert!(matches!(parse("NOT_RUNNING", today), Ok(Answer::NotRunning)));
        assert!(parse("garbage", today).is_err());
    }
    #[test]
    fn scripts_avoid_names_mail_reads_as_its_own() {
        for script in [READ, SET_FLAG] {
            for name in ["dates", "messages", "mailboxes", "accounts", "subjects", "senders"] {
                assert!(!script.contains(&format!("set {name} to")), "{name}");
            }
        }
    }
    #[test]
    fn links_open_the_message_in_mail() {
        let f = Flag {
            id: "<abc+1/2@ex.com>".into(),
            account: String::new(),
            mailbox: String::new(),
            subject: String::new(),
            sender: String::new(),
            received: d("2026-12-20"),
        };
        assert_eq!(f.link(), "message://%3Cabc+1%2F2@ex.com%3E");
    }
    #[test]
    fn errors_give_advice_without_raw_text() {
        let e = explain("execution error: Not authorized to send Apple events to Mail. (-1743)");
        assert!(e.contains("Privacy & Security") && !e.contains("Apple events"));
        assert_eq!(explain("whatever (-600)"), NOT_RUNNING);
        assert!(!explain("secret subject text").contains("secret"));
        let e = explain("execution error: Can't set secret. (-10006)\n");
        assert!(e.contains("(error -10006)") && !e.contains("secret"));
    }
    fn flag(id: &str) -> Flag {
        Flag { id: id.into(), account: "A".into(), mailbox: "INBOX".into(), subject: id.into(), sender: "Pat".into(), received: d("2026-12-20") }
    }
    #[test]
    fn changes_wait_for_mail_and_survive_old_lists() {
        let today = Local::now().date_naive();
        let mut m = AppleMail { loaded: true, ..Default::default() };
        let before = Instant::now();
        m.merge(vec![flag("a"), flag("b")], before);
        let a = m.tasks("a")[0].clone();
        m.set(&a, Some(today), false);
        assert_eq!((m.count(""), m.tasks("").len()), (1, 2), "done at once, and still listed as done");

        // Mail is closed: the change stays queued, even across a relaunch.
        m.sent(vec![("a".into(), false, Err(NOT_RUNNING.into()))]);
        assert!(m.closed && m.error.is_none());
        let mut m = AppleMail::default();
        m.load();
        assert!(m.items.iter().any(|i| i.flag.id == "a" && i.unsent && i.done == Some(today)));
        m.merge(vec![flag("a"), flag("b")], Instant::now());
        assert_eq!(m.count(""), 1, "a flag still on in Mail doesn't undo a waiting change");

        // Mail takes it, then a list asked for earlier arrives late.
        let asked = Instant::now();
        m.sent(vec![("a".into(), false, Ok(true))]);
        m.merge(vec![flag("a"), flag("b")], asked);
        assert_eq!(m.count(""), 1);
        // Flagged again in Mail later: open again. Unflagged there: gone.
        m.merge(vec![flag("a")], Instant::now());
        assert_eq!(m.tasks("").iter().map(|t| (t.description.as_str(), t.completed)).collect::<Vec<_>>(), [("a", false)]);

        // Reopening a message that no longer exists drops it.
        m.set(&a, Some(today), false);
        m.set(&a, None, false);
        m.sent(vec![("a".into(), false, Ok(true))]);
        assert!(m.items[0].unsent, "an answer about the older change doesn't settle the newer one");
        m.sent(vec![("a".into(), true, Ok(false))]);
        assert!(m.items.is_empty() && m.error.is_some());
    }
    #[test]
    fn turning_off_forgets_messages() {
        let ctx = egui::Context::default();
        let mut m = AppleMail::default();
        m.fixture();
        assert_eq!(m.count(""), 1);
        assert_eq!(m.count("pat"), 1);
        assert_eq!(m.count("nothing"), 0);
        m.poll(&ctx, false);
        assert_eq!(m.count(""), 0);
        assert!(!store().exists());
    }
}
