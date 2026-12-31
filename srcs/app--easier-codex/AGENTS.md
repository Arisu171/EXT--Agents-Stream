# Easier Codex CLI: agent guide

Native terminal companion of Easier Codex, written in Rust. The `easier` command picks a folder, runs a shell or launch template in it, and reviews agent edits without VS Code. One key switches between the terminal and its pending files.

## Layout

- `build.rs`: puts `assets/ico/app.ico` from the repo root and the version details into the Windows program
- `src/main.rs`: command line and tab entry points
- `src/ui/folders.rs`: folder tree and command prompt
- `src/ui/templates.rs`: name, shell, and command fields of an open launch template
- `src/ui/chat.rs`: a hosted terminal with its review, and the keys between them
- `src/ui/pending.rs`: pending list, and every accept, reject, undo, and navigation step
- `src/ui/editor.rs`: diff editor with nano keys
- `src/command.rs`: commands, completion, and the optional slash; other input runs in the default terminal
- `src/profiles.rs`, `src/settings.rs`: terminals, templates, and settings in the editor's user folder; only templates are written, one at a time
- `src/config.rs`: the user's `config.json`
- `src/presence.rs`: tells which folders have an open review
- `src/editorHost.rs`: asks the extension for tabs, answered by `srcs/ext--easier-codex/codex-agents/src/agents/terminalHost.ts`
- `src/launch.rs`: tabs and shell startup commands
- `src/terminal/`: hosted terminals: pseudo console (`pty.rs`), raw input and output (`console.rs`), reserved keys (`input.rs`), and the screen model for coming back (`screen.rs`)
- `src/install.rs`: registers `easier` on the user's PATH
- `src/watch.rs`, `src/rules.rs`: baseline, file watching, git operations, and exclusions
- `src/store.rs`: pending files shared by all running processes
- `src/review.rs`, `src/diff.rs`: accept, reject, undo, and change blocks
- `src/buffer.rs`, `src/highlight.rs`: text editing and syntax colours

## Build

```bash
node srcs/app--easier-codex/tools/buildCli.mjs            # writes build/debug/ and build/release/
node srcs/app--easier-codex/tools/buildCli.mjs --debug    # only the debug build, for testing
node srcs/app--easier-codex/tools/buildCli.mjs --install  # also registers the release build
cd srcs/app--easier-codex && cargo test                  # unit tests
```

## Notes

- Behaviour follows the extension. When `diffManager.ts`, `hunkCalculator.ts`, `reviewHistory.ts`, or the watcher changes there, check the matching module here
- The lists in `rules.rs` must equal `fileTypeRules.ts` and `pathExclusions.ts`; a unit test compares them
- State lives in `%LOCALAPPDATA%/easier-codex`. Set `EASIER_HOME` to another folder when testing, and `EASIER_WINDOW` to open tabs in another window
- Change files only through `Review`: it registers the content first, so no running watcher reports it as an agent edit
- Only valid UTF-8 text is tracked, because other text could not be written back unchanged
- While a hosted terminal is shown, never print anything else: it would shift the program's screen
- Do not edit `target/` by hand
