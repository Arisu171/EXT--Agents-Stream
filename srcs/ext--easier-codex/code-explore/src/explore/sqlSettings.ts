import { readFile } from 'fs/promises';
import { existsSync } from 'fs';
import { dirname, isAbsolute, join, resolve } from 'path';
import { ConfigError, ConfigSection } from './projectConfig';
import { SqlConnection } from './sqlCommand';
import { DATABASES, toDatabaseType } from './sqlDatabases';
import { DatabaseUrl, MEMORY_DATABASE, parseDatabaseUrl } from './sqlUrl';

export const DEFAULT_ENV_FILE = '.env';

const VARIABLE_PATTERN = /\$\{env:([^}]+)\}/g;

/** Summary: The fields that are always written, in this order, so that users see what they can fill in. */
const FIELDS = [
  'directCmd', 'type', 'url', 'container', 'host', 'port', 'database', 'user', 'password', 'envFile', 'clientPath', 'arguments',
] as const;

/** Summary: Fields that belong to the user instead of a chosen database, so another choice keeps them. */
const KEPT_FIELDS: readonly string[] = ['directCmd', 'envFile', 'arguments'];

/** Summary: Fields that are kept out of the shared file, unless they only name a variable. */
const PRIVATE_FIELDS: readonly string[] = ['user', 'password'];

/**
 * Summary: The database of a project, as stored in `sql` of the project config. Null means not filled in.
 * Notice:
 * - Every value except `type`, `envFile`, and `directCmd` may contain `${env:NAME}`, which is read from `envFile`.
 * - Users can add fields of their own for `directCmd`.
 */
export interface SqlSettings {
  /** Summary: Command that runs a SQL file, with `{file}` and the names of fields. Replaces everything below. */
  directCmd?: string | null;
  /** Summary: Name of a type in `sqlDatabases.json`. Only needed when `url` does not start with one. */
  type?: string | null;
  /** Summary: Database URL in any notation of `parseDatabaseUrl`. The values below replace parts of it. */
  url?: string | null;
  container?: string | null;
  host?: string | null;
  port?: number | string | null;
  /** Summary: Null when the user was not asked yet, empty to connect without a database. */
  database?: string | null;
  user?: string | null;
  password?: string | null;
  /** Summary: Absolute, or relative to the project. Defaults to `.env` in the project. */
  envFile?: string | null;
  clientPath?: string | null;
  arguments?: string | null;
  [ownField: string]: unknown;
}

/** Summary: Raised when the settings refer to something that does not exist. */
export class SettingsError extends ConfigError {}

/** Summary: Returns the settings with every known field, those without a value as null. */
export function completeSettings(settings: SqlSettings): SqlSettings {
  return { ...Object.fromEntries(FIELDS.map((name) => [name, null])), ...settings };
}

/** Summary: Replaces the database in the settings, and keeps what does not depend on it. */
export function replaceDatabase(settings: SqlSettings | undefined, database: SqlSettings): SqlSettings {
  const cleared = FIELDS.filter((name) => !KEPT_FIELDS.includes(name)).map((name) => [name, null]);
  return completeSettings({ ...settings, ...Object.fromEntries(cleared), ...database });
}

/** Summary: Joins both files. Values of this computer win over the shared ones. */
export function mergeSettings({ shared, local }: ConfigSection): SqlSettings | undefined {
  if (!shared && !local) {
    return undefined;
  }

  const settings: SqlSettings = { ...shared, ...Object.fromEntries(Object.entries(local ?? {}).filter(([, value]) => value !== null)) };
  const wrong = FIELDS.find((name) => !['string', 'number', 'undefined'].includes(typeof (settings[name] ?? undefined)));

  if (wrong) {
    throw new SettingsError(`"${wrong}" in "sql" has to be a text, a number, or null.`);
  }

  return { ...settings, ...(typeof settings.directCmd === 'number' ? { directCmd: String(settings.directCmd) } : {}) };
}

/**
 * Summary: Divides the settings into what can be shared and what stays on this computer.
 * Input: `previous` holds the local values before the change. Those that did not change stay local, whichever field it is.
 */
export function splitSettings(settings: SqlSettings, previous: Record<string, unknown> = {}): ConfigSection {
  const isLocal = ([name, value]: [string, unknown]) => value !== null && value !== undefined && value !== '' && (
    previous[name] === value || (PRIVATE_FIELDS.includes(name) && !/^\$\{env:[^}]+\}$/.test(String(value)))
  );
  const entries = Object.entries(completeSettings(settings));

  return {
    shared: Object.fromEntries(entries.map((entry) => [entry[0], isLocal(entry) ? null : entry[1]])),
    local: Object.fromEntries(entries.filter(isLocal)),
  };
}

/**
 * Summary: Returns the fields that decide which program runs, or that are put on its command line without quotes.
 * Notice: The placeholders of `directCmd` count as well, because one of them can be the program.
 */
export function getCommandFields(settings: SqlSettings): Record<string, string> {
  const { directCmd } = settings;
  const names = directCmd
    ? ['directCmd', 'arguments', ...[...directCmd.matchAll(/(?<!\$)\{([^{}\s]+)\}/g)].map(([, name]) => name)]
    : ['clientPath', 'arguments'];
  const isSet = (name: string) => Object.prototype.hasOwnProperty.call(settings, name) && ![null, undefined, ''].includes(settings[name] as string);
  return Object.fromEntries([...new Set(names)].filter(isSet).map((name) => [name, String(settings[name])]));
}

export function toVariable(name: string): string {
  return `\${env:${name}}`;
}

/**
 * Summary: Reads the variables of an env file.
 * Notice: Follows dotenv: quotes are removed, `\n` is only a line break in double quotes, and ` #` starts a comment
 *         after a value without quotes. References to other variables are not expanded.
 */
export function parseEnv(text: string): Map<string, string> {
  const variables = new Map<string, string>();
  const line = /^[ \t]*(?:export[ \t]+)?([\w.-]+)[ \t]*=[ \t]*(?:"((?:\\.|[^"\\])*)"|'([^']*)'|([^\r\n]*))/gm;

  for (const [, name, double, single, plain] of text.replace(/^\uFEFF/, '').matchAll(line)) {
    variables.set(name, double !== undefined
      ? double.replace(/\\(.)/gs, (_, character: string) => ({ n: '\n', r: '\r', t: '\t' })[character] ?? character)
      : single ?? plain.replace(/(^|\s)#.*$/, '').trim());
  }

  return variables;
}

/**
 * Summary: Finds the file that a relative path in a database URL means.
 * Notice: Tools disagree on the folder it is relative to. Prisma uses the one of its schema, which usually is `prisma`.
 */
function locateDatabase(path: string, directory: string, envFile: string): string {
  if (path === MEMORY_DATABASE || isAbsolute(path)) {
    return path;
  }

  const folders = ['.', dirname(envFile), 'prisma'];
  const folder = folders.find((candidate) => existsSync(resolve(directory, candidate, path)));
  return folder && folder !== '.' ? join(folder, path) : path;
}

/** Summary: Returns a function that replaces the variables of a value, reading the env file when the first one is used. */
export function createExpander(
  directory: string,
  envFile: string,
): (value: string | number | null | undefined) => Promise<string | undefined> {
  let variables: Map<string, string> | undefined;
  let hasFile = true;

  return async (value) => {
    const text = value === undefined || value === null ? undefined : String(value);

    if (!text?.includes('${env:')) {
      return text;
    }

    variables ??= parseEnv(await readFile(resolve(directory, envFile), 'utf8').catch(() => {
      hasFile = false;
      return '';
    }));

    return text.replace(VARIABLE_PATTERN, (_, name: string) => {
      const found = variables!.get(name) ?? process.env[name];
      if (found === undefined) {
        throw new SettingsError(hasFile
          ? `The variable "${name}" was not found in "${envFile}".`
          : `The env file "${envFile}" with the variable "${name}" does not exist.`);
      }
      return found;
    });
  };
}

/**
 * Summary: Turns the stored settings into a connection, with variables replaced by their values.
 * Input: `directory` is the project that a relative `envFile` belongs to.
 * Output: Throws a `SettingsError` that names the variable or file when one is missing.
 * Notice:
 * - The env file wins over the environment of the editor, which can be older than the file.
 * - Errors never quote the URL, because it can contain a password.
 * - `mysql://` is also used for MariaDB, so `type` may name any type with the protocol of the URL.
 */
export async function resolveSettings(settings: SqlSettings, directory: string): Promise<SqlConnection> {
  const envFile = settings.envFile || DEFAULT_ENV_FILE;
  const expand = createExpander(directory, envFile);
  const namedType = toDatabaseType(settings.type ?? undefined);

  if (settings.type && !namedType) {
    throw new SettingsError(`"${settings.type}" is not a supported database type.`);
  }

  const urlText = await expand(settings.url);
  const url: Partial<DatabaseUrl> | undefined = urlText ? parseDatabaseUrl(urlText, namedType) : {};
  const type = namedType ?? url?.type;

  if (!url || !type) {
    throw new SettingsError(namedType
      ? 'The database URL could not be read.'
      : 'The type of the database is not known. Set "type", or a URL that starts with it.');
  }

  const definition = DATABASES[type];

  if (url.type && DATABASES[url.type].protocol !== definition.protocol) {
    throw new SettingsError(`The database URL is for ${DATABASES[url.type].label}, but "type" is ${definition.label}.`);
  }

  const port = await expand(settings.port) || url.port;

  if (port && !/^\d{1,5}$/.test(port)) {
    throw new SettingsError(settings.port
      ? `"${port}" is not a port number.`
      : 'The port in the database URL is not a number. Characters such as / and ? in the password have to be encoded.');
  }

  return {
    type,
    executable: await expand(settings.clientPath) || definition.client,
    container: await expand(settings.container) || undefined,
    host: await expand(settings.host) || url.host,
    port: port ? Number(port) : definition.port,
    user: await expand(settings.user) || url.user,
    password: await expand(settings.password) || url.password,
    database: await expand(settings.database)
      ?? (url.database && definition.kind === 'file' ? locateDatabase(url.database, directory, envFile) : url.database),
    arguments: await expand(settings.arguments),
  };
}
