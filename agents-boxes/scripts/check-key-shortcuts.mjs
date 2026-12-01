import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const {
  resolveTerminalShortcut,
  TERMINAL_INTERRUPT_BYTE,
} = require(path.join(root, 'out', 'boxes', 'terminalKeyShortcuts.js'));

function check(label, input, expected) {
  const got = resolveTerminalShortcut(input);
  assert.deepEqual(got, expected, label);
}

const base = {
  type: 'keydown',
  key: '',
  ctrlKey: true,
  metaKey: false,
  shiftKey: false,
  altKey: false,
  hasSelection: false,
};

check('ctrl+c with selection copies', { ...base, key: 'c', hasSelection: true }, { kind: 'copy' });
check('ctrl+c without selection interrupts', { ...base, key: 'c', hasSelection: false }, { kind: 'interrupt' });
check('ctrl+v pastes', { ...base, key: 'v' }, { kind: 'paste' });
check('ctrl+z passes to terminal', { ...base, key: 'z' }, { kind: 'pass' });
check('ctrl+shift+z passes to terminal', { ...base, key: 'z', shiftKey: true }, { kind: 'pass' });
check('plain c passes', { ...base, key: 'c', ctrlKey: false }, { kind: 'pass' });
check('keyup ignored', { ...base, type: 'keyup', key: 'v' }, { kind: 'pass' });
check('cmd+c with selection copies', { ...base, key: 'c', ctrlKey: false, metaKey: true, hasSelection: true }, { kind: 'copy' });
check('cmd+c without selection passes', { ...base, key: 'c', ctrlKey: false, metaKey: true, hasSelection: false }, { kind: 'pass' });
check('KeyV code pastes', { ...base, key: 'Process', code: 'KeyV' }, { kind: 'paste' });

assert.equal(TERMINAL_INTERRUPT_BYTE, 0x03);

console.log('terminal key shortcuts: ok');
