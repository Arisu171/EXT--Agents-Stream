import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const {
  resolveTerminalShortcut,
  shouldKeepKeyInTerminal,
  TERMINAL_INTERRUPT_BYTE,
} = require(path.join(root, 'out', 'agents', 'terminalKeyShortcuts.js'));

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
check('ctrl+shift+c with selection copies', { ...base, key: 'C', shiftKey: true, hasSelection: true }, { kind: 'copy' });
check('ctrl+shift+c without selection is noop', { ...base, key: 'C', shiftKey: true, hasSelection: false }, { kind: 'noop' });
check('ctrl+v pastes', { ...base, key: 'v' }, { kind: 'paste' });
check('ctrl+shift+v pastes', { ...base, key: 'V', shiftKey: true }, { kind: 'paste' });
check('ctrl+insert with selection copies', { ...base, key: 'Insert', code: 'Insert', hasSelection: true }, { kind: 'copy' });
check('ctrl+insert without selection is noop', { ...base, key: 'Insert', code: 'Insert', hasSelection: false }, { kind: 'noop' });
check('shift+insert pastes', { ...base, key: 'Insert', code: 'Insert', ctrlKey: false, shiftKey: true }, { kind: 'paste' });
check('cmd+k clears on mac', { ...base, key: 'k', ctrlKey: false, metaKey: true }, { kind: 'clear' });
check('ctrl+k passes to shell', { ...base, key: 'k' }, { kind: 'pass' });
check('ctrl+z passes to terminal', { ...base, key: 'z' }, { kind: 'pass' });
check('ctrl+shift+z passes to terminal', { ...base, key: 'z', shiftKey: true }, { kind: 'pass' });
check('plain c passes', { ...base, key: 'c', ctrlKey: false }, { kind: 'pass' });
check('keyup ignored', { ...base, type: 'keyup', key: 'v' }, { kind: 'pass' });
check('cmd+c with selection copies', { ...base, key: 'c', ctrlKey: false, metaKey: true, hasSelection: true }, { kind: 'copy' });
check('cmd+c without selection passes', { ...base, key: 'c', ctrlKey: false, metaKey: true, hasSelection: false }, { kind: 'pass' });
check('KeyV code pastes', { ...base, key: 'Process', code: 'KeyV' }, { kind: 'paste' });

assert.equal(shouldKeepKeyInTerminal({ ...base, key: 'p' }), true, 'ctrl+p stays in terminal');
assert.equal(shouldKeepKeyInTerminal({ ...base, key: 'w' }), true, 'ctrl+w stays in terminal');
assert.equal(shouldKeepKeyInTerminal({ ...base, key: 'k' }), true, 'ctrl+k stays in terminal');
assert.equal(shouldKeepKeyInTerminal({ ...base, key: 'P', shiftKey: true }), false, 'ctrl+shift+p bubbles to VS Code');
assert.equal(shouldKeepKeyInTerminal({ ...base, key: 'Z', shiftKey: true }), true, 'ctrl+shift+z stays in terminal');
assert.equal(shouldKeepKeyInTerminal({ ...base, key: 'Backspace' }), true, 'ctrl+backspace stays in terminal');
assert.equal(shouldKeepKeyInTerminal({ ...base, key: 'h', ctrlKey: false, altKey: true }), false, 'alt+h bubbles');

assert.equal(TERMINAL_INTERRUPT_BYTE, 0x03);

console.log('terminal key shortcuts: ok');
