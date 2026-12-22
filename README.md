---
title: README
date created: 2026-11-09T18:44
date modified: 2026-11-10T11:09
---
# Checkmarkdown

A native macOS task list for local Markdown files, and optional Obsidian vaults. Start with **On My Mac** and add other folders when you want them. No Checkmarkdown account is needed.

> **0.4.0 development preview.** See the [Mac preview guide](docs/mac-preview.md) for testing, storage, backups and Microsoft setup. Multi-device iCloud editing is experimental. Use disposable files until live sync and sign-in checks pass. The [product roadmap](docs/product-roadmap.md) describes the planned release.

![Checkmarkdown](docs/screenshot.png)

## Features

### Your Tasks in One Place
- Scans your selected Markdown folders for tasks and brings them into the app. Refreshes are almost instant and update live as you write notes.
- **All** groups open tasks by due date: Overdue, Today, Next 7 Days, Later and No Due Date.
- **Starred** shows tasks you star. Starring sets the task's ⏳ scheduled date to today, so it also shows as scheduled in Obsidian.
- **Completed** lists tasks done today, in the past 7 days or the past 30 days. Uncheck one to reopen it.
- A view for each vault, plus Quick Find.
- Optionally group by file instead of by date.
- **Kanban View** sorts tasks into To do, In progress and Done. Click the range beside Done to choose how many days of completed tasks it shows.
- **Calendar View** shows All, Starred, a folder or a list as a month or a week, with each task on its due date. Switch views with the buttons beside the title.
- Light and dark themes, or match macOS.
- Choice of font and text size, a native menu bar and keyboard shortcuts.

### Working with Tasks
- Check a task off to mark it done in its note (`[x]` and `✅ date`)
- Click a task's name to rename it. Updating it here will update it in the correct MD file. Dates, priority, tags stay on the line.
- Click the source name to reveal an ordinary note in Finder or open a vault note in Obsidian. With the free [Advanced URI](https://github.com/Vinzent03/obsidian-advanced-uri) plugin enabled, the note opens at the task's line.
- Delete a task to remove its line in the source note.
- Double-click a task's row (anywhere but its name) to add additional notes.
- Quickly change due dates from this app, with changes updating in your notes immediately.
- Edit multiple tasks at once. Cmd-click to add or remove a task from the selection, Shift-click to select a range, Cmd-A to select everything shown, Esc to clear.
- Right-click anywhere on a task for a menu to rename it, open it in Obsidian, add it to lists, move it or delete it.
- In the calendar, drag a task to another day to change its due date, or click it for details. Double-click a day, or click its +, to add a task there. **No date** lists tasks without a due date, ready to drag onto a day.
- In the Kanban view, drag a card to another column or to any place in To do or In progress. Cards you haven't placed follow the list's order, below the ones you have. Done is always newest first.
- Drag a task up or down to reorder it within its group, such as Today or Next 7 Days. Starred tasks always stay at the top of their group.
- Move a task to another vault from the right-click menu. Its line moves to `Vault Tasks.md` in that vault, and its notes and lists go with it. This only shows when you use more than one vault.
- A bell plays when you complete a task and a ding when you star one. You can turn them off in Settings.

### Adding Tasks
- Type in the new task box and press Enter. Tasks go to `Vault Tasks.md` at the root of the chosen vault.
- The vault you pick is remembered for each list, and for All and Starred, so a work list keeps adding to your work vault.
- **Natural language dates:** a phrase at the start or end of the task sets the due date and is left out of the name. "Send report fri" becomes "Send report" due Friday. It understands today, tomorrow, weekday names, next week, next monday, in 3 days, in 2 weeks, nov 15 and 11/15.
- **Quick capture:** press Ctrl+Option+Space anywhere on your Mac to open a small window, type a task and press Enter. It's added to `Vault Tasks.md`, the same note as tasks added in the app, in the vault you pick in Settings. The note and shortcut can be changed. It works even when the app is hidden or minimized.

### Notes and Lists
- **Notes:** click the ≡ button on a task to add notes. Markdown works: bullets, checkboxes, **bold**, _italic_, `code`, headings and links.
- **Lists:** make your own lists under Lists in the sidebar. Add tasks by dragging them onto a list, from a task's notes panel, by right-clicking a task, or with Move to list.
- Notes and list membership are saved in `.vault-tasks.json` at each folder’s root. Keep this hidden file alongside your Markdown. The first time a task gets notes, a list or a new position from dragging (in the list or the Kanban view), the app adds an Obsidian block ID (`^vt-abc123`) to the end of its line so it can find the task again after edits.

## Install
Checkmarkdown is free and runs on any Mac with macOS 11 or later, Apple Silicon or Intel. Obsidian is optional.

1. Go to the [latest release](https://github.com/Giantbore/vault-tasks/releases/latest). Under **Assets**, click the file ending in `.dmg` to download it.
2. Open the downloaded file and drag **Checkmarkdown** onto the **Applications** folder.
3. Open **Checkmarkdown** from Applications. The first time, macOS blocks it. Follow the steps below to allow it.

### Open It the First Time
macOS shows a warning because Checkmarkdown is a free project without a paid Apple Developer signature. Only continue if you downloaded it from this page.

**macOS 15 or later**
1. Open Checkmarkdown. When the warning appears, click **Done**.
2. Open **System Settings → Privacy & Security** and scroll down to **Security**.
3. Next to the message about Checkmarkdown, click **Open Anyway**, then confirm with your password or Touch ID.

**macOS 14 or earlier**
1. In Applications, right-click **Checkmarkdown** and choose **Open**.
2. Click **Open** again.

After that, it opens like any other app. If you'd rather skip the warning, you can [build it yourself](#build-from-source).

### Update
Quit Checkmarkdown, download the newest `.dmg` and drag the app to Applications again. Choose **Replace** when asked. Your tasks and settings stay where they are. macOS may ask you to allow the new version once.

**Coming from Vault Tasks?** Checkmarkdown is the new name for the same app. Quit Vault Tasks, install Checkmarkdown, then drag the old app to the Trash. Your tasks, notes and settings carry over. Some files keep the old name, such as `Vault Tasks.md` and `.vault-tasks.json`, so nothing gets lost.

### Uninstall
Quit Checkmarkdown and drag it from Applications to the Trash. Your Markdown files stay in their folders. Tasks kept in **On My Mac** are stored in `~/Library/Application Support/vault-tasks`, so keep that folder if you want them.

### Build from Source
You only need this if you want to change the code or build the app yourself. Run each command in the Terminal app. It's fine if you haven't used Rust before.

1. Install Apple's command line tools. Skip this if you already have them.
   ```bash
   xcode-select --install
   ```
2. Install Rust. Accept the default options, then close and reopen Terminal.
   ```bash
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
   ```
3. Download the source code.
   ```bash
   git clone https://github.com/Giantbore/vault-tasks.git
   cd vault-tasks
   ```
4. Build and install the app. The first build takes a few minutes.
   ```bash
   ./bundle.sh --install
   ```

The app opens when it's done. It updates the copy you already have, or installs to the Applications folder inside your home folder if you don't have one. To update later, run `git pull` and then `./bundle.sh --install` again.

To test changes beside your regular app, use `./bundle.sh --preview --install`. The preview has its own settings. See the [Mac preview guide](docs/mac-preview.md).

## First-Time Setup

1. Choose **On My Mac** or **Add a folder**. A folder can be your Obsidian vault, an iCloud Drive folder or any folder on your Mac. Existing configurations keep their selected folders.
2. In **Settings** (⌘,), you can add a folder, back up, restore or export, or turn on flagged messages from Apple Mail.
3. Optional: under **Excluded folders**, add folders to skip, such as templates or recipes.
4. Under **Quick capture**, pick the vault and note that captured tasks go to. The default is `Vault Tasks.md` in your first vault, the same note tasks added in the app go to. It's created the first time you add a task. You can also change the shortcut there, written like `ctrl+option+space` or `cmd+shift+k`. macOS doesn't need any extra permission for it. If another app already uses the shortcut, the Settings page will let you know.
5. Optional: Settings shows whether the Tasks and Advanced URI plugins are installed in each vault.

Regular settings use `~/Library/Application Support/vault-tasks/config.json`. The isolated preview uses `vault-tasks-preview` instead.

## Task Format
Tasks are Markdown checkboxes in `.md` files.
```markdown
- [ ] Renew passport #personal 📅 2026-11-15 ⏫
```
These Tasks plugin markers are understood:
- `📅 2026-11-15` due date
- `⏳ 2026-11-15` scheduled date (used for Starred)
- `🛫 2026-11-15` start date
- `➕ 2026-11-15` created date
- `✅ 2026-11-15` done date
- `🔺 ⏫ 🔼 🔽 ⏬` priority
- `🔁 every week` recurrence
- `^block-id` an Obsidian block ID, which the app uses to attach notes and lists

`[ ]` is open, `[/]` is in progress and `[x]` is done. Other statuses, tasks in code blocks and hidden folders such as `.obsidian` are skipped.

The app opens with the tasks it found last time, then checks every note for changes. A small ring on each folder's icon shows progress while it does. The last results are kept in the app's settings folder on your Mac, never in your notes, and are removed with the folder.

When the app changes a task it only edits that task's line and keeps everything else on it. It re-reads the note right before writing, and if the line changed since the last scan it stops and asks you to refresh, so it won't overwrite an edit you made in Obsidian.

## Keyboard Shortcuts
- ⌘N new task, ⌘R refresh, ⌘, Settings
- ⌘1 All, ⌘2 Starred, ⌘3 Completed
- ⌘= bigger text, ⌘- smaller text, ⌘0 normal text
- Up and Down move between tasks
- Space completes, and T, M and W set today, tomorrow and next week, for the highlighted task or all selected tasks
- Backspace or Delete asks to delete the highlighted or selected tasks
- Cmd-A selects all tasks shown, Esc clears the selection
- In the calendar, Left and Right change the month or week, and T returns to today
- Ctrl+Option+Space quick capture, from any app

## Sounds
A bell plays when you complete a task and a ding when you star one. The sounds are built into the app. Turn them off under **Settings → Sound**.

## Development
```bash
cargo run
```
```bash
cargo test
```
```bash
cargo clippy
```
- `src/main.rs` the app window, views, selection and settings
- `src/cal_view.rs` the month and week calendar
- `src/folders.rs` setup, folder selection and settings recovery
- `src/backup.rs` snapshots, export and restore
- `src/storage.rs` file checks, locking and guarded writes
- `src/apple.m` Apple file coordination, bookmarks, Keychain and HTTPS
- `src/apple_mail.rs` flagged messages from the Mail app
- `src/outlook.rs` and `src/outlook/` read-only flagged messages, hidden unless built with `--features outlook`
- `src/scanner.rs` independent background scans
- `src/tasks.rs` scans vaults, parses tasks and edits task lines
- `src/natural_date.rs` turns phrases like "next friday" into dates
- `src/meta.rs` notes and lists stored in `.vault-tasks.json`
- `src/capture.rs` the system-wide quick-capture shortcut
- `src/menu.rs` the macOS menu bar
- `src/theme.rs` light and dark colors
- `src/fonts.rs` bundled fonts
- `assets/` icons and fonts. After editing an icon SVG, run `cargo run --example make_icon` to regenerate the PNGs and `assets/AppIcon.icns`.

GitHub Actions builds, lints and tests every push.

### Publish a Release
1. Change `version` in `Cargo.toml`, run `cargo build` to update `Cargo.lock`, then commit and push both.
2. Tag that commit with the same version and push the tag.
   ```bash
   git tag v0.4.0
   git push origin v0.4.0
   ```
3. GitHub Actions tests the app, builds the `.dmg` for Apple Silicon and Intel, and attaches it to a draft release.
4. Open the draft on the Releases page, add what's new, and click **Publish release**.

To make the same file on your Mac, run `./bundle.sh --universal --dmg`. It's saved in `target/`.

## About
Checkmarkdown was built with [Claude Code](https://claude.com/claude-code). It's a personal project that I maintain in my spare time, so issues and pull requests are welcome, but replies may be slow.

Built with [egui](https://github.com/emilk/egui). The bundled fonts, Manrope and Source Serif 4, are under the SIL Open Font License (see `assets/fonts/README.md`).

## License
MIT. See [LICENSE](LICENSE).
