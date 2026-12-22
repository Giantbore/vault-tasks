# Checkmarkdown 0.4.0 · Mac preview

This development build runs beside the existing app. It has a separate bundle identifier, settings, Outlook connection and local task folder. A folder you explicitly connect is live. Use sample folders or copies for testing.

## Try it on your Mac

1. Quit the regular Checkmarkdown app if you want to try Control-Option-Space. Only one running app can register that shortcut.
2. From the repository, run `./bundle.sh --preview --install`. It quits the preview if it's open, installs it to `~/Applications` and reopens it. Run the same command after each change.
3. Choose **On My Mac**. Type “Call Pat tomorrow” and press Return. Add a note, put it on a list and check it off. Quit, reopen, and find the task in **Completed**.
4. In **Settings → Task folders**, choose **Back up…**. Create a new file. Use **Restore…** and select a new empty folder. Both copies stay visible until you disconnect one.
5. Disconnect the restored copy and check the original again. Disconnecting a folder leaves its files on disk.

```sh
./bundle.sh --preview --install
```

A local build uses an ad hoc signature. This is a personal test build. It has no Developer ID notarization or App Store review. If a downloaded copy causes a Gatekeeper warning, use the local build above. Keep macOS security settings enabled.

## What lives where

| Item | Storage in the preview |
| --- | --- |
| Local tasks | `~/Library/Application Support/vault-tasks-preview/On My Mac/Vault Tasks.md` |
| Linked tasks | Existing Markdown files in folders you select. In-place edits are visible in other apps. |
| Notes, list membership, drag order | `.vault-tasks.json` in each task folder, keyed by task block ID |
| Preferences, empty lists, folder authorizations | `config.json` and previous settings in the preview’s Application Support directory |
| Recovery | `Backups` in the same directory. Managed folders keep seven daily snapshots, taken when the app sees tasks. Storage switches create additional snapshots. Linked folders use manual backups. |
| Outlook | Refresh token in macOS Keychain. Connection reference and locally completed message IDs in `outlook.json`. Subjects, links and follow-up dates stay in memory. |

Backups are readable JSON. **Back up…** includes the selected folder’s visible Markdown files, including unrelated prose, plus its companion data and the app’s list names. Manual backups skip excluded Markdown paths. **Export task list…** writes just the scanned checkbox lines across the connected folders. Neither export includes Outlook data. Protect exported files like your original notes. Local snapshots alone cannot protect against loss of the Mac.

If two editors change the same note, refresh and compare the saved note with the draft offered in the app. Copy any unsaved draft before quitting. If settings are damaged and a previous copy exists, **Restore previous settings** preserves the damaged copy for inspection.

## Try iCloud Drive with disposable tasks

- **New folder** — Choose **Add a folder** at setup or **+ Add folder…** in Settings, and pick an empty folder in iCloud Drive. An empty iCloud folder gets daily backups like On My Mac. Apple handles the file transfers.
- **Move from local** — Choose **Use iCloud…** beside the local folder. Pick an empty iCloud Drive folder. Confirm the copy. Checkmarkdown backs up, verifies the destination and switches active locations. The original stays on disk. Use **Copy to Mac…** to return to local storage.
- **Existing vault** — Connect the existing folder once. Do not copy the same vault into a second synchronized folder.
- **Unavailable files** — Make the folder available in Finder, then retry. For lost access, choose **Reconnect…** and select the same folder. A missing folder is never silently recreated by quick capture.

**Multi-device editing is experimental.** Check two Macs with the same iCloud account and a disposable folder. Verify the Markdown and hidden companion file both arrive. Test one edit on each device while offline, simultaneous additions, competing changes to one note, clearing a list and removing a task. Reconnect and compare both sets of files and backups. Stop using the test folder if a change disappears. A successful save on one Mac does not confirm upload or receipt. Keep important vaults on their existing setup until these checks pass.

## Apple Mail flags

Turn on **Settings → Apple Mail → Show flagged Mail messages**. macOS asks once to let Checkmarkdown control Mail. Flags come from every account set up in Mail, including work accounts, so no Microsoft approval is needed. While Mail is open, the app refreshes about every two minutes. **Refresh** in the Mail view also works when Mail is closed: it opens Mail hidden in the background and leaves it running.

1. Flag a message in Mail. It appears in **All** and **Mail** after a refresh. **Open in Mail** opens the message.
2. Check it off. The flag clears in Mail, and in other apps once the account syncs. It moves to **Completed**, where unchecking it flags it again.
3. Quit Mail and check a message off. It completes right away, and the flag clears the next time both apps are open.
4. Open the Kanban view for **All**. Mail cards can be placed, moved to In progress and finished. In progress and card order are kept only in Checkmarkdown.
5. If you chose Don't Allow, turn it on in **System Settings → Privacy & Security → Automation**.

Subjects, senders and completion dates are kept in `mail.json` in the app's settings folder on this Mac, never in task folders or backups. Finished messages are kept for a year. Turning the feature off deletes the file. If you clear a flag in Mail itself, the message leaves the app without going to Completed. Trash and Junk are skipped. A Gmail message shows once even though it appears in several mailboxes.

## Connect Outlook

Outlook is hidden for now. Build with `./bundle.sh --preview --outlook` to include it.

Open **Settings → Outlook** and choose **Set up Outlook…**. The app walks you through four steps, with a link to Microsoft’s page and Copy buttons for each value. You do this once. After that, the Mac stays connected until you choose **Disconnect & clear**. If you already have an app ID, choose **I already have an app ID**.

You need an Azure account, or permission from your organization to register apps. The steps below match the app.

1. **Create the registration.** On Microsoft’s [App registrations](https://go.microsoft.com/fwlink/?linkid=2083908) page, select **New registration**. Name it `Checkmarkdown`. Under **Supported account types**, choose **Any Entra ID Tenant + Personal Microsoft accounts**. Select **Register**.
2. **Add the sign-in address.** Open **Manage → Authentication → Add Redirect URI → Mobile and desktop applications**. Under **Custom redirect URIs**, enter `http://localhost` and select **Configure**. Do not choose Web.
3. **Allow access to flags.** Open **Manage → API permissions → Add a permission → Microsoft Graph → Delegated permissions**. Check `Mail.ReadBasic` and select **Add permissions**. You can remove the default `User.Read` permission. No client secret is needed.
4. **Connect.** Open **Overview** and copy the **Application (client) ID**. Paste it into Checkmarkdown and choose **Connect Outlook…**. Review the permissions in the Microsoft sign-in window.

| Microsoft shows | What to do |
| --- | --- |
| `AADSTS50011` | The sign-in address is missing or different. Repeat step 2. |
| `AADSTS700016` | Copy the Application (client) ID again. The Object ID and Directory ID look similar. |
| `AADSTS50194` | The registration only allows one organization. Create it again with the account type in step 1. |
| Need admin approval | Your organization has to approve the app. Ask your administrator, or try a personal Outlook.com account. |

### Test the connection

1. With a test account, flag a sample message. Refresh and check **All** and **Outlook**. Open its web link, move the message to a different mail folder, and refresh again. Check the task off, quit, reopen and verify that Outlook still has the flag. In the Outlook view, uncheck the local completion to reopen.
2. Clear the Outlook flag and refresh. Flag it again and refresh. Confirm it returns once. Try going offline and reconnecting. **Disconnect & clear** removes the app’s local mail state and Keychain entry. Revoke Microsoft consent separately in the Microsoft account’s app permissions if desired.

To embed the public ID in a local build, set `VAULT_TASKS_MICROSOFT_CLIENT_ID` when running the bundle script. Never supply a secret. The request filters for flagged items and selects a few fields. Microsoft’s permission covers basic properties of the whole mailbox. The app filters out messages in the default Deleted Items and Junk folders. It fetches while open and refreshes about every five minutes. Restarting offline leaves the Outlook view empty until a successful refresh.

See Microsoft’s [registration guide](https://learn.microsoft.com/en-us/entra/identity-platform/quickstart-register-app), [desktop redirect guidance](https://learn.microsoft.com/en-us/entra/identity-platform/scenario-desktop-app-registration), [permissions reference](https://learn.microsoft.com/en-us/graph/permissions-reference#mailreadbasic) and [consent policies](https://learn.microsoft.com/en-us/entra/identity/enterprise-apps/configure-user-consent).

## Engineering checks

```sh
cargo test --locked
cargo test --locked --features preview
cargo clippy --all-targets --all-features --locked -- -D warnings
./bundle.sh --preview --zip
./bundle.sh --sandbox
```

The sandbox prototype has its own bundle ID. Its entitlements cover chosen folders and bookmarks, outbound requests and the local OAuth listener. Check folder access after relaunch, denied permissions, quick capture while hidden, sounds, source-note opening, Keychain access and sign-in on a real Mac. The regular app build retains the original settings location. Transition from a non-sandboxed installation into a signed App Store container still needs a migration test.
