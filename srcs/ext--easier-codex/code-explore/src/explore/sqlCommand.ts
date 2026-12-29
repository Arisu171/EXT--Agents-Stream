import { quoteArgument, ShellKind } from './runCommand';
import { CommandPart, DatabaseType, DATABASES } from './sqlDatabases';

/** Summary: A database to run scripts on, with all variables of the settings replaced. */
export interface SqlConnection {
  type: DatabaseType;
  /** Summary: Path of the client, or its name when it is on the PATH. */
  executable: string;
  /** Summary: Docker container that holds the server and the client. Host and port are not used with it. */
  container?: string;
  /** Summary: Address of the server. For SQL Server also an instance, such as `localhost\SQLEXPRESS`. */
  host?: string;
  port?: number;
  user?: string;
  /** Notice: Must only reach the client through its environment, never through a command line. */
  password?: string;
  /** Summary: Database name, or database file. Undefined when the user was not asked yet, empty for none. */
  database?: string;
  /** Summary: Extra options exactly as typed by the user, left for the shell to interpret. */
  arguments?: string;
}

export interface SqlCommand {
  executable: string;
  launcher?: string;
  args: string;
}

const LOCAL_HOST_PATTERN = /^(localhost|127\.0\.0\.1|::1|\.|\(local\)|\(localdb\))(\\|$)/i;

/** Summary: Returns the environment that hands the password of a connection to its client, if there is one. */
export function getPasswordEnvironment({ type, password }: SqlConnection): Record<string, string> | undefined {
  const variable = DATABASES[type].passwordVariable;
  return variable && password ? { [variable]: password } : undefined;
}

/**
 * Summary: Tells whether a script picks its database itself, with `USE`, `\c`, `.open`, or `ATTACH`.
 * Notice: Only looks at the start of lines outside of comments, not at the whole SQL grammar.
 */
export function selectsDatabase(type: DatabaseType, sql: string): boolean {
  const { pattern, flags } = DATABASES[type].selectsDatabase;
  return new RegExp(pattern, flags).test(sql.replace(/\/\*[\s\S]*?\*\//g, '').replace(/^\uFEFF/, ''));
}

/** Summary: Fills in a command of `sqlDatabases.json`. A condition holds when the value of that name is not empty. */
function buildCommand(parts: CommandPart[], values: Record<string, string>, shell: ShellKind): string {
  return parts.map((part) => {
    if (typeof part === 'object') {
      return 'raw' in part ? part.raw : buildCommand((values[part.if] ? part.then : part.else) ?? [], values, shell);
    }
    if (part === '{arguments}') {
      return values.arguments;
    }
    const value = part.replace(/\{(\w+)\}/g, (_, name: string) => values[name] ?? '');
    return /^[\w.+=:/-]+$/.test(value) ? value : quoteArgument(shell, value);
  }).filter(Boolean).join(' ');
}

/**
 * Summary: Builds the command that sends the script to a client inside of a Docker container.
 * Notice:
 * - PowerShell has no `<` and re-encodes piped text, so the redirection is left to cmd or sh there.
 * - No double quotes may appear in the inner command, because it is wrapped in them on Windows.
 * - `-e NAME` without a value passes the variable of the terminal on, so the password is not shown.
 * - Git Bash would rewrite `/opt/...` into a Windows path without `MSYS_NO_PATHCONV`.
 */
function buildContainerCommand(
  connection: SqlConnection,
  values: Record<string, string>,
  shell: ShellKind,
  filePath: string,
  isWindows: boolean,
): SqlCommand {
  const { label, container } = DATABASES[connection.type];

  if (!container) {
    throw new Error(`${label} databases are files and cannot be used in a container.`);
  }

  const script = buildCommand(container.command, values, 'posix');
  const redirectShell = shell === 'powershell' ? (isWindows ? 'cmd' : 'posix') : shell;

  if (redirectShell === 'cmd' && script.includes('"')) {
    throw new Error('Use single quotes instead of double quotes in the arguments for a container.');
  }

  const args = [
    'exec -i', ...Object.keys(getPasswordEnvironment(connection) ?? {}).map((name) => `-e ${name}`), connection.container,
    'sh -c', quoteArgument(redirectShell, script), '<', quoteArgument(redirectShell, filePath),
  ].join(' ');

  if (shell === 'powershell') {
    return isWindows
      ? { executable: 'cmd', args: `/d /c ${quoteArgument(shell, `docker ${args}`)}` }
      : { executable: 'sh', args: `-c ${quoteArgument(shell, `docker ${args}`)}` };
  }

  return { executable: 'docker', launcher: shell === 'posix' && isWindows ? 'env MSYS_NO_PATHCONV=1' : undefined, args };
}

/**
 * Summary: Builds the command that runs a SQL file on a connection and exits.
 * Input: `filePath` is absolute; `database` is the name to connect to, or the absolute path of a database file;
 *        `needsCodePage` tells sqlcmd to read the file as UTF-8.
 * Output: Throws when the connection cannot be expressed in the shell.
 */
export function buildSqlCommand(options: {
  connection: SqlConnection;
  shell: ShellKind;
  filePath: string;
  isWindows: boolean;
  database?: string;
  needsCodePage?: boolean;
}): SqlCommand {
  const { connection, shell, filePath, isWindows, database = '', needsCodePage } = options;
  const { type, executable, container, host = 'localhost', port, user = '', password } = connection;

  if ([executable, host, user, database].some((value) => value.includes('"'))) {
    throw new Error('Double quotes are not supported in the SQL connection.');
  }

  if (container && !/^[\w.-]+$/.test(container)) {
    throw new Error(`"${container}" is not a valid container name.`);
  }

  const flag = (value: unknown) => value ? 'yes' : '';
  const values: Record<string, string> = {
    host,
    port: String(port ?? ''),
    user,
    database,
    file: filePath,
    portableFile: /^([a-z]:|\\\\)/i.test(filePath) ? filePath.replace(/\\/g, '/') : filePath,
    arguments: connection.arguments ?? '',
    password: flag(password),
    rootUser: flag(user === 'root'),
    localHost: flag(LOCAL_HOST_PATTERN.test(host)),
    quoteInPath: flag(filePath.includes(`'`)),
    needsCodePage: flag(needsCodePage),
  };

  return container
    ? buildContainerCommand(connection, values, shell, filePath, isWindows)
    : { executable, args: buildCommand(DATABASES[type].command, values, shell) };
}
