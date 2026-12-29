import { existsSync } from 'fs';
import { mkdir, readFile, writeFile } from 'fs/promises';
import { dirname, join } from 'path';

const FOLDER = '.easier';
const SHARED_FILE = 'config.json';
const LOCAL_FILE = 'local.json';
const VERSION = 1;

type Fields = Record<string, unknown>;

/** Summary: A part of the project config: what can be shared, and what stays on this computer. */
export interface ConfigSection {
  shared?: Fields;
  local?: Fields;
}

/** Summary: Raised when the user has to correct the config. `file` is the one to open, when it is known. */
export class ConfigError extends Error {
  constructor(message: string, readonly file?: string) {
    super(message);
  }
}

export function getConfigPath(directory: string): string {
  return join(directory, FOLDER, SHARED_FILE);
}

function getLocalPath(directory: string): string {
  return join(directory, FOLDER, LOCAL_FILE);
}

/** Summary: Returns the closest folder with a project config, starting at the given one and going up. */
export function findConfigDirectory(start: string): string | undefined {
  for (let directory = start; ; directory = dirname(directory)) {
    if (existsSync(getConfigPath(directory)) || existsSync(getLocalPath(directory))) {
      return directory;
    }
    if (dirname(directory) === directory) {
      return undefined;
    }
  }
}

function isFields(value: unknown): value is Fields {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

async function readText(path: string): Promise<string | undefined> {
  try {
    return await readFile(path, 'utf8');
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === 'ENOENT') {
      return undefined;
    }
    throw error;
  }
}

/** Summary: Reads one of the two files. Notice: The text of the file is never quoted, because it can hold a password. */
async function readConfig(path: string): Promise<Fields | undefined> {
  const text = await readText(path);

  if (!text?.trim()) {
    return undefined;
  }

  let config: unknown;
  try {
    config = JSON.parse(text.replace(/^\uFEFF/, ''));
  } catch {
    throw new ConfigError(`"${path}" is not valid JSON. Comments and trailing commas are not supported.`, path);
  }

  if (!isFields(config)) {
    throw new ConfigError(`"${path}" has to contain a JSON object.`, path);
  }

  if (typeof config.version === 'number' && config.version > VERSION) {
    throw new ConfigError(`"${path}" was written by a newer version of Easier Codex.`, path);
  }

  return config;
}

function getSection(config: Fields | undefined, name: string, path: string): Fields | undefined {
  const section = config?.[name] ?? undefined;

  if (section !== undefined && !isFields(section)) {
    throw new ConfigError(`"${name}" in "${path}" has to be a JSON object.`, path);
  }

  return section;
}

/** Summary: Reads a section from both files of a project. */
export async function readSection(directory: string, name: string): Promise<ConfigSection> {
  const [sharedPath, localPath] = [getConfigPath(directory), getLocalPath(directory)];
  const [shared, local] = await Promise.all([readConfig(sharedPath), readConfig(localPath)]);
  return { shared: getSection(shared, name, sharedPath), local: getSection(local, name, localPath) };
}

/** Summary: Keeps the local file out of git, without touching other lines of an existing ignore file. */
async function ignoreLocalFile(directory: string): Promise<void> {
  const path = join(directory, FOLDER, '.gitignore');
  const text = await readText(path) ?? '';

  if (!text.split(/\r?\n/).some((line) => line.trim() === LOCAL_FILE)) {
    await writeFile(path, `${text}${text && !text.endsWith('\n') ? '\n' : ''}${LOCAL_FILE}\n`);
  }
}

/**
 * Summary: Replaces a section in both files, and leaves the other sections as they are.
 * Notice:
 * - A file that cannot be read is not overwritten.
 * - The local file is ignored by git before it is written, and only created when there is something to put into it.
 */
export async function writeSection(directory: string, name: string, { shared, local }: ConfigSection): Promise<void> {
  const [sharedPath, localPath] = [getConfigPath(directory), getLocalPath(directory)];
  const [sharedConfig, localConfig] = await Promise.all([readConfig(sharedPath), readConfig(localPath)]);
  const format = (config: Fields) => `${JSON.stringify(config, null, 2)}\n`;

  await mkdir(join(directory, FOLDER), { recursive: true });
  await ignoreLocalFile(directory);

  if (localConfig || Object.keys(local ?? {}).length) {
    await writeFile(localPath, format({ ...localConfig, [name]: local ?? {} }), { mode: 0o600 });
  }

  await writeFile(sharedPath, format({ version: VERSION, ...sharedConfig, [name]: shared ?? {} }));
}
