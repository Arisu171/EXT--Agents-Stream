# Easier Codex: run guide

This guide is for developers cloning the monorepo. Follow the **assets link** step before any compile.

## Prerequisites

- Node.js 20+ (or the version you already use for VS Code extension work)
- npm
- VS Code or Cursor
- Windows: Developer Mode or an elevated shell helps if symlink creation fails (junctions usually work without elevation)

## 1. Link `assets/` into the four packages (required)

Every package loads icons and webview files from `./assets/...`. That folder must point at the repo-root `assets/` directory.

### Option A: use the sync script (recommended)

From the repository root:

```bash
node assets/tools/sync-assets.mjs
```

This creates `code-checkex/assets`, `codex-agents/assets`, `code-explore/assets`, and `easier-codex/assets` as junctions (Windows) or directory symlinks (POSIX), and copies `LICENSE` into each package.
It also hardlinks the repo-root `README.md` into `easier-codex/README.md` so VS Code can read the extension README from the VSIX.

### Option B: manual links

**Windows (PowerShell, repo root):**

```powershell
New-Item -ItemType Junction -Path "code-checkex\assets" -Target (Resolve-Path "assets")
New-Item -ItemType Junction -Path "codex-agents\assets" -Target (Resolve-Path "assets")
New-Item -ItemType Junction -Path "code-explore\assets" -Target (Resolve-Path "assets")
New-Item -ItemType Junction -Path "easier-codex\assets" -Target (Resolve-Path "assets")
Copy-Item -Force "LICENSE" "code-checkex\LICENSE"
Copy-Item -Force "LICENSE" "codex-agents\LICENSE"
Copy-Item -Force "LICENSE" "code-explore\LICENSE"
Copy-Item -Force "LICENSE" "easier-codex\LICENSE"
```

**macOS / Linux (repo root):**

```bash
ln -s ../assets code-checkex/assets
ln -s ../assets codex-agents/assets
ln -s ../assets code-explore/assets
ln -s ../assets easier-codex/assets
cp LICENSE code-checkex/LICENSE
cp LICENSE codex-agents/LICENSE
cp LICENSE code-explore/LICENSE
cp LICENSE easier-codex/LICENSE
```

Verify:

```bash
# Expect icon.png under each package assets path
ls code-checkex/assets/icon.png
ls codex-agents/assets/icon.png
ls code-explore/assets/icon.png
ls easier-codex/assets/icon.png
```

`npm run compile` / `precompile` also runs sync, but linking once up front avoids editor and vsce surprises.

## 2. Install dependencies

```bash
cd easier-codex
npm install
```

`npm run compile` builds every package, so also run `npm install` inside `code-checkex`, `codex-agents`, and `code-explore`.

## 3. Compile

```bash
cd easier-codex
npm run compile
```

This compiles Check, Agents, Explore, and the shell, stages `out/check`, `out/agents`, and `out/explore`, and re-runs asset sync.

## 4. Launch (F5)

1. Open `ex.code-workspace` in VS Code / Cursor.
2. Run launch configuration **Run Easier Codex**.
3. A new Extension Development Host window opens with the unified extension.

Optional: **Run Diff Extension (Check only)**, **Run Chat Extension (Agents only)**, or **Run Explore Extension (Explore only)** for isolated debugging.

## 5. Package a `.vsix`

```bash
cd easier-codex
npm run package
```

Artifact: `build/easier-codex-<version>.vsix` at the repo root.

Install from the VSIX in VS Code: **Extensions: Install from VSIX...**

Production dependencies (`diff`, `ignore`, `monaco-editor`, `node-pty`, xterm packages) are bundled into the `.vsix`. Native `node-pty` is built for the machine that ran `npm run package`; another OS/arch may need a local rebuild.

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| Missing icon or blank diff/terminal chrome | `assets` link missing; re-run `node assets/tools/sync-assets.mjs` |
| Terminal fails to spawn | Rebuild `node-pty` for the host Electron ABI |
| `vsce` license warning | Root `LICENSE` must be copied into `easier-codex/` (sync script does this) |
| Stale Check/Agents/Explore behavior after edit | Re-run `npm run compile` in `easier-codex`, then reload the Extension Development Host |

## Related docs

- [README.md](../README.md)
- [ARCHITECTURE.md](../ARCHITECTURE.md)
- [ROADMAP.md](../ROADMAP.md)
