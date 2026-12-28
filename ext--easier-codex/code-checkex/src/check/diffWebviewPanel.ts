
import * as vscode from 'vscode';
import { DiffManager } from './diffManager';
import { Hunk } from './hunkCalculator';
import { fromLf, toLf } from './eol';
import { detectLanguageId } from './language';

export const DIFF_EDITOR_VIEW_TYPE = 'code-checkex.diffEditor';

const ICON_UNDO = '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/></svg>';

type IncomingMsg =
  | { type: 'ready' }
  | { type: 'acceptHunk'; newOriginal: string; newCurrent: string }
  | { type: 'rejectHunk'; newOriginal: string; newCurrent: string }
  | { type: 'editModified'; newCurrent: string }
  | { type: 'acceptAll' }
  | { type: 'rejectAll' }
  | { type: 'undoBlock' }
  | { type: 'undoFile' }
  | { type: 'reviewNote'; note: string; startLine: number; endLine: number; removed: string[]; added: string[] }
  | { type: 'nextFile' }
  | { type: 'prevFile' }
  | { type: 'save' }
  | { type: 'undo' }
  | { type: 'redo' }
  | { type: 'cursor'; line: number; column: number; topLine?: number };

interface NavPayload {
  currentIdx: number;
  total: number;
  undo: { block?: string; file?: string };
}

export class DiffEditorProvider implements vscode.CustomTextEditorProvider {
  constructor(
    private readonly extensionUri: vscode.Uri,
    private readonly diffManager: DiffManager
  ) {}

  async resolveCustomTextEditor(
    document: vscode.TextDocument,
    webviewPanel: vscode.WebviewPanel,
    _token: vscode.CancellationToken
  ): Promise<void> {
    const filePath = document.uri.fsPath;
    const t0 = Date.now();
    const tlog = (label: string): void => {
      console.log('[code-checkex TIMING ext] +' + (Date.now() - t0) + 'ms ' + label);
    };
    tlog('resolveCustomTextEditor entry');
    if (!this.diffManager.hasPendingDiff(filePath)) {
      webviewPanel.webview.html = '<!DOCTYPE html><html lang="en"><body></body></html>';
      setTimeout(() => {
        void (async () => {
          try {
            await vscode.commands.executeCommand('vscode.openWith', document.uri, 'default');
          } catch {
          } finally {
            webviewPanel.dispose();
          }
        })();
      }, 0);
      return;
    }
    const monacoRoot = vscode.Uri.joinPath(this.extensionUri, 'node_modules', 'monaco-editor', 'min');
    const viewRoot = vscode.Uri.joinPath(this.extensionUri, 'assets', 'view');

    webviewPanel.webview.options = {
      enableScripts: true,
      localResourceRoots: [monacoRoot, viewRoot],
    };

    const initialSnapshot = this.diffManager.getSnapshotContent(filePath);
    if (initialSnapshot === undefined) {
      webviewPanel.webview.html = '<!DOCTYPE html><html lang="en"><body></body></html>';
      setTimeout(() => {
        void (async () => {
          try {
            await vscode.commands.executeCommand('vscode.openWith', document.uri, 'default');
          } catch {
          } finally {
            webviewPanel.dispose();
          }
        })();
      }, 0);
      return;
    }

    const initialSet = this.buildSetPayload(document, filePath, initialSnapshot);
    let sentSnapshot: string | undefined = initialSnapshot;
    let sentContent: string | undefined = initialSet.currentContent;
    let sentNav = JSON.stringify(initialSet.nav);
    let awaitingSet = false;

    webviewPanel.webview.html = this.buildHtml(webviewPanel.webview, initialSet);
    tlog('webview.html assigned');

    this.diffManager.registerPanel(filePath, webviewPanel);

    const disposables: vscode.Disposable[] = [];

    const postNav = (): void => {
      const nav = this.computeNav(filePath);
      const serialized = JSON.stringify(nav);
      if (serialized === sentNav) { return; }
      sentNav = serialized;
      void webviewPanel.webview.postMessage({ type: 'nav', nav });
    };

    const postSet = (): void => {
      const snapshot = this.diffManager.getSnapshotContent(filePath);
      if (snapshot === undefined) {
        webviewPanel.dispose();
        return;
      }
      const currentContent = toLf(document.getText());
      if (!awaitingSet && snapshot === sentSnapshot && currentContent === sentContent) {
        postNav();
        return;
      }
      const payload = this.buildSetPayload(document, filePath, snapshot, currentContent);
      sentSnapshot = snapshot;
      sentContent = payload.currentContent;
      sentNav = JSON.stringify(payload.nav);
      awaitingSet = false;
      void webviewPanel.webview.postMessage(payload);
    };

    let webviewReady = false;
    let pendingSet = false;
    let isDisposed = false;

    const review = async (run: () => Promise<unknown>): Promise<void> => {
      awaitingSet = true;
      try {
        await run();
      } catch (err: unknown) {
        const message = err instanceof Error ? err.message : String(err);
        void vscode.window.showErrorMessage(`Code Checkex: could not finish the review - ${message}`);
      }
      if (awaitingSet && !isDisposed) { postSet(); }
    };

    disposables.push(
      webviewPanel.webview.onDidReceiveMessage(async (msg: IncomingMsg) => {
        if (msg.type === 'ready') {
          webviewReady = true;
          tlog('received ready from webview');
          const liveSnapshot = this.diffManager.getSnapshotContent(filePath);
          const liveContent = toLf(document.getText());
          if (pendingSet || liveSnapshot !== sentSnapshot || liveContent !== sentContent) {
            pendingSet = false;
            postSet();
          } else {
            postNav();
          }
          tlog('ready sync done');
          return;
        }
        switch (msg.type) {
          case 'acceptHunk':
            await review(() => this.diffManager.applyHunkAcceptFromWebview(filePath, msg.newOriginal, msg.newCurrent));
            return;
          case 'rejectHunk':
            await review(() => this.diffManager.applyHunkRejectFromWebview(filePath, msg.newOriginal, msg.newCurrent));
            return;
          case 'editModified':
            await this.applyModifiedEdit(document, msg.newCurrent);
            return;
          case 'acceptAll':
            await review(() => this.diffManager.acceptAndAdvance(filePath));
            return;
          case 'rejectAll':
            await review(() => this.diffManager.revertAndAdvance(filePath));
            return;
          case 'undoBlock':
            await review(() => this.diffManager.undoBlock(filePath));
            return;
          case 'undoFile':
            await review(() => this.diffManager.undoFile(filePath));
            return;
          case 'reviewNote': {
            const { note, startLine, endLine, removed, added } = msg;
            const sent = await sendReviewNote({ path: document.uri.fsPath, note, startLine, endLine, removed, added });
            if (!isDisposed) { void webviewPanel.webview.postMessage({ type: 'reviewNoteResult', sent }); }
            return;
          }
          case 'nextFile':
            await this.gotoSibling(filePath, +1);
            return;
          case 'prevFile':
            await this.gotoSibling(filePath, -1);
            return;
          case 'save':
            await document.save();
            return;
          case 'undo':
            await vscode.commands.executeCommand('undo');
            return;
          case 'redo':
            await vscode.commands.executeCommand('redo');
            return;
          case 'cursor':
            this.diffManager.setLastCursor(filePath, msg.line, msg.column, msg.topLine);
            return;
        }
      })
    );

    disposables.push(
      vscode.workspace.onDidChangeTextDocument((e) => {
        if (e.document.uri.toString() !== document.uri.toString()) {
          return;
        }
        if (webviewReady) {
          postSet();
        } else {
          pendingSet = true;
        }
      })
    );

    disposables.push(
      this.diffManager.onDidChangeDiffs(() => {
        if (!webviewReady) {
          pendingSet = true;
          return;
        }
        if (awaitingSet || this.diffManager.getSnapshotContent(filePath) !== sentSnapshot) {
          postSet();
        } else {
          postNav();
        }
      })
    );

    disposables.push(
      vscode.window.onDidChangeActiveColorTheme(() => {
        void webviewPanel.webview.postMessage({
          type: 'theme-change',
          theme: currentMonacoTheme(),
        });
      })
    );

    disposables.push(
      vscode.workspace.onDidChangeConfiguration((e) => {
        if (!e.affectsConfiguration('editor')) { return; }
        void webviewPanel.webview.postMessage({
          type: 'config-change',
          editorConfig: readEditorConfig(),
        });
      })
    );

    webviewPanel.onDidDispose(() => {
      isDisposed = true;
      this.diffManager.unregisterPanel(filePath, webviewPanel);
      while (disposables.length) {
        disposables.pop()?.dispose();
      }
    });

    if (pendingSet && webviewReady) {
      postSet();
    }
  }

  private async applyModifiedEdit(document: vscode.TextDocument, newCurrent: string): Promise<void> {
    const expanded = fromLf(
      newCurrent,
      document.eol === vscode.EndOfLine.CRLF ? '\r\n' : '\n'
    );
    if (document.getText() === expanded) { return; }
    const edit = new vscode.WorkspaceEdit();
    const fullRange = new vscode.Range(
      new vscode.Position(0, 0),
      document.lineAt(document.lineCount - 1).range.end
    );
    edit.replace(document.uri, fullRange, expanded);
    await vscode.workspace.applyEdit(edit);
  }

  private async gotoSibling(currentPath: string, direction: 1 | -1): Promise<void> {
    const count = this.diffManager.getPendingCount();
    if (count <= 1) { return; }
    const idx = this.diffManager.getPendingIndex(currentPath);
    if (idx === -1) { return; }
    const nextPath = this.diffManager.getPendingFileAt((idx + direction + count) % count);
    if (!nextPath) { return; }
    await this.diffManager.openDiff(nextPath);
  }

  private computeNav(filePath: string): NavPayload {
    const idx = this.diffManager.getPendingIndex(filePath);
    return {
      currentIdx: idx === -1 ? 0 : idx + 1,
      total: this.diffManager.getPendingCount(),
      undo: this.diffManager.getUndoLabels(filePath),
    };
  }

  private buildSetPayload(
    document: vscode.TextDocument,
    filePath: string,
    snapshot: string,
    precomputedCurrentLf?: string
  ): SetPayload {
    const originalContent = toLf(snapshot);
    const currentContent = precomputedCurrentLf ?? toLf(document.getText());
    const hunks = this.diffManager.computeHunksCached(filePath, originalContent, currentContent);
    return {
      type: 'set',
      filePath,
      language: detectLanguageId(filePath),
      originalContent,
      currentContent,
      hunks,
      theme: currentMonacoTheme(),
      editorConfig: readEditorConfig(),
      nav: this.computeNav(filePath),
    };
  }

  private buildHtml(webview: vscode.Webview, initialSet: SetPayload): string {
    const monacoBase = webview.asWebviewUri(
      vscode.Uri.joinPath(this.extensionUri, 'node_modules', 'monaco-editor', 'min', 'vs')
    );
    const scriptUri = webview.asWebviewUri(
      vscode.Uri.joinPath(this.extensionUri, 'assets', 'view', 'diff.monaco.js')
    );
    const styleUri = webview.asWebviewUri(
      vscode.Uri.joinPath(this.extensionUri, 'assets', 'view', 'diff.monaco.css')
    );
    const cspSource = webview.cspSource;
    const nonce = makeNonce();
    const editorConfig = initialSet.editorConfig;
    const langScriptTags = basicLanguageScripts(initialSet.language)
      .map((rel) => `<script nonce="${nonce}" src="${monacoBase}/basic-languages/${rel}"></script>`)
      .join('\n  ');

    return `<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="UTF-8" />
  <meta http-equiv="Content-Security-Policy" content="
    default-src 'none';
    img-src ${cspSource} data:;
    style-src ${cspSource} 'unsafe-inline';
    font-src ${cspSource} data:;
    script-src ${cspSource} 'nonce-${nonce}' 'unsafe-eval';
    connect-src ${cspSource};
    worker-src blob:;
    child-src blob:;
  " />
  <link rel="stylesheet" data-name="vs/editor/editor.main" href="${monacoBase}/editor/editor.main.css" />
  <link rel="stylesheet" href="${styleUri}" />
  <title>Code Checkex</title>
</head>
<body>
  <div id="toolbar">
    <div class="pill pill-hunks">
      <button id="btn-prev-hunk" class="nav-btn" title="Previous hunk (Shift+F7)" aria-label="Previous hunk">
        <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 10l4-4 4 4"/></svg>
      </button>
      <span id="hunk-counter">0 / 0</span>
      <button id="btn-next-hunk" class="nav-btn" title="Next hunk (F7)" aria-label="Next hunk">
        <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 6l4 4 4-4"/></svg>
      </button>
      <button id="btn-accept-hunk" class="toolbar-btn icon-btn accept" type="button" title="Accept current change block (Ctrl+Y)" aria-label="Accept hunk">
        <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="square" stroke-linejoin="miter" aria-hidden="true"><path d="M2.5 8.5L6 12L13.5 3.5"/></svg>
      </button>
      <button id="btn-reject-hunk" class="toolbar-btn icon-btn reject" type="button" title="Reject current change block (Ctrl+N)" aria-label="Reject hunk">
        <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="square" aria-hidden="true"><path d="M3.5 3.5L12.5 12.5M12.5 3.5L3.5 12.5"/></svg>
      </button>
      <button id="btn-undo-hunk" class="toolbar-btn icon-btn" type="button" title="Nothing to undo" aria-label="Undo last change block" disabled>${ICON_UNDO}</button>
      <button id="btn-note-hunk" class="toolbar-btn icon-btn" type="button" title="Send a note about this change block to the agent" aria-label="Send note to agent">
        <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 15a2 2 0 0 1-2 2H8l-5 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"/></svg>
      </button>
    </div>
    <div class="pill pill-files">
      <button id="btn-prev-file" class="nav-btn" title="Previous file (Alt+H)" aria-label="Previous file">
        <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M10 4l-4 4 4 4"/></svg>
      </button>
      <span id="file-counter">${initialSet.nav.currentIdx} / ${initialSet.nav.total}</span>
      <button id="btn-next-file" class="nav-btn" title="Next file (Alt+L)" aria-label="Next file">
        <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M6 4l4 4-4 4"/></svg>
      </button>
      <button id="btn-accept-file" class="toolbar-btn icon-btn accept" type="button" title="Accept all changes in this file (Ctrl+Shift+Y)" aria-label="Accept file">
        <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="square" stroke-linejoin="miter" aria-hidden="true"><path d="M2.5 8.5L6 12L13.5 3.5"/></svg>
      </button>
      <button id="btn-reject-file" class="toolbar-btn icon-btn reject" type="button" title="Reject all changes in this file" aria-label="Reject file">
        <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="square" aria-hidden="true"><path d="M3.5 3.5L12.5 12.5M12.5 3.5L3.5 12.5"/></svg>
      </button>
      <button id="btn-undo-file" class="toolbar-btn icon-btn" type="button" title="Nothing to undo" aria-label="Undo last reviewed file" disabled>${ICON_UNDO}</button>
    </div>
    <span id="toolbar-file"></span>
  </div>
  <div id="note-box" role="dialog" aria-label="Note for the agent" hidden>
    <div id="note-target"></div>
    <textarea id="note-text" rows="2" placeholder="What should the agent change?"></textarea>
    <div id="note-hint">Enter: add to the agent's prompt &nbsp; Shift+Enter: new line &nbsp; Esc: close</div>
  </div>
  <div id="container"></div>
  ${buildSkeleton(editorConfig)}

  <script nonce="${nonce}">
    window.__MONACO_BASE__ = ${safeJson(monacoBase.toString())};
    window.__INITIAL_SET__ = ${safeJson(initialSet)};
  </script>
  <script nonce="${nonce}" src="${monacoBase}/loader.js"></script>
  <script nonce="${nonce}">
    require.config({ paths: { vs: window.__MONACO_BASE__ } });
  </script>
  <script nonce="${nonce}" src="${monacoBase}/editor/editor.main.nls.js"></script>
  <script nonce="${nonce}" src="${monacoBase}/editor/editor.main.js"></script>
  ${langScriptTags}
  <script nonce="${nonce}" src="${scriptUri}"></script>
</body>
</html>`;
  }
}

/**
 * Summary: Hands a review note to the active Codex Agents terminal.
 * Output: true when the terminal took it.
 */
async function sendReviewNote(note: {
  path: string;
  note: string;
  startLine: number;
  endLine: number;
  removed: string[];
  added: string[];
}): Promise<boolean> {
  try {
    return await vscode.commands.executeCommand<boolean>('codex-agents.addReviewNote', note) === true;
  } catch (err: unknown) {
    const message = err instanceof Error ? err.message : String(err);
    void vscode.window.showErrorMessage(`Code Checkex: could not send the note - ${message}`);
    return false;
  }
}

function currentMonacoTheme(): string {
  switch (vscode.window.activeColorTheme.kind) {
    case vscode.ColorThemeKind.Light: return 'vs';
    case vscode.ColorThemeKind.Dark: return 'vs-dark';
    case vscode.ColorThemeKind.HighContrast: return 'hc-black';
    case vscode.ColorThemeKind.HighContrastLight: return 'hc-light';
    default: return 'vs-dark';
  }
}

interface EditorConfigPayload {
  fontFamily: string;
  fontSize: number;
  lineHeight: number;
  tabSize: number;
  insertSpaces: boolean;
  wordWrap: string;
  renderWhitespace: string;
  minimapEnabled: boolean;
}

function readEditorConfig(): EditorConfigPayload {
  const cfg = vscode.workspace.getConfiguration('editor');
  return {
    fontFamily: cfg.get<string>('fontFamily', 'Consolas, "Courier New", monospace'),
    fontSize: cfg.get<number>('fontSize', 14),
    lineHeight: cfg.get<number>('lineHeight', 0),
    tabSize: cfg.get<number>('tabSize', 4),
    insertSpaces: cfg.get<boolean>('insertSpaces', true),
    wordWrap: cfg.get<string>('wordWrap', 'off'),
    renderWhitespace: cfg.get<string>('renderWhitespace', 'selection'),
    minimapEnabled: cfg.get<boolean>('minimap.enabled', true),
  };
}

function monacoLineHeight(fontSize: number, lineHeight: number): number {
  const golden = process.platform === 'darwin' ? 1.5 : 1.35;
  let h = lineHeight === 0 ? golden * fontSize : lineHeight < 8 ? lineHeight * fontSize : lineHeight;
  h = Math.round(h);
  return Math.max(8, h);
}

const SKELETON_SHAPE: Array<[number, number]> = [
  [0, 38], [0, 52], [1, 44], [1, 61], [2, 35], [2, 48], [1, 22], [0, 8], [0, 0],
  [0, 46], [1, 57], [1, 33], [2, 64], [2, 41], [1, 12], [0, 8], [0, 0], [0, 29],
];

function buildSkeleton(cfg: EditorConfigPayload): string {
  const fontSize = cfg.fontSize > 0 ? cfg.fontSize : 14;
  const lineHeight = monacoLineHeight(fontSize, cfg.lineHeight);
  const rows: string[] = [];
  for (let i = 0; i < 80; i++) {
    const [indent, width] = SKELETON_SHAPE[i % SKELETON_SHAPE.length];
    const bar = width > 0
      ? `<span class="sk-code" style="margin-left:${indent * 2}em;width:${width}%"></span>`
      : '';
    rows.push(`<div class="sk-row"><span class="sk-num"></span>${bar}</div>`);
  }
  return `<div id="skeleton" aria-busy="true" aria-label="Loading diff" style="--sk-line-height:${lineHeight}px;font-size:${fontSize}px">`
    + `<div class="sk-rows">${rows.join('')}</div>`
    + '<div class="sk-error" hidden>Failed to load the diff editor.</div></div>';
}

interface SetPayload {
  type: 'set';
  filePath: string;
  language: string;
  originalContent: string;
  currentContent: string;
  hunks: Hunk[];
  theme: string;
  editorConfig: EditorConfigPayload;
  nav: NavPayload;
}

function basicLanguageScripts(language: string): string[] {
  if (!language || language === 'plaintext' || language === 'json') {
    return [];
  }
  if (language === 'c') {
    return ['cpp/cpp.js'];
  }
  if (language === 'javascript') {
    return ['typescript/typescript.js', 'javascript/javascript.js'];
  }
  return [`${language}/${language}.js`];
}

function safeJson(value: unknown): string {
  return JSON.stringify(value)
    .replace(/</g, '\\u003c')
    .replace(/>/g, '\\u003e')
    .replace(/&/g, '\\u0026')
    .replace(/\u2028/g, '\\u2028')
    .replace(/\u2029/g, '\\u2029');
}

function makeNonce(): string {
  const alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789';
  let out = '';
  for (let i = 0; i < 32; i++) {
    out += alphabet.charAt(Math.floor(Math.random() * alphabet.length));
  }
  return out;
}
