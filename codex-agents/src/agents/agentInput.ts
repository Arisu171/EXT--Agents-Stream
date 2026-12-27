import * as path from 'path';

const PASTE_START = '\x1b[200~';
const PASTE_END = '\x1b[201~';
const MAX_QUOTED_LINES = 60;

export interface ReviewNote {
  path: string;
  note: string;
  startLine: number;
  endLine: number;
  removed: string[];
  added: string[];
}

/**
 * Summary: Encodes text so that any terminal program receives it as typed but unsent input.
 * Input: `bracketedPaste` tells whether the running program enabled bracketed paste (DECSET 2004).
 * Output: The bytes to write to the PTY. They never contain a key that submits or completes.
 * Notice:
 * - Bracketed paste is the one input path that agent CLIs share: it keeps line breaks inside the prompt.
 * - Line breaks are sent as LF. On Windows a CR reaches some programs as the Enter key even inside a paste,
 *   which could submit the prompt or confirm a dialog that happens to be open.
 * - Codex on Windows drops line breaks and tabs from a paste, so each break follows a space and tabs become
 *   spaces. The parts then stay apart in every program.
 * - Programs without it would treat a line break as Enter, so the text is joined into one line.
 * - Control characters are removed first, or pasted code could close the paste early and press keys.
 */
export function encodeForPrompt(text: string, bracketedPaste: boolean): string {
  const clean = text
    .replace(/\r\n?/g, '\n')
    .replace(/\t/g, '    ')
    .replace(/[\u0000-\u0008\u000b-\u001f\u007f-\u009f]/g, '');
  if (bracketedPaste) {
    return PASTE_START + clean.replace(/\n/g, ' \n') + PASTE_END;
  }
  return clean.replace(/\s*\n\s*/g, ' ');
}

/**
 * Summary: Writes a path the way agents and shells both accept it.
 * Output: Relative to `cwd` when inside it, with forward slashes, quoted when it holds unusual characters.
 * Notice: No leading "@" is added, because it opens a completion popup in some agent CLIs.
 */
export function formatPath(filePath: string, cwd: string | undefined): string {
  const relative = cwd ? path.relative(cwd, filePath) : '';
  const isInside = relative !== '' && !path.isAbsolute(relative) && relative.split(path.sep)[0] !== '..';
  const shown = (isInside ? relative : filePath).split(path.sep).join('/');
  return /^[\p{L}\p{N}_./:~+-]+$/u.test(shown) ? shown : `"${shown}"`;
}

export function formatPaths(filePaths: readonly string[], cwd: string | undefined): string {
  return filePaths.map((filePath) => `${formatPath(filePath, cwd)} `).join('');
}

/**
 * Summary: Formats a review note as a prompt: location, request, and the change it is about.
 * Notice: Long changes are left out, since the agent can read them at the given lines.
 */
export function formatReviewNote(review: ReviewNote, cwd: string | undefined): string {
  const { note, startLine, endLine, removed, added } = review;
  const lines = endLine > startLine ? `${startLine}-${endLine}` : `${startLine}`;
  const parts = [`${formatPath(review.path, cwd)}:${lines}`, note];
  if (removed.length + added.length <= MAX_QUOTED_LINES) {
    parts.push('```diff', ...removed.map((line) => `-${line}`), ...added.map((line) => `+${line}`), '```');
  }
  return `${parts.join('\n')}\n`;
}
