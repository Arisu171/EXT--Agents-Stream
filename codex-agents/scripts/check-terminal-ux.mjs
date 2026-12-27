import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import path from 'node:path';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

const Module = require('node:module');
const origLoad = Module._load;
Module._load = function (request, parent, isMain) {
  if (request === 'vscode') {
    return {
      Uri: {
        joinPath: (base, ...parts) => ({ fsPath: path.join(base.fsPath || base, ...parts), toString: () => 'vscode-resource://test/' + parts.join('/') }),
      },
    };
  }
  return origLoad.apply(this, arguments);
};

const { extractSelectionText, isLikelyMarginWrap } = require(path.join(root, 'out', 'agents', 'terminalSelection.js'));
const {
  collectLogicalLine,
  detectLinksInText,
  offsetToBufferPos,
  parseFileLinkTarget,
  trimUrlTrailing,
} = require(path.join(root, 'out', 'agents', 'terminalLinks.js'));
const { buildChatTerminalHtml } = require(path.join(root, 'out', 'agents', 'chatTerminalHtml.js'));

function makeLine(text, isWrapped = false) {
  return {
    isWrapped,
    translateToString(trimRight = false, startCol = 0, endCol = undefined) {
      const slice = text.slice(startCol, endCol);
      return trimRight ? slice.replace(/\s+$/, '') : slice;
    },
  };
}

function makeTerm(rows, pos, cols = 20) {
  return {
    cols,
    buffer: {
      active: {
        length: rows.length,
        getLine: (y) => rows[y],
      },
    },
    getSelectionPosition: () => pos,
    getSelection: () => '',
  };
}

// 1. Soft-wrapped sentence with trailing space preserved
{
  const term = makeTerm([
    makeLine('Hello world this is ', false),
    makeLine('a wrapped sentence. ', true),
  ], { start: { x: 0, y: 0 }, end: { x: 19, y: 1 } }, 20);
  assert.equal(extractSelectionText(term), 'Hello world this is a wrapped sentence.');
}

// 2. Soft-wrapped mid-word sentence (no newline inserted)
{
  const term = makeTerm([
    makeLine('abcdefghijklmnopqrst', false),
    makeLine('uvwxyz              ', true),
  ], { start: { x: 0, y: 0 }, end: { x: 6, y: 1 } }, 20);
  assert.equal(extractSelectionText(term), 'abcdefghijklmnopqrstuvwxyz');
}

// 3. Margin-wrapped unwrapped rows from ConPTY joined cleanly
{
  const term = makeTerm([
    makeLine('12345678901234567890', false),
    makeLine('continues here      ', false),
  ], { start: { x: 0, y: 0 }, end: { x: 14, y: 1 } }, 20);
  assert.equal(isLikelyMarginWrap('12345678901234567890', 'continues here      ', 20), true);
  assert.equal(extractSelectionText(term), '12345678901234567890continues here');
}

// 4. Hard-broken lines (code, prompts, short lines) keep newlines
{
  const term = makeTerm([
    makeLine('line one            ', false),
    makeLine('line two            ', false),
  ], { start: { x: 0, y: 0 }, end: { x: 8, y: 1 } }, 20);
  assert.equal(extractSelectionText(term), 'line one\nline two');
  assert.equal(isLikelyMarginWrap('const x = foo(a, b);', 'const y = bar(c, d);', 20), false);
  assert.equal(isLikelyMarginWrap('12345678901234567890', 'PS C:\\Users\\test>', 20), false);
  assert.equal(isLikelyMarginWrap('12345678901234567890', '- list item', 20), false);
}

// 5. Reversed selection normalized properly
{
  const term = makeTerm([
    makeLine('Hello world this is ', false),
    makeLine('reversed.           ', true),
  ], { start: { x: 9, y: 1 }, end: { x: 0, y: 0 } }, 20);
  assert.equal(extractSelectionText(term), 'Hello world this is reversed.');
}

// 6. Link detection (URLs, trailing punctuation, balanced parens, file paths, wrapped URLs)
assert.equal(trimUrlTrailing('https://example.com/a.'), 'https://example.com/a');
assert.equal(trimUrlTrailing('https://en.wikipedia.org/wiki/Foo_(bar))'), 'https://en.wikipedia.org/wiki/Foo_(bar)');
assert.deepEqual(parseFileLinkTarget('src/app.ts:42:7'), { path: 'src/app.ts', line: 42, col: 7 });
assert.deepEqual(parseFileLinkTarget('C:\\proj\\main.py(12,3)'), { path: 'C:\\proj\\main.py', line: 12, col: 3 });

{
  const links = detectLinksInText('See https://example.com/docs?a=1 and E:\\repo\\src\\index.ts:15:3 or ./foo/bar.js:8');
  assert.equal(links.length, 3);
  assert.equal(links[0].kind, 'url');
  assert.equal(links[0].url, 'https://example.com/docs?a=1');
  assert.equal(links[1].kind, 'file');
  assert.equal(links[1].path, 'E:\\repo\\src\\index.ts');
  assert.equal(links[1].line, 15);
  assert.equal(links[1].col, 3);
  assert.equal(links[2].kind, 'file');
  assert.equal(links[2].path, './foo/bar.js');
  assert.equal(links[2].line, 8);
}

// 7. Wrapped URL maps to exact 1-based inclusive ILink.range
{
  const buffer = {
    length: 2,
    getLine: (y) => [
      makeLine('Go https://example.c', false),
      makeLine('om/path/page        ', true),
    ][y],
  };
  const logical = collectLogicalLine(buffer, 2);
  assert.equal(logical.text, 'Go https://example.com/path/page');
  const links = detectLinksInText(logical.text);
  assert.equal(links.length, 1);
  assert.deepEqual(offsetToBufferPos(logical.segments, links[0].startIndex), { x: 4, y: 1 });
  assert.deepEqual(offsetToBufferPos(logical.segments, links[0].endIndex - 1), { x: 12, y: 2 });
}

// 8. Generated webview HTML script parses cleanly and suppresses default context menu
{
  const html = buildChatTerminalHtml({
    webview: {
      cspSource: 'vscode-webview:',
      asWebviewUri: (u) => u.toString(),
    },
    extensionUri: { fsPath: root },
  });
  assert.ok(html.includes('preventDefaultContextMenuItems'), 'must suppress VS Code default Cut/Copy/Paste menu');
  assert.ok(html.includes('id="term-context-menu"'), 'must include custom terminal context menu');
  const scripts = [...html.matchAll(/<script[^>]*>([\s\S]*?)<\/script>/g)];
  const inlineScript = scripts.map((m) => m[1]).find((s) => s.trim().length > 0);
  assert.ok(inlineScript, 'must contain inline script');
  new vm.Script(inlineScript, { filename: 'chatTerminalHtml.inline.js' });
}

console.log('terminal ux checks: ok');
