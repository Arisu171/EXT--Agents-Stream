# Repository Guidelines

## Purpose

Easier Codex is a local VS Code / Cursor extension monorepo:

- `code-checkex/`: diff review (Monaco, watcher, snapshots)
- `codex-agents/`: embedded terminal / chat (xterm, node-pty)
- `code-explore/`: run executables, compress and extract archives
- `easier-codex/`: one shippable extension (`orias.easier-codex`)
- `assets/`: shared icons, media, style, view scripts, and tools
- `public/`: end-user setup guide

## Docs

- `README.md`: overview and quick start
- `ARCHITECTURE.md`: package boundaries and runtime flow
- `ROADMAP.md`: near-term plan
- `public/GUIDE.md`: symlink, compile, F5, package
- `LICENSE`: MIT, Copyright (c) 2026 orias \<alongworkez@gmail.com\>

## Build

Link `assets/` first (see `public/GUIDE.md`), then:

```bash
cd easier-codex && npm install && npm run compile
```

Package: `cd easier-codex && npm run package` writes `build/*.vsix`.

## Safety

- Do not edit generated `out/` by hand
- Do not commit secrets, `.env*`, or `.vsix`
- Keep MIT `LICENSE` and copyright attribution
- Edit shared assets under repo-root `assets/`; package `assets/` entries are links only
- Comments: English only, no inline narration (see `.agents/rules/comment.mdc`), no em-dashes
