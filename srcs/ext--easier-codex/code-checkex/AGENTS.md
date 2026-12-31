# Code Checkex

Diff-review package for Easier Codex. Detects AI CLI file edits and opens a Monaco custom diff editor for hunk accept / revert.

## Layout

- `src/extension.ts`: activation and wiring
- `src/check/`: diff state, snapshots, hunks, review undo, Monaco host, navigation
- `src/watcher/`: baseline, path rules, burst hold, git branch / reflog
- `src/runner/`: optional Claude programmatic session
- `src/views/`: pending-files webview
- `src/cmds/`: commands
- `src/utils/`: coalesce, notify
- `../assets/view/`: `diffMonaco.js` / `diffMonaco.css` (via package `assets/` link)

## Build

From repo root, link assets first (`node srcs/ext--easier-codex/assets/tools/syncAssets.mjs` or see `public/docs/GUIDE.md`), then:

```bash
npm install
npm run compile
```

Primary workflow is the unified extension: open `ex.code-workspace` and run **Run Easier Codex**.

## Notes

- Custom editor id: `code-checkex.diffEditor` (not the VS Code native diff)
- Snapshots persist in workspace state under `code-checkex.snapshots`
- Accept advances the in-memory baseline; revert writes original content to disk
- Undo history (`reviewHistory.ts`) is in memory only: record a step for every new way to accept or reject
- Do not edit `out/` by hand
- Deep design: root `ARCHITECTURE.md`
