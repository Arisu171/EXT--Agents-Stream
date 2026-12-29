import definitions from './sqlDatabases.json';

export type DatabaseType = keyof typeof definitions.types;

export type UrlKey = keyof typeof definitions.urlKeys;

/**
 * Summary: One part of a command line.
 * Notice:
 * - A string is one argument. `{name}` is replaced, and the result is quoted for the shell.
 * - `{arguments}` on its own is what the user typed, which is left for the shell to interpret.
 * - `raw` is shell syntax that must not be quoted. It must not contain double quotes.
 */
export type CommandPart = string | { raw: string } | { if: string; then?: CommandPart[]; else?: CommandPart[] };

/** Summary: How a database container is recognized and used. */
export interface ContainerDefinition {
  /** Summary: Environment variable that only images of this server define. */
  marker?: string;
  /** Summary: Last segments of image names, for images without the marker. */
  images: string[];
  /** Summary: The first rule that applies gives the user: a fixed name, or the value of a variable. */
  users: { when?: string[]; from?: string[]; name?: string }[];
  databases: string[];
  /** Summary: Whether the database is named after the user when no variable names it. */
  databaseIsUser?: boolean;
  /** Summary: POSIX shell command that reads the script from stdin. */
  command: CommandPart[];
}

export interface DatabaseDefinition {
  label: string;
  kind: 'server' | 'file';
  /** Summary: Network protocol, which `sqlProbe.ts` recognizes. Compatible servers share one. */
  protocol?: string;
  schemes: string[];
  client: string;
  port?: number;
  defaultUser?: string;
  defaultDatabase?: string;
  passwordVariable?: string;
  /** Summary: File in which the client itself looks for a password. */
  clientSettings?: string;
  argumentsExample?: string;
  /** Summary: Finds scripts that pick their database themselves. */
  selectsDatabase: { pattern: string; flags: string };
  /** Summary: Database to connect to for such scripts, when the client needs one. */
  databaseWhenSelected?: string;
  extensions?: string[];
  signature?: { offset: number; text: string };
  command: CommandPart[];
  container?: ContainerDefinition;
}

/**
 * Summary: Everything that differs between the supported databases, from `sqlDatabases.json`.
 * Notice:
 * - SQL Server has no port, because only TCP uses ports and its Express and Developer editions turn TCP off.
 *   Without one, sqlcmd can use shared memory or look up the instance. Without a user, it signs in with the Windows account.
 * - psql before version 17 ignores options after a positional argument on Windows and macOS, so those of the user come last.
 * - In a terminal, psql on Windows assumes the legacy code page for files, so UTF-8 is set explicitly.
 * - The psql pager is off, because the next command sent to the terminal would be typed into it.
 * - sqlite3 and duckdb apply arguments in order, so output options of the user have to precede the file.
 * - sqlite3 has no escape for a single quote inside `.read '...'`. Such paths use `-init`, which runs before
 *   the output options of the user are applied. `-bail` is what makes the exit code report a failed script.
 * - MySQL 9 turns `source` off unless `--commands` is given. `--loose-` keeps older clients from rejecting it.
 * - mysql only accepts `--login-path` and `--defaults-*` as the first option, so those of the user come first.
 * - mysql uses a socket for `localhost` on Linux and ignores the port, unless TCP is requested.
 * - sqlcmd 18 rejects the self-signed certificate of a default server. It is only trusted on this computer.
 * - In containers, the password that the image was started with is read there, unless the connection has its own.
 *   Assignments do not split words, so these variables are safe without quotes.
 */
export const DATABASES: Record<DatabaseType, DatabaseDefinition> = definitions.types as Record<DatabaseType, DatabaseDefinition>;

export const DATABASE_TYPES = Object.keys(DATABASES) as DatabaseType[];

export const URL_KEYS: Record<UrlKey, string[]> = definitions.urlKeys;

export function toDatabaseType(name: string | undefined): DatabaseType | undefined {
  return DATABASE_TYPES.find((type) => type === name);
}

export function findTypeOfScheme(scheme: string): DatabaseType | undefined {
  return DATABASE_TYPES.find((type) => DATABASES[type].schemes.includes(scheme.toLowerCase()));
}
