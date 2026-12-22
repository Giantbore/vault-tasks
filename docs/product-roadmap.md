---
title: product-roadmap
date created: 2026-12-19T12:10
date modified: 2026-12-20T15:10
---
# Checkmarkdown · Mac Launch Plan

**Proposed scope · December 19, 2026 · Starting from the local v0.3.0 build**

> **0.4.0 development preview** · See the [Mac test guide](mac-preview.md). Local storage and recovery have automated coverage. iCloud Drive is available for testing. Outlook is hidden until Microsoft sign-in can be tested live (build with `--outlook`). Keep the current app for daily work until the live checks below pass.

A Mac task list for people whose work is split between notes and flagged Outlook messages. Start typing immediately. Keep your tasks in readable Markdown. Bring an existing Obsidian vault if you have one.

**First sale** — Aim for a $4.99 one-time Mac App Store purchase. Give buyers the convenience of a trusted installation, updates, recovery and support. Keep core features usable offline with no Checkmarkdown account, subscription, ad network or task server. Treat iCloud Drive and Microsoft as separate choices.

**The demo** — Press Control-Option-Space during a meeting and type "Send the proposal tomorrow." Flag a related message in Outlook. After the next refresh, both appear in All alongside a checklist from a linked note. Open the original email in Outlook on the web. Disconnect Microsoft and the typed task and checklist remain.

## What to Build, in Order

| Milestone | What a customer can do | Evidence needed to move on |
| --- | --- | --- |
| 0. Protect existing data | Upgrade without losing the current setup | Add a regression test and fix the competing-save failure below. Preserve existing vaults and capture destinations. |
| 1. Standalone Mac | Create a first task without installing or configuring anything else | A new user can capture a task in under a minute, quit, relaunch, export and restore. An existing user can keep working as before. |
| 2. Optional iCloud Drive | Choose where a task folder lives and change that choice later | Two devices can edit offline and reconnect without silent loss. A missing folder never looks like an empty list. |
| 3. Outlook flags | Flag an email and see it with other tasks on Mac | One item per message, correct completion behavior, clear permissions, clean disconnect. |
| 4. Trusted Mac release | Buy, install and update through the Mac App Store | A small external beta passes the checks below. No customer needs to bypass a macOS security warning. |
| 5. iPhone and iPad | Capture, view and complete tasks away from the Mac | A single mobile app works on both sizes, offline and with a chosen iCloud folder. |

**Try the risky parts early.** During milestone 1, test the Mac sandbox and Microsoft consent with disposable data. Build the full Outlook feature after storage is reliable. A small phone test for iCloud can happen before the full mobile app. Defer Apple Reminders, Gmail, Google Tasks, calendars, Microsoft To Do, a general integration framework and other platforms.

## What We Can Reuse

Keep the current Rust and egui Mac app. The Markdown reader and editor, date parser, notes, lists, background scans and quick capture already do useful work. Separate file operations and task rules from the Mac interface as we change them. Keep AppKit, menus, shortcuts, permissions and account sign-in in platform code.

| Finding from the local source | Product decision |
| --- | --- |
| The scanner accepts a plain folder. First launch currently looks in Obsidian's iCloud location and starts in Settings when no vault is configured. | Create a local task folder on demand. Only inspect external folders the user chooses. |
| Task lines live in Markdown. Notes, list membership and order live in `.vault-tasks.json`. Empty lists and sidebar order also depend on local settings. | Keep existing files compatible. Include all three kinds of data in a full backup. Explain what a Markdown-only export leaves out. |
| Opening a source note and completing a recurring task currently rely on Obsidian. | Offer **Show in Finder** for ordinary folders. Preserve the existing Obsidian handoff for supported vaults. Explain unsupported recurrence and preserve the original line. Defer a standalone recurrence engine. |
| The bundler signs locally with an ad hoc identity. The current download instructions include a manual security exception. | Keep that build for development. Prepare a separate App Store build and test the first upgrade from the existing app. |

### Implementation Status

| Milestone | Verified locally | Still to verify |
| --- | --- | --- |
| 0 | Stale editors, failed writes, duplicate folder names, metadata conflicts, competing moves and settings recovery | Upgrade a copy of a long-lived vault and exercise permissions after a relaunch. |
| 1 | First-run screen, typed task with a date, relaunch, backup, restore and seven-snapshot retention | Test quick capture while hidden, accessibility, the sandboxed build and recovery with a new user. Linked folders currently use manual backups. |
| 2 | Folder selection and transfer code, checks for stale files and pending downloads, verified copy into an empty folder | Exercise the Apple file coordinator and check both Markdown and hidden metadata across two real Macs. Competing offline edits remain experimental. |
| 3 | Simulated message pages, callback validation, deduplication, local completion, reflagging, privacy checks and the two task views | Register the Microsoft app, verify Keychain persistence and run the live personal and authorized work mailbox tests. |

### Original Tests that Changed the Plan

The 25 existing Rust tests passed locally. Two additional checks ran against a temporary copy using synthetic data. Neither used a personal vault.

- **Passed** — Created a task in a plain folder, attached a note, list and sort position, completed and reopened it, then reloaded all three details. No Obsidian directory was present.
- **Failed in 0.3.0, fixed in the 0.4.0 preview** — Two copies loaded the same metadata. Copy A saved a note on task one. Copy B then saved a note on task two using its older view. Both saves reported success, but only the second note remained. The Markdown tasks survived. This simulated two writers on disk, without connecting to iCloud.

## First Development Backlog

Each row is a separate piece of work. Start with VT-01 and VT-02.

| ID | Change | Acceptance check |
| --- | --- | --- |
| VT-01 | Preserve the current reliability work in `main.rs`, `meta.rs`, `tasks.rs` and the new `scanner.rs`. Add the two scenarios above as regression tests. | A clean checkout contains the scanner. The stale-save case fails before the fix and passes afterward. |
| VT-02 | Protect writes in `meta.rs`, `tasks.rs` and configuration. Coordinate access, reread the latest version, apply only the intended change and replace files atomically. | Different-task edits survive together. Conflicting edits keep both versions for review. Failed writes retain the prior file and the unsaved draft. Repeated retries create no duplicate tasks. |
| VT-03 | Give each task folder a stable identity, a display name and an explicit capture destination. Separate app-managed folders from linked folders. | Two folders with identical names stay distinct. Reject duplicate or nested roots and writes outside the selected folder. Removing a folder disconnects it without deleting files. |
| VT-04 | Add the first-run choices below, migrate old settings and update quick capture. | Existing installs keep exclusions, lists, custom capture note, shortcut and per-view destinations. Corrupt settings prompt recovery. No automatic move or scan of unrelated folders. |
| VT-05 | Add local snapshots, export and restore. Keep backups outside scanned folders. | Restore into a new folder, preview counts and compare completed tasks, dates, notes, lists and order. Interrupted moves and restores are recoverable. |
| VT-06 | Build an early sandboxed Mac prototype. Test folder permissions after relaunch, quick capture while hidden, opening notes, sound and migration from the old settings path. | The app works with selected folders and persists access via security-scoped bookmarks. If access is revoked, it asks to reconnect and preserves the draft. |
| VT-07 | Test Microsoft sign-in and read a flagged sample email before building the Outlook interface. | Record which account types allow access, which require an administrator and whether the minimum permission returns the flag, date and working link. |

### First Launch

**Where would you like to keep your tasks?**

- **On My Mac** · Recommended. Open an empty list with the cursor ready. Store `Vault Tasks.md` and its companion data in the app's Application Support folder. No sign-in.
- **Add a folder** · An Obsidian vault, an iCloud Drive folder or any folder on the Mac. Read tasks from its Markdown files and save new tasks there. Ask before connecting. An empty iCloud Drive folder is managed by the app and gets daily backups. A vault already in iCloud needs no second copy.

Allow local and linked folders together. Show the destination when more than one is available. If the selected destination is offline, keep the draft and offer an explicit local save. Never silently route a work task into a personal folder.

### Backup and Recovery

For app-managed storage, keep a rolling set of local snapshots and take one before migration or restore. Start with seven daily snapshots and a visible **Delete backups** action. For linked vaults, explain any local copies, limit recovery copies to files the app changes and avoid duplicating a whole vault. Keep a full export separate from recovery. Exclude credentials, mailbox caches, machine paths and permission bookmarks. Warn before exporting any original note that includes unrelated text. Make a readable task-only Markdown export available too.

## Optional iCloud Drive

Start with a user-selected folder in Finder or Files. This preserves editable files and avoids maintaining a second database. A dedicated iCloud container or CloudKit can wait. Apple handles file transfer. Checkmarkdown still owns safe edits and recovery.

1. For an existing local list, preview the destination, back up, copy, verify by reopening, then switch the active folder. Keep the original outside the active scan. Offer the same path back to local storage. Never merge into a nonempty folder silently.
2. Coordinate file access with Apple's file APIs, check for conflicting versions and handle files awaiting download. Validate the hidden metadata file on each device. Show **Waiting for download**, **Reconnect folder** or **Review changes** when appropriate. A local save does not prove another device received it.
3. Test simultaneous task additions, edits to different notes, conflicting changes to one note, deletions, unavailable storage, interrupted transfers and relaunch after losing access. Test with real iCloud Drive before advertising sync. If conflicts cannot be recovered, hold the feature back.

## Outlook Flagged Email

**Proposed first version** — One Microsoft mailbox per Mac. Read flags into a separate on-device list that also appears in **All**. Show the subject, Outlook badge and follow-up date when present. Keep work email subjects and links out of Markdown, iCloud Drive, app backups, exports and logs by default. Show a clear **Open in Outlook** action. Local tasks keep working if Microsoft is unavailable.

**Early feasibility check.** Use a [separate app registration](https://learn.microsoft.com/en-us/entra/identity-platform/quickstart-register-app) under the developer's control and synthetic messages. Test personal Outlook.com and an authorized Microsoft 365 work account. An organization can [restrict consent](https://learn.microsoft.com/en-us/entra/identity/enterprise-apps/configure-user-consent). If blocked, explain the need for admin approval and keep the local app usable. Only advertise account types that pass.

- **Consent.** Use Microsoft's native sign-in with PKCE and a private [Keychain token cache](https://learn.microsoft.com/en-us/entra/msal/objc/howto-v2-keychain-objc). No password collection or embedded client secret. Start with delegated [Mail.ReadBasic](https://learn.microsoft.com/en-us/graph/permissions-reference#mailreadbasic). Explain that the permission covers basic properties across the mailbox. The app requests only flagged items and skips bodies, previews and attachments.
- **Refresh.** Test [Graph messages](https://learn.microsoft.com/en-us/graph/api/user-list-messages?view=graph-rest-1.0) filtered to active flags. Request the [message](https://learn.microsoft.com/en-us/graph/api/resources/message?view=graph-rest-1.0) ID, subject, flag and web link. Check folder moves, Junk and Deleted Items, pagination, date boundaries and throttling. Use the account plus [immutable message ID](https://learn.microsoft.com/en-us/graph/outlook-immutable-id) to prevent duplicates. Refresh on launch, periodically while running and on demand. Show the last successful refresh.
- **Completion.** Checking an item off marks it done on this Mac. A still-flagged message stays done across refresh and restart. Offer Undo. [Updating the flag in Outlook](https://learn.microsoft.com/en-us/graph/api/message-update?view=graph-rest-1.0) requires broader mail access and is deferred.
- **Removal.** A confirmed clear or completion in Outlook removes the active item. A confirmed new flag after a clear brings it back. An interrupted refresh never counts as an unflag. Disconnect stops requests and removes the app's account tokens, local mail cache and completion records. Explain how to revoke Microsoft consent separately.

**Test before release** — Flag a message, move it, relaunch, go offline, reconnect, complete locally, refresh, clear and reflag in Outlook, then disconnect. Confirm no duplicate or unintended write to Outlook or a task folder.

## When to Spend Money

| Stage | Plan |
| --- | --- |
| Now · no Apple membership fee | Build and test on Mac. Xcode and the iOS SDK are installed. Once a mobile target exists, use the simulator or a [free Personal Team](https://developer.apple.com/help/account/basics/about-your-developer-account) on your own device. Free device profiles expire after seven days, requiring a rebuild and reinstall. |
| Beta · $99 USD per year | Enroll in the [Apple Developer Program](https://developer.apple.com/programs/) when a release candidate is ready for TestFlight, or earlier if a required capability needs it. The [fee](https://developer.apple.com/help/account/membership/program-enrollment) recurs annually. TestFlight is for distributing the beta. |
| First sale · $4.99 proposed | Start with a paid Mac App Store app. Use one permanent bundle ID and app record to preserve the option of [universal purchase](https://developer.apple.com/help/app-store-connect/create-an-app-record/add-platforms/) later. Avoid promising a mobile release date. |
| Alternative download | If the Mac App Store sandbox blocks an essential workflow, evaluate [Developer ID signing and notarization](https://developer.apple.com/help/account/certificates/create-developer-id-certificates), hardened runtime and a stapled ticket. Budget separately for checkout, signed updates and support. |

At $4.99, about **24 sales per year** cover membership at the approved [Small Business Program](https://developer.apple.com/app-store/small-business-program/) rate of 15%, or **29** at the [standard 30% rate](https://developer.apple.com/programs/whats-included/). This covers only the fee, before taxes, refunds, support or development time.

### Mac Release Checklist

- [ ] Before paying, show the workflow to five prospective users, including someone without Obsidian and someone with a work mailbox. Ask what it would replace and whether they would pay $4.99. Use sample data.
- [ ] Use [App Sandbox](https://developer.apple.com/documentation/security/protecting-user-data-with-app-sandbox) and [user-selected folder access](https://developer.apple.com/documentation/security/accessing-files-from-the-macos-app-sandbox). Verify migration from the current build on a clean Mac account, plus install, update and rollback with copied data.
- [ ] Check keyboard navigation, VoiceOver, light and dark modes, text size and error recovery. Test each claimed Mac architecture and OS version.
- [ ] Review dependencies and license notices, including the repository's MIT license and [bundled fonts](https://openfontlicense.org/ofl-faq/). Confirm rights to the two bundled sounds or replace them. Inspect logs and network traffic with integrations off and on.
- [ ] Publish a support page and [privacy policy](https://developer.apple.com/help/app-store-connect/manage-app-information/manage-app-privacy/). Explain local plaintext files, recovery copies, iCloud, Microsoft consent and deletion. Complete privacy disclosures, [paid agreement, tax and banking setup](https://developer.apple.com/help/app-store-connect/manage-banking-information/enter-banking-information), screenshots and [reviewer access](https://developer.apple.com/app-store/review/guidelines/).
- [ ] In TestFlight, aim for four of five testers to create a task unassisted in under a minute and three to use it again the next week. Collect feedback directly. Resolve every known silent data-loss, unapproved disclosure or installation blocker before selling.

## First iPhone and iPad Build

Prototype a SwiftUI list backed by the existing Rust task rules through a small interface. Use one fixture to prove add, read, complete, reopen and round-trip back to Mac before committing to that architecture. Keep the Mac interface working while testing this. Start with quick capture, Today, All, notes and completion. Use the [Files folder picker](https://developer.apple.com/documentation/uikit/providing-access-to-directories) for the same iCloud Drive folder and test [file conflicts](https://developer.apple.com/documentation/foundation/nsfileversion/isconflict) on real devices. Keep Outlook Mac-only for the first mobile test. Connecting another device to work mail requires a separate explicit decision.
