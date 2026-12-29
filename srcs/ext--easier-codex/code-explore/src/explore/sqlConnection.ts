import * as vscode from 'vscode';
import { readFile } from 'fs/promises';
import { basename, dirname, isAbsolute, relative, resolve, sep } from 'path';
import { SqlConnection } from './sqlCommand';
import { DATABASE_TYPES, DatabaseType, DATABASES } from './sqlDatabases';
import {
  ConnectionProblem,
  DatabaseContainer,
  findProblem,
  getContainerUser,
  getFileType,
  getTypeOfExtension,
  listContainers,
  startContainer,
} from './sqlProbe';
import {
  completeSettings,
  parseEnv,
  replaceDatabase,
  resolveSettings,
  SettingsError,
  SqlSettings,
  toVariable,
} from './sqlSettings';
import { MEMORY_DATABASE, parseDatabaseUrl } from './sqlUrl';

const GROUP = 'code-explore';
/** Summary: Settings that can be in a project file outside of the group. */
const SINGLE_SETTINGS = ['runInFileDirectory', 'clearTerminal', 'compatibilityLayer'];
const ENV_FILE_GLOB = '**/{.env,.env.*,*.env}';
const IGNORED_GLOB = '**/{node_modules,.git,.venv}/**';
const MAX_FILES = 50;
const SERVER_TYPES = DATABASE_TYPES.filter((type) => DATABASES[type].kind === 'server');
const FILE_TYPES = DATABASE_TYPES.filter((type) => DATABASES[type].kind === 'file');

const CHOOSE_ACTION = 'Choose Another Database';
const RUN_ACTION = 'Run Anyway';
const START_ACTION = 'Start Container';
const LOCATE_ACTION = 'Locate Client...';
const SETTINGS_ACTION = 'Open Settings';

type Credentials = Pick<SqlSettings, 'user' | 'password' | 'envFile'>;

/** Summary: What is stored for a project, and the same with its variables replaced. */
export interface ProjectDatabase {
  settings: SqlSettings;
  connection: SqlConnection;
}

/** Notice: `pick` returns undefined when the user cancels it, and `again` to show the list once more. */
interface ConnectionItem extends vscode.QuickPickItem {
  pick?: () => Promise<SqlSettings | 'again' | undefined> | SqlSettings | 'again';
}

/** Summary: Returns the folder that relative database files of a SQL file belong to. */
export function getProjectDirectory(fileUri: vscode.Uri): string {
  return vscode.workspace.getWorkspaceFolder(fileUri)?.uri.fsPath ?? dirname(fileUri.fsPath);
}

/** Summary: Tells whether the settings say how to run a script, instead of only listing the fields. */
function isFilled(settings: SqlSettings | undefined): boolean {
  return !!(settings?.directCmd || settings?.type || settings?.url);
}

/**
 * Summary: Reads the stored database of the project that a file belongs to.
 * Notice:
 * - The scopes are read one by one, because the merged value would mix the fields of two databases.
 * - Settings in which nothing is filled in yet do not hide those of a wider scope.
 */
export function readSettings(fileUri: vscode.Uri): SqlSettings | undefined {
  const values = vscode.workspace.getConfiguration(GROUP, fileUri).inspect<SqlSettings>('sql');
  const scopes = [values?.workspaceFolderValue, values?.workspaceValue, values?.globalValue].filter((value) => !!value);
  const settings = scopes.find((value) => isFilled(value)) ?? scopes[0];
  return settings && { ...settings };
}

/**
 * Summary: Stores the database as `sql` in the `code-explore` group of `.vscode/settings.json`.
 * Notice:
 * - Nothing is stored for files outside of the opened folders, because they have no project.
 * - The editor ignores `code-explore.name` lines above a `code-explore` group in the same file, so they move into it.
 */
export async function saveSettings(fileUri: vscode.Uri, settings: SqlSettings): Promise<void> {
  if (!vscode.workspace.getWorkspaceFolder(fileUri)) {
    return;
  }

  const target = vscode.ConfigurationTarget.WorkspaceFolder;
  const configuration = vscode.workspace.getConfiguration(undefined, fileUri);
  const group = configuration.inspect<Record<string, unknown>>(GROUP)?.workspaceFolderValue ?? {};

  try {
    await configuration.update(GROUP, { ...group, sql: completeSettings(settings) }, target);

    for (const name of Object.keys(group).filter((key) => SINGLE_SETTINGS.includes(key))) {
      await configuration.update(`${GROUP}.${name}`, undefined, target);
    }
  } catch (error) {
    void vscode.window.showWarningMessage(
      `The database could not be saved: ${error instanceof Error ? error.message : String(error)}`,
    );
  }
}

function rejectQuotes(value: string): string | undefined {
  return value.includes('"') ? 'Double quotes are not supported.' : undefined;
}

/** Summary: Turns a path into the form that is stored: relative inside of the project, so others can use it too. */
function toStoredPath(directory: string, path: string): string {
  const relativePath = relative(directory, path);
  return relativePath.startsWith('..') || isAbsolute(relativePath) ? path : relativePath.split(sep).join('/');
}

/** Summary: Lets the user choose one variable of an env file, those with a fitting name first. */
async function pickVariable(title: string, names: string[], likely: RegExp, noneLabel?: string): Promise<string | undefined> {
  const sorted = [...names].sort((a, b) => Number(likely.test(b)) - Number(likely.test(a)));
  const none = noneLabel ? [{ label: `$(circle-slash) ${noneLabel}`, name: '' }] : [];
  const item = await vscode.window.showQuickPick(
    [...sorted.map((name) => ({ label: `$(symbol-variable) ${name}`, name })), ...none],
    { title, placeHolder: 'Only the name of the variable is saved, not its value', ignoreFocusOut: true },
  );
  return item?.name;
}

/** Summary: Lists the env files of a project, those nearest to the root first, without templates. */
async function findEnvFiles(directory: string): Promise<string[]> {
  const files = await vscode.workspace.findFiles(new vscode.RelativePattern(directory, ENV_FILE_GLOB), IGNORED_GLOB, MAX_FILES);
  return files
    .map(({ fsPath }) => toStoredPath(directory, fsPath))
    .filter((path) => !/\.(example|sample|template|dist)$/i.test(path))
    .sort((a, b) => a.split('/').length - b.split('/').length || a.localeCompare(b));
}

/** Summary: Asks for an env file and the variables in it that hold the user name and the password. */
async function askEnvCredentials(directory: string, title: string): Promise<Credentials | undefined> {
  const found = await findEnvFiles(directory);
  const choice = await vscode.window.showQuickPick(
    [...found.map((path) => ({ label: `$(file) ${path}`, path })), { label: '$(folder-opened) Another file...', path: '' }],
    { title, placeHolder: 'Env file with the user name and the password', ignoreFocusOut: true },
  );

  if (!choice) {
    return undefined;
  }

  let envFile = choice.path;

  if (!envFile) {
    const [uri] = await vscode.window.showOpenDialog({ defaultUri: vscode.Uri.file(directory), openLabel: 'Use Env File' }) ?? [];
    if (!uri) {
      return undefined;
    }
    envFile = toStoredPath(directory, uri.fsPath);
  }

  const names = [...parseEnv(await readFile(resolve(directory, envFile), 'utf8')).keys()];

  if (!names.length) {
    throw new Error(`"${envFile}" has no variables.`);
  }

  const user = await pickVariable(`${title}: user name`, names, /user/i);
  const password = user && await pickVariable(`${title}: password`, names, /pass|pwd/i, 'No password');

  if (!user || password === undefined) {
    return undefined;
  }

  return {
    user: toVariable(user),
    ...(password ? { password: toVariable(password) } : {}),
    envFile,
  };
}

async function askDirectCredentials(type: DatabaseType, title: string): Promise<Credentials | undefined> {
  const user = await vscode.window.showInputBox({
    title: `${title}: user name`,
    value: DATABASES[type].defaultUser,
    ignoreFocusOut: true,
    validateInput: (value) => value.trim() ? rejectQuotes(value) : 'Enter a user name.',
  });
  const password = user && await vscode.window.showInputBox({
    title: `${title}: password`,
    prompt: 'Saved as plain text in .vscode/settings.json. Leave empty for none',
    password: true,
    ignoreFocusOut: true,
  });

  return !user || password === undefined ? undefined : { user: user.trim(), ...(password ? { password } : {}) };
}

/** Summary: Lets the user decide where the user name and the password of a server come from. */
async function askCredentials(type: DatabaseType, directory: string, title: string): Promise<Credentials | undefined> {
  const { client, clientSettings } = DATABASES[type];
  const choice = await vscode.window.showQuickPick([
    {
      label: '$(file) Use variables of an env file',
      detail: 'Saves the path of the file and the names of the variables',
      ask: () => askEnvCredentials(directory, title),
    },
    {
      label: '$(edit) Enter them here',
      detail: 'Saves both as plain text in .vscode/settings.json. Do not commit that file then',
      ask: () => askDirectCredentials(type, title),
    },
    {
      label: clientSettings ? '$(circle-slash) Not needed' : '$(account) Use my Windows account',
      detail: clientSettings
        ? `Saves nothing. ${client} uses its own settings, such as ${clientSettings}`
        : 'Usual for SQL Server on this computer. Saves nothing',
      ask: () => Promise.resolve<Credentials>({}),
    },
  ], { title: `${title}: user name and password`, ignoreFocusOut: true });

  return choice?.ask();
}

/** Summary: Asks for a server that is not in a container, and says where a project usually keeps these values. */
async function askServer(type: DatabaseType, directory: string): Promise<SqlSettings | undefined> {
  const { label, port: defaultPort } = DATABASES[type];
  const title = `${label} server`;
  const isSqlServer = type === 'sqlserver';
  const address = await vscode.window.showInputBox({
    title: `${title} (1/2)`,
    prompt: isSqlServer
      ? 'Server name as in SQL Server Management Studio, such as localhost, localhost\\SQLEXPRESS, or (localdb)\\MSSQLLocalDB. Add a port only when the server needs one'
      : 'Address of the server. In the .env file of the project: DB_HOST and DB_PORT, or the part of DATABASE_URL between @ and /',
    value: isSqlServer ? 'localhost' : `localhost:${defaultPort}`,
    ignoreFocusOut: true,
    validateInput: (value) => /^[^\s":,]+([:,]\d{1,5})?$/.test(value.trim())
      ? undefined
      : `Enter an address such as ${isSqlServer ? 'localhost\\SQLEXPRESS' : 'localhost:5432'}.`,
  });

  if (address === undefined) {
    return undefined;
  }

  const [host, enteredPort] = address.trim().split(/[:,]/);
  const port = enteredPort ? Number(enteredPort) : defaultPort;
  const credentials = await askCredentials(type, directory, `${title} (2/2)`);

  return credentials && { type, host, ...(port ? { port } : {}), ...credentials };
}

/** Summary: Asks for the name of the database on a server, for scripts that do not pick one themselves. */
export function askDatabase(type: DatabaseType): Thenable<string | undefined> {
  return vscode.window.showInputBox({
    title: `${DATABASES[type].label} database`,
    prompt: 'Name of the database. In the .env file: DB_NAME, or the last part of DATABASE_URL. In docker-compose.yml: POSTGRES_DB or MYSQL_DATABASE. Leave empty to connect without one',
    value: DATABASES[type].defaultDatabase,
    ignoreFocusOut: true,
    validateInput: rejectQuotes,
  });
}

async function browseDatabase(directory: string): Promise<SqlSettings | 'again' | undefined> {
  const [uri] = await vscode.window.showOpenDialog({ defaultUri: vscode.Uri.file(directory), openLabel: 'Use Database' }) ?? [];

  if (!uri) {
    return 'again';
  }

  const type = await getFileType(uri.fsPath);

  if (!type) {
    void vscode.window.showErrorMessage('The file is not a SQLite or DuckDB database.');
    return 'again';
  }

  return { type, database: toStoredPath(directory, uri.fsPath) };
}

async function createDatabase(directory: string): Promise<SqlSettings | 'again'> {
  const uri = await vscode.window.showSaveDialog({
    defaultUri: vscode.Uri.joinPath(vscode.Uri.file(directory), 'dev.db'),
    filters: Object.fromEntries(FILE_TYPES.map((type) => [DATABASES[type].label, DATABASES[type].extensions ?? []])),
    saveLabel: 'Use Database',
  });

  if (!uri) {
    return 'again';
  }

  const type = await getFileType(uri.fsPath) ?? getTypeOfExtension(uri.fsPath);
  return { type, database: toStoredPath(directory, uri.fsPath) };
}

function separator(label: string): ConnectionItem {
  return { label, kind: vscode.QuickPickItemKind.Separator };
}

async function getDockerItems(directory: string): Promise<ConnectionItem[]> {
  const containers = await listContainers();

  if (containers === 'notInstalled') {
    return [];
  }

  if (containers === 'notRunning') {
    return [separator('Docker'), {
      label: '$(refresh) Look for containers again',
      description: 'Docker is not running. Start it first',
      pick: () => 'again',
    }];
  }

  const isOwn = ({ directory: folder }: DatabaseContainer) => {
    const path = folder && relative(directory, folder);
    return path !== undefined && !path.startsWith('..') && !isAbsolute(path);
  };
  const rank = (container: DatabaseContainer) => (isOwn(container) ? 0 : 2) + (container.running ? 0 : 1);

  return containers.length === 0 ? [] : [
    separator('Docker containers'),
    ...containers.sort((a, b) => rank(a) - rank(b)).map((container): ConnectionItem => ({
      label: `$(package) ${container.name}`,
      description: [
        DATABASES[container.type].label,
        container.database && `database ${container.database}`,
        isOwn(container) && 'this project',
        !container.running && 'stopped',
      ].filter(Boolean).join(', '),
      pick: () => ({
        type: container.type,
        container: container.name,
        ...(container.database ? { database: container.database } : {}),
      }),
    })),
  ];
}

/**
 * Summary: Lists the variables of env files that hold a database URL.
 * Notice: `file:` is not only used for databases, so such a value also needs a fitting name.
 */
async function getUrlItems(directory: string): Promise<ConnectionItem[]> {
  const items = await Promise.all((await findEnvFiles(directory)).map(async (envFile) => {
    const variables = parseEnv(await readFile(resolve(directory, envFile), 'utf8').catch(() => ''));
    return [...variables].flatMap(([name, value]): ConnectionItem[] => {
      const url = parseDatabaseUrl(value);
      if (!url || (/^file:/i.test(value) && !/db|database|sql/i.test(name))) {
        return [];
      }
      const place = url.host && ` on ${url.host}${url.port ? `:${url.port}` : ''}`;
      return [{
        label: `$(link) ${name}`,
        description: `${DATABASES[url.type].label}, ${url.database ?? 'no database'}${place ?? ''}, from ${envFile}`,
        pick: () => ({ url: toVariable(name), envFile }),
      }];
    });
  }));
  const found = items.flat();
  return found.length ? [separator('Database URLs in env files'), ...found] : [];
}

async function getFileItems(directory: string): Promise<ConnectionItem[]> {
  const files = await vscode.workspace.findFiles(
    new vscode.RelativePattern(directory, `**/*.{${FILE_TYPES.flatMap((type) => DATABASES[type].extensions ?? []).join(',')}}`), IGNORED_GLOB, MAX_FILES,
  );
  const items = await Promise.all(files.map(async ({ fsPath }): Promise<ConnectionItem | undefined> => {
    const type = await getFileType(fsPath);
    const database = toStoredPath(directory, fsPath);
    return type && { label: `$(database) ${database}`, description: DATABASES[type].label, pick: () => ({ type, database }) };
  }));
  const found = items.filter((item): item is ConnectionItem => !!item);
  return found.length ? [separator('Database files in this project'), ...found] : [];
}

/**
 * Summary: Lets the user choose the database of a project from what was found, or describe another one.
 * Input: `reason` tells why the previous one cannot be used.
 */
async function chooseSettings(fileUri: vscode.Uri, reason?: string): Promise<SqlSettings | undefined> {
  const directory = getProjectDirectory(fileUri);

  for (;;) {
    const items = Promise.all([
      getDockerItems(directory), getUrlItems(directory), getFileItems(directory),
    ]).then(([docker, urls, files]): ConnectionItem[] => [
      ...docker,
      ...urls,
      ...files,
      separator('Servers without Docker'),
      ...SERVER_TYPES.map((type): ConnectionItem => ({
        label: `$(server) ${DATABASES[type].label}`,
        description: `needs ${DATABASES[type].client} on this computer`,
        pick: () => askServer(type, directory),
      })),
      separator('Other'),
      {
        label: '$(terminal) Write my own command',
        description: 'fills in directCmd in .vscode/settings.json',
        pick: () => writeDirectCommand(fileUri),
      },
      { label: '$(folder-opened) Open a SQLite or DuckDB file...', pick: () => browseDatabase(directory) },
      { label: '$(new-file) New SQLite or DuckDB file...', pick: () => createDatabase(directory) },
      ...FILE_TYPES.map((type): ConnectionItem => ({
        label: `$(beaker) ${DATABASES[type].label} in memory`,
        description: 'keeps nothing',
        pick: () => ({ type, database: MEMORY_DATABASE }),
      })),
    ]);
    const item = await vscode.window.showQuickPick(items, {
      title: reason ? `${reason} Choose the database again` : 'Database of this project',
      placeHolder: 'Where SQL files of this project run. The choice is saved in .vscode/settings.json',
      matchOnDescription: true,
      ignoreFocusOut: true,
    });
    const settings = await item?.pick?.();

    if (settings !== 'again') {
      return settings;
    }
  }
}

/** Summary: Opens the project file with the settings, or those of the user when the project has none. */
async function openSettings(fileUri: vscode.Uri): Promise<void> {
  const folder = vscode.workspace.getWorkspaceFolder(fileUri);
  try {
    await vscode.window.showTextDocument(vscode.Uri.joinPath(folder?.uri ?? fileUri, '.vscode', 'settings.json'));
  } catch {
    await vscode.commands.executeCommand('workbench.action.openSettingsJson');
  }
}

/** Summary: Writes every field to the project and opens the file, so the user can enter a command. */
async function writeDirectCommand(fileUri: vscode.Uri): Promise<undefined> {
  if (!vscode.workspace.getWorkspaceFolder(fileUri)) {
    void vscode.window.showErrorMessage('Open the folder of the SQL file first. The command is saved in its settings.');
    return undefined;
  }

  await saveSettings(fileUri, readSettings(fileUri) ?? {});
  await openSettings(fileUri);
  void vscode.window.showInformationMessage(
    'Enter your command as "directCmd", such as: psql -U {user} -d {database} -f {file}. Then run the SQL file again.',
  );
  return undefined;
}

/** Summary: Tells what is wrong with the settings and offers to open them. */
export async function showSettingsError(fileUri: vscode.Uri, message: string): Promise<void> {
  if (await vscode.window.showWarningMessage(`${message} The SQL file was not run.`, SETTINGS_ACTION) === SETTINGS_ACTION) {
    await openSettings(fileUri);
  }
}

async function startStoppedContainer(name: string): Promise<void> {
  try {
    await vscode.window.withProgress(
      { location: vscode.ProgressLocation.Notification, title: `Starting ${name}` }, () => startContainer(name),
    );
    void vscode.window.showInformationMessage(`Started ${name}. Run the SQL file again once the server is ready.`);
  } catch (error) {
    void vscode.window.showErrorMessage(`Could not start ${name}: ${error instanceof Error ? error.message : String(error)}`);
  }
}

async function locateClient(type: DatabaseType): Promise<string | undefined> {
  const { client } = DATABASES[type];
  const [uri] = await vscode.window.showOpenDialog({ title: `Locate ${client}`, openLabel: 'Use Client' }) ?? [];

  if (uri && basename(uri.fsPath).toLowerCase().replace(/\.(exe|cmd|bat)$/, '') !== client) {
    void vscode.window.showErrorMessage(`The file is not ${client}.`);
    return undefined;
  }

  return uri?.fsPath;
}

/** Summary: Replaces the variables of the settings and checks the result. */
async function checkSettings(
  settings: SqlSettings,
  directory: string,
  isNew: boolean,
): Promise<{ connection?: SqlConnection; problem?: ConnectionProblem }> {
  try {
    const connection = await resolveSettings(settings, directory);
    const problem = await findProblem(connection, directory, isNew);

    if (!problem && connection.container && !connection.user) {
      connection.user = await getContainerUser(connection.container);
    }

    return { connection, problem };
  } catch (error) {
    if (error instanceof SettingsError) {
      return { problem: { kind: 'settings', message: error.message } };
    }
    throw error;
  }
}

/**
 * Summary: Returns the database of a project after checking it, asking for it when there is none or when it no longer fits.
 * Input: `chooseAgain` ignores what is stored.
 * Output: Undefined when the script must not run. A new choice is stored as soon as it is known to be of the right type.
 */
export async function resolveDatabase(fileUri: vscode.Uri, chooseAgain = false): Promise<ProjectDatabase | undefined> {
  const directory = getProjectDirectory(fileUri);
  const stored = readSettings(fileUri);
  let settings = chooseAgain || !(stored?.type || stored?.url) ? undefined : stored;
  let isNew = false;
  let reason: string | undefined;

  for (;;) {
    if (!settings) {
      const choice = await chooseSettings(fileUri, reason);
      settings = choice && replaceDatabase(stored, choice);
      isNew = true;
    }

    if (!settings) {
      return undefined;
    }

    const current: SqlSettings = settings;
    const { connection, problem } = await vscode.window.withProgress(
      { location: vscode.ProgressLocation.Window, title: 'Checking the database' }, () => checkSettings(current, directory, isNew),
    );

    if (problem?.kind === 'changed') {
      reason = problem.message;
      settings = undefined;
      continue;
    }

    if (isNew) {
      await saveSettings(fileUri, current);
    }

    if (!problem) {
      return { settings: current, connection: connection! };
    }

    const actions = {
      unreachable: [RUN_ACTION],
      stopped: [START_ACTION],
      missingClient: [LOCATE_ACTION, RUN_ACTION],
      dockerDown: [],
      settings: [SETTINGS_ACTION],
    }[problem.kind];
    const action = await vscode.window.showWarningMessage(`${problem.message} The SQL file was not run.`, ...actions, CHOOSE_ACTION);

    switch (action) {
      case RUN_ACTION:
        return { settings: current, connection: connection! };
      case START_ACTION:
        await startStoppedContainer(connection!.container!);
        return undefined;
      case SETTINGS_ACTION:
        await openSettings(fileUri);
        return undefined;
      case LOCATE_ACTION: {
        const clientPath = await locateClient(connection!.type);
        if (!clientPath) {
          return undefined;
        }
        settings = { ...current, clientPath };
        isNew = true;
        break;
      }
      case CHOOSE_ACTION:
        reason = undefined;
        settings = undefined;
        break;
      default:
        return undefined;
    }
  }
}
