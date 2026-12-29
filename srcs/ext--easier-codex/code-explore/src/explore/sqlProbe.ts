import { execFile } from 'child_process';
import { statSync } from 'fs';
import { open } from 'fs/promises';
import { connect } from 'net';
import { delimiter, extname, isAbsolute, join, resolve } from 'path';
import { SqlConnection } from './sqlCommand';
import { ContainerDefinition, DATABASE_TYPES, DatabaseType, DATABASES } from './sqlDatabases';
import { MEMORY_DATABASE } from './sqlUrl';

const DOCKER_TIMEOUT_MS = 10_000;
const CONNECT_TIMEOUT_MS = 3_000;
const HEADER_LENGTH = 32;
/** Notice: MySQL speaks first. Its greeting can be late while the server looks up the client name. */
const GREETING_WAIT_MS = 1_500;

/** Notice: PostgreSQL `SSLRequest`: length 8, code 80877103. The server answers with the single byte S or N. */
const POSTGRES_SSL_REQUEST = Buffer.from([0, 0, 0, 8, 4, 210, 22, 47]);
/** Notice: Smallest TDS `PRELOGIN` packet, with version and encryption options. SQL Server answers with packet type 4. */
const SQL_SERVER_PRELOGIN = Buffer.from([
  0x12, 0x01, 0x00, 0x1a, 0, 0, 0, 0, 0x00, 0x00, 0x0b, 0x00, 0x06, 0x01, 0x00, 0x11, 0x00, 0x01, 0xff, 0, 0, 0, 0, 0, 0, 0x02,
]);

export interface DatabaseContainer {
  name: string;
  type: DatabaseType;
  user?: string;
  database?: string;
  running: boolean;
  /** Summary: Folder of the compose project that created the container. */
  directory?: string;
}

/**
 * Summary: Why a connection cannot be used.
 * Notice: `changed` means the stored values are wrong and have to be chosen again. The other kinds can go away on their own.
 */
export interface ConnectionProblem {
  kind: 'changed' | 'unreachable' | 'stopped' | 'missingClient' | 'dockerDown' | 'settings';
  message: string;
}

/** Notice: The names are those of `protocol` in `sqlDatabases.json`. */
type Protocol = 'postgresql' | 'mysql' | 'sqlserver';

interface ContainerDetails {
  Name: string;
  State: { Running: boolean };
  Config: { Image: string; Env: string[] | null; Labels: Record<string, string> | null };
}

function docker(...args: string[]): Promise<string> {
  return new Promise((resolvePromise, reject) => {
    execFile('docker', args, { timeout: DOCKER_TIMEOUT_MS, windowsHide: true, maxBuffer: 64 * 1024 * 1024 }, (error, stdout, stderr) => {
      if (error) {
        reject(Object.assign(new Error(stderr.trim() || error.message), { code: error.code }));
      } else {
        resolvePromise(stdout);
      }
    });
  });
}

/**
 * Summary: Tells which database server an image runs, or undefined for any other image.
 * Notice: Variables such as `POSTGRES_PASSWORD` are also set on applications, so only those of the server images count.
 */
function getImageType(image: string, env: Map<string, string>): DatabaseType | undefined {
  const path = `/${image.toLowerCase().replace(/@.*$/, '').replace(/:[^/:]*$/, '')}`;
  const find = (matches: (container: ContainerDefinition) => boolean) => DATABASE_TYPES.find((type) => {
    const { container } = DATABASES[type];
    return container !== undefined && matches(container);
  });

  return find(({ marker }) => marker !== undefined && env.has(marker))
    ?? find(({ images }) => images.some((name) => path.endsWith(`/${name}`)));
}

/** Summary: Reads the server type, user, and database that a container was created with. */
export function describeContainer(details: ContainerDetails): DatabaseContainer | undefined {
  const env = new Map((details.Config.Env ?? []).map((entry): [string, string] => {
    const index = entry.indexOf('=');
    return [entry.slice(0, index), entry.slice(index + 1)];
  }));
  const first = (...names: string[]) => names.map((name) => env.get(name)).find(Boolean);
  const type = getImageType(details.Config.Image, env);
  const container = type && DATABASES[type].container;

  if (!container) {
    return undefined;
  }

  const user = container.users
    .filter(({ when }) => !when || first(...when))
    .map(({ from, name }) => name ?? first(...from ?? []))
    .find(Boolean);

  return {
    name: details.Name.replace(/^\//, ''),
    type,
    user,
    database: first(...container.databases) ?? (container.databaseIsUser ? user : undefined),
    running: details.State.Running,
    directory: details.Config.Labels?.['com.docker.compose.project.working_dir'],
  };
}

/** Summary: Lists the database containers, or tells why there are none to list. */
export async function listContainers(): Promise<DatabaseContainer[] | 'notInstalled' | 'notRunning'> {
  try {
    const ids = (await docker('ps', '--all', '--quiet')).split(/\s+/).filter(Boolean);
    const details = ids.length ? JSON.parse(await docker('container', 'inspect', ...ids)) as ContainerDetails[] : [];
    return details.map(describeContainer).filter((container): container is DatabaseContainer => !!container);
  } catch (error) {
    return (error as NodeJS.ErrnoException).code === 'ENOENT' ? 'notInstalled' : 'notRunning';
  }
}

/** Summary: Returns the user that a database container was created with. */
export async function getContainerUser(name: string): Promise<string | undefined> {
  const [details] = JSON.parse(await docker('container', 'inspect', name)) as ContainerDetails[];
  return describeContainer(details)?.user;
}

export async function startContainer(name: string): Promise<void> {
  await docker('start', name);
}

/** Summary: Returns the type of a database file from its extension, or the first one that uses files. */
export function getTypeOfExtension(path: string): DatabaseType {
  const extension = extname(path).slice(1).toLowerCase();
  const types = DATABASE_TYPES.filter((type) => DATABASES[type].kind === 'file');
  return types.find((type) => DATABASES[type].extensions?.includes(extension)) ?? types[0];
}

/**
 * Summary: Tells of which type a database file is, from its first bytes.
 * Output: Undefined when the file is missing or of another type. Empty files are told apart by their extension.
 */
export async function getFileType(path: string): Promise<DatabaseType | undefined> {
  try {
    const file = await open(path);
    try {
      const { bytesRead, buffer } = await file.read(Buffer.alloc(HEADER_LENGTH), 0, HEADER_LENGTH, 0);
      return bytesRead === 0 ? getTypeOfExtension(path) : DATABASE_TYPES.find((type) => {
        const { signature } = DATABASES[type];
        return signature && buffer.toString('latin1', signature.offset, signature.offset + signature.text.length) === signature.text;
      });
    } finally {
      await file.close();
    }
  } catch {
    return undefined;
  }
}

/**
 * Summary: Finds out which kind of database server listens on a port, without logging in.
 * Output: `unreachable` when nothing accepts the connection, `other` when it is none of the known servers,
 *         and undefined when the server did not answer in time.
 */
export function identifyServer(host: string, port: number, expected: Protocol): Promise<Protocol | 'other' | 'unreachable' | undefined> {
  return new Promise((resolvePromise) => {
    const socket = connect({ host, port });
    let connected = false;
    let timer = setTimeout(() => finish('unreachable'), CONNECT_TIMEOUT_MS);

    const finish = (result: Protocol | 'other' | 'unreachable' | undefined) => {
      clearTimeout(timer);
      socket.destroy();
      resolvePromise(result);
    };

    socket.on('connect', () => {
      connected = true;
      clearTimeout(timer);
      if (expected === 'mysql') {
        timer = setTimeout(() => {
          socket.write(POSTGRES_SSL_REQUEST);
          timer = setTimeout(() => finish(undefined), GREETING_WAIT_MS);
        }, GREETING_WAIT_MS);
      } else {
        socket.write(expected === 'postgresql' ? POSTGRES_SSL_REQUEST : SQL_SERVER_PRELOGIN);
        timer = setTimeout(() => finish(undefined), CONNECT_TIMEOUT_MS);
      }
    });

    socket.on('data', (data) => {
      if (data.length === 1 && (data[0] === 0x53 || data[0] === 0x4e)) {
        finish('postgresql');
      } else if (data.length > 4 && data[3] === 0 && (data[4] === 0x0a || data[4] === 0xff)) {
        finish('mysql');
      } else if (data.length > 4 && data[0] === 0x04 && data[1] === 0x01) {
        finish('sqlserver');
      } else {
        finish('other');
      }
    });

    socket.on('error', () => finish(connected ? 'other' : 'unreachable'));
    socket.on('close', () => finish('other'));
  });
}

function isFile(path: string): boolean {
  return statSync(path, { throwIfNoEntry: false })?.isFile() ?? false;
}

/** Summary: Tells whether a command can be started, either as a path or by its name on the PATH. */
export function isInstalled(command: string): boolean {
  const extensions = process.platform === 'win32' ? ['', '.exe', '.cmd', '.bat'] : [''];
  const folders = isAbsolute(command) ? [''] : (process.env.PATH ?? '').split(delimiter).filter(Boolean);
  return folders.some((folder) => extensions.some((extension) => isFile(join(folder, command + extension))));
}

/**
 * Summary: Tells whether sqlcmd has to be told that a script is UTF-8.
 * Notice: The ODBC version on Windows reads files in the code page of the console. The Go version always reads UTF-8 and
 *         rejects the option for it, and is recognized because only it accepts `--version`. Scripts that are not valid
 *         UTF-8 keep the default.
 */
export async function needsUtf8CodePage(command: string, sql: string): Promise<boolean> {
  if (process.platform !== 'win32' || /^[\x00-\x7f]*$/.test(sql) || sql.includes('\ufffd')) {
    return false;
  }

  return new Promise((resolvePromise) => {
    execFile(command, ['--version'], { timeout: CONNECT_TIMEOUT_MS, windowsHide: true }, (error) => resolvePromise(!!error));
  });
}

async function findContainerProblem(type: DatabaseType, name: string): Promise<ConnectionProblem | undefined> {
  let details: ContainerDetails[];

  try {
    details = JSON.parse(await docker('container', 'inspect', name)) as ContainerDetails[];
  } catch (error) {
    return /no such container/i.test((error as Error).message)
      ? { kind: 'changed', message: `The container "${name}" no longer exists.` }
      : { kind: 'dockerDown', message: `Docker is not running, so the container "${name}" cannot be reached.` };
  }

  const actual = describeContainer(details[0])?.type;

  if (actual && actual !== type) {
    return { kind: 'changed', message: `The container "${name}" now runs ${DATABASES[actual].label} instead of ${DATABASES[type].label}.` };
  }

  return details[0].State.Running ? undefined : { kind: 'stopped', message: `The container "${name}" is stopped.` };
}

/**
 * Summary: Checks that a connection still leads to a database of its type.
 * Input: `directory` is the folder that relative database files belong to; `isNew` allows a file that does not exist yet.
 * Output: The first problem found, or undefined when the script can be run.
 * Notice: SQL Server without a port is not contacted, because it may only accept shared memory. sqlcmd reports it when missing.
 */
export async function findProblem(
  connection: SqlConnection,
  directory: string,
  isNew = false,
): Promise<ConnectionProblem | undefined> {
  const { type, executable, container, database, port, host = 'localhost' } = connection;
  const { label, kind, protocol } = DATABASES[type];

  if (container) {
    return findContainerProblem(type, container);
  }

  if (kind === 'file') {
    if (!database) {
      return { kind: 'changed', message: `No ${label} database file is set.` };
    }
    if (database !== MEMORY_DATABASE) {
      const path = resolve(directory, database);
      const actual = await getFileType(path);

      if (actual !== type && (isFile(path) || !isNew)) {
        return {
          kind: 'changed',
          message: !isFile(path) ? `The database file "${database}" no longer exists.` :
            `"${database}" is ${actual ? `a ${DATABASES[actual].label}` : 'not a'} database, not ${label}.`,
        };
      }
    }
  } else if (port) {
    const expected = protocol as Protocol;
    const actual = await identifyServer(host, port, expected);

    if (actual === 'unreachable') {
      return { kind: 'unreachable', message: `No server answers at ${host}:${port}.` };
    }
    if (actual && actual !== expected) {
      return {
        kind: 'changed',
        message: `The server at ${host}:${port} is ${actual === 'other' ? 'not' : `${DATABASES[actual].label}, not`} ${label}.`,
      };
    }
  }

  return isInstalled(executable)
    ? undefined
    : { kind: 'missingClient', message: `The command "${executable}" was not found on this computer.` };
}
