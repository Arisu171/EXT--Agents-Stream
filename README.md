<p align="center">
  <img src="assets/icon.png" width="128" alt="Easier Codex icon">
</p>

<h1 align="center">Easier Codex</h1>

<p align="center">
  Review AI-generated file edits with confidence and run AI CLI tools inside VS Code or Cursor.
</p>

<p align="center">
  <a href="LICENSE">
    <img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="MIT License">
  </a>
  <a href="https://github.com/Arisu171/EXT--Agents-Stream/releases">
    <img src="https://img.shields.io/badge/status-local%20extension-orange.svg" alt="Local extension">
  </a>
  <a href="https://github.com/Arisu171/EXT--Agents-Stream/issues">
    <img src="https://img.shields.io/badge/support-issues-lightgrey.svg" alt="Report an issue">
  </a>
</p>

Easier Codex combines diff review, an embedded terminal, and explorer tools in one extension:

- **Code Checkex** detects edits made by AI tools, opens them in a clear Monaco diff view, and lets you accept or revert individual hunks or whole files.
- **Codex Agents** provides a multi-tab terminal with IDE-aware profiles and launch templates for AI CLI workflows.
- **Code Explore** runs `.exe` files and compresses or extracts archives from the explorer and editor menus.

## Features

### Review AI edits

- Detect changes in tracked workspace files
- Keep before-images for each edit session
- Compare original and modified content in a dedicated diff editor
- Accept or revert changes by hunk, by file, or by folder, from the diff or straight from the pending list
- Undo reviews by hunk or by file (kept in memory until the window closes)
- Send a note about a change block to the agent running in the terminal
- Navigate pending files from the Code Checkex activity-bar view
- Resume pending edits after VS Code reload
- Exclude files or folders using `.gitignore`-style patterns

### Work in an embedded terminal

- Open multiple terminal tabs
- Run AI CLIs without leaving VS Code
- Use IDE-aware terminal profiles
- Keep terminal sessions organized with launch templates
- Send files from the explorer to the agent's prompt, or open a terminal in any folder
- Prevent Alt+Tab from moving focus away from the terminal

### Run files and handle archives

- Run `.exe` files in a terminal, with or without arguments
- Compress files and folders to zip, 7z, tar.gz, tar.xz, tar.zst, or tar
- Extract zip, 7z, rar, and tar archives into a new folder
- Hold `Alt` in the menus for the variant that asks for options

## Requirements

- VS Code 1.85 or newer, or a compatible editor such as Cursor
- Node.js and platform-specific native dependencies when building from source
- `bsdtar` for zip, 7z, and rar archives (included with Windows 10 and newer)
- `node-pty` must match the Electron ABI used by the host editor

## Installation

### Install a VSIX

1. Download `easier-codex-<version>.vsix`.
2. Open VS Code.
3. Run **Extensions: Install from VSIX...**.
4. Select the `.vsix` file.
5. Reload the window if prompted.

For local development, you can also launch the extension with VS Code's Extension Development Host.

## Getting started

1. Open a workspace folder.
2. Start an AI CLI in the Codex Agents terminal.
3. Let the AI edit files in the workspace.
4. Open **Code Checkex** in the Activity Bar.
5. Review the pending files and accept or revert the changes.
6. To ask for a correction, use the note button in the diff. The note lands in the agent's prompt; press `Enter` there to send it.

## Commands

| Command | Description |
| --- | --- |
| `Code Checkex: Start Claude Session` | Start a Claude session |
| `Code Checkex: Accept All Changes` | Accept all hunks across the pending files |
| `Code Checkex: Accept All Changes (All Files)` | Accept every pending file |
| `Code Checkex: Revert All Changes` | Revert all pending hunks |
| `Code Checkex: Undo Last Review` | Undo the last accepted or reverted file, or the last bulk action |
| `Code Checkex: Open Pending File` | Open a pending file |
| `Code Checkex: Accept File` | Accept all changes in a file |
| `Code Checkex: Get Pending Summaries` | Refresh pending file summaries |
| `Code Checkex: Next Edited File` | Navigate to the next edited file |
| `Code Checkex: Previous Edited File` | Navigate to the previous edited file |
| `Codex Agents: Focus Terminal` | Focus the embedded terminal |
| `Code Explore: Send to Codex Agents` | Add the selected paths to the terminal prompt |
| `Code Explore: Open in Codex Agents` | Open a terminal or launch template in the folder |
| `Code Explore: Run Executable` | Run the selected `.exe` file |
| `Code Explore: Run Executable With Arguments` | Ask for arguments, then run the file |
| `Code Explore: Compress to Zip` | Compress the selection next to it |
| `Code Explore: Compress As...` | Choose the format and destination |
| `Code Explore: Extract Archive` | Extract into a new folder next to the archive |
| `Code Explore: Extract Archive To...` | Choose the destination folder |

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+Shift+A` | Start Claude session |
| `Cmd+Shift+A` | Start Claude session on macOS |
| `Ctrl+Shift+Y` | Accept all hunks |
| `Ctrl+Shift+Z` | Revert all hunks |
| `Alt+H` | Open the previous edited file |
| `Alt+L` | Open the next edited file |

## Settings

### Code Checkex

- `code-checkex.supportedFileDetectionMode`
- `code-checkex.includedPaths`
- `code-checkex.excludedPaths`
- `code-checkex.respectGitignore`
- `code-checkex.maxFileLines`
- `code-checkex.baselineScanConcurrency`
- `code-checkex.burstDetectionEnabled`
- `code-checkex.burstDetectionWindowMs`
- `code-checkex.burstDetectionThreshold`
- `code-checkex.burstDetectionHoldMs`

Deprecated extension settings for file detection remain available for backward compatibility. New configurations should use `code-checkex.includedPaths` and `code-checkex.excludedPaths`.

### Codex Agents

- `codex-agents.preventAltMenuFocus`

### Code Explore

- `code-explore.runInFileDirectory`
- `code-explore.clearTerminal`
- `code-explore.compatibilityLayer`
- `code-explore.tarPath`

## Privacy

Easier Codex operates locally in VS Code or Cursor. It does not provide a cloud backend or account system. AI CLI tools may have their own network access, authentication, data handling, and usage policies.

## Troubleshooting

### Terminal does not start

Rebuild or reinstall `node-pty` for the Electron ABI used by your VS Code or Cursor build.

### Extension assets are missing

When running from source, synchronize the shared assets and rebuild the extension:

```bash
node assets/tools/sync-assets.mjs
cd easier-codex
npm run compile
```

### VSIX is not working

Remove older copies, package the extension again, and install the fresh VSIX.

```bash
cd easier-codex
npm run package
```

## License

MIT License. Copyright (c) 2026 orias \<alongworkez@gmail.com\>.

See [LICENSE](LICENSE).

---

<p align="center">
  <strong>Easier Codex</strong><br>
  AI-assisted diff review, terminal, and explorer workflows for VS Code and Cursor
</p>

<p align="center">
  <a href="https://github.com/Arisu171/EXT--Agents-Stream">Repository</a>
  ·
  <a href="https://github.com/Arisu171/EXT--Agents-Stream/issues">Report an issue</a>
  ·
  <a href="LICENSE">MIT License</a>
</p>
