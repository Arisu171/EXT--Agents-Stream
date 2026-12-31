# Code Explore

Explorer tools package for Easier Codex. Runs `.exe` and `.sql` files in a terminal, and compresses or extracts archives from the explorer, editor title, and editor context menus.

## Layout

- `src/extension.ts`: activation and wiring
- `src/explore/exeRunner.ts`: run commands for executables
- `src/explore/sqlRunner.ts`: run commands for SQL files
- `src/explore/projectConfig.ts`: finds, reads, and writes the project config in `.easier`, free of the VS Code API
- `src/explore/commandApproval.ts`: asks before a project runs its own command, client, or options
- `src/explore/sqlConnection.ts`: asks for the database of a project, stores it, and asks again when it no longer fits
- `src/explore/sqlSettings.ts`: stored form of the database and its env variables, free of the VS Code API
- `src/explore/sqlDatabases.json`: table of everything that differs between the supported databases; `sqlDatabases.ts` describes its fields
- `src/explore/sqlDirect.ts`: fills in the command that the user wrote in `directCmd`, free of the VS Code API
- `src/explore/sqlUrl.ts`: reads database URLs, free of the VS Code API
- `src/explore/sqlCommand.ts`: fills in the command lines of the table, on this computer and in containers, free of the VS Code API
- `src/explore/sqlProbe.ts`: recognizes containers, servers, and database files, free of the VS Code API
- `src/explore/terminal.ts`: the terminal shared by both runners, and the one for commands with a password
- `src/explore/runCommand.ts`: command line and quoting per shell, free of the VS Code API
- `src/explore/archiver.ts`: compress / extract commands, prompts, and notifications
- `src/explore/archive.ts`: tar detection and archive logic, free of the VS Code API
- `src/explore/agentBridge.ts`: hands files and folders to Codex Agents
- `src/explore/target.ts`: resolves the file a command was invoked on

## Build

From repo root, link assets first (`node srcs/ext--easier-codex/assets/tools/syncAssets.mjs` or see `public/docs/GUIDE.md`), then:

```bash
npm install
npm run compile
```

Primary workflow is the unified extension: open `ex.code-workspace` and run **Run Easier Codex**.

## Notes

- Commands and settings use the `code-explore.` prefix
- Commands, menus, and settings are declared in both this `package.json` and `easier-codex/package.json`: change them together
- The archive extensions in the `when` clauses must match `ARCHIVE_PATTERN` in `archive.ts`
- A new database is an entry in `sqlDatabases.json` and a `type` value in `assets/schemas/projectConfig.json`. Only a new network protocol needs code, in `identifyServer`
- Never put a SQL password on a command line. Users decide whether it is stored directly or as a variable, and it reaches the client through the environment. Typed ones are only written to `local.json`
- A new field of `sql` goes into `FIELDS` in `sqlSettings.ts`, which writes it as null, and into the schema. When it can start a program or is not quoted, it also goes into `getCommandFields`
- What belongs to a project goes into `.easier`, because programs without VS Code will read it too. Settings of the editor stay in the `code-explore.` settings
- `exeRunner.ts`, `terminal.ts`, and `target.ts` derive from exe-runner (MIT): keep the copyright lines in their headers
- Do not edit `out/` by hand
