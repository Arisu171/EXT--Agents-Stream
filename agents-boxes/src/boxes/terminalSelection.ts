export interface SelectionPosition {
  start: { x: number; y: number };
  end: { x: number; y: number };
}

export interface BufferLineLike {
  readonly isWrapped: boolean;
  translateToString(trimRight?: boolean, startColumn?: number, endColumn?: number): string;
}

export interface BufferLike {
  getLine(y: number): BufferLineLike | undefined;
}

export interface TerminalSelectionLike {
  readonly cols: number;
  readonly buffer: { readonly active: BufferLike };
  getSelectionPosition(): SelectionPosition | undefined;
  getSelection(): string;
}

const NBSP_RE = /\u00a0/g;
const BOX_DRAWING_RE = /[─━│┃┌┐└┘├┤┬┴┼╭╮╯╰═║╔╗╚╝╠╣╦╩╬]/;
const PROMPT_PREFIX_RE = /^(?:PS\s+[A-Za-z]:|[A-Za-z]:\\[^>]*>|\/[^\s]*\s*[$#%]|\$\s|>\s)/;
const LIST_PREFIX_RE = /^\s*(?:[-*•]\s|\d+[.)]\s)/;
const HARD_END_RE = /[;{}]|=>\s*$/;

/**
 * Summary: Determines whether an unwrapped full-width buffer row likely wrapped at the right margin.
 * Input: currentRaw is the untrimmed text of the row; nextRaw is the untrimmed text of the following row;
 *        cols is the active terminal width in columns.
 * Output: True when the two rows should be joined without inserting a newline.
 * Notice:
 * - Only applies to rows that reach the exact right margin so normal code and log lines keep line breaks.
 */
export function isLikelyMarginWrap(currentRaw: string, nextRaw: string, cols: number): boolean {
  if (cols <= 0) {
    return false;
  }
  const curTrimmed = currentRaw.replace(/\s+$/, '');
  const nextTrimmed = nextRaw.replace(/\s+$/, '');
  if (!curTrimmed || !nextTrimmed) {
    return false;
  }
  if (curTrimmed.length < cols) {
    return false;
  }
  if (HARD_END_RE.test(curTrimmed)) {
    return false;
  }
  if (BOX_DRAWING_RE.test(curTrimmed) || BOX_DRAWING_RE.test(nextTrimmed)) {
    return false;
  }
  if (PROMPT_PREFIX_RE.test(nextTrimmed) || LIST_PREFIX_RE.test(nextTrimmed)) {
    return false;
  }
  return true;
}

/**
 * Summary: Extracts the selected terminal text while unwrapping soft-wrapped and margin-wrapped lines.
 * Input: term is an xterm Terminal-like instance exposing getSelectionPosition and buffer.active.
 * Output: Selected text with logical lines separated by "\n", or an empty string when nothing is selected.
 * Notice:
 * - Preserves trailing spaces at wrap boundaries where the next row has isWrapped === true.
 */
export function extractSelectionText(term: TerminalSelectionLike): string {
  const pos = term.getSelectionPosition();
  if (!pos) {
    return '';
  }
  let start = pos.start;
  let end = pos.end;
  if (start.y > end.y || (start.y === end.y && start.x > end.x)) {
    const tmp = start;
    start = end;
    end = tmp;
  }
  if (start.y === end.y && start.x === end.x) {
    return '';
  }

  const buffer = term.buffer.active;
  const cols = term.cols || 0;
  const lines: string[] = [];
  let prevJoined = false;

  for (let y = start.y; y <= end.y; y++) {
    const line = buffer.getLine(y);
    if (!line) {
      continue;
    }
    const nextLine = y < end.y ? buffer.getLine(y + 1) : undefined;
    const startCol = y === start.y ? start.x : 0;
    const endCol = y === end.y ? end.x : undefined;
    const isFullRowEnd = y < end.y;
    const nextWrapped = !!nextLine?.isWrapped;
    const rawCurrent = isFullRowEnd ? line.translateToString(false, startCol, endCol) : '';
    const rawNext = nextLine ? nextLine.translateToString(false) : '';
    const joinNext = isFullRowEnd && (nextWrapped || (startCol === 0 && isLikelyMarginWrap(rawCurrent, rawNext, cols)));
    const text = joinNext
      ? rawCurrent.replace(NBSP_RE, ' ')
      : line.translateToString(true, startCol, endCol).replace(NBSP_RE, ' ');

    if (y === start.y) {
      lines.push(text);
    } else if (line.isWrapped) {
      lines[lines.length - 1] += text;
    } else if (prevJoined) {
      lines[lines.length - 1] += text;
    } else {
      lines.push(text);
    }
    prevJoined = joinNext && !nextWrapped;
  }

  return lines.join('\n');
}
