# CLAUDE.md

Monorepo **Easier Codex**: two projects side by side in `srcs/`, usually updated together. `srcs/ext--easier-codex/` holds the extension (three source packages in one shippable extension), `srcs/app--easier-codex/` the native command line tool.

Local use only; no public GitHub remote yet.

License: MIT. Copyright (c) 2026 orias \<alongworkez@gmail.com\>. See `LICENSE`.

## Packages

| Folder | Role | Docs |
| --- | --- | --- |
| `srcs/ext--easier-codex/code-checkex/` | Diff review | `srcs/ext--easier-codex/code-checkex/AGENTS.md`, root `ARCHITECTURE.md` |
| `srcs/ext--easier-codex/codex-agents/` | Terminal / chat | `srcs/ext--easier-codex/codex-agents` sources, root `ARCHITECTURE.md` |
| `srcs/ext--easier-codex/code-explore/` | Run executables and SQL files, archives | `srcs/ext--easier-codex/code-explore/AGENTS.md`, root `ARCHITECTURE.md` |
| `srcs/app--easier-codex/` | Terminal version (`easier`, Rust) | `srcs/app--easier-codex/AGENTS.md`, root `ARCHITECTURE.md` |
| `srcs/ext--easier-codex/easier-codex/` | Unified shell | `srcs/ext--easier-codex/easier-codex/package.json` |
| `srcs/ext--easier-codex/assets/` | Shared static files + tools | `srcs/ext--easier-codex/assets/tools/`, `public/docs/GUIDE.md` |

`build/debug/` (testing) and `build/release/easier-codex-<version>/` (use, one folder per version) hold the output of both projects, `.cache/` the compiler cache; only `build/release/CHANGELOG.md` is committed. Root holds workspace + project docs (`README.md`, `ARCHITECTURE.md`, `ROADMAP.md`, `public/docs/GUIDE.md`). Edit feature code in Check / Agents / Explore; edit shared static files in `srcs/ext--easier-codex/assets/`; F5 via `easier-codex`.

## Commands

```bash
node srcs/ext--easier-codex/assets/tools/syncAssets.mjs
(cd srcs/ext--easier-codex/easier-codex && npm install && npm run compile)
node srcs/app--easier-codex/tools/buildCli.mjs
(cd srcs/ext--easier-codex/easier-codex && npm run package)
```

Two changelogs, written by hand and never with a script (see `AGENTS.md`): root `CHANGELOG.md` for the code, updated with every commit that changes it, and `build/release/CHANGELOG.md` for the product, updated after every release build. If the same version was built again, edit only its section.

Open `ex.code-workspace` and launch **Run Easier Codex**.

Comment rules: English only, no inline comments inside function bodies, no em-dashes (`.agents/rules/comment.mdc`).
