<!--
  Copyright (c) 2026 Ahmet Kiremitci.
  Licensed under the Apache License, Version 2.0.

  File: install.md
  Author: Ahmet Kiremitci
  Description: End-user installation, update and uninstall guide for AgentUndo on macOS
-->

# Installing AgentUndo

This guide covers installing, updating and removing the AgentUndo desktop
application on macOS. It describes the `0.1.0-alpha` build.

## 1. Download a package

Pick the package for your platform from
[GitHub Releases](https://github.com/akiremitci/agentundo/releases):

| Platform | Package | Verification |
| --- | --- | --- |
| macOS Apple Silicon (arm64) | `AgentUndo_<version>_aarch64.dmg` | Runtime-verified |
| macOS Intel (x64) | `AgentUndo_<version>_macos_x86_64.dmg` | Build + tests verified, runtime-unverified |
| Linux x64 | `AgentUndo_<version>_linux_x86_64.deb` / `.AppImage` | Build + tests verified; AppImage launch smoke passed (headless Xvfb) |
| Linux ARM64 | `AgentUndo_<version>_linux_aarch64.deb` / `.AppImage` | Build + tests verified; AppImage launch smoke passed (headless Xvfb) |
| Windows x64 / ARM64 | Not published yet | Desktop tests do not pass on Windows; a patch release is required |

Every package has a matching `.sha256` asset; verify it before installing:

```bash
shasum -a 256 -c AgentUndo_<version>_<platform>.<ext>.sha256   # macOS/Linux
```

The release page also carries the version number and the changelog entry for that
build.

## 2. System requirements

| Requirement | Value |
| --- | --- |
| Operating system | macOS 12 (Monterey) or later on macOS; a recent 64-bit Linux distribution on Linux |
| Processor | Apple Silicon (arm64) is the only runtime-verified configuration; Intel macOS is build- and test-verified; Linux x64 and ARM64 are build- and test-verified and their AppImage passed a headless launch smoke |
| Disk space | About 8 MB to download, about 25 MB installed, plus space for recorded history |
| Network | Not required for recording, standards or recovery |

The packages are unsigned: the macOS DMG is ad-hoc signed and not notarized,
Gatekeeper therefore blocks the first launch (see below), and the Linux packages
carry no distributor signature. Windows packages are not published yet because
the desktop test suite does not pass on Windows. See
[technical-debt.md](technical-debt.md) (`WIN-2`).

Recorded history is stored locally and grows with use: the database holds
metadata, and a content-addressed snapshot directory holds one copy of each
distinct file content AgentUndo has seen. Expect storage roughly proportional to
the files your agents change, not to the number of changes.

## 3. Install

1. Open the downloaded `.dmg` file. A Finder window appears with the AgentUndo
   icon and an `Applications` shortcut.
2. Drag **AgentUndo** onto the `Applications` shortcut.
3. Eject the disk image: select it in the Finder sidebar and press the eject
   button (or drag it to the Trash).
4. Open **AgentUndo** from `Applications`.

The first launch of an unsigned build is described in the next section.

## 4. macOS security and permissions

AgentUndo is not yet signed with a Developer ID certificate or notarized, so
Gatekeeper blocks the first launch with a message such as _"AgentUndo cannot be
opened because Apple cannot check it for malicious software"_.

To allow it:

1. In Finder, right-click (or Control-click) **AgentUndo** and choose **Open**.
2. Confirm **Open** in the dialog. macOS remembers the decision for later
   launches.

If the dialog does not offer **Open**, use **System Settings → Privacy &
Security**, scroll to the security notice about AgentUndo and choose **Open
Anyway**, then launch the app again.

**Full Disk Access** is not required for normal use. Grant it only if your project
folders live in a protected location (for example `Desktop`, `Documents` or an
external volume) and monitoring reports permission errors. **Screen Recording**
is never required: AgentUndo does not capture your screen.

## 5. First run

The application opens on the **Dashboard**. It contains no project data yet, so
the panels are empty.

Projects are registered explicitly, never discovered by scanning your disk:

1. Open **Projects**.
2. Enter the absolute path of a project folder (for example
   `~/Projects/my-app`) and confirm.
3. The project appears in the registry and the Dashboard, Activity and Recovery
   screens can now use it.

To record changes from an agent, start the agent in that project while AgentUndo
is running. For OpenCode, open the project in OpenCode once so it creates its
local session data; AgentUndo reads that data read-only and needs no plugin or
configuration change.

Closing the window does not quit the application. It keeps running in the menu
bar, where monitoring can be paused or resumed and where **Quit** lives.

## 6. Updates

There is no in-app updater yet.

1. Quit AgentUndo from the menu bar.
2. Download the new DMG from
   [GitHub Releases](https://github.com/akiremitci/agentundo/releases).
3. Drag the new **AgentUndo** into `Applications`, replacing the old copy.
4. Launch the app again.

Your history and settings are kept, because the database lives outside the
application bundle. Database migrations run automatically on launch and are
additive; existing history is preserved.

## 7. Uninstall

1. Quit AgentUndo from the menu bar (closing the window only hides it).
2. Drag **AgentUndo** from `Applications` to the Trash.
3. Optional: delete the local data directory to remove all recorded history:

   ```bash
   rm -rf ~/Library/Application\ Support/AgentUndo
   ```

Deleting the data directory is permanent. Any change set recorded there — and the
snapshots needed to undo it — is gone.

## 8. Local data locations

| What | Path |
| --- | --- |
| Metadata database (SQLite) | `~/Library/Application Support/AgentUndo/agentundo.sqlite3` |
| Snapshot blobs | `~/Library/Application Support/AgentUndo/snapshots/` |
| Settings (theme, language, pause state, watcher, auto-start) | Stored in the same database |
| API keys | macOS Keychain, never in the database |

Snapshot files are content-addressed: each distinct file content is stored once
under `snapshots/<two-character hash prefix>/<remaining hash>` and is written
read-only. The data directory is created with owner-only permissions (`0700`).

The directory can be relocated by setting `AGENTUNDO_DATA_DIR` to an absolute
path before launching the application. Do this only for a fresh install or while
the app is closed; pointing a running install at a second directory splits the
history.

## 9. Troubleshooting and FAQ

**The app will not open and macOS reports an unidentified developer.**
Follow section 4. Right-click → **Open** is enough in most cases; otherwise allow
the app under **System Settings → Privacy & Security**.

**No projects are listed after launching.**
This is expected on a fresh install. Register a project folder on the **Projects**
screen. If a previously registered project is missing, check whether it was
removed from the registry: removal only unregisters the project and keeps its
history, so re-adding the same path restores access to it.

**Where is my data?**
See section 8. The database is
`~/Library/Application Support/AgentUndo/agentundo.sqlite3`.

**How do I reset the application completely?**
Quit from the menu bar, move `~/Library/Application Support/AgentUndo` to the
Trash, then relaunch. The app recreates an empty database and snapshot directory
on the next launch.

**I closed the window but the app is still running.**
That is the intended behaviour: it keeps monitoring and stays in the menu bar.
Use **Quit** there to exit. Starting a second copy focuses the running window
instead of opening a second recorder against the same database.

**A change was not recorded.**
Make sure the application was running while the agent worked, monitoring is not
paused, and the project is registered with the same path the agent used. For
OpenCode, open the project there at least once so its local session data exists.

**My API key is not stored in the database.**
Correct. Keys are written to the macOS Keychain. Deleting a provider in the app
removes its key from the Keychain and keeps the review history readable.

## Getting help

- Report a bug or ask a question on
  [GitHub Issues](https://github.com/akiremitci/agentundo/issues).
- Report security problems privately, as described in [SECURITY.md](../SECURITY.md).
