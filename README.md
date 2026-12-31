<p align="center">
  <img src="srcs/ext--easier-codex/assets/icon.png" width="128" alt="Easier Codex icon">
</p>

<h1 align="center" style="color: #2b78e4;">Easier Codex</h1>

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

<h2 style="color: #4CAF50;">Core Features</h2>

Easier Codex combines diff review, an embedded terminal, and explorer tools in one extension:

- **Code Checkex** detects edits made by AI tools, opens them in a clear Monaco diff view, and lets you accept or revert individual hunks or whole files.
- **Codex Agents** provides a multi-tab terminal with IDE-aware profiles and launch templates for AI CLI workflows.
- **Code Explore** runs `.exe` and `.sql` files and compresses or extracts archives from the explorer and editor menus.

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
- Run `.sql` files on PostgreSQL, MySQL, MariaDB, SQL Server, SQLite, or DuckDB, also inside Docker containers
- Compress files and folders to zip, 7z, tar.gz, tar.xz, tar.zst, or tar
- Extract zip, 7z, rar, and tar archives into a new folder
- Hold `Alt` in the menus for the variant that asks for options

<h2 style="color: #ff9800;">Directory Structure</h2>

```text
/EXT--Agents-Stream
|-- assets/                     # Files of the whole product, such as the icon of easier-codex.exe
|-- build/release/              # Release output, one folder per version; only CHANGELOG.md is committed
|-- public/docs/                # Run guide for developers
|-- srcs/
|   |-- app--easier-codex/      # The easier command (Rust)
|   |-- ext--easier-codex/      # The VS Code and Cursor extension
|   |   |-- assets/             # Shared icons, media, styles, view scripts, and build tools
|   |   |-- code-checkex/       # Diff review
|   |   |-- codex-agents/       # Embedded terminal
|   |   |-- code-explore/       # Executables, SQL files, and archives
|   |   |-- easier-codex/       # The one extension that ships the three
```

<h2 style="color: #e91e63;">Documentation Index</h2>

- [Run guide](public/docs/GUIDE.md): link the shared assets, compile, launch with F5, package, and build `easier`.
- [Architecture](ARCHITECTURE.md): package boundaries, the diff pipeline, and the build tools.
- [Roadmap](ROADMAP.md): near-term plan.
- [Code changelog](CHANGELOG.md): what changed in the sources.
- [Release changelog](build/release/CHANGELOG.md): what each release gives its users.

<h2>Installation</h2>

### Install a VSIX

1. Download `easier-codex.vsix`.
2. Open VS Code.
3. Run **Extensions: Install from VSIX...**.
4. Select the `.vsix` file.
5. Reload the window if prompted.

For local development, you can also launch the extension with VS Code's Extension Development Host.

<h2>Getting started</h2>

1. Open a workspace folder.
2. Start an AI CLI in the Codex Agents terminal.
3. Let the AI edit files in the workspace.
4. Open **Code Checkex** in the Activity Bar.
5. Review the pending files and accept or revert the changes.
6. To ask for a correction, use the note button in the diff. The note lands in the agent's prompt; press `Enter` there to send it.

<h2>Run SQL files</h2>

The first run in a project asks for its database and saves the answer. Later runs do not ask.

- **Docker:** choose the container. User, password, and database are read from it, and the client inside of it is used.
- **A database URL in an env file:** choose the variable, such as `DATABASE_URL`.
- **SQLite and DuckDB:** choose the file.
- **Other servers:** enter the address, then decide where the user name and the password come from: variables of an env file, typed in, or not needed. The client has to be installed.

The answer is kept in the folder `.easier` of the project:

| File | Content |
| --- | --- |
| `.easier/config.json` | Everything that can be shared. You can commit it |
| `.easier/local.json` | A user name and password that were typed in, as plain text. Its values replace those in `config.json` |
| `.easier/.gitignore` | Keeps `local.json` out of git. Created automatically |

All fields are written, and those that are not filled in are `null`, so you can complete them by hand. The editor describes each field:

```json
{
  "version": 1,
  "sql": {
    "directCmd": null,
    "type": "postgresql",
    "url": null,
    "container": null,
    "host": "localhost",
    "port": 5432,
    "database": "app",
    "user": "${env:DB_USER}",
    "password": "${env:DB_PASSWORD}",
    "envFile": "backend/.env",
    "clientPath": null,
    "arguments": null
  }
}
```

The closest `.easier` folder above the SQL file is used, and relative paths start at the folder that contains it. Both files are plain JSON without comments. **Open Project Config** opens the shared one.

A cloned project can bring its own `directCmd`, `clientPath`, or `arguments`. You are asked once before they are used, and again when they change.

`directCmd` runs your own command instead, without a question or a check. The other fields then only provide its values:

```json
"directCmd": "docker exec -i my-db psql -U {user} -d {database} < {file}"
```

- `{file}` is the SQL file. `{name}` is any field, also one you add yourself. Other names in braces, and `${name}`, are left to the terminal.
- Paths and values get their quotes automatically. In PowerShell, put double quotes around an argument that starts with a password and goes on after it, such as `"{user}:{password}@host"`.
- `{password}`, `{url}`, and values from an env file are passed as environment variables, so the terminal does not show them.
- A command with `<` is run by `cmd` when the terminal is PowerShell, which has no `<`. Use double quotes in it, not single ones.
- **Write my own command**, in the list of databases, writes all fields and opens the file.

Without `directCmd`:

- With a database URL, one line is enough: `"sql": { "url": "${env:DATABASE_URL}" }`. Common notations are understood: `postgresql://`, `mysql+pymysql://`, `jdbc:sqlserver://`, `file:./dev.db`, or pairs such as `Server=...;Database=...`, which also need `type`. Other values next to `url` replace parts of it.
- `type` is `postgresql`, `mysql`, `mariadb`, `sqlserver`, `sqlite`, or `duckdb`. With Docker, `container` takes the place of host, port, user, and password.
- Any other value can be written directly or as `${env:NAME}`. `envFile` is absolute or relative to the project, and only needed when the file is not `.env` in the project.
- Write a password itself only into `local.json`. It is plain text.
- The password is given to the client in a terminal of its own, *Code Explore SQL*, and is not shown in the command.
- SQL Server: `host` is the name used in SQL Server Management Studio, such as `localhost\SQLEXPRESS`. Without `user`, the Windows account is used.
- The database name is only asked for when a script does not pick one itself, with `USE` or `\c`.
- Before each run, the type of the container, server, or file is checked, except for SQL Server without a port. When it no longer fits, the script is not run and the database is asked for again. **Choose SQL Database** changes it at any time.

<h2>Work without VS Code</h2>

The `easier` command brings the review to any terminal. It is a separate native program; see [the guide](public/docs/GUIDE.md) to build and register it.

- `easier` lists the folders below the current one. Press `Tab` to switch between the folders and the prompt.
- Type any command, such as `claude`, and press `Enter` to run it in the selected folder with your default terminal, right where you are. `Ctrl+Enter` (or `Alt+Enter`) opens it in a new tab instead.
- Every terminal has its own pending files behind it: `F12` switches between the two, and the program keeps running meanwhile. `Shift+F12` goes back to the first screen, which lists the running terminals; `F12`, a click, or the number and `Enter` shows one again.
- New tabs open where you started `easier`: in the same Windows Terminal window, in the VS Code terminal panel, or in Codex Agents. The last two need this extension in that window; Windows Terminal is used when it does not answer.
- `new` or `open` opens the default terminal, `open cmd` another one, and `open -t Claude` a launch template. Matching entries appear while you type.
- `diff` shows only the pending files of the folder. With `Ctrl+Enter` they get a tab of their own, unless one is already open.
- When a program ends while files are pending, its review stays open.
- `edit`, `Ctrl+E`, or `Ctrl+I` lists the launch templates. `→` or a click opens one to change its name, shell, and commands in place; this also works in the list of `open`. `+ new template` adds one. Edits apply to the running `easier` at once, and `Ctrl+X` saves them for later sessions and for the extension.
- `easier new`, `easier open -t Claude`, `easier edit`, and `easier diff` open a new tab straight from a shell. `easier pending` always reviews in the terminal you are in.
- `exit` leaves `easier`. It asks once more while terminals run inside it, because they end with it.
- Every command also works with a slash, such as `/open`. `/` lists the commands, and a mistyped slash command shows an error instead of running in a terminal. `slashCommands` in `%LOCALAPPDATA%\easier-codex\config.json` sets which commands are listed and in which order; `switchKey` and `homeKey` replace `F12` and `Shift+F12` with other function keys.
- Terminals, templates, and `code-checkex.*` settings come from your VS Code settings.
- Reviews in `easier` and in the extension are separate: accepting a file in one does not accept it in the other.

| Key in the pending list | Action |
| --- | --- |
| `Enter`, `→`, or click | Open the file |
| `a`, `r` | Accept or reject the file or folder |
| `A`, `R` | Accept or reject everything |
| `u` | Undo the last review |
| `F12`, `Esc`, or `q` | Back to the terminal, or to the first screen |

| Key in the diff | Action |
| --- | --- |
| `Ctrl+Enter` or `F5` | Accept the change and go to the next one |
| `Shift+Enter` or `Shift+F5` | Accept the file and go to the next pending file |
| `Ctrl+Delete` or `F6`, `Shift+Delete` or `Shift+F6` | Reject the change, or the file |
| `F9`, `Shift+F9` | Undo the last reviewed change, or the whole file |
| `F7`, `Shift+F7` | Next or previous change |
| `Alt+L`, `Alt+H` | Next or previous pending file |
| `Ctrl+X` | Save |
| `Esc` or `Ctrl+O` | Back to the list |
| `Ctrl+G` | Show every key; editing works as in nano |

<h2>Commands</h2>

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
| `Code Explore: Run SQL File` | Save the `.sql` file and run it on the database of the project |
| `Code Explore: Run SQL File With Arguments` | Ask for extra options of the client first |
| `Code Explore: Choose SQL Database` | Change the database of the project |
| `Code Explore: Open Project Config` | Open `.easier/config.json`, and create it when there is none |
| `Code Explore: Compress to Zip` | Compress the selection next to it |
| `Code Explore: Compress As...` | Choose the format and destination |
| `Code Explore: Extract Archive` | Extract into a new folder next to the archive |
| `Code Explore: Extract Archive To...` | Choose the destination folder |

<h2>Keyboard shortcuts</h2>

| Shortcut | Action |
| --- | --- |
| `Ctrl+Shift+A` | Start Claude session |
| `Cmd+Shift+A` | Start Claude session on macOS |
| `Ctrl+Shift+Y` | Accept all hunks |
| `Ctrl+Shift+Z` | Revert all hunks |
| `Alt+H` | Open the previous edited file |
| `Alt+L` | Open the next edited file |

<h2>Settings</h2>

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

<h2>Build and test</h2>

Install the dependencies once, with `npm install` in each of `code-checkex`, `codex-agents`, `code-explore`, and `easier-codex` under `srcs/ext--easier-codex/`. The [run guide](public/docs/GUIDE.md) has the full steps.

```bash
(cd srcs/ext--easier-codex/easier-codex && npm run compile)
node srcs/app--easier-codex/tools/buildCli.mjs
(cd srcs/app--easier-codex && cargo test)
(cd srcs/ext--easier-codex/easier-codex && npm run package)
```

<h2>Privacy</h2>

Easier Codex operates locally in VS Code or Cursor. It does not provide a cloud backend or account system. AI CLI tools may have their own network access, authentication, data handling, and usage policies.

<h2>Troubleshooting</h2>

### Terminal does not start

Rebuild or reinstall `node-pty` for the Electron ABI used by your VS Code or Cursor build.

### Extension assets are missing

When running from source, synchronize the shared assets and rebuild the extension:

```bash
node srcs/ext--easier-codex/assets/tools/syncAssets.mjs
cd srcs/ext--easier-codex/easier-codex
npm run compile
```

### VSIX is not working

Remove older copies, package the extension again, and install the fresh VSIX.

```bash
cd srcs/ext--easier-codex/easier-codex
npm run package
```

<h2>License</h2>

MIT License. Copyright (c) 2026 orias \<alongworkez@gmail.com\>.

See [LICENSE](LICENSE). [NOTICE](NOTICE) names the included code of other projects.

<h2 style="color: #607d8b;">System Requirements</h2>

- VS Code 1.85 or newer, or a compatible editor such as Cursor
- Node.js and platform-specific native dependencies when building from source
- Rust 1.89 or newer to build the `easier` command
- To run `.sql` files: Docker, or the command line client of the database (`psql`, `mysql`, `mariadb`, `sqlcmd`, `sqlite3`, or `duckdb`)
- `bsdtar` for zip, 7z, and rar archives (included with Windows 10 and newer)
- `node-pty` must match the Electron ABI used by the host editor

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
