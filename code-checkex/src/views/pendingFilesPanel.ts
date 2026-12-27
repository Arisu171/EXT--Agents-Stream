import * as vscode from 'vscode';
import { DiffManager } from '../check/diffManager';
import { coalesce } from '../utils/coalesce';
import { buildPendingTree, type PendingViewMode } from './pendingFilesTree';

const VIEW_MODE_KEY = 'code-checkex.pendingViewMode';

export class PendingFilesPanel implements vscode.WebviewViewProvider {
  public static readonly viewType = 'code-checkex.pendingFiles';

  private view: vscode.WebviewView | undefined;
  private viewMode: PendingViewMode;
  private readonly refreshSoon: { schedule: () => void; dispose: () => void };

  constructor(
    private readonly extensionUri: vscode.Uri,
    private readonly diffManager: DiffManager,
    private readonly state?: vscode.Memento,
  ) {
    const saved = this.state?.get<string>(VIEW_MODE_KEY);
    this.viewMode = saved === 'tree' ? 'tree' : 'list';
    this.refreshSoon = coalesce(() => { void this.refresh(); }, 120, 600);
    this.syncViewModeContext();
  }

  getViewMode(): PendingViewMode {
    return this.viewMode;
  }

  setViewMode(mode: PendingViewMode): void {
    if (this.viewMode === mode) {
      this.syncViewModeContext();
      return;
    }
    this.viewMode = mode;
    void this.state?.update(VIEW_MODE_KEY, mode);
    this.syncViewModeContext();
    void this.refresh();
  }

  private syncViewModeContext(): void {
    void vscode.commands.executeCommand('setContext', VIEW_MODE_KEY, this.viewMode);
  }

  resolveWebviewView(
    webviewView: vscode.WebviewView,
    _context: vscode.WebviewViewResolveContext,
    _token: vscode.CancellationToken,
  ): void {
    this.view = webviewView;
    webviewView.webview.options = {
      enableScripts: true,
      localResourceRoots: [this.extensionUri],
    };
    webviewView.webview.html = this.buildHtml(webviewView.webview);
    webviewView.webview.onDidReceiveMessage((msg: unknown) => {
      void this.onMessage(msg);
    });
    webviewView.onDidDispose(() => {
      if (this.view === webviewView) {
        this.view = undefined;
      }
    });
    this.syncViewModeContext();
    void this.refresh();
  }

  scheduleRefresh(): void {
    this.refreshSoon.schedule();
  }

  dispose(): void {
    this.refreshSoon.dispose();
  }

  private async onMessage(msg: unknown): Promise<void> {
    if (!msg || typeof msg !== 'object') {
      return;
    }
    const m = msg as { type?: string; path?: string; paths?: unknown };
    if (m.type === 'ready') {
      await this.refresh();
      return;
    }
    if (m.type === 'open' && typeof m.path === 'string') {
      try {
        await this.diffManager.openDiff(m.path);
      } catch (err: unknown) {
        const message = err instanceof Error ? err.message : String(err);
        void vscode.window.showErrorMessage(`Code Checkex: could not open file - ${message}`);
      }
      return;
    }
    if (m.type === 'accept' && typeof m.path === 'string') {
      try {
        await this.diffManager.acceptAndAdvance(m.path);
      } catch (err: unknown) {
        const message = err instanceof Error ? err.message : String(err);
        void vscode.window.showErrorMessage(`Code Checkex: could not accept file - ${message}`);
      }
      await this.refresh();
      return;
    }
    if (m.type === 'reject' && typeof m.path === 'string') {
      try {
        await this.diffManager.revertAndAdvance(m.path);
      } catch (err: unknown) {
        const message = err instanceof Error ? err.message : String(err);
        void vscode.window.showErrorMessage(`Code Checkex: could not reject file - ${message}`);
      }
      await this.refresh();
      return;
    }
    if ((m.type === 'acceptFolder' || m.type === 'rejectFolder') && Array.isArray(m.paths)) {
      const targets = m.paths.filter((p): p is string => typeof p === 'string' && p.length > 0);
      const isAccept = m.type === 'acceptFolder';
      try {
        if (isAccept) {
          await this.diffManager.acceptMany(targets);
        } else {
          await this.diffManager.revertMany(targets);
        }
      } catch (err: unknown) {
        const message = err instanceof Error ? err.message : String(err);
        void vscode.window.showErrorMessage(
          `Code Checkex: could not ${isAccept ? 'accept' : 'reject'} folder - ${message}`
        );
      }
      await this.refresh();
      return;
    }
    if (m.type === 'acceptAll') {
      try {
        await this.diffManager.acceptAllPending();
      } catch (err: unknown) {
        const message = err instanceof Error ? err.message : String(err);
        void vscode.window.showErrorMessage(`Code Checkex: could not accept all - ${message}`);
      }
      await this.refresh();
    }
  }

  private async refresh(): Promise<void> {
    if (!this.view) {
      return;
    }
    const files = await this.diffManager.getPendingSummaries();
    const count = files.length;
    this.view.badge = count > 0
      ? { value: count, tooltip: `${count} pending file${count === 1 ? '' : 's'}` }
      : undefined;
    const tree = buildPendingTree(files);
    void this.view.webview.postMessage({
      type: 'pending',
      files,
      tree,
      viewMode: this.viewMode,
    });
  }

  private buildHtml(webview: vscode.Webview): string {
    const nonce = Array.from({ length: 24 }, () =>
      'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789'.charAt(
        Math.floor(Math.random() * 62)
      )
    ).join('');
    const csp = [
      `default-src 'none'`,
      `style-src ${webview.cspSource} 'unsafe-inline'`,
      `script-src 'nonce-${nonce}'`,
    ].join('; ');

    return `<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="UTF-8">
<meta http-equiv="Content-Security-Policy" content="${csp}">
<style>
  html, body {
    margin: 0; padding: 0; height: 100%;
    background: var(--vscode-sideBar-background, #1e1e1e);
    color: var(--vscode-foreground, #cccccc);
    font-family: var(--vscode-font-family);
    font-size: 13px;
  }
  body {
    display: flex; flex-direction: column; overflow: hidden;
  }
  #list {
    --pending-row-h: 22px;
    --tree-indent: 5px;
    flex: 1 1 auto; min-height: 0; overflow-y: auto; overflow-x: hidden; padding: 0;
    box-sizing: border-box;
  }
  .row {
    display: flex; flex-wrap: nowrap; align-items: center; gap: 4px;
    height: var(--pending-row-h); padding: 0 6px 0 8px; cursor: pointer;
    box-sizing: border-box; overflow: hidden; white-space: nowrap;
    user-select: none;
  }
  .row-folder, .row-tree-file {
    gap: 0;
    padding: 0 6px 0 4px;
  }
  .row:hover { background: var(--vscode-list-hoverBackground, rgba(128,128,128,0.14)); }
  .tree-children {
    position: relative;
    padding-left: var(--tree-indent);
  }
  .tree-children::before {
    content: '';
    position: absolute;
    top: 2px;
    bottom: 2px;
    left: 10.5px;
    border-left: 1px solid color-mix(in srgb, var(--vscode-tree-indentGuidesStroke, rgba(128,128,128,0.5)) 32%, transparent);
    pointer-events: none;
  }
  .twistie {
    flex: 0 0 14px; width: 14px; height: 14px; margin-right: 2px;
    display: inline-flex; align-items: center; justify-content: center;
    color: var(--vscode-icon-foreground, var(--vscode-foreground));
    opacity: 0.85;
  }
  .twistie svg { display: block; transition: transform 0.08s ease; }
  .row-folder.collapsed .twistie svg { transform: rotate(-90deg); }
  .twistie.spacer { visibility: hidden; }
  .meta {
    flex: 1 1 auto; min-width: 0; overflow: hidden;
    display: flex; flex-direction: row; flex-wrap: nowrap; align-items: center; gap: 6px;
    white-space: nowrap; height: var(--pending-row-h);
  }
  .name, .folder-name {
    flex: 0 1 auto; min-width: 0;
    height: var(--pending-row-h); line-height: var(--pending-row-h);
    overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
    color: var(--vscode-foreground, #cccccc);
  }
  .row-tree-file .name, .row-folder .folder-name {
    flex: 1 1 auto;
  }
  .path {
    flex: 1 1 auto; min-width: 0;
    height: var(--pending-row-h); line-height: var(--pending-row-h);
    overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
    font-size: 12px; opacity: 0.45;
  }
  .stats {
    flex: 0 0 auto; display: flex; align-items: center; gap: 5px;
    height: var(--pending-row-h); line-height: var(--pending-row-h);
    font-variant-numeric: tabular-nums; font-size: 12px; white-space: nowrap;
    margin-left: 6px;
  }
  .row-folder .stats { opacity: 0.72; }
  .add { color: var(--vscode-gitDecoration-addedResourceForeground, #81b88b); }
  .del { color: var(--vscode-gitDecoration-deletedResourceForeground, #c74e39); }
  .accept, .reject {
    flex: 0 0 auto; width: 20px; height: 20px; padding: 0; border: none; border-radius: 4px;
    background: transparent; cursor: pointer; line-height: 0;
    display: inline-flex; align-items: center; justify-content: center;
    color: var(--vscode-gitDecoration-addedResourceForeground, #81b88b);
  }
  .reject { color: var(--vscode-gitDecoration-deletedResourceForeground, #c74e39); }
  .row-folder .accept, .row-tree-file .accept { margin-left: 4px; }
  .row-folder .accept, .row-folder .reject { opacity: 0; }
  .row-folder:hover .accept, .row-folder .accept:focus-visible,
  .row-folder:hover .reject, .row-folder .reject:focus-visible { opacity: 1; }
  .accept svg, .reject svg { display: block; }
  .accept:hover, .reject:hover { background: var(--vscode-toolbar-hoverBackground, rgba(128,128,128,0.18)); }
  .empty {
    padding: 10px 12px; opacity: 0.55; font-size: 12px;
  }
  #footer {
    flex: 0 0 auto; padding: 6px 8px;
    border-top: 1px solid var(--vscode-panel-border, rgba(128,128,128,0.25));
  }
  #btn-accept-all {
    width: 100%; height: 28px; border-radius: 7px; cursor: pointer;
    font-family: inherit; font-size: 12px; font-weight: 600;
    color: var(--vscode-foreground, #cccccc);
    background: color-mix(in srgb, var(--vscode-sideBar-background, #1e1e1e) 72%, #000);
    border: 1px solid var(--vscode-panel-border, rgba(128,128,128,0.45));
    transition: border-color 0.12s, filter 0.12s, opacity 0.12s;
  }
  #btn-accept-all.has-pending {
    border-color: var(--vscode-focusBorder, #007acc);
  }
  #btn-accept-all:disabled {
    opacity: 0.45; cursor: default;
  }
  #btn-accept-all:not(:disabled):hover { filter: brightness(1.1); }
</style>
</head>
<body>
  <div id="list"><div class="empty">No pending files</div></div>
  <div id="footer">
    <button id="btn-accept-all" type="button" disabled>Accept all 0 pending files</button>
  </div>
  <script nonce="${nonce}">
    (function () {
      const vscode = acquireVsCodeApi();
      const persisted = vscode.getState() || {};
      const list = document.getElementById('list');
      const btnAcceptAll = document.getElementById('btn-accept-all');
      let pendingCount = 0;
      let lastFiles = [];
      let lastTree = [];
      let viewMode = ${JSON.stringify(this.viewMode)};
      const collapsedFolders = new Set(Array.isArray(persisted.collapsed) ? persisted.collapsed : []);
      const ICON_TICK = '<svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="square" stroke-linejoin="miter" aria-hidden="true"><path d="M2.5 8.5L6 12L13.5 3.5"/></svg>';
      const ICON_CROSS = '<svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="square" aria-hidden="true"><path d="M3.5 3.5L12.5 12.5M12.5 3.5L3.5 12.5"/></svg>';
      const ICON_CHEVRON = '<svg viewBox="0 0 16 16" width="10.5" height="10.5" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4.5 6.25L8 9.75l3.5-3.5"/></svg>';

      function saveUiState() {
        vscode.setState({ collapsed: Array.from(collapsedFolders) });
      }

      function updateAcceptAll(n) {
        pendingCount = n;
        btnAcceptAll.textContent = 'Accept all ' + n + ' pending file' + (n === 1 ? '' : 's');
        btnAcceptAll.disabled = n === 0;
        btnAcceptAll.classList.toggle('has-pending', n > 0);
      }

      function parentFolder(rel, name) {
        const r = String(rel || '').replace(/\\\\/g, '/');
        const base = name || r.split('/').pop() || '';
        if (!r || r === base) return '';
        if (base && r.endsWith('/' + base)) return r.slice(0, -(base.length + 1));
        const i = r.lastIndexOf('/');
        return i === -1 ? '' : r.slice(0, i);
      }

      function makeStats(additions, deletions) {
        const stats = document.createElement('div');
        stats.className = 'stats';
        const add = document.createElement('span');
        add.className = 'add';
        add.textContent = '+' + (additions || 0);
        const del = document.createElement('span');
        del.className = 'del';
        del.textContent = '-' + (deletions || 0);
        stats.appendChild(add);
        stats.appendChild(del);
        return stats;
      }

      function makeActionBtn(className, icon, title, onClick) {
        const btn = document.createElement('button');
        btn.type = 'button';
        btn.className = className;
        btn.innerHTML = icon;
        btn.title = title;
        btn.setAttribute('aria-label', title);
        btn.addEventListener('click', (e) => {
          e.stopPropagation();
          onClick();
        });
        return btn;
      }

      function appendActions(row, suffix, acceptMsg, rejectMsg) {
        row.appendChild(makeActionBtn('accept', ICON_TICK, 'Accept' + suffix, () => vscode.postMessage(acceptMsg)));
        row.appendChild(makeActionBtn('reject', ICON_CROSS, 'Reject' + suffix, () => vscode.postMessage(rejectMsg)));
      }

      function renderListRow(f) {
        const row = document.createElement('div');
        row.className = 'row';
        row.title = f.relativePath || f.path;
        const meta = document.createElement('div');
        meta.className = 'meta';
        const name = document.createElement('div');
        name.className = 'name';
        name.textContent = f.name || f.path;
        name.title = f.name || f.path;
        meta.appendChild(name);
        const folder = parentFolder(f.relativePath, f.name);
        if (folder) {
          const pathEl = document.createElement('div');
          pathEl.className = 'path';
          pathEl.textContent = folder;
          pathEl.title = f.relativePath || f.path;
          meta.appendChild(pathEl);
        }
        row.appendChild(meta);
        row.appendChild(makeStats(f.additions, f.deletions));
        appendActions(row, '', { type: 'accept', path: f.path }, { type: 'reject', path: f.path });
        row.addEventListener('click', () => {
          vscode.postMessage({ type: 'open', path: f.path });
        });
        list.appendChild(row);
      }

      function renderTreeNodes(nodes, container) {
        for (const node of nodes || []) {
          if (node.kind === 'folder') {
            const isCollapsed = collapsedFolders.has(node.id);
            const row = document.createElement('div');
            row.className = 'row row-folder' + (isCollapsed ? ' collapsed' : '');
            row.title = node.fullPath;
            row.setAttribute('role', 'treeitem');
            row.setAttribute('aria-expanded', String(!isCollapsed));
            const twistie = document.createElement('span');
            twistie.className = 'twistie';
            twistie.innerHTML = ICON_CHEVRON;
            row.appendChild(twistie);
            const label = document.createElement('div');
            label.className = 'folder-name';
            label.textContent = node.name;
            label.title = node.fullPath;
            row.appendChild(label);
            row.appendChild(makeStats(node.additions, node.deletions));
            const paths = node.filePaths || [];
            appendActions(row, ' folder', { type: 'acceptFolder', paths }, { type: 'rejectFolder', paths });
            row.addEventListener('click', () => {
              if (collapsedFolders.has(node.id)) collapsedFolders.delete(node.id);
              else collapsedFolders.add(node.id);
              saveUiState();
              render();
            });
            container.appendChild(row);
            if (!isCollapsed && (node.children || []).length > 0) {
              const childrenWrap = document.createElement('div');
              childrenWrap.className = 'tree-children';
              childrenWrap.setAttribute('role', 'group');
              renderTreeNodes(node.children, childrenWrap);
              container.appendChild(childrenWrap);
            }
          } else if (node.kind === 'file' && node.file) {
            const f = node.file;
            const row = document.createElement('div');
            row.className = 'row row-tree-file';
            row.title = f.relativePath || f.path;
            row.setAttribute('role', 'treeitem');
            const spacer = document.createElement('span');
            spacer.className = 'twistie spacer';
            row.appendChild(spacer);
            const name = document.createElement('div');
            name.className = 'name';
            name.textContent = f.name || f.path;
            name.title = f.relativePath || f.path;
            row.appendChild(name);
            row.appendChild(makeStats(f.additions, f.deletions));
            appendActions(row, '', { type: 'accept', path: f.path }, { type: 'reject', path: f.path });
            row.addEventListener('click', () => {
              vscode.postMessage({ type: 'open', path: f.path });
            });
            container.appendChild(row);
          }
        }
      }

      function render() {
        list.innerHTML = '';
        updateAcceptAll(lastFiles.length);
        if (!lastFiles.length) {
          list.removeAttribute('role');
          const empty = document.createElement('div');
          empty.className = 'empty';
          empty.textContent = 'No pending files';
          list.appendChild(empty);
          return;
        }
        if (viewMode === 'tree') {
          list.setAttribute('role', 'tree');
          renderTreeNodes(lastTree, list);
        } else {
          list.setAttribute('role', 'list');
          lastFiles.forEach(renderListRow);
        }
      }

      btnAcceptAll.addEventListener('click', () => {
        if (pendingCount === 0) return;
        vscode.postMessage({ type: 'acceptAll' });
      });

      window.addEventListener('message', (e) => {
        const msg = e.data;
        if (msg && msg.type === 'pending') {
          lastFiles = msg.files || [];
          lastTree = msg.tree || [];
          if (msg.viewMode === 'tree' || msg.viewMode === 'list') {
            viewMode = msg.viewMode;
          }
          render();
        }
      });
      vscode.postMessage({ type: 'ready' });
    })();
  </script>
</body>
</html>`;
  }
}
