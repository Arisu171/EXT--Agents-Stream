# Changelog

All notable changes to this project will be documented in this file.

What changed in the code of both projects, newest first, one entry per commit or group of related commits. Written by hand. What a user gets in each release is described in `build/release/CHANGELOG.md`.

Paths and names are the ones in use at the time of the change.

## [Unreleased] - 2026-12-31 - Project standard

### Changed

- **File names**: `syncAssets.mjs`, `buildCli.mjs`, `diffMonaco.js` and `.css`, `projectConfig.json`, `editorHost.rs`, `cmds/registry.ts`, `runner/factory.ts`, and the scripts of `codex-agents` are camelCase and no longer repeat their folder.
- **Run guide**: moved from `public/GUIDE.md` to `public/docs/GUIDE.md`.
- **Documents**: the README follows the section order of the other projects, and `AGENTS.md` and `CLAUDE.md` are identical.
- **Repository config**: add `.editorconfig`, `.gitattributes`, `.nvmrc`, and the Prettier config, and reorder `.gitignore`.

### Fixed

- **Run guide**: the manual commands that copy `LICENSE` into the packages use the right path.

## 2026-12-29

### Project config in `.easier`

- Store the database of a project in `.easier/config.json` instead of `.vscode/settings.json`, so programs other than the editor can read it. `projectConfig.ts` finds the closest folder above a file, and reads and writes the files without the VS Code API.
- Typed user names and passwords go into `.easier/local.json`, which a generated `.easier/.gitignore` keeps out of git. `sqlSettings.ts` joins and divides the two files.
- `commandApproval.ts` asks once before a project runs its own `directCmd`, `clientPath`, or `arguments`, and again when they change.
- Remove the `code-explore` settings group. `archiver.ts` reads `tarPath` as before, which has the scope `machine`.
- Add `code-explore.openConfig`, and `assets/schemas/project-config.json`, which both manifests assign to the files with `jsonValidation`.

### SQL runner

- Add `code-explore.runSql`, `runSqlWithArgs`, and `chooseSqlDatabase` to Code Explore, in `sqlRunner.ts`. Unsaved edits are saved first.
- `sqlConnection.ts` asks for the database on the first run and stores it in the project as `sql` in the new `code-explore` group. Single settings in the same file move into the group. It asks again when the check before a run finds another type of database.
- `sqlSettings.ts` replaces `${env:NAME}` with values from an env file. Passwords reach the client through the environment of a separate, transient terminal.
- `tarPath` is only read from the user settings, because the group would let a project set it.
- `sqlProbe.ts` recognizes database containers with `docker inspect`, servers by their first bytes, and database files by their header.
- `sqlDatabases.json` holds everything that differs between the databases: URL schemes, client, port, command lines, and how their containers and files are recognized. `sqlCommand.ts` fills in the command lines, on this computer or through `docker exec`.
- `sqlDirect.ts` runs the command in `directCmd` instead, with `{file}` and the fields of the settings filled in. Secrets are written as references to environment variables. All fields of `sql` are written, with null for those without a value.
- `sqlUrl.ts` reads database URLs in the notations of common tools, and the names of their options from the same table.
- SQL Server is addressed by instance name and signed in to with the Windows account by default. It is only contacted before a run when a port is set, because Express and Developer turn TCP off. `sqlcmd` gets `-f i:65001` for UTF-8 scripts, except the Go version, which has no such option.
- Move the shared terminal from `exeRunner.ts` to `terminal.ts`. `runCommand.ts` exports `quoteArgument`, and its option `filePath` is now `executable`.

### Build output and logs

- `build-cli.mjs` and `package.mjs` write `easier-codex.exe` and `easier-codex.vsix`. Release builds go into `build/release/easier-codex-<version>/`, with the version from `Cargo.toml` and `package.json`. The installed command keeps the name `easier`.
- Add `build.rs`, which puts `assets/ico/app.ico` and the version details into the Windows program with `winresource`.
- Add this file and the release log, with rules for updating them in `AGENTS.md` and `CLAUDE.md`.

### Terminals inside easier

- Add `src/terminal/`: a Windows pseudo console (`pty.rs`), raw console access (`console.rs`), shortcut detection in the input (`input.rs`), and a `vt100` screen model that repaints a terminal when it is shown again (`screen.rs`).
- Add `src/ui/chat.rs`, which pairs a terminal with the review of its folder. `ui/folders.rs` runs commands in place, and `launch.rs` opens one tab with a `TabSpec` instead of two tabs.
- Unwrap key sequences that arrive one character at a time, as in the VS Code terminal.
- `config.rs` reads `switchKey` and `homeKey`.
- `Store::open` no longer reads every entry. The watcher thread removes old reviewed entries.

### Repository layout

- Move both projects into `srcs/`, and the Cargo target folder into `.cache/cargo`.
- Build debug and release variants of both projects. The two build tools accept `--debug` and `--release`.
- `assemble.mjs` rewrites source map paths while staging, and `tsconfig.json` sets `inlineSources`.
- Fix `.vscodeignore`: `!out/**` and broad `node_modules` rules let source maps and unused files into the VSIX.
- Remove `vscode:prepublish` from the shell package, because `npm run package` already compiles.

## 2026-12-28

### Speed with thousands of pending files

- `Review::list` keeps its results and compares only files whose stamps changed.
- Moving between files does not refresh the list.
- Bulk accept uses several threads and announces its changes once.
- Undo history lookups on every draw are no longer quadratic.

### Notices

- Add `NOTICE`, copied into the VSIX, and restore the license header of `xterm.css`.

### Native command and two projects

- Add the Rust crate `app--easier-codex` with the `easier` command: folder tree, prompt, launch templates, pending list, diff view, and file watcher.
- Move the extension packages and shared assets into `ext--easier-codex/`.
- Add `terminalHost.ts`, through which `easier` asks the extension for terminal tabs.
- Launch templates are merged with changes made by other programs instead of overwriting them.
- Files that are not valid UTF-8 are not tracked.

### Rename, Code Explore, and review undo

- Rename `agents-stream` to `easier-codex`, `agents-check` to `code-checkex`, and `agents-boxes` to `codex-agents`, with their command and setting IDs.
- Add the `code-explore` package, partly based on `exe-runner`.
- Add review undo, reject in the pending lists, review notes, and moving on to the next file or block.
- Watch git repositories outside the workspace while a terminal is in them.
- Never treat a file without a baseline as new, and scan folders that start with a dot.
- Run reviews one at a time, and ignore the git side of a source control diff when writing.
- Remove the session copies of launch templates.
- `assemble.mjs` empties every `out/` before compiling.

## 2026-12-20

### Terminal UX and pending files tree

- Add `terminalLinks.ts` for clickable URLs and file paths, and `terminalSelection.ts` for copying wrapped lines without extra line breaks.
- Extend `terminalKeyShortcuts.ts`, and add a context menu to the terminal.
- Add `pendingFilesTree.ts` for a tree view of the pending files.
- Remove `bundle-runtime.mjs` and go back to an unbundled build.

## 2026-12-02

### Terminal workflows and packaging

- Add `terminalKeyShortcuts.ts` for keyboard shortcuts in the terminal.
- Store launch templates in a JSON file.
- Add `bundle-runtime.mjs` to bundle each package.

## 2026-11-23

### First version

- Add `agents-check` (diff review), `agents-boxes` (terminal), and the `agents-stream` shell package, with shared assets and build tools.
- Link `README.md` into the shell package from `sync-assets.mjs`.
