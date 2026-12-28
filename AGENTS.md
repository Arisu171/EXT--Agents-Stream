# Repository Guidelines

## Purpose

Easier Codex is one repository with two projects that are usually updated together:

- `ext--easier-codex/`: the VS Code / Cursor extension
  - `code-checkex/`: diff review (Monaco, watcher, snapshots)
  - `codex-agents/`: embedded terminal / chat (xterm, node-pty)
  - `code-explore/`: run executables, compress and extract archives
  - `easier-codex/`: one shippable extension (`orias.easier-codex`)
  - `assets/`: shared icons, media, style, view scripts, and extension tools
- `app--easier-codex/`: native `easier` command for the terminal (Rust)
- `public/`: end-user setup guide
- `build/`: packaged output of both projects (not committed)

## Docs

- `README.md`: overview and quick start
- `ARCHITECTURE.md`: package boundaries and runtime flow
- `ROADMAP.md`: near-term plan
- `public/GUIDE.md`: symlink, compile, F5, package
- `LICENSE`: MIT, Copyright (c) 2026 orias \<alongworkez@gmail.com\>
- `NOTICE`: included code of other projects, trademarks

## Build

Link `assets/` first (see `public/GUIDE.md`), then:

```bash
cd ext--easier-codex/easier-codex && npm install && npm run compile
```

Command line tool: `node app--easier-codex/tools/build-cli.mjs` writes `build/easier.exe`; tests run with `cargo test` in `app--easier-codex`.

Package: `cd ext--easier-codex/easier-codex && npm run package` writes `build/*.vsix`.

## Safety

- Do not edit generated `out/` by hand
- Do not commit secrets, `.env*`, or `.vsix`
- Keep MIT `LICENSE`, `NOTICE`, and copyright attribution.
- Edit shared assets under `ext--easier-codex/assets/`; package `assets/` entries are links only
- Comments: English only, no inline narration (see `.agents/rules/comment.mdc`), no em-dashes
