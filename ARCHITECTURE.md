# Architecture

## Overview

Easier Codex is a local VS Code extension monorepo. Three source packages implement features; one shell package ships them together under a single `extensionDevelopmentPath` / `.vsix`.

```
easier-codex (activate)
  ├── out/check/*   ← assembled from code-checkex
  ├── out/agents/*  ← assembled from codex-agents
  └── out/explore/* ← assembled from code-explore

assets/ (repo root)
  └── junction/symlink as <pkg>/assets in each package
```

## Package boundaries

### code-checkex

Detects file edits from AI CLIs (workspace watcher + baseline), stores before-images, and opens a Monaco **custom** diff editor (`code-checkex.diffEditor`) for hunk-level accept / revert.

Main areas under `code-checkex/src/`:

| Area | Responsibility |
| --- | --- |
| `check/` | Diff state, snapshots, hunks, review undo, Monaco webview host, navigation |
| `watcher/` | Baseline scan, path rules, burst hold, git branch / reflog |
| `runner/` | Optional Claude programmatic runner (`startSession`) |
| `views/` | Pending-files webview |
| `cmds/` | Command registration |
| `utils/` | Coalesced refresh, notify helpers |

Webview assets for the diff UI live in `assets/view/` (`diff.monaco.js`, `diff.monaco.css`). Monaco itself is loaded from `node_modules/monaco-editor/min` at runtime.

### codex-agents

Embedded PTY terminal (xterm.js + node-pty) with multi-tab sessions, IDE profiles, and launch templates. When running inside Easier Codex, Check API is injected; when running alone, Agents may fall back to the `orias.code-checkex` extension id.

Main areas under `codex-agents/src/agents/`:

| Area | Responsibility |
| --- | --- |
| `chatTerminalPanel.ts` / `chatTerminalHtml.ts` | Webview host and HTML shell |
| `terminalSessions.ts` / `ptySession.ts` | Session store and PTY lifecycle |
| `terminalProfiles.ts` / `launchTemplates.ts` / `terminalThemes.ts` | Profiles, templates, themes |
| `agentInput.ts` | Encodes notes and paths for the prompt of any agent CLI, without the VS Code API |
| `freshEnv.ts` / `cwdTracker.ts` / `altMenuFocus.ts` | Windows env refresh, cwd, focus tweak |

Static terminal assets: `assets/media/` (xterm scripts), `assets/style/terminal.css`.

### code-explore

Runs `.exe` files in a shared terminal, and compresses or extracts archives through the system `tar`. It contributes commands to the explorer, editor title, and editor context menus. It depends on no other package; the two entries that target Codex Agents only call its commands.

Main areas under `code-explore/src/explore/`:

| Area | Responsibility |
| --- | --- |
| `exeRunner.ts` | Run commands and terminal reuse |
| `runCommand.ts` | Command line and quoting per shell |
| `archiver.ts` | Compress / extract commands, prompts, notifications |
| `archive.ts` | tar detection, compress and extract, without the VS Code API |
| `agentBridge.ts` | Hands files and folders to Codex Agents |
| `target.ts` | Resolves the file a command was invoked on |

### easier-codex

Thin activate/deactivate shell. `assets/tools/assemble.mjs` compiles Check, Agents, and Explore, copies each `out/` into `easier-codex/out/check`, `out/agents`, and `out/explore`, then syncs the `assets/` link.

### assets

Single shared tree (not duplicated per package):

| Path | Contents |
| --- | --- |
| `icon.png` / `icon.svg` | Extension and activity-bar icons |
| `media/` | xterm browser bundles |
| `style/` | Shared CSS (terminal) |
| `view/` | Diff webview scripts |
| `tools/` | `sync-assets.mjs`, `assemble.mjs`, `package.mjs` |

Each of `code-checkex`, `codex-agents`, `code-explore`, and `easier-codex` must expose `./assets` as a directory junction (Windows) or symlink (POSIX) to the repo-root `assets/` folder. Runtime URIs are always `extensionUri/assets/...`.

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
| `assets/tools/sync-assets.mjs` | Link `assets/`, copy root `LICENSE` into each package |
| `assets/tools/assemble.mjs` | Compile Check + Agents + Explore + shell, stage `out/` |
| `assets/tools/package.mjs` | `vsce package` into repo-root `build/*.vsix` |

`easier-codex` npm scripts: `compile` → assemble; `package` → compile then package.
