# CLAUDE.md

Monorepo **Easier Codex**: two projects side by side, usually updated together. `ext--easier-codex/` holds the extension (three source packages in one shippable extension), `app--easier-codex/` the native command line tool.

Local use only; no public GitHub remote yet.

License: MIT. Copyright (c) 2026 orias \<alongworkez@gmail.com\>. See `LICENSE`.

## Packages

| Folder | Role | Docs |
| --- | --- | --- |
| `ext--easier-codex/code-checkex/` | Diff review | `ext--easier-codex/code-checkex/AGENTS.md`, root `ARCHITECTURE.md` |
| `ext--easier-codex/codex-agents/` | Terminal / chat | `ext--easier-codex/codex-agents` sources, root `ARCHITECTURE.md` |
| `ext--easier-codex/code-explore/` | Run executables, archives | `ext--easier-codex/code-explore/AGENTS.md`, root `ARCHITECTURE.md` |
| `app--easier-codex/` | Terminal version (`easier`, Rust) | `app--easier-codex/AGENTS.md`, root `ARCHITECTURE.md` |
| `ext--easier-codex/easier-codex/` | Unified shell | `ext--easier-codex/easier-codex/package.json` |
| `ext--easier-codex/assets/` | Shared static files + tools | `ext--easier-codex/assets/tools/`, `public/GUIDE.md` |

Root holds workspace + project docs (`README.md`, `ARCHITECTURE.md`, `ROADMAP.md`, `public/GUIDE.md`). Edit feature code in Check / Agents / Explore; edit shared static files in `ext--easier-codex/assets/`; F5 via `easier-codex`.

## Commands

```bash
node ext--easier-codex/assets/tools/sync-assets.mjs
(cd ext--easier-codex/easier-codex && npm install && npm run compile)
node app--easier-codex/tools/build-cli.mjs
```

Open `ex.code-workspace` and launch **Run Easier Codex**.

Comment rules: English only, no inline comments inside function bodies, no em-dashes (`.agents/rules/comment.mdc`).
