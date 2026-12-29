import * as vscode from 'vscode';
import { readFile } from 'fs/promises';
import { resolve } from 'path';
import { approveCommand, registerCommandApproval } from './commandApproval';
import { ConfigError } from './projectConfig';
import { buildSqlCommand, getPasswordEnvironment, selectsDatabase } from './sqlCommand';
import {
  askDatabase,
  getProjectDirectory,
  openConfig,
  ProjectDatabase,
  readSettings,
  resolveDatabase,
  saveSettings,
  showConfigError,
} from './sqlConnection';
import { DATABASES } from './sqlDatabases';
import { prepareDirectCommand } from './sqlDirect';
import { needsUtf8CodePage } from './sqlProbe';
import { SqlSettings } from './sqlSettings';
import { MEMORY_DATABASE } from './sqlUrl';
import { getTargetUri } from './target';
import { runInTerminal } from './terminal';

/** Summary: Writes unsaved edits of the file to disk. Resolves to false when that fails. */
async function saveFile(fileUri: vscode.Uri): Promise<boolean> {
  const document = vscode.workspace.textDocuments.find(({ uri }) => uri.toString() === fileUri.toString());
  return !document?.isDirty || document.save();
}

/**
 * Summary: Returns the database to connect to, asking only when neither the settings nor the script name one.
 * Output: An empty string to connect without a database, or undefined when the user cancels.
 * Notice: A script that picks its database may also create it, so the stored one is not used for it on a server.
 */
async function getDatabase(
  fileUri: vscode.Uri,
  { settings, connection }: ProjectDatabase,
  sql: string,
): Promise<string | undefined> {
  const { type, database } = connection;

  if (DATABASES[type].kind === 'file') {
    return !database || database === MEMORY_DATABASE ? MEMORY_DATABASE : resolve(getProjectDirectory(fileUri), database);
  }

  if (selectsDatabase(type, sql)) {
    return DATABASES[type].databaseWhenSelected ?? '';
  }

  if (database !== undefined) {
    return database;
  }

  const answer = (await askDatabase(type))?.trim();

  if (answer !== undefined) {
    await saveSettings(fileUri, { ...settings, database: answer });
  }

  return answer;
}

/** Summary: Runs the command that the user wrote, without asking for a database or checking it. */
async function runDirect(
  extensionUri: vscode.Uri,
  fileUri: vscode.Uri,
  settings: SqlSettings & { directCmd: string },
  withArgs: boolean,
): Promise<void> {
  const directory = getProjectDirectory(fileUri);

  if (!await approveCommand(directory, settings)) {
    return;
  }

  const args = withArgs ? await vscode.window.showInputBox({
    prompt: 'Extra options for "directCmd", for this run only',
    placeHolder: '--option value',
    value: settings.directCmd.includes('{arguments}') ? settings.arguments ?? '' : '',
  }) : undefined;

  if (withArgs && args === undefined) {
    return;
  }

  const { environment, build } = await prepareDirectCommand(
    settings, directory, fileUri.fsPath, process.platform === 'win32', args?.trim(),
  );
  runInTerminal(extensionUri, fileUri, build, environment);
}

/** Summary: Runs the target on the database of its project, asking for extra arguments when `withArgs` is set. */
async function runSql(extensionUri: vscode.Uri, fileUri: vscode.Uri, withArgs = false): Promise<void> {
  if (!await saveFile(fileUri)) {
    void vscode.window.showErrorMessage('The SQL file was not run, because it could not be saved.');
    return;
  }

  const settings = await readSettings(fileUri);

  if (settings?.directCmd) {
    await runDirect(extensionUri, fileUri, { ...settings, directCmd: settings.directCmd }, withArgs);
    return;
  }

  const project = await resolveDatabase(fileUri);

  if (!project) {
    return;
  }

  const { connection } = project;
  const { client, kind, argumentsExample } = DATABASES[connection.type];

  if (withArgs) {
    const args = await vscode.window.showInputBox({
      prompt: `Extra options for ${client}, for this run only. The database itself is already set`,
      placeHolder: argumentsExample ?? '--option value',
      value: connection.arguments,
    });

    if (args === undefined) {
      return;
    }

    connection.arguments = args.trim();
  }

  const sql = kind === 'file' ? '' : await readFile(fileUri.fsPath, 'utf8');
  const database = await getDatabase(fileUri, project, sql);

  if (database === undefined) {
    return;
  }

  const needsCodePage = connection.type === 'sqlserver' && !connection.container && await needsUtf8CodePage(connection.executable, sql);

  runInTerminal(extensionUri, fileUri, (shell) => buildSqlCommand({
    connection, shell, filePath: fileUri.fsPath, isWindows: process.platform === 'win32', database, needsCodePage,
  }), getPasswordEnvironment(connection));
}

async function chooseDatabase(fileUri: vscode.Uri): Promise<void> {
  const project = await resolveDatabase(fileUri, true);

  if (project) {
    const { type, container, host, database } = project.connection;
    const name = `${DATABASES[type].label}: ${container ?? host ?? database}`;
    void vscode.window.showInformationMessage(project.settings.directCmd
      ? `Saved ${name}. SQL files still run with "directCmd", until it is null.`
      : `SQL files of this project now run on ${name}.`);
  }
}

/** Summary: Runs a command on its target, and shows what went wrong. */
async function runCommand(run: (fileUri: vscode.Uri) => Promise<void>, uri?: vscode.Uri): Promise<void> {
  const fileUri = getTargetUri(uri);

  if (!fileUri) {
    return;
  }

  try {
    await run(fileUri);
  } catch (error) {
    if (error instanceof ConfigError) {
      await showConfigError(fileUri, error);
    } else {
      void vscode.window.showErrorMessage(`The SQL file was not run: ${error instanceof Error ? error.message : String(error)}`);
    }
  }
}

/** Notice: The config is opened even when it cannot be read, because that is when it has to be corrected. */
async function openProjectConfig(): Promise<void> {
  const activeUri = vscode.window.activeTextEditor?.document.uri;

  try {
    await openConfig(activeUri?.scheme === 'file' ? activeUri : undefined);
  } catch (error) {
    if (!(error instanceof ConfigError && error.file)) {
      throw error;
    }
    await vscode.window.showTextDocument(vscode.Uri.file(error.file));
    void vscode.window.showWarningMessage(error.message);
  }
}

export function registerSqlRunner(context: vscode.ExtensionContext): void {
  const { extensionUri } = context;
  const register = (command: string, run: (fileUri: vscode.Uri) => Promise<void>) =>
    vscode.commands.registerCommand(command, (uri?: vscode.Uri) => runCommand(run, uri));

  registerCommandApproval(context);
  context.subscriptions.push(
    register('code-explore.runSql', (fileUri) => runSql(extensionUri, fileUri)),
    register('code-explore.runSqlWithArgs', (fileUri) => runSql(extensionUri, fileUri, true)),
    register('code-explore.chooseSqlDatabase', chooseDatabase),
    vscode.commands.registerCommand('code-explore.openConfig', openProjectConfig),
  );
}
