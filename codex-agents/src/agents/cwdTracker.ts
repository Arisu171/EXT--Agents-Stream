import * as fs from 'fs';
import * as os from 'os';
import * as path from 'path';

const ANSI_CSI = /\x1b\[[0-9;?]*[ -/]*[@-~]/g;
const ANSI_OSC = /\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)/g;

export function isAbsoluteFsPath(p: string): boolean {
  if (!p) {
    return false;
  }
  if (process.platform === 'win32') {
    return /^[A-Za-z]:[\\/]/.test(p) || p.startsWith('\\\\');
  }
  return p.startsWith('/');
}

/**
 * Summary: Reads the latest working directory that a shell reported in its output.
 * Input: `chunk` is raw PTY output; `isCmd` enables the bare `C:\path>` prompt of cmd.exe.
 * Output: The reported directory, or `currentCwd` when the chunk reports none.
 * Notice: The cmd.exe prompt is only trusted for cmd sessions, since other output can look like it.
 */
export function extractCwdFromOutput(chunk: string, currentCwd: string, isCmd = false): string {
  let cwd = currentCwd;

  const osc633 = /(?:\x1b|\x9d)]633;P;Cwd=([^\x07\x1b]+)(?:\x07|\x1b\\)/g;
  let m: RegExpExecArray | null;
  while ((m = osc633.exec(chunk)) !== null) {
    const next = sanitizeCwd(m[1]);
    if (next) {
      cwd = next;
    }
  }

  const osc7 = /(?:\x1b|\x9d)]7;([^\x07\x1b]+)(?:\x07|\x1b\\)/g;
  while ((m = osc7.exec(chunk)) !== null) {
    const next = cwdFromFileUrl(m[1]);
    if (next) {
      cwd = next;
    }
  }

  const msysTitle = /\x1b][02];(?:MINGW|MSYS|UCRT|CLANG)\w*:(\/[^\x07\x1b]*)(?:\x07|\x1b\\)/g;
  while ((m = msysTitle.exec(chunk)) !== null) {
    cwd = resolveDirectory(m[1], cwd) ?? cwd;
  }

  const plain = chunk.replace(ANSI_OSC, '').replace(ANSI_CSI, '');
  const psPrompt = /(?:^|[\r\n])(?:\([^()\r\n]+\)\s*)*PS\s+([A-Za-z]:[^>\r\n]+?)>\s*/g;
  while ((m = psPrompt.exec(plain)) !== null) {
    const next = sanitizeCwd(m[1]);
    if (next) {
      cwd = next;
    }
  }

  if (isCmd) {
    const cmdPrompt = /(?:^|[\r\n])(?:\([^()\r\n]+\)\s*)*([A-Za-z]:\\[^<>:"|?*\r\n]*)>/g;
    while ((m = cmdPrompt.exec(plain)) !== null) {
      cwd = resolveDirectory(m[1], cwd) ?? cwd;
    }
  }

  return cwd;
}

/**
 * Summary: Predicts the working directory after a launch template's commands ran.
 * Input: `commands` are shell lines; `initialCwd` is where the shell starts.
 * Output: The directory after following every `cd` style command whose target exists.
 * Notice: Templates often start an agent right after `cd`, so no prompt is printed that would report it.
 */
export function cwdAfterCommands(commands: readonly string[], initialCwd: string): string {
  let cwd = initialCwd;
  for (const command of commands) {
    for (const statement of command.match(/(?:"[^"]*"|'[^']*'|[^;&|\r\n"'])+/g) ?? []) {
      const change = /^(?:cd|chdir|set-location|sl|pushd|push-location)(?:\s+(?:\/d|--|-path|-literalpath))*\s+(.+)$/i
        .exec(statement.trim());
      if (change) {
        cwd = resolveDirectory(change[1].trim().replace(/^(['"])(.*)\1$/, '$2'), cwd) ?? cwd;
      }
    }
  }
  return cwd;
}

function resolveDirectory(target: string, base: string): string | undefined {
  let expanded = target.replace(/^~(?=$|[\\/])/, () => os.homedir());
  if (process.platform === 'win32') {
    expanded = expanded.replace(/^\/([A-Za-z])(?=$|\/)/, '$1:/');
  }
  const resolved = path.resolve(base, expanded);
  try {
    return fs.statSync(resolved).isDirectory() ? resolved : undefined;
  } catch {
    return undefined;
  }
}

function cwdFromFileUrl(raw: string): string | undefined {
  const trimmed = raw.trim();
  if (!trimmed.startsWith('file://')) {
    return sanitizeCwd(trimmed);
  }
  try {
    let rest = trimmed.slice('file://'.length);
    if (rest.startsWith('/')) {
      rest = rest.slice(1);
    }
    const slash = rest.indexOf('/');
    if (slash > 0 && /^[A-Za-z]:/.test(rest.slice(slash + 1))) {
      rest = rest.slice(slash + 1);
    }
    return sanitizeCwd(decodeURIComponent(rest));
  } catch {
    return undefined;
  }
}

function sanitizeCwd(raw: string): string | undefined {
  const cleaned = raw
    .replace(ANSI_CSI, '')
    .replace(ANSI_OSC, '')
    .trim()
    .replace(/^['"]|['"]$/g, '');
  if (!cleaned || /[\r\n\x00]/.test(cleaned)) {
    return undefined;
  }
  if (!isAbsoluteFsPath(cleaned)) {
    return undefined;
  }
  try {
    return path.resolve(cleaned);
  } catch {
    return undefined;
  }
}
