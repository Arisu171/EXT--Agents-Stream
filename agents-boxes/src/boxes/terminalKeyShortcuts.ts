export const TERMINAL_INTERRUPT_BYTE = 0x03;

export type TerminalShortcutAction =
  | { kind: 'copy' }
  | { kind: 'interrupt' }
  | { kind: 'paste' }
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

function keyOf(e: TerminalShortcutInput): string {
  const fromKey = String(e.key || '').toLowerCase();
  if (fromKey.length === 1) {
    return fromKey;
  }
  const code = String(e.code || '');
  if (code.startsWith('Key') && code.length === 4) {
    return code.slice(3).toLowerCase();
  }
  return fromKey;
}

export function resolveTerminalShortcut(e: TerminalShortcutInput): TerminalShortcutAction {
  if (e.type !== 'keydown' || !isMod(e)) {
    return { kind: 'pass' };
  }
  const key = keyOf(e);
  if (key === 'c' && !e.shiftKey) {
    if (e.hasSelection) {
      return { kind: 'copy' };
    }
    if (e.ctrlKey) {
      return { kind: 'interrupt' };
    }
    return { kind: 'pass' };
  }
  if (key === 'v' && !e.shiftKey) {
    return { kind: 'paste' };
  }
  return { kind: 'pass' };
}
