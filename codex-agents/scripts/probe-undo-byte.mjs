import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const htmlJs = fs.readFileSync(path.join(root, 'out', 'agents', 'chatTerminalHtml.js'), 'utf8');
const panelJs = fs.readFileSync(path.join(root, 'out', 'agents', 'chatTerminalPanel.js'), 'utf8');
const shortcutsJs = fs.readFileSync(path.join(root, 'out', 'agents', 'terminalKeyShortcuts.js'), 'utf8');

assert.ok(!htmlJs.includes('performWordUndo'), 'webview must not word-undo');
assert.ok(!htmlJs.includes('performWordRedo'), 'webview must not word-redo');
assert.ok(!htmlJs.includes('runTerminalUndo'), 'webview must not handle host undo');
assert.ok(!htmlJs.includes('runTerminalRedo'), 'webview must not handle host redo');
assert.ok(!htmlJs.includes('takeLastWord'), 'webview must not track line words');
assert.ok(!panelJs.includes('runTerminalUndo'), 'panel must not post runTerminalUndo');
assert.ok(!panelJs.includes('runTerminalRedo'), 'panel must not post runTerminalRedo');
assert.ok(!panelJs.includes('sendUndoToActive'), 'panel must not expose sendUndoToActive');
assert.ok(!shortcutsJs.includes("kind: 'undo'"), 'shortcuts must not claim undo');
assert.ok(!shortcutsJs.includes("kind: 'redo'"), 'shortcuts must not claim redo');
console.log('undo pass-through probe: ok');
