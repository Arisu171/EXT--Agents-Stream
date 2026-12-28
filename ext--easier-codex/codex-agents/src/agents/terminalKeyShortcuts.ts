export const TERMINAL_INTERRUPT_BYTE = 0x03;

export type TerminalShortcutAction =
  | { kind: 'copy' }
  | { kind: 'interrupt' }
  | { kind: 'paste' }
  | { kind: 'clear' }
  | { kind: 'noop' }
  | { kind: 'pass' };

export type TerminalShortcutInput = {
  type: string;
  key: string;
  code?: string;
  ctrlKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
  hasSelection: boolean;
};

function isMod(e: TerminalShortcutInput): boolean {
  return !!(e.ctrlKey || e.metaKey) && !e.altKey;
}

function keyOf(e: Pick<TerminalShortcutInput, 'key' | 'code'>): string {
  const fromKey = String(e.key || '').toLowerCase();
  if (fromKey.length === 1) {
    return fromKey;
  }
  const code = String(e.code || '');
  if (code.startsWith('Key') && code.length === 4) {
    return code.slice(3).toLowerCase();
  }
  if (code === 'Insert') {
    return 'insert';
  }
  return fromKey;
}

/**
 * Summary: Resolves a keyboard event into a terminal host action or pass-through.
 * Input: e describes the DOM keyboard event and whether the terminal currently has a selection.
 * Output: Action descriptor consumed by the webview key handler.
 * Notice:
 * - Ctrl+Z and Ctrl+Shift+Z intentionally pass through to the shell/PTY.
 * - Ctrl+Shift+C and Ctrl+Insert without selection return noop to avoid sending SIGINT or opening external consoles.
 */
export function resolveTerminalShortcut(e: TerminalShortcutInput): TerminalShortcutAction {
  if (!e || e.type !== 'keydown') {
    return { kind: 'pass' };
  }
  const key = keyOf(e);

  if (key === 'insert' && !e.altKey && !e.metaKey) {
    if (e.shiftKey && !e.ctrlKey) {
      return { kind: 'paste' };
    }
    if (e.ctrlKey && !e.shiftKey) {
      return e.hasSelection ? { kind: 'copy' } : { kind: 'noop' };
    }
    return { kind: 'pass' };
  }

  if (!isMod(e)) {
    return { kind: 'pass' };
  }

  if (key === 'c') {
    if (e.shiftKey) {
      return e.hasSelection ? { kind: 'copy' } : { kind: 'noop' };
    }
    if (e.hasSelection) {
      return { kind: 'copy' };
    }
    if (e.ctrlKey) {
      return { kind: 'interrupt' };
    }
    return { kind: 'pass' };
  }

  if (key === 'v') {
    return { kind: 'paste' };
  }

  if (key === 'k' && e.metaKey && !e.ctrlKey && !e.shiftKey) {
    return { kind: 'clear' };
  }

  return { kind: 'pass' };
}

/**
 * Summary: Returns true when a keydown event belongs to the shell and should not bubble to VS Code.
 * Input: e describes the DOM keyboard event.
 * Output: True to stop event propagation after xterm handles the key.
 * Notice:
 * - Leaves Ctrl+Shift chords (except Ctrl+Shift+Z) free for VS Code commands such as Command Palette and DevTools.
 */
export function shouldKeepKeyInTerminal(e: Omit<TerminalShortcutInput, 'hasSelection'>): boolean {
  if (!e || e.type !== 'keydown' || e.altKey) {
    return false;
  }
  const key = keyOf(e);
  if (e.ctrlKey && !e.metaKey && e.shiftKey) {
    return key === 'z' || key === 'c' || key === 'v';
  }
  if (!e.ctrlKey || e.metaKey || e.shiftKey) {
    return false;
  }
  if (key.length === 1 && key >= 'a' && key <= 'z') {
    return true;
  }
  return key === 'backspace'
    || key === 'delete'
    || key === 'arrowleft'
    || key === 'arrowright'
    || key === 'arrowup'
    || key === 'arrowdown'
    || key === 'home'
    || key === 'end'
    || key === '['
    || key === ']'
    || key === '\\';
}
