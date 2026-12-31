# Code Checkex: agent guide

Diff-review package for Easier Codex. Detects file edits of AI CLI tools inside VS Code or Cursor and opens a Monaco custom diff editor to accept or revert them by hunk.

## Layout

- `src/extension.ts`: activation and wiring
- `src/check/`: diff state, snapshots, hunks, review undo, Monaco host, navigation
- `src/watcher/`: baseline, path rules, burst hold, git branch / reflog
- `src/runner/`: optional Claude programmatic session
- `src/views/`: pending-files webview
- `src/cmds/`: commands
- `src/utils/`: coalesce, notify
- `../assets/view/`: `diffMonaco.js` / `diffMonaco.css` (via package `assets/` link)

## Architecture (short)

- `WorkspaceWatcher` and the baseline store detect external writes
- `DiffManager` owns before-images, panels, and accept / revert
- `DiffEditorProvider` hosts the Monaco DiffEditor in a webview (`assets/view/`)
- `GitBranchWatcher` clears or holds burst writes on branch / reflog events
- Optional `ClaudeRunner` for the built-in `startSession` (Claude only)

End of line: normalize to LF for hunk math, and restore the document's line ending on write-back. The whole monorepo is described in the root `ARCHITECTURE.md`.

## Build

Link the shared `assets/` first, from the repo root with `node srcs/ext--easier-codex/assets/tools/syncAssets.mjs` (or see `public/docs/GUIDE.md`). Then, in this folder:

```bash
npm install
npm run compile
npm run watch
```

The primary workflow is the unified extension: open `ex.code-workspace` and run **Run Easier Codex**.

## Notes

- Custom editor id: `code-checkex.diffEditor` (not the VS Code native diff)
- Snapshots persist in workspace state under `code-checkex.snapshots`
- Accept advances the in-memory baseline; revert writes the original content to disk
- Undo history (`reviewHistory.ts`) is in memory only: record a step for every new way to accept or reject
- Do not edit `out/` by hand

`CLAUDE.md` is an exact copy of this file. Edit `AGENTS.md`, then run `cp AGENTS.md CLAUDE.md`.
