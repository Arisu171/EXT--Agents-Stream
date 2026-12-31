# Repository Guidelines

## Purpose

Easier Codex is one repository with two projects that are usually updated together:

- `srcs/ext--easier-codex/`: the VS Code / Cursor extension
  - `code-checkex/`: diff review (Monaco, watcher, snapshots)
  - `codex-agents/`: embedded terminal / chat (xterm, node-pty)
  - `code-explore/`: run executables and SQL files, compress and extract archives
  - `easier-codex/`: one shippable extension (`orias.easier-codex`)
  - `assets/`: shared icons, media, style, view scripts, and extension tools
- `srcs/app--easier-codex/`: native `easier` command for the terminal (Rust)
- `assets/`: files of the whole product, such as `ico/app.ico`, the icon of `easier-codex.exe`
- `public/`: end-user setup guide
- `build/debug/`, `build/release/easier-codex-<version>/`: output of both projects, for testing and for use (only the release `CHANGELOG.md` is committed)
- `.cache/`: compiler cache (not committed)

## Docs

- `README.md`: overview and quick start
- `ARCHITECTURE.md`: package boundaries and runtime flow
- `ROADMAP.md`: near-term plan
- `CHANGELOG.md`: code changes
- `build/release/CHANGELOG.md`: product changes for each release
- `public/docs/GUIDE.md`: symlink, compile, F5, package
- `LICENSE`: MIT, Copyright (c) 2026 orias \<alongworkez@gmail.com\>
- `NOTICE`: included code of other projects, trademarks

## Build

Link `assets/` first (see `public/docs/GUIDE.md`), then:

```bash
cd srcs/ext--easier-codex/easier-codex && npm install && npm run compile
```

Command line tool: `node srcs/app--easier-codex/tools/buildCli.mjs` writes `easier-codex.exe`; tests run with `cargo test` in `srcs/app--easier-codex`.

Package: `cd srcs/ext--easier-codex/easier-codex && npm run package` writes `easier-codex.vsix`.

Both write `build/debug/` and `build/release/easier-codex-<version>/`. For a new release, raise the version in `Cargo.toml` (then run `cargo check` to update `Cargo.lock`) and in `easier-codex/package.json` to the same number. It gets its own folder; building the same version again replaces its files. Pass `--debug` or `--release` for only one, with npm after `--`: `npm run package -- --debug`.

There are two changelogs, both written by hand and never by a script:

- `CHANGELOG.md`: the code. Add what changed in the sources, under its date, with every commit that changes them.
- `build/release/CHANGELOG.md`: the product. Describe what users of a release get.

After every release build, update the product log:

- New version: add a section at the top with its build date, source commit, and changes.
- Same version built again: edit only the section of that version, and leave the others as they are.

## Safety

- Do not edit generated `out/` by hand
- Do not commit secrets, `.env*`, or `.vsix`
- Keep MIT `LICENSE`, `NOTICE`, and copyright attribution.
- Edit shared assets under `srcs/ext--easier-codex/assets/`; package `assets/` entries are links only
- Comments: English only, no inline narration (see `.agents/rules/comment.mdc`), no em-dashes
