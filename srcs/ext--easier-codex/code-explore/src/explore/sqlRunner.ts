import * as vscode from 'vscode';
import { readFile } from 'fs/promises';
import { resolve } from 'path';
import { buildSqlCommand, getPasswordEnvironment, selectsDatabase } from './sqlCommand';
import {
  askDatabase,
  getProjectDirectory,
  ProjectDatabase,
  readSettings,
  resolveDatabase,
  saveSettings,
  showSettingsError,
} from './sqlConnection';
import { DATABASES } from './sqlDatabases';
import { prepareDirectCommand } from './sqlDirect';
import { needsUtf8CodePage } from './sqlProbe';
import { SettingsError, SqlSettings } from './sqlSettings';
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
  const args = withArgs ? await vscode.window.showInputBox({
    prompt: 'Extra options for "directCmd", for this run only',
    placeHolder: '--option value',
    value: settings.directCmd.includes('{arguments}') ? settings.arguments ?? '' : '',
  }) : undefined;

  if (withArgs && args === undefined) {
    return;
  }

  try {
    const { environment, build } = await prepareDirectCommand(
      settings, getProjectDirectory(fileUri), fileUri.fsPath, process.platform === 'win32', args?.trim(),
    );
    runInTerminal(extensionUri, fileUri, build, environment);
  } catch (error) {
    if (!(error instanceof SettingsError)) {
      throw error;
    }
    await showSettingsError(fileUri, error.message);
  }
}

/** Summary: Runs the target on the database of its project, asking for extra arguments when `withArgs` is set. */
async function runSql(extensionUri: vscode.Uri, uri?: vscode.Uri, withArgs = false): Promise<void> {
  const fileUri = getTargetUri(uri);

  if (!fileUri) {
    return;
  }

  if (!await saveFile(fileUri)) {
    void vscode.window.showErrorMessage('The SQL file was not run, because it could not be saved.');
    return;
  }

  const settings = readSettings(fileUri);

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

async function chooseDatabase(uri?: vscode.Uri): Promise<void> {
  const fileUri = getTargetUri(uri);
  const project = fileUri && await resolveDatabase(fileUri, true);

  if (project) {
    const { type, container, host, database } = project.connection;
    const name = `${DATABASES[type].label}: ${container ?? host ?? database}`;
    void vscode.window.showInformationMessage(project.settings.directCmd
      ? `Saved ${name}. SQL files still run with "directCmd", until it is null.`
      : `SQL files of this project now run on ${name}.`);
  }
}

export function registerSqlRunner(context: vscode.ExtensionContext): void {
  const register = (command: string, run: (uri?: vscode.Uri) => Promise<void>) =>
    vscode.commands.registerCommand(command, (uri?: vscode.Uri) => run(uri).catch((error: unknown) => {
      void vscode.window.showErrorMessage(`The SQL file was not run: ${error instanceof Error ? error.message : String(error)}`);
    }));

  context.subscriptions.push(
    register('code-explore.runSql', (uri) => runSql(context.extensionUri, uri)),
    register('code-explore.runSqlWithArgs', (uri) => runSql(context.extensionUri, uri, true)),
    register('code-explore.chooseSqlDatabase', chooseDatabase),
  );
}
