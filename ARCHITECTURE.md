# Architecture

## Overview

Easier Codex is a local VS Code extension monorepo. Three source packages implement features; one shell package ships them together under a single `extensionDevelopmentPath` / `.vsix`.

```
easier-codex (activate)
  ├── out/check/*   ← assembled from code-checkex
  ├── out/agents/*  ← assembled from codex-agents
  └── out/explore/* ← assembled from code-explore

srcs/ext--easier-codex/assets/
  └── junction/symlink as <pkg>/assets in each package
```

## Package boundaries

### code-checkex

Detects file edits from AI CLIs (workspace watcher + baseline), stores before-images, and opens a Monaco **custom** diff editor (`code-checkex.diffEditor`) for hunk-level accept / revert.

Main areas under `srcs/ext--easier-codex/code-checkex/src/`:

| Area | Responsibility |
| --- | --- |
| `check/` | Diff state, snapshots, hunks, review undo, Monaco webview host, navigation |
| `watcher/` | Baseline scan, path rules, burst hold, git branch / reflog |
| `runner/` | Optional Claude programmatic runner (`startSession`) |
| `views/` | Pending-files webview |
| `cmds/` | Command registration |
| `utils/` | Coalesced refresh, notify helpers |

Webview assets for the diff UI live in `assets/view/` (`diffMonaco.js`, `diffMonaco.css`). Monaco itself is loaded from `node_modules/monaco-editor/min` at runtime.

### codex-agents

Embedded PTY terminal (xterm.js + node-pty) with multi-tab sessions, IDE profiles, and launch templates. When running inside Easier Codex, Check API is injected; when running alone, Agents may fall back to the `orias.code-checkex` extension id.

Main areas under `srcs/ext--easier-codex/codex-agents/src/agents/`:

| Area | Responsibility |
| --- | --- |
| `chatTerminalPanel.ts` / `chatTerminalHtml.ts` | Webview host and HTML shell |
| `terminalSessions.ts` / `ptySession.ts` | Session store and PTY lifecycle |
| `terminalProfiles.ts` / `launchTemplates.ts` / `terminalThemes.ts` | Profiles, templates, themes |
| `terminalHost.ts` | Opens tabs for `easier` processes started in this window |
| `agentInput.ts` | Encodes notes and paths for the prompt of any agent CLI, without the VS Code API |
| `freshEnv.ts` / `cwdTracker.ts` / `altMenuFocus.ts` | Windows env refresh, cwd, focus tweak |

Static terminal assets: `assets/media/` (xterm scripts), `assets/style/terminal.css`.

### code-explore

Runs `.exe` files, and `.sql` files through a command line client on this computer or in a Docker container, in a shared terminal. Compresses or extracts archives through the system `tar`. It contributes commands to the explorer, editor title, and editor context menus. It depends on no other package; the two entries that target Codex Agents only call its commands.

Main areas under `srcs/ext--easier-codex/code-explore/src/explore/`:

| Area | Responsibility |
| --- | --- |
| `exeRunner.ts` | Run commands for executables |
| `sqlRunner.ts` | Run commands for SQL files, saving before a run |
| `projectConfig.ts` | Finds, reads, and writes `.easier/config.json` and `.easier/local.json`, without the VS Code API |
| `commandApproval.ts` | Asks before a project runs a command, client, or options that the user has not seen yet |
| `sqlConnection.ts` | Asks for the database of a project, stores it in its config, and asks again when the check fails |
| `sqlSettings.ts` | Stored form of the database and `${env:NAME}` variables, without the VS Code API |
| `sqlDatabases.json` / `sqlDatabases.ts` | Table of the supported databases: clients, command lines, URL schemes, containers |
| `sqlDirect.ts` | Fills in the command that the user wrote in `directCmd`, without the VS Code API |
| `sqlUrl.ts` | Reads database URLs, without the VS Code API |
| `sqlCommand.ts` | Fills in the command lines of the table, without the VS Code API |
| `sqlProbe.ts` | Recognizes containers, servers, and database files before a run, without the VS Code API |
| `terminal.ts` | Terminal shared by both runners, and a separate one for commands with a password |
| `runCommand.ts` | Command line and quoting per shell |
| `archiver.ts` | Compress / extract commands, prompts, notifications |
| `archive.ts` | tar detection, compress and extract, without the VS Code API |
| `agentBridge.ts` | Hands files and folders to Codex Agents |
| `target.ts` | Resolves the file a command was invoked on |

### app--easier-codex

Native Rust program, next to the extension project and not part of it, for working without VS Code. It shares no code or running state with the extension, only its rules, and it reads the terminal profiles, launch templates, and `code-checkex.*` settings that the editor saved.

- `easier` shows a folder tree and a prompt. `open`, or any input that is not a command of `easier`, starts a chat: a hosted terminal together with the review of its folder, in the same process. `Enter` shows it on the first screen, `Ctrl+Enter` in a new tab. Startup commands wait until the review has its baseline.
- A hosted terminal is a Windows pseudo console. While it is shown, its output goes to the real terminal unchanged and input comes back unchanged, so scrollback, selection, colours, and keys work as without `easier`. A screen model (`vt100`) runs along. When the terminal comes back from the review, the rows that scrolled away meanwhile and the current screen are printed from it. Only the function keys in `config.json` are held back from the program.
- In an editor, `easier` asks the extension for its tabs. `terminalHost.ts` puts a request folder into the terminal environment as `EASIER_TERMINAL_HOST`, one for the terminal panel and one for Codex Agents, and accepts a request by renaming its file. `easier` takes back a request that nobody accepts and uses Windows Terminal.
- `config.json` in the same folder holds the user's settings for `easier`: the commands listed after `/`, and the keys that leave a hosted terminal. It is created with the defaults and never overwritten.
- A review holds a shared lock on a file in `%LOCALAPPDATA%/easier-codex/reviews` while it records edits, and on another one while it has a tab of its own. Other `easier` processes probe them, so a folder gets one review tab and a closed tab never counts as open.
- `easier` edits launch templates in memory and writes one template at a time into the extension's `launch-templates.json`. The extension watches that file and merges it with its own unsaved edits, so neither side overwrites the other.
- Every review process watches its folder on its own. Pending files are shared through one JSON file per path in `%LOCALAPPDATA%/easier-codex`, guarded by a lock file, so no background server is needed.
- A review registers the content it leaves on disk. Other processes then take that content as their baseline instead of reporting an edit.
- Undo history stays in the memory of one process, as in the extension.

See `srcs/app--easier-codex/AGENTS.md` for the modules.

### easier-codex

Thin activate/deactivate shell. `srcs/ext--easier-codex/assets/tools/assemble.mjs` compiles Check, Agents, and Explore, copies each `out/` into `easier-codex/out/check`, `out/agents`, and `out/explore`, then syncs the `assets/` link.

### assets

Single shared tree (not duplicated per package):

| Path | Contents |
| --- | --- |
| `icon.png` / `icon.svg` | Extension and activity-bar icons |
| `media/` | xterm browser bundles |
| `style/` | Shared CSS (terminal) |
| `view/` | Diff webview scripts |
| `tools/` | `syncAssets.mjs`, `assemble.mjs`, `package.mjs` |

Each of `code-checkex`, `codex-agents`, `code-explore`, and `easier-codex` must expose `./assets` as a directory junction (Windows) or symlink (POSIX) to `srcs/ext--easier-codex/assets/`. Runtime URIs are always `extensionUri/assets/...`.

## Activation flow

1. Host loads `easier-codex` (`onStartupFinished`).
2. Shell `require`s and activates the assembled `./explore/extension`, which is independent of the others.
3. Shell `require`s `./check/extension` and `./agents/extension`; Check activates and returns its API.
4. Agents activates with that API (pending list, accept/revert hooks, settings bridge) and keeps Check informed of every terminal's working directory (`watchDirectories`).

## Diff pipeline (Check)

1. Baseline scanner snapshots eligible text files per watched root: each workspace folder, plus each git repository outside the workspace that a Codex Agents terminal is currently in (`watcher/watchRoots.ts`).
2. `WorkspaceWatcher` observes saves and external writes; exclusions, gitignore, size limits, and burst detection filter noise.
3. On a qualifying edit, `DiffManager` keeps the before-image and opens the Monaco custom editor.
4. Webview posts hunk accept/reject; accept advances the in-memory baseline, reject writes original content back to disk.
5. Snapshots persist in workspace state so pending diffs survive reload.
6. Every accept and reject is pushed to `ReviewHistory`, an in-memory stack of the last 100 actions. Undo restores the before-image, and for a reject also the file content. Later edits elsewhere in the file are kept; when they overlap, undo stops with a warning instead of overwriting them.

## Commands between packages

Packages reach each other through internal commands, so each one still activates alone.

| Command | Caller | Effect |
| --- | --- | --- |
| `codex-agents.addReviewNote` | Check | Adds a note about a change block to the active prompt |
| `codex-agents.insertPaths` | Explore | Adds paths to the active prompt |
| `codex-agents.openTerminalAt` | Explore | Opens a profile or template in a folder |

Text is inserted as a bracketed paste, or as one line when the running program did not enable it, and is never submitted. See `encodeForPrompt` for the line break rules.

## Build and package

| Script | Action |
| --- | --- |
| `srcs/ext--easier-codex/assets/tools/syncAssets.mjs` | Link `assets/`, copy root `LICENSE` into each package |
| `srcs/ext--easier-codex/assets/tools/assemble.mjs` | Compile Check + Agents + Explore + shell, stage `out/` |
| `srcs/app--easier-codex/tools/buildCli.mjs` | Build the `easier` program into `build/debug/` and `build/release/easier-codex-<version>/`, register the release build with `--install` |
| `srcs/ext--easier-codex/assets/tools/package.mjs` | `vsce package` into `build/debug/` (with source maps) and `build/release/easier-codex-<version>/` |

`easier-codex` npm scripts: `compile` → assemble; `package` → compile then package. Both build tools accept `--debug` or `--release` for only one of the two. Cargo keeps its cache in `.cache/cargo/`.
