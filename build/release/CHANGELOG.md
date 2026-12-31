# Release history

What each release of Easier Codex gives its users, and what changed. Code changes are in the `CHANGELOG.md` at the repository root. Newest version first, one section per folder `easier-codex-<version>/`.

Written by hand, never by a script. When a release is built again under the same version, update only the section of that version. A new version gets a new section at the top.

## 0.1.0

| | |
| --- | --- |
| First built | 2026-12-29 |
| Last built | 2026-12-29 |
| Source | commit `d9e1fef` |
| `easier-codex.exe` | The `easier` command, for Windows |
| `easier-codex.vsix` | The extension `orias.easier-codex`, for VS Code 1.85 or newer |

First release under the name Easier Codex. It replaces Agents Stream 0.1.0 (2026-12-02).

### Before updating from Agents Stream

- Review all pending files first. VS Code sees a different extension, so the pending list is not carried over.
- Uninstall `orias.agents-stream`, because both extensions register some of the same commands. `brandonfowler.exe-runner` is no longer needed either.
- Launch templates are carried over. The terminal appearance has to be set again.

### Added

Extension:

- Code Explore: run `.exe` files, and compress or extract archives from the explorer.
- Run `.sql` files on PostgreSQL, MySQL, MariaDB, SQL Server, SQLite, or DuckDB, also inside Docker containers. The database is asked for once per project, or read from a variable such as `DATABASE_URL`.
- Run `.sql` files with a command of your own instead, written as `directCmd`.
- The database of a project is kept in `.easier/config.json`, which can be shared. Typed passwords stay in `.easier/local.json`, which git ignores.
- Undo for reviews, by change, by file, or for a whole bulk action.
- Reject buttons for files and folders in the pending lists.
- Notes about a change, and files from the explorer, can be sent to the prompt of the running agent.
- Open a terminal or a launch template in any folder.

The `easier` command, new in this release:

- Choose a folder and run any command, terminal, or launch template in it, without VS Code.
- Terminals run inside `easier`. `F12` switches to the pending files of the terminal and back, `Shift+F12` goes to the first screen, and `Ctrl+Enter` opens a new tab instead.
- Pending list and diff view with accept, reject, undo, and editing.
- Launch templates can be edited in place and are shared with the extension.
- New tabs open in the terminal that `easier` was started in: Windows Terminal, VS Code, or Codex Agents.
- `easier-codex.exe` has its own icon, and shows its name and version in the file properties.

### Changed

- Renamed: Agents Stream to Easier Codex, Agents Check to Code Checkex, Agents Boxes to Codex Agents.
- After a file is accepted or rejected, the next pending file opens. The last one stays open in the normal editor.
- After a change is accepted or rejected, the caret moves to the next change.
- The counter shows `0 / n` until the caret or the mouse reaches a change.

### Fixed

- Rejecting an existing file in a folder such as `.github` could delete it.
- Edits in git repositories outside the workspace were not tracked.
- Files that are not valid UTF-8 could be damaged by a reject. They are no longer tracked.
- Rejected files could come back to the pending list after a few seconds.
- Saving launch templates overwrote changes made by other programs.

### Known limits

- Running `.sql` files has not been tried on a real SQL Server or MariaDB yet.
- `easier` does not run `.sql` files or read `.easier` yet.
- `easier` opens terminals only on Windows.
- Reviews in `easier` and in the extension are separate: accepting a file in one does not accept it in the other.
- Edits made in the first seconds after opening an empty terminal in `easier` can be missed.
