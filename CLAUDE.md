# CLAUDE.md

Monorepo **Easier Codex**: three source packages, one shippable extension.

Local use only; no public GitHub remote yet.

License: MIT. Copyright (c) 2026 orias \<alongworkez@gmail.com\>. See `LICENSE`.

## Packages

| Folder | Role | Docs |
| --- | --- | --- |
| `code-checkex/` | Diff review | `code-checkex/AGENTS.md`, root `ARCHITECTURE.md` |
| `codex-agents/` | Terminal / chat | `codex-agents` sources, root `ARCHITECTURE.md` |
| `code-explore/` | Run executables, archives | `code-explore/AGENTS.md`, root `ARCHITECTURE.md` |
| `easier-codex/` | Unified shell | `easier-codex/package.json` |
| `assets/` | Shared static files + tools | `assets/tools/`, `public/GUIDE.md` |

Root holds workspace + project docs (`README.md`, `ARCHITECTURE.md`, `ROADMAP.md`, `public/GUIDE.md`). Edit feature code in Check / Agents / Explore; edit shared static files in `assets/`; F5 via `easier-codex`.

## Commands

```bash
node assets/tools/sync-assets.mjs
cd easier-codex && npm install && npm run compile
```

Open `ex.code-workspace` and launch **Run Easier Codex**.

Comment rules: English only, no inline comments inside function bodies, no em-dashes (`.agents/rules/comment.mdc`).
