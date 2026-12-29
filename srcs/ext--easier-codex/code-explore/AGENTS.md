# Code Explore

Explorer tools package for Easier Codex. Runs `.exe` files in a terminal, and compresses or extracts archives from the explorer, editor title, and editor context menus.

## Layout

- `src/extension.ts`: activation and wiring
- `src/explore/exeRunner.ts`: run commands and their shared terminal
- `src/explore/runCommand.ts`: command line and quoting per shell, free of the VS Code API
- `src/explore/archiver.ts`: compress / extract commands, prompts, and notifications
- `src/explore/archive.ts`: tar detection and archive logic, free of the VS Code API
- `src/explore/agentBridge.ts`: hands files and folders to Codex Agents
- `src/explore/target.ts`: resolves the file a command was invoked on

## Build

From repo root, link assets first (`node srcs/ext--easier-codex/assets/tools/sync-assets.mjs` or see `public/GUIDE.md`), then:

```bash
npm install
npm run compile
```

Primary workflow is the unified extension: open `ex.code-workspace` and run **Run Easier Codex**.

## Notes

- Commands and settings use the `code-explore.` prefix
- Commands, menus, and settings are declared in both this `package.json` and `easier-codex/package.json`: change them together
- The archive extensions in the `when` clauses must match `ARCHIVE_PATTERN` in `archive.ts`
- `exeRunner.ts` and `target.ts` derive from exe-runner (MIT): keep the copyright lines in their headers
- Do not edit `out/` by hand
