import type { BufferLike, BufferLineLike } from './terminalSelection';

export interface LogicalLineSegment {
  y: number;
  startOffset: number;
  endOffset: number;
}

export interface LogicalLine {
  text: string;
  startY: number;
  endY: number;
  segments: LogicalLineSegment[];
}

export interface DetectedTerminalLink {
  kind: 'url' | 'file';
  text: string;
  startIndex: number;
  endIndex: number;
  url?: string;
  path?: string;
  line?: number;
  col?: number;
}

const URL_RE = /\b(?:https?:\/\/|mailto:|file:\/\/)[^\s<>"'`]+/gi;
const FILE_PATH_RE = /(?:^|[\s"'`([<,=])((?:[A-Za-z]:[\\/][^\s"'`<>|*?()]+|(?:\.\.?[\\/]|\/)[^\s"'`<>|*?()]+|[A-Za-z0-9_.-]+(?:[\\/][A-Za-z0-9_.-]+)+\.[A-Za-z0-9]{1,12}|[A-Za-z0-9_.-]+\.[A-Za-z0-9]{1,12}(?::\d+(?::\d+)?|\(\d+(?:,\s*\d+)?\)))(?::(\d+)(?::(\d+))?|\((\d+)(?:,\s*(\d+))?\))?)/g;
const TRAILING_PUNCT_RE = /[.,;:!?'"]$/;

/**
 * Summary: Strips trailing sentence punctuation and unmatched closing brackets from a matched URL.
 * Input: raw is the candidate URL substring.
 * Output: Cleaned URL string.
 * Notice: None.
 */
export function trimUrlTrailing(raw: string): string {
  let out = raw;
  while (out.length > 0) {
    if (TRAILING_PUNCT_RE.test(out)) {
      out = out.slice(0, -1);
      continue;
    }
    const last = out[out.length - 1];
    if (last === ')' || last === ']' || last === '}') {
      const open = last === ')' ? '(' : last === ']' ? '[' : '{';
      let opens = 0;
      let closes = 0;
      for (const ch of out) {
        if (ch === open) { opens++; }
        else if (ch === last) { closes++; }
      }
      if (closes > opens) {
        out = out.slice(0, -1);
        continue;
      }
    }
    break;
  }
  return out;
}

/**
 * Summary: Parses an optional :line:col or (line,col) suffix from a file link string.
 * Input: raw is the matched file path token.
 * Output: Parsed path plus optional 1-based line and column numbers.
 * Notice: None.
 */
export function parseFileLinkTarget(raw: string): { path: string; line?: number; col?: number } {
  let cleaned = raw.trim().replace(/[.,;]+$/, '');
  let m = /^(.*?):(\d+):(\d+)$/.exec(cleaned);
  if (m) {
    return { path: m[1], line: Number(m[2]), col: Number(m[3]) };
  }
  m = /^(.*?):(\d+)$/.exec(cleaned);
  if (m) {
    return { path: m[1], line: Number(m[2]) };
  }
  m = /^(.*?)\((\d+),\s*(\d+)\)$/.exec(cleaned);
  if (m) {
    return { path: m[1], line: Number(m[2]), col: Number(m[3]) };
  }
  m = /^(.*?)\((\d+)\)$/.exec(cleaned);
  if (m) {
    return { path: m[1], line: Number(m[2]) };
  }
  cleaned = cleaned.replace(/:$/, '');
  return { path: cleaned };
}

/**
 * Summary: Collects the full soft-wrapped logical line containing bufferLineNumber (1-based).
 * Input: buffer is the active xterm buffer; bufferLineNumber is 1-based as passed to ILinkProvider.provideLinks.
 * Output: Logical line text and segment offsets, or undefined if the row does not exist.
 * Notice:
 * - Preserves trailing spaces on wrapped rows so URLs and paths split at the margin stay intact.
 */
export function collectLogicalLine(buffer: BufferLike & { readonly length: number }, bufferLineNumber: number): LogicalLine | undefined {
  const rowIndex = bufferLineNumber - 1;
  if (rowIndex < 0 || rowIndex >= buffer.length) {
    return undefined;
  }
  let startY = rowIndex;
  while (startY > 0) {
    const line: BufferLineLike | undefined = buffer.getLine(startY);
    if (!line?.isWrapped) {
      break;
    }
    startY--;
  }
  let endY = rowIndex;
  while (endY + 1 < buffer.length) {
    const next: BufferLineLike | undefined = buffer.getLine(endY + 1);
    if (!next?.isWrapped) {
      break;
    }
    endY++;
  }

  let text = '';
  const segments: LogicalLineSegment[] = [];
  for (let y = startY; y <= endY; y++) {
    const line = buffer.getLine(y);
    if (!line) {
      continue;
    }
    const piece = line.translateToString(y === endY);
    const startOffset = text.length;
    text += piece;
    segments.push({ y, startOffset, endOffset: text.length });
  }
  return { text, startY, endY, segments };
}

/**
 * Summary: Finds URL and local file links within a logical line string.
 * Input: text is the unwrapped logical line text.
 * Output: Non-overlapping links sorted by startIndex.
 * Notice:
 * - File path matching skips ranges already claimed by URLs.
 */
export function detectLinksInText(text: string): DetectedTerminalLink[] {
  const links: DetectedTerminalLink[] = [];
  if (!text) {
    return links;
  }

  const overlaps = (s: number, e: number): boolean =>
    links.some((l) => s < l.endIndex && e > l.startIndex);

  URL_RE.lastIndex = 0;
  let m: RegExpExecArray | null;
  while ((m = URL_RE.exec(text)) !== null) {
    const trimmed = trimUrlTrailing(m[0]);
    if (!trimmed) {
      continue;
    }
    links.push({
      kind: 'url',
      text: trimmed,
      url: trimmed,
      startIndex: m.index,
      endIndex: m.index + trimmed.length,
    });
  }

  FILE_PATH_RE.lastIndex = 0;
  while ((m = FILE_PATH_RE.exec(text)) !== null) {
    const full = m[0];
    const token = m[1];
    if (!token) {
      continue;
    }
    const startIndex = m.index + full.indexOf(token);
    const endIndex = startIndex + token.length;
    if (overlaps(startIndex, endIndex)) {
      continue;
    }
    if (/^(?:https?|mailto|file):\/\//i.test(token)) {
      continue;
    }
    if (/^\/[0-9/.-]+$/.test(token) && !/\.[A-Za-z0-9]{1,12}$/.test(token)) {
      continue;
    }
    const parsed = parseFileLinkTarget(token);
    if (!parsed.path || parsed.path === '.' || parsed.path === '..' || parsed.path === '/') {
      continue;
    }
    links.push({
      kind: 'file',
      text: token,
      path: parsed.path,
      line: parsed.line,
      col: parsed.col,
      startIndex,
      endIndex,
    });
  }

  links.sort((a, b) => a.startIndex - b.startIndex);
  return links;
}

/**
 * Summary: Maps a 0-based inclusive character offset inside a LogicalLine to a 1-based xterm buffer cell position.
 * Input: segments are from collectLogicalLine; offset is 0-based inclusive.
 * Output: 1-based inclusive { x, y } position compatible with xterm ILink.range.
 * Notice:
 * - For a match [startIndex, endIndex), call with startIndex and endIndex - 1.
 */
export function offsetToBufferPos(
  segments: LogicalLineSegment[],
  offset: number,
): { x: number; y: number } {
  for (const seg of segments) {
    if (offset < seg.endOffset) {
      return {
        x: Math.max(1, offset - seg.startOffset + 1),
        y: seg.y + 1,
      };
    }
  }
  const last = segments[segments.length - 1];
  return {
    x: Math.max(1, (last ? offset - last.startOffset : offset) + 1),
    y: (last ? last.y : 0) + 1,
  };
}
