import { spawn } from 'child_process';
import { existsSync } from 'fs';
import { mkdir, rename, rm } from 'fs/promises';
import { basename, dirname, isAbsolute, join, parse, relative, sep } from 'path';

/** Summary: Archive formats that can be created. */
export const FORMATS = ['zip', '7z', 'tar.gz', 'tar.xz', 'tar.zst', 'tar'] as const;

/** Notice: Keep in sync with the `when` clauses in the code-explore and easier-codex package.json files. */
const ARCHIVE_PATTERN = /\.(zip|7z|rar|tar|tgz|tbz2?|txz|tzst|tar\.(gz|bz2|xz|zst))$/i;
const NON_TAR_PATTERN = /\.(zip|7z|rar)$/i;
const MAX_STDERR_LENGTH = 2000;

/** Summary: Raised when the user cancels a running task. */
export class CancelledError extends Error {}

/** Notice: Only bsdtar (libarchive) handles zip, 7z, and rar. GNU tar only handles tarballs. */
interface Tar {
  path: string;
  isBsd: boolean;
}

/**
 * Summary: Runs a command and resolves with its standard output.
 * Notice:
 * - No shell is involved, so paths never need quoting.
 * - Only the start of stderr is kept, because tar can print one warning per file.
 * - Settles on `close` rather than `exit`, so files are no longer locked when the caller cleans up.
 */
function run(command: string, args: string[], signal?: AbortSignal, cwd?: string): Promise<string> {
  return new Promise<string>((resolve, reject) => {
    if (signal?.aborted) {
      reject(new CancelledError());
      return;
    }

    const child = spawn(command, args, { cwd, windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] });
    const cancel = () => child.kill();
    let stdout = '';
    let stderr = '';

    signal?.addEventListener('abort', cancel, { once: true });
    child.stdout.setEncoding('utf8').on('data', (data: string) => { stdout += data; });
    child.stderr.setEncoding('utf8').on('data', (data: string) => { stderr = (stderr + data).slice(0, MAX_STDERR_LENGTH); });

    child.on('error', (error) => {
      signal?.removeEventListener('abort', cancel);
      reject(error);
    });

    child.on('close', (code) => {
      signal?.removeEventListener('abort', cancel);

      if (signal?.aborted) {
        reject(new CancelledError());
      } else if (code !== 0) {
        reject(new Error(stderr.trim() || `${basename(command)} exited with code ${code}`));
      } else {
        resolve(stdout);
      }
    });
  });
}

/**
 * Summary: Finds a tar executable able to handle the archive.
 * Notice: On Windows only the system tar is considered, so GNU tar from Git Bash is never picked up from the PATH.
 */
async function findTar(archive: string, customPath?: string): Promise<Tar> {
  let candidates = ['bsdtar', 'tar'];

  if (customPath) {
    candidates = [customPath];
  } else if (process.platform === 'win32') {
    candidates = [join(process.env.SystemRoot ?? 'C:\\Windows', 'System32', 'tar.exe')];
  }

  for (const path of candidates) {
    const version = await run(path, ['--version']).catch(() => undefined);

    if (version === undefined) {
      continue;
    }

    const isBsd = version.includes('bsdtar');

    if (!isBsd && NON_TAR_PATTERN.test(archive)) {
      throw new Error(`bsdtar is required for ${parse(archive).ext} files. Install it (e.g. the "libarchive-tools" package) or set "code-explore.tarPath".`);
    }

    return { path, isBsd };
  }

  throw new Error(`Could not run ${candidates.join(' or ')}. Set "code-explore.tarPath" to a tar executable.`);
}

function isInside(parent: string, child: string): boolean {
  const path = relative(parent, child);
  return path === '' || (path !== '..' && !path.startsWith('..' + sep) && !isAbsolute(path));
}

/** Summary: Returns a path in `directory` that is unused, appending " (n)" to the name when needed. */
export function getUniquePath(directory: string, name: string, extension = ''): string {
  let path = join(directory, name + extension);

  for (let i = 1; existsSync(path); i++) {
    path = join(directory, `${name} (${i})${extension}`);
  }

  return path;
}

/** Summary: Tells whether the path ends with the extension of a format that can be created. */
export function hasWritableExtension(path: string): boolean {
  return FORMATS.some((format) => path.toLowerCase().endsWith('.' + format));
}

/**
 * Summary: Picks the deepest directory containing all sources, and a name for their archive.
 * Input: sources is a non-empty list of absolute paths; isDirectory describes the first one.
 * Output: Throws when the sources are on different drives.
 */
export function getArchiveLocation(
  sources: string[],
  isDirectory: boolean,
): { directory: string; name: string } {
  let directory = dirname(sources[0]);

  while (!sources.every((source) => source !== directory && isInside(directory, source))) {
    if (dirname(directory) === directory) {
      throw new Error('Files on different drives cannot be compressed together.');
    }

    directory = dirname(directory);
  }

  const name = sources.length > 1 ? basename(directory) :
    isDirectory ? basename(sources[0]) : parse(sources[0]).name;

  return { directory, name: name || 'archive' };
}

/**
 * Summary: Compresses the sources into one archive, whose extension decides the format.
 * Input: directory contains every source, and entry names are relative to it.
 * Output: Throws without touching an existing archive when it fails or is cancelled.
 * Notice:
 * - Sources already included by a selected parent folder are skipped.
 * - Entries start with "./" so tar never treats a leading "@" as an archive to include.
 * - The archive is written to a partial file first and only then replaces the destination.
 * - Zip needs an explicit UTF-8 header charset, or non-ASCII names are silently mangled on Windows.
 */
export async function compress(
  sources: string[],
  directory: string,
  archive: string,
  signal?: AbortSignal,
  tarPath?: string,
): Promise<void> {
  if (sources.some((source) => isInside(source, archive))) {
    throw new Error('The archive cannot be saved inside of a folder being compressed.');
  }

  const tar = await findTar(archive, tarPath);

  const entries = sources
    .filter((source) => !sources.some((other) => other !== source && isInside(other, source)))
    .map((source) => './' + relative(directory, source).split(sep).join('/'));

  const partial = join(dirname(archive), `.${process.pid}-${Date.now()}-${basename(archive)}`);

  const args = ['-a', '-cf', partial];

  if (/\.zip$/i.test(archive)) {
    args.push('--options', 'zip:hdrcharset=UTF-8');
  }

  try {
    await run(tar.path, [...args, '--', ...entries], signal, directory);
    await rename(partial, archive);
  } catch (error) {
    await rm(partial, { force: true });
    throw error;
  }
}

/**
 * Summary: Extracts the archive into a new folder inside `directory`.
 * Output: The path of the new folder. The folder is removed again when extraction fails or is cancelled.
 * Notice:
 * - The folder is created non-recursively, so an existing one is never reused or cleaned up.
 * - bsdtar gets a dummy passphrase, so encrypted archives fail instead of waiting for input forever.
 */
export async function extract(
  archive: string,
  directory: string,
  signal?: AbortSignal,
  tarPath?: string,
): Promise<string> {
  const tar = await findTar(archive, tarPath);
  const name = basename(archive).replace(ARCHIVE_PATTERN, '') || 'archive';
  const destination = getUniquePath(directory, name);

  await mkdir(destination);

  const args = ['-xf', archive, '-C', destination];

  if (tar.isBsd) {
    args.push('--passphrase', 'none');
  }

  try {
    await run(tar.path, args, signal);
  } catch (error) {
    await rm(destination, { recursive: true, force: true });

    if (error instanceof Error && /passphrase|encrypt/i.test(error.message)) {
      throw new Error('Password-protected archives are not supported.');
    }

    throw error;
  }

  return destination;
}
