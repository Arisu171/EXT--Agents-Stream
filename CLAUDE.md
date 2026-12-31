# Easier Codex: agent guide

Easier Codex reviews the file edits of AI CLI tools and runs those tools, inside VS Code or Cursor and in a terminal. One repository holds two projects side by side in `srcs/`, which are usually updated together. MIT License, Copyright (c) 2026 orias \<alongworkez@gmail.com\>.

| Path | Content |
| --- | --- |
| `srcs/ext--easier-codex/code-checkex/` | Diff review (Monaco, watcher, snapshots). Guide: its `AGENTS.md`. |
| `srcs/ext--easier-codex/codex-agents/` | Embedded terminal and chat (xterm, node-pty). |
| `srcs/ext--easier-codex/code-explore/` | Run executables and SQL files, compress and extract archives. Guide: its `AGENTS.md`. |
| `srcs/ext--easier-codex/easier-codex/` | The one shippable extension (`orias.easier-codex`), which assembles the three above. |
| `srcs/ext--easier-codex/assets/` | Shared icons, media, styles, view scripts, and extension tools. |
| `srcs/app--easier-codex/` | Native `easier` command for the terminal (Rust). Guide: its `AGENTS.md`. |
| `assets/` | Files of the whole product, such as `ico/app.ico`, the icon of `easier-codex.exe`. |
| `public/docs/` | Run guide for developers. |
| `build/debug/`, `build/release/easier-codex-<version>/` | Output of both projects, for testing and for use. Only the release `CHANGELOG.md` is committed. |
| `.cache/` | Compiler cache, not committed. |

## Read before you touch

- Package boundaries and runtime flow: [ARCHITECTURE.md](ARCHITECTURE.md).
- Linking `assets/`, compiling, F5 and packaging: [GUIDE.md](public/docs/GUIDE.md).
- User-facing behaviour and settings: [README.md](README.md). Near-term plan: [ROADMAP.md](ROADMAP.md).
- Included code of other projects and trademarks: [NOTICE](NOTICE).

## Verify

Link the shared `assets/` first (`node srcs/ext--easier-codex/assets/tools/syncAssets.mjs`; `npm run compile` also does it), and run `npm install` once in each of the four packages.

```bash
(cd srcs/ext--easier-codex/easier-codex && npm run compile)
(cd srcs/ext--easier-codex/codex-agents && node scripts/checkKeyShortcuts.mjs && node scripts/checkTerminalUx.mjs && node scripts/probeUndoByte.mjs)
(cd srcs/app--easier-codex && cargo test)
```

The scripts of `codex-agents` read the compiled `out/`, so compile first. To try the extension, open `ex.code-workspace` and launch **Run Easier Codex**.

## Build and package

- `node srcs/app--easier-codex/tools/buildCli.mjs` writes `easier-codex.exe`.
- `cd srcs/ext--easier-codex/easier-codex && npm run package` writes `easier-codex.vsix`.

Both write `build/debug/` and `build/release/easier-codex-<version>/`. Pass `--debug` or `--release` for only one, with npm after `--`: `npm run package -- --debug`. For a new release, raise the version in `Cargo.toml` (then run `cargo check` to update `Cargo.lock`) and in `easier-codex/package.json` to the same number. It gets its own folder; building the same version again replaces its files.

There are two changelogs, both written by hand and never by a script:

- [CHANGELOG.md](CHANGELOG.md): the code. Add what changed in the sources, under the dated `Unreleased` section at the top, with every commit that changes them.
- `build/release/CHANGELOG.md`: the product. Describe what users of a release get.

After every release build, update the product log:

- New version: add a section at the top with its build date, source commit, and changes.
- Same version built again: edit only the section of that version, and leave the others as they are.

## Rules the tooling only partly enforces

- Edit feature code in `code-checkex`, `codex-agents`, and `code-explore`; `easier-codex` is only the shell. F5 goes through `easier-codex`.
- Edit shared static files under `srcs/ext--easier-codex/assets/`; the `assets/` folder of a package is a link only.
- The `README.md` in `easier-codex` is a hard link to the root one. Edit the root file in place, never delete and recreate it.
- Do not edit generated `out/` by hand.
- Do not commit secrets, `.env*`, or `.vsix`.
- Keep the MIT `LICENSE`, `NOTICE`, and copyright attribution.

## Writing and commits

- Code, comments, file names, documents and commit messages are in English. Reply to the user in the language they write in.
- Comments: English only, no inline comments inside function bodies, no em-dashes (see `.agents/rules/comment.mdc`).
- Folders are lower case or camelCase, files camelCase (PascalCase for C# and React components). Rust files that are camelCase are wired with `#[path = "..."] mod name;`.
- Commits follow `type(scope): subject`, imperative, lower case, at most 72 characters, one purpose each.
- Work lands on `main`.

`CLAUDE.md` is an exact copy of this file. Edit `AGENTS.md`, then run `cp AGENTS.md CLAUDE.md`.
