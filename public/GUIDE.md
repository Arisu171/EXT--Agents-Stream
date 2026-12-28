# Easier Codex: run guide

This guide is for developers cloning the monorepo. Follow the **assets link** step before any compile.

## Prerequisites

- Node.js 20+ (or the version you already use for VS Code extension work)
- npm
- VS Code or Cursor
- Windows: Developer Mode or an elevated shell helps if symlink creation fails (junctions usually work without elevation)

## 1. Link `assets/` into the four packages (required)

Every package loads icons and webview files from `./assets/...`. That folder must point at `ext--easier-codex/assets/`.

### Option A: use the sync script (recommended)

From the repository root:

```bash
node ext--easier-codex/assets/tools/sync-assets.mjs
```

Inside `ext--easier-codex/`, this creates `code-checkex/assets`, `codex-agents/assets`, `code-explore/assets`, and `easier-codex/assets` as junctions (Windows) or directory symlinks (POSIX), and copies the repo-root `LICENSE` into each package.
It also hardlinks the repo-root `README.md` into `ext--easier-codex/easier-codex/README.md` so VS Code can read the extension README from the VSIX.

### Option B: manual links

**Windows (PowerShell, in `ext--easier-codex/`):**

```powershell
New-Item -ItemType Junction -Path "code-checkex\assets" -Target (Resolve-Path "assets")
New-Item -ItemType Junction -Path "codex-agents\assets" -Target (Resolve-Path "assets")
New-Item -ItemType Junction -Path "code-explore\assets" -Target (Resolve-Path "assets")
New-Item -ItemType Junction -Path "easier-codex\assets" -Target (Resolve-Path "assets")
Copy-Item -Force "..\LICENSE" "code-checkex\LICENSE"
Copy-Item -Force "..\LICENSE" "codex-agents\LICENSE"
Copy-Item -Force "..\LICENSE" "code-explore\LICENSE"
Copy-Item -Force "..\LICENSE" "easier-codex\LICENSE"
```

**macOS / Linux (in `ext--easier-codex/`):**

```bash
ln -s ../assets code-checkex/assets
ln -s ../assets codex-agents/assets
ln -s ../assets code-explore/assets
ln -s ../assets easier-codex/assets
cp ../LICENSE code-checkex/LICENSE
cp ../LICENSE codex-agents/LICENSE
cp ../LICENSE code-explore/LICENSE
cp ../LICENSE easier-codex/LICENSE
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
cd ext--easier-codex/easier-codex
npm install
```

`npm run compile` builds every package, so also run `npm install` inside `code-checkex`, `codex-agents`, and `code-explore` in `ext--easier-codex/`.

## 3. Compile

```bash
cd ext--easier-codex/easier-codex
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
cd ext--easier-codex/easier-codex
npm run package
```

Artifact: `build/easier-codex-<version>.vsix` at the repo root.

Install from the VSIX in VS Code: **Extensions: Install from VSIX...**

Production dependencies (`diff`, `ignore`, `monaco-editor`, `node-pty`, xterm packages) are bundled into the `.vsix`. Native `node-pty` is built for the machine that ran `npm run package`; another OS/arch may need a local rebuild.

## 6. Build the `easier` command

Needs Rust 1.89 or newer, and Windows Terminal to open tabs.

```bash
node app--easier-codex/tools/build-cli.mjs --install
```

This writes `build/easier.exe`, copies it to `%LOCALAPPDATA%\Programs\easier-codex\bin`, and adds that folder to your PATH. Open a new terminal and run `easier`. Run `easier uninstall` to remove it.

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| Missing icon or blank diff/terminal chrome | `assets` link missing; re-run `node ext--easier-codex/assets/tools/sync-assets.mjs` |
| Terminal fails to spawn | Rebuild `node-pty` for the host Electron ABI |
| `Ctrl+I` moves the focus in `easier` instead of listing the templates | The terminal sends the same code for `Ctrl+I` and `Tab`; use `Ctrl+E` or `F2` |
| `easier` in VS Code opens its tabs in Windows Terminal | Install the extension in that window, then open a new terminal; older terminals do not know the window |
| `easier` is not recognized | Open a new terminal; terminals that were already open keep the old PATH |
| Ctrl+Enter or Shift+Enter does nothing special | The terminal does not send them; use `F5` and `Shift+F5` |
| `vsce` license warning | Root `LICENSE` must be copied into `ext--easier-codex/easier-codex/` (sync script does this) |
| Stale Check/Agents/Explore behavior after edit | Re-run `npm run compile` in `easier-codex`, then reload the Extension Development Host |

## Related docs

- [README.md](../README.md)
- [ARCHITECTURE.md](../ARCHITECTURE.md)
- [ROADMAP.md](../ROADMAP.md)
