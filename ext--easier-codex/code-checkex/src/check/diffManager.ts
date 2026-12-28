
import * as fs from 'fs';
import * as path from 'path';
import * as vscode from 'vscode';
import { calculateHunks, Hunk } from './hunkCalculator';
import { detectEol, fromLf, toLf } from './eol';
import { exceedsLineLimit } from '../watcher/fileSizeLimit';
import { decodeText } from '../watcher/fileTypeRules';
import { DIFF_EDITOR_VIEW_TYPE } from './diffWebviewPanel';
import { SnapshotStore, SnapshotState } from './snapshotStore';
import { ReviewHistory, ReviewStep, reverseChange } from './reviewHistory';
import { sortLikePendingTree } from './treeOrder';
import { coalesce } from '../utils/coalesce';
import { isSameOrDescendant, pendingDisplayPath } from '../watcher/watchRoots';

function normalizePath(filePath: string): string {
  const fsPath = vscode.Uri.file(path.resolve(filePath)).fsPath;
  return process.platform === 'win32' ? fsPath.toLowerCase() : fsPath;
}

function canonicalCasePath(filePath: string): string {
  try {
    return fs.realpathSync.native(filePath);
  } catch {
    return filePath;
  }
}

function isFileNotFound(error: unknown): boolean {
  return error instanceof vscode.FileSystemError && error.code === 'FileNotFound';
}

export class DiffManager {
  private _onDidChangeDiffs = new vscode.EventEmitter<void>();
  public readonly onDidChangeDiffs = this._onDidChangeDiffs.event;
  private readonly _onWillWriteFile = new vscode.EventEmitter<{ absPath: string; content: string }>();
  /** Notice: Fires only for writes that bypass an open document, before the file changes on disk. */
  public readonly onWillWriteFile = this._onWillWriteFile.event;

  private snapshots: Map<string, SnapshotState> = new Map();
  private hunkCache = new Map<string, { originalLf: string; currentLf: string; hunks: Hunk[] }>();
  private summaryCache = new Map<string, { snapshotContent: string; mtime: number; size: number; additions: number; deletions: number }>();
  private pendingOrder: { display: string[]; index: Map<string, number> } | undefined;
  private displayPaths: Map<string, string> = new Map();
  private readonly history = new ReviewHistory();
  private reviewQueue: Promise<unknown> = Promise.resolve();
  private readonly store: SnapshotStore;
  private readonly saveSoon = coalesce(() => this.saveNow());
  private savePending = false;
  private lastSaveAt = 0;
  private panels: Map<string, vscode.WebviewPanel> = new Map();
  private lastCursors: Map<string, { line: number; column: number; topLine?: number }> = new Map();

  private pendingActiveTabPath: string | undefined;
  private pendingActiveTabCaptured = false;
  private pendingActiveTabCapturedAt = 0;
  private static readonly PENDING_ACTIVE_TAB_TTL_MS = 15000;

  constructor(private readonly context: vscode.ExtensionContext) {
    this.store = new SnapshotStore(context.workspaceState);
    this.snapshots = this.store.load();
  }

  async snapshotBefore(filePath: string): Promise<void> {
    const absPath = normalizePath(filePath);
    if (this.snapshots.has(absPath)) {
      return;
    }
    const uri = vscode.Uri.file(absPath);
    try {
      await vscode.workspace.fs.stat(uri);
    } catch (err) {
      if (isFileNotFound(err)) {
        this.setSnapshot(absPath,{ content: '', fileExistedBefore: false });
        this.rememberDisplayPath(filePath);
        this.scheduleSave();
      }
      return;
    }

    try {
      const content = decodeText(await vscode.workspace.fs.readFile(uri));
      if (content === undefined || exceedsLineLimit(content)) { return; }
      this.setSnapshot(absPath,{ content, fileExistedBefore: true });
      this.rememberDisplayPath(filePath);
    } catch {
      return;
    }
    this.scheduleSave();
  }

  /**
   * Summary: Opens or reveals the diff editor for a pending file.
   * Input: `filePath` is any path form of the file; `preserveFocus` keeps focus where it is.
   * Output: true when a diff editor is shown, false when there is nothing to review or the file is unreadable.
   * Notice: A pending file whose content matches its snapshot is dropped from the pending list.
   */
  async openDiff(filePath: string, options?: { preserveFocus?: boolean }): Promise<boolean> {
    const absPath = normalizePath(filePath);
    const snapshot = this.snapshots.get(absPath);
    if (snapshot === undefined) { return false; }

    let modifiedContent: string | undefined;
    try {
      modifiedContent = decodeText(await vscode.workspace.fs.readFile(vscode.Uri.file(absPath)));
    } catch {
      return false;
    }
    if (modifiedContent === undefined) { return false; }

    const originalLf = toLf(snapshot.content);
    const currentLf = toLf(modifiedContent);
    const hunks = this.computeHunksCached(absPath, originalLf, currentLf);
    if (hunks.length === 0) {
      if (!snapshot.fileExistedBefore) { return false; }
      this.deleteSnapshot(absPath);
      this.scheduleSave();
      this._onDidChangeDiffs.fire();
      return false;
    }

    const preserveFocus = options?.preserveFocus === true;

    const existing = this.panels.get(absPath);
    if (existing) {
      existing.reveal(vscode.ViewColumn.Active, preserveFocus);
      return true;
    }

    await this.closeTextTabsFor(absPath);

    await vscode.commands.executeCommand(
      'vscode.openWith',
      vscode.Uri.file(canonicalCasePath(absPath)),
      DIFF_EDITOR_VIEW_TYPE,
      { preview: false, preserveFocus } satisfies vscode.TextDocumentShowOptions
    );
    return true;
  }

  computeHunksCached(filePath: string, originalLf: string, currentLf: string): Hunk[] {
    const absPath = normalizePath(filePath);
    const cached = this.hunkCache.get(absPath);
    if (cached && cached.originalLf === originalLf && cached.currentLf === currentLf) {
      return cached.hunks;
    }
    const hunks = calculateHunks(originalLf, currentLf);
    this.hunkCache.set(absPath, { originalLf, currentLf, hunks });
    return hunks;
  }

  private async closeTextTabsFor(absPath: string): Promise<void> {
    await this.closeTextTabsForAll(new Set([absPath]));
  }

  private async closeTextTabsForAll(absPaths: ReadonlySet<string>): Promise<void> {
    const targets: vscode.Tab[] = [];
    for (const group of vscode.window.tabGroups.all) {
      for (const tab of group.tabs) {
        if (!(tab.input instanceof vscode.TabInputText)) { continue; }
        if (absPaths.has(normalizePath(tab.input.uri.fsPath))) {
          if (tab.isDirty) { continue; }
          targets.push(tab);
        }
      }
    }
    if (targets.length === 0) { return; }
    try {
      await vscode.window.tabGroups.close(targets);
    } catch (err) {
      console.error('[code-checkex] closeTextTabsFor failed:', err);
    }
  }

  loadSnapshot(filePath: string, content: string, fileExistedBefore = true): void {
    const absPath = normalizePath(filePath);
    if (!this.snapshots.has(absPath)) {
      this.setSnapshot(absPath,{ content, fileExistedBefore });
      this.rememberDisplayPath(filePath);
      this.scheduleSave();
      this._onDidChangeDiffs.fire();
    }
  }

  /**
   * Summary: Runs one accept, reject, or undo after the previous one has finished.
   * Notice: Reviews span several file operations. Overlapping ones would record states that never existed,
   * for example when reject is clicked twice. Never call a queued method from inside another one.
   */
  private enqueue<T>(review: () => Promise<T>): Promise<T> {
    const result = this.reviewQueue.then(review);
    this.reviewQueue = result.catch(() => undefined);
    return result;
  }

  /**
   * Summary: Accepts several files as one undoable action without opening anything.
   * Output: The number of files that were pending.
   */
  acceptMany(filePaths: readonly string[]): Promise<number> {
    return this.enqueue(async () => this.acceptFiles(filePaths));
  }

  private acceptFiles(filePaths: readonly string[]): number {
    const targets = filePaths.map(normalizePath).filter((absPath) => this.snapshots.has(absPath));
    if (targets.length === 0) { return 0; }
    const action = this.history.beginAction();
    for (const absPath of targets) {
      this.record(action, 'file', absPath, true, this.snapshots.get(absPath)!);
      this.dropPending(absPath);
    }
    this.saveNow();
    this._onDidChangeDiffs.fire();
    return targets.length;
  }

  /**
   * Summary: Rejects several files as one undoable action, restoring or deleting them on disk.
   * Output: The number of files that were pending. Throws on the first file that cannot be restored; the
   * files before it stay rejected and undoable.
   */
  revertMany(filePaths: readonly string[]): Promise<number> {
    return this.enqueue(() => this.revertFiles(filePaths));
  }

  private async revertFiles(filePaths: readonly string[]): Promise<number> {
    const targets = filePaths.map(normalizePath).filter((absPath) => this.snapshots.has(absPath));
    if (targets.length === 0) { return 0; }
    const action = this.history.beginAction();
    try {
      for (const absPath of targets) {
        if (!this.snapshots.has(absPath)) { continue; }
        await this.restoreSnapshot(action, absPath);
        this.dropPending(absPath);
      }
    } finally {
      this.saveNow();
      this._onDidChangeDiffs.fire();
    }
    return targets.length;
  }

  private dropPending(absPath: string): void {
    this.deleteSnapshot(absPath);
    this.closePanel(absPath);
    this.lastCursors.delete(absPath);
  }

  private record(
    action: number,
    kind: ReviewStep['kind'],
    absPath: string,
    resolved: boolean,
    snapshot: SnapshotState,
    write?: ReviewStep['write'],
  ): void {
    this.history.push({
      action, kind, absPath, displayPath: this.getDisplayPath(absPath), resolved, snapshot, write,
    });
  }

  /**
   * Summary: Accepts a file and moves its visible diff editor on to the next pending file.
   * Input: `filePath` is any path form of a pending file.
   * Output: Shows the next pending file in tree order, wrapping to the first; when no other file can be
   * opened, shows the accepted file in the normal text editor.
   * Notice: Files without a visible diff editor are only accepted, so nothing opens unexpectedly.
   * The old panel closes after its replacement opens so that no unrelated tab is shown in between.
   */
  acceptAndAdvance(filePath: string): Promise<void> {
    return this.enqueue(() => this.acceptFile(filePath));
  }

  private async acceptFile(filePath: string): Promise<void> {
    const absPath = normalizePath(filePath);
    const snapshot = this.snapshots.get(absPath);
    if (!snapshot) { return; }
    if (!this.panels.get(absPath)?.visible) {
      this.acceptFiles([absPath]);
      return;
    }

    this.record(this.history.beginAction(), 'file', absPath, true, snapshot);
    await this.resolveAndAdvance(absPath);
  }

  /**
   * Summary: Reverts a file and moves its visible diff editor on to the next pending file.
   * Input: `filePath` is any path form of a pending file.
   * Output: Same navigation as `acceptAndAdvance`; a file that did not exist before is deleted and only closed.
   * Notice: Files without a visible diff editor are only reverted, so nothing opens unexpectedly.
   */
  revertAndAdvance(filePath: string): Promise<void> {
    return this.enqueue(() => this.revertFile(filePath));
  }

  private async revertFile(filePath: string): Promise<void> {
    const absPath = normalizePath(filePath);
    if (!this.snapshots.has(absPath)) { return; }
    if (!this.panels.get(absPath)?.visible) {
      await this.revertFiles([absPath]);
      return;
    }

    await this.restoreSnapshot(this.history.beginAction(), absPath);
    await this.resolveAndAdvance(absPath);
  }

  private async resolveAndAdvance(absPath: string): Promise<void> {
    const index = Math.max(0, this.getPendingIndex(absPath));
    this.deleteSnapshot(absPath);
    this.saveNow();

    const remaining = this.getPendingFiles();
    let advanced = false;
    for (const next of [...remaining.slice(index), ...remaining.slice(0, index)]) {
      advanced = await this.openDiff(next);
      if (advanced) { break; }
    }
    if (!advanced) { await this.reopenAsTextEditor(absPath); }

    this.closePanel(absPath);
    this.lastCursors.delete(absPath);
    this._onDidChangeDiffs.fire();
  }

  private async restoreSnapshot(action: number, absPath: string): Promise<void> {
    const snapshot = this.snapshots.get(absPath)!;
    const before = await this.readText(absPath);
    if (snapshot.fileExistedBefore) {
      await this.writeFile(absPath, snapshot.content);
    } else {
      await this.deleteFile(absPath);
    }
    await this.recordWrite(action, 'file', absPath, true, snapshot, before);
  }

  private async recordWrite(
    action: number,
    kind: ReviewStep['kind'],
    absPath: string,
    resolved: boolean,
    snapshot: SnapshotState,
    before: string | undefined,
  ): Promise<void> {
    const write = before === undefined ? undefined : { before, after: await this.readText(absPath) };
    this.record(action, kind, absPath, resolved, snapshot, write);
  }

  /**
   * Summary: Names what the two undo buttons of a file's diff editor would restore.
   * Input: `filePath` is the file whose diff editor is asking, or undefined outside one.
   * Output: A file name or file count for each button, undefined when there is nothing to undo.
   */
  getUndoLabels(filePath?: string): { block?: string; file?: string } {
    const absPath = filePath === undefined ? undefined : normalizePath(filePath);
    const block = this.history.peekBlock(absPath);
    const steps = this.history.peekFile(absPath);
    const files = new Set(steps.map((step) => step.absPath));
    return {
      block: block && path.basename(block.displayPath),
      file: files.size > 1 ? `${files.size} files` : steps[0] && path.basename(steps[0].displayPath),
    };
  }

  /** Summary: Undoes the last accepted or rejected change block and shows its file. */
  undoBlock(filePath?: string): Promise<boolean> {
    return this.enqueue(() => {
      const step = this.history.peekBlock(filePath === undefined ? undefined : normalizePath(filePath));
      return this.undoSteps(step ? [step] : []);
    });
  }

  /** Summary: Undoes the whole last review of a file, or a whole bulk action, and shows the result. */
  undoFile(filePath?: string): Promise<boolean> {
    return this.enqueue(() =>
      this.undoSteps(this.history.peekFile(filePath === undefined ? undefined : normalizePath(filePath))));
  }

  /**
   * Summary: Reverses steps, puts their files back in the pending list, and shows the first one.
   * Input: `steps` is ordered newest first.
   * Output: true when at least one step was undone.
   * Notice: A file that cannot be restored is left untouched and loses its history, because its older steps
   * could no longer find the state they left behind.
   */
  private async undoSteps(steps: readonly ReviewStep[]): Promise<boolean> {
    this.history.remove(steps);
    const restored = new Set<string>();
    const failed = new Map<string, string>();
    for (const step of steps) {
      if (failed.has(step.absPath)) { continue; }
      const undone = await this.undoStep(step).catch((err: unknown) => {
        console.error('[code-checkex] undo failed:', err);
        return false;
      });
      if (undone) {
        restored.add(step.absPath);
      } else {
        failed.set(step.absPath, path.basename(step.displayPath));
      }
    }

    if (failed.size > 0) {
      this.history.dropWhere((absPath) => failed.has(absPath));
      void vscode.window.showWarningMessage(
        `Code Checkex: could not undo ${Array.from(failed.values()).join(', ')} because it changed after the review or cannot be written.`
      );
    }
    if (restored.size === 0) { return false; }

    this.saveNow();
    this._onDidChangeDiffs.fire();
    const isShown = Array.from(restored).some((absPath) => this.panels.get(absPath)?.visible);
    const target = this.getPendingFiles().find((file) => restored.has(normalizePath(file)));
    if (!isShown && target) { await this.openDiff(target); }
    return true;
  }

  private async undoStep(step: ReviewStep): Promise<boolean> {
    const current = await this.readText(step.absPath);
    if (step.write) {
      const { before, after } = step.write;
      if (current === undefined) {
        await vscode.workspace.fs.createDirectory(vscode.Uri.file(path.dirname(step.displayPath)));
        await this.writeToDisk(vscode.Uri.file(step.displayPath), before);
      } else if (after === undefined) {
        if (toLf(current) !== toLf(before)) { return false; }
      } else {
        const restored = reverseChange(current, before, after);
        if (restored === undefined) { return false; }
        if (restored !== current) { await this.writeFile(step.absPath, restored); }
      }
    } else if (current === undefined) {
      return false;
    }
    this.setSnapshot(step.absPath, step.snapshot);
    this.rememberDisplayPath(step.displayPath);
    return true;
  }

  /** Notice: Other schemes, such as the git side of a source control diff, share the path but not the text. */
  private findOpenDocument(absPath: string): vscode.TextDocument | undefined {
    return vscode.workspace.textDocuments.find((doc) =>
      doc.uri.scheme === 'file' && normalizePath(doc.uri.fsPath) === absPath);
  }

  /**
   * Summary: Reads a file as the user sees it: unsaved editor text first, then disk, undefined when missing.
   * Notice: Fails for a file that is no longer UTF-8 text, so it is never written back damaged.
   */
  private async readText(absPath: string): Promise<string | undefined> {
    const doc = this.findOpenDocument(absPath);
    if (doc?.isDirty) { return doc.getText(); }
    let bytes: Uint8Array;
    try {
      bytes = await vscode.workspace.fs.readFile(vscode.Uri.file(absPath));
    } catch (err) {
      if (fs.existsSync(absPath)) { throw err; }
      return undefined;
    }
    const text = decodeText(bytes);
    if (text === undefined) { throw new Error(`${path.basename(absPath)} is not UTF-8 text`); }
    return text;
  }

  async forgetDeleted(paths: string[]): Promise<number> {
    const roots = paths.map(normalizePath);
    const isUnder = (key: string): boolean => roots.some((root) =>
      key === root || key.startsWith(root.endsWith(path.sep) ? root : root + path.sep));
    const dirty = new Set(vscode.workspace.textDocuments
      .filter((doc) => doc.isDirty)
      .map((doc) => normalizePath(doc.uri.fsPath)));

    const forgotten = new Set<string>();
    for (const key of this.snapshots.keys()) {
      if (!isUnder(key) || dirty.has(key) || fs.existsSync(key)) { continue; }
      forgotten.add(key);
    }
    if (forgotten.size === 0) { return 0; }

    for (const key of forgotten) {
      this.deleteSnapshot(key);
      this.closePanel(key);
      this.lastCursors.delete(key);
      this.displayPaths.delete(key);
    }
    this.saveNow();
    await this.closeTextTabsForAll(forgotten);
    this._onDidChangeDiffs.fire();
    return forgotten.size;
  }

  async acceptAllPending(underRoot?: string): Promise<number> {
    const targets = underRoot
      ? (await this.getPendingSummaries(underRoot)).map((file) => file.path)
      : this.getPendingFiles();
    return this.acceptMany(targets);
  }

  hasPendingDiff(filePath: string): boolean {
    return this.snapshots.has(normalizePath(filePath));
  }

  getPendingFiles(): string[] {
    return this.getPendingOrder().display.slice();
  }

  getPendingIndex(filePath: string): number {
    return this.getPendingOrder().index.get(normalizePath(filePath)) ?? -1;
  }

  getPendingCount(): number {
    return this.snapshots.size;
  }

  async getPendingSummaries(underRoot?: string): Promise<Array<{
    path: string;
    name: string;
    relativePath: string;
    additions: number;
    deletions: number;
  }>> {
    const rootFs = underRoot && underRoot.trim()
      ? vscode.Uri.file(underRoot.trim()).fsPath
      : undefined;
    const rootNorm = rootFs
      ? (process.platform === 'win32' ? rootFs.replace(/[/\\]+$/, '').toLowerCase() : rootFs.replace(/[/\\]+$/, ''))
      : undefined;

    const targets: Array<{ displayPath: string; absPath: string; snapshot: SnapshotState }> = [];
    for (const displayPath of this.getPendingFiles()) {
      const absPath = normalizePath(displayPath);
      if (rootNorm) {
        const fileNorm = process.platform === 'win32' ? absPath.toLowerCase() : absPath;
        const under =
          fileNorm === rootNorm
          || fileNorm.startsWith(rootNorm + path.sep)
          || fileNorm.startsWith(rootNorm + '/');
        if (!under) {
          continue;
        }
      }
      const snapshot = this.snapshots.get(absPath);
      if (snapshot) {
        targets.push({ displayPath, absPath, snapshot });
      }
    }

    type SummaryItem = {
      path: string;
      name: string;
      relativePath: string;
      additions: number;
      deletions: number;
    };
    const out = new Array<SummaryItem>(targets.length);
    let nextIndex = 0;
    const workerCount = Math.min(8, targets.length);
    const workers = Array.from({ length: workerCount }, async () => {
      while (nextIndex < targets.length) {
        const idx = nextIndex++;
        const { displayPath, absPath, snapshot } = targets[idx]!;
        const uri = vscode.Uri.file(absPath);
        let additions = 0;
        let deletions = 0;
        let mtime = -1;
        let size = -1;
        try {
          const stat = await vscode.workspace.fs.stat(uri);
          if (typeof stat.mtime === 'number' && typeof stat.size === 'number') {
            mtime = stat.mtime;
            size = stat.size;
          }
        } catch {
        }

        const cached = this.summaryCache.get(absPath);
        if (
          cached &&
          mtime >= 0 &&
          cached.mtime === mtime &&
          cached.size === size &&
          cached.snapshotContent === snapshot.content
        ) {
          additions = cached.additions;
          deletions = cached.deletions;
        } else {
          let current = '';
          try {
            current = Buffer.from(
              await vscode.workspace.fs.readFile(uri)
            ).toString('utf8');
          } catch {
            current = '';
          }
          try {
            const hunks = this.computeHunksCached(absPath, toLf(snapshot.content), toLf(current));
            for (const hunk of hunks) {
              additions += hunk.addedLines.length;
              deletions += hunk.removedLines.length;
            }
          } catch {
          }
          if (mtime >= 0) {
            this.summaryCache.set(absPath, {
              snapshotContent: snapshot.content,
              mtime,
              size,
              additions,
              deletions,
            });
          }
        }

        const name = path.basename(displayPath);
        let relativePath = name;
        if (rootFs) {
          relativePath = path.relative(rootFs, displayPath) || name;
        } else {
          relativePath = pendingDisplayPath(displayPath);
        }
        out[idx] = {
          path: displayPath,
          name,
          relativePath: relativePath.split(path.sep).join('/'),
          additions,
          deletions,
        };
      }
    });
    await Promise.all(workers);
    return out;
  }

  getPendingFileAt(index: number): string | undefined {
    return this.getPendingOrder().display[index];
  }

  private getPendingOrder(): { display: string[]; index: Map<string, number> } {
    if (!this.pendingOrder) {
      const keyByDisplay = new Map<string, string>();
      for (const key of this.snapshots.keys()) {
        keyByDisplay.set(this.getDisplayPath(key), key);
      }
      const display = sortLikePendingTree(Array.from(keyByDisplay.keys()));
      const index = new Map(display.map((p, i): [string, number] => [keyByDisplay.get(p)!, i]));
      this.pendingOrder = { display, index };
    }
    return this.pendingOrder;
  }

  flushPendingSave(): void {
    if (this.savePending) { this.saveNow(); }
  }

  private scheduleSave(): void {
    if (!this.savePending && Date.now() - this.lastSaveAt >= 500) {
      this.saveNow();
      return;
    }
    this.savePending = true;
    this.saveSoon.schedule();
  }

  private saveNow(): void {
    this.saveSoon.dispose();
    this.savePending = false;
    this.lastSaveAt = Date.now();
    void this.store.save(this.snapshots);
  }

  private setSnapshot(absPath: string, snapshot: SnapshotState): void {
    if (!this.snapshots.has(absPath)) { this.pendingOrder = undefined; }
    this.snapshots.set(absPath, snapshot);
    this.hunkCache.delete(absPath);
    this.summaryCache.delete(absPath);
  }

  private deleteSnapshot(absPath: string): void {
    this.snapshots.delete(absPath);
    this.hunkCache.delete(absPath);
    this.summaryCache.delete(absPath);
    this.pendingOrder = undefined;
  }

  private clearSnapshots(): void {
    this.snapshots.clear();
    this.hunkCache.clear();
    this.summaryCache.clear();
    this.pendingOrder = undefined;
  }

  getDisplayPath(filePath: string): string {
    const key = normalizePath(filePath);
    const known = this.displayPaths.get(key);
    if (known) { return known; }
    const onDisk = canonicalCasePath(key);
    const display = normalizePath(onDisk) === key ? onDisk : key;
    if (display !== key) { this.displayPaths.set(key, display); }
    return display;
  }

  private rememberDisplayPath(filePath: string): void {
    const key = normalizePath(filePath);
    const resolved = path.resolve(filePath);
    if (resolved !== key && normalizePath(resolved) === key) { this.displayPaths.set(key, resolved); }
  }

  getSnapshot(filePath: string): string | undefined {
    return this.snapshots.get(normalizePath(filePath))?.content;
  }

  getSnapshotContent(filePath: string): string | undefined {
    return this.getSnapshot(filePath);
  }

  setLastCursor(filePath: string, line: number, column: number, topLine?: number): void {
    this.lastCursors.set(normalizePath(filePath), { line, column, topLine });
  }

  getActiveFilePath(): string | undefined {
    const active = vscode.window.tabGroups.activeTabGroup.activeTab;
    if (active?.input instanceof vscode.TabInputCustom) {
      if (active.input.viewType === DIFF_EDITOR_VIEW_TYPE) {
        return normalizePath(active.input.uri.fsPath);
      }
    }
    const first = this.panels.keys().next();
    return first.done ? undefined : first.value;
  }

  disposeAll(): void {
    this.clearSnapshots();
    this.displayPaths.clear();
    this.lastCursors.clear();
    for (const panel of this.panels.values()) {
      panel.dispose();
    }
    this.panels.clear();
  }

  /**
   * Summary: Drops every pending diff below one root without touching the files.
   * Input: `root` is an absolute directory, normally a watched repository.
   * Output: The number of dropped diffs; an active diff that was dropped reopens as a text editor.
   * Notice: Diffs of other repositories keep their before-images.
   */
  async clearUnder(root: string): Promise<number> {
    const rootKey = normalizePath(root);
    this.history.dropWhere((absPath) => isSameOrDescendant(absPath, rootKey));
    const keys = Array.from(this.snapshots.keys()).filter((key) => isSameOrDescendant(key, rootKey));
    if (keys.length === 0) { return 0; }
    if (keys.length === this.snapshots.size) {
      await this.clearAll();
      return keys.length;
    }

    const active = this.takeActiveDiffPath();
    const activeDiffPath = active !== undefined && keys.includes(active) ? active : undefined;
    for (const key of keys) {
      this.deleteSnapshot(key);
      this.displayPaths.delete(key);
      if (key !== activeDiffPath) { this.lastCursors.delete(key); }
      this.closePanel(key);
    }
    this.saveNow();
    this._onDidChangeDiffs.fire();
    if (activeDiffPath) { await this.reopenAsTextEditor(activeDiffPath); }
    return keys.length;
  }

  private takeActiveDiffPath(): string | undefined {
    const hint = this.consumePendingActiveTabHint();
    if (!hint.captured) { return this.getLiveActiveDiffPath(); }
    return hint.path !== undefined && this.snapshots.has(hint.path) ? hint.path : undefined;
  }

  async clearAll(): Promise<void> {
    const activeDiffPath = this.takeActiveDiffPath();

    this.disposeAll();
    this.saveSoon.dispose();
    this.savePending = false;
    await this.store.clear();
    this._onDidChangeDiffs.fire();

    if (activeDiffPath) {
      await this.reopenAsTextEditor(activeDiffPath);
    }
  }

  private getLiveActiveDiffPath(): string | undefined {
    const activeTab = vscode.window.tabGroups.activeTabGroup.activeTab;
    return activeTab?.input instanceof vscode.TabInputCustom &&
      activeTab.input.viewType === DIFF_EDITOR_VIEW_TYPE &&
      this.panels.has(normalizePath(activeTab.input.uri.fsPath))
        ? normalizePath(activeTab.input.uri.fsPath)
        : undefined;
  }

  markActiveTabBeforeAutoOpen(): void {
    this.pendingActiveTabPath = this.getCurrentTabFsPath();
    this.pendingActiveTabCaptured = true;
    this.pendingActiveTabCapturedAt = Date.now();
  }

  private getCurrentTabFsPath(): string | undefined {
    const tab = vscode.window.tabGroups.activeTabGroup.activeTab;
    const uri =
      tab?.input instanceof vscode.TabInputText ? tab.input.uri :
      tab?.input instanceof vscode.TabInputCustom ? tab.input.uri :
      tab?.input instanceof vscode.TabInputNotebook ? tab.input.uri :
      undefined;
    return uri ? normalizePath(uri.fsPath) : undefined;
  }

  private consumePendingActiveTabHint(): { captured: boolean; path: string | undefined } {
    const captured = this.pendingActiveTabCaptured;
    const path = this.pendingActiveTabPath;
    const capturedAt = this.pendingActiveTabCapturedAt;
    this.pendingActiveTabCaptured = false;
    this.pendingActiveTabPath = undefined;
    this.pendingActiveTabCapturedAt = 0;
    if (!captured || Date.now() - capturedAt > DiffManager.PENDING_ACTIVE_TAB_TTL_MS) {
      return { captured: false, path: undefined };
    }
    return { captured, path };
  }

  registerPanel(filePath: string, panel: vscode.WebviewPanel): void {
    const absPath = normalizePath(filePath);

    if (!this.snapshots.has(absPath)) {
      panel.dispose();
      return;
    }

    const existing = this.panels.get(absPath);
    if (existing && existing !== panel) {
      existing.dispose();
    }
    this.panels.set(absPath, panel);
  }

  unregisterPanel(filePath: string, panel: vscode.WebviewPanel): void {
    const absPath = normalizePath(filePath);
    const existing = this.panels.get(absPath);
    if (existing === panel) {
      this.panels.delete(absPath);
    }
  }

  private closePanel(absPath: string): void {
    const panel = this.panels.get(absPath);
    if (panel) {
      this.panels.delete(absPath);
      panel.dispose();
    }
  }

  private async reopenAsTextEditor(absPath: string): Promise<void> {
    try {
      await vscode.workspace.fs.stat(vscode.Uri.file(absPath));
    } catch (err) {
      if (!isFileNotFound(err)) {
        console.error('[code-checkex] cannot stat file before reopening:', err);
      }
      this.lastCursors.delete(absPath);
      return;
    }
    const cursor = this.lastCursors.get(absPath);
    this.lastCursors.delete(absPath);
    const uri = vscode.Uri.file(canonicalCasePath(absPath));
    const showOptions: vscode.TextDocumentShowOptions = { preview: false };
    if (cursor) {
      const pos = new vscode.Position(
        Math.max(0, cursor.line - 1),
        Math.max(0, cursor.column - 1)
      );
      showOptions.selection = new vscode.Range(pos, pos);
    }
    try {
      const editor = await vscode.window.showTextDocument(uri, showOptions);
      if (cursor?.topLine !== undefined) {
        const lastLine = Math.max(0, editor.document.lineCount - 1);
        const top = Math.min(lastLine, Math.max(0, cursor.topLine - 1));
        editor.revealRange(
          new vscode.Range(top, 0, top, 0),
          vscode.TextEditorRevealType.AtTop
        );
      }
    } catch (err) {
      console.error('[code-checkex] reopenAsTextEditor failed:', err);
    }
  }

  applyHunkAcceptFromWebview(filePath: string, newOriginal: string, newCurrent: string): Promise<void> {
    return this.enqueue(() => this.acceptBlock(filePath, newOriginal, newCurrent));
  }

  private async acceptBlock(filePath: string, newOriginal: string, newCurrent: string): Promise<void> {
    const absPath = normalizePath(filePath);
    const snapshot = this.snapshots.get(absPath);
    if (!snapshot) { return; }

    const resolved = newOriginal === newCurrent;
    this.record(this.history.beginAction(), 'block', absPath, resolved, snapshot);
    this.setSnapshot(absPath,{
      ...snapshot,
      content: fromLf(newOriginal, detectEol(snapshot.content)),
    });
    this.saveNow();

    if (resolved) {
      await this.resolveAndAdvance(absPath);
    } else {
      this._onDidChangeDiffs.fire();
    }
  }

  applyHunkRejectFromWebview(filePath: string, newOriginal: string, newCurrent: string): Promise<void> {
    return this.enqueue(() => this.rejectBlock(filePath, newOriginal, newCurrent));
  }

  private async rejectBlock(filePath: string, newOriginal: string, newCurrent: string): Promise<void> {
    const absPath = normalizePath(filePath);
    const snapshot = this.snapshots.get(absPath);
    if (!snapshot) { return; }

    const resolved = newOriginal === newCurrent;
    const before = await this.readText(absPath);
    await this.writeFile(absPath, newCurrent, { fromLf: true });
    if (resolved && !snapshot.fileExistedBefore && newCurrent.length === 0) {
      await this.deleteFile(absPath);
    }
    await this.recordWrite(this.history.beginAction(), 'block', absPath, resolved, snapshot, before);

    if (resolved) {
      await this.resolveAndAdvance(absPath);
    } else {
      this._onDidChangeDiffs.fire();
    }
  }

  private async writeFile(
    absPath: string,
    content: string,
    opts?: { fromLf?: boolean }
  ): Promise<void> {
    const uri = vscode.Uri.file(absPath);
    const doc = this.findOpenDocument(absPath);

    let payload = content;
    if (opts?.fromLf) {
      let eol: '\r\n' | '\n';
      if (doc) {
        eol = doc.eol === vscode.EndOfLine.CRLF ? '\r\n' : '\n';
      } else {
        try {
          const bytes = await vscode.workspace.fs.readFile(uri);
          eol = detectEol(Buffer.from(bytes).toString('utf8'));
        } catch {
          eol = '\n';
        }
      }
      payload = fromLf(content, eol);
    }

    if (doc) {
      const edit = new vscode.WorkspaceEdit();
      const fullRange = new vscode.Range(
        new vscode.Position(0, 0),
        doc.lineAt(doc.lineCount - 1).range.end
      );
      edit.replace(uri, fullRange, payload);
      const applied = await vscode.workspace.applyEdit(edit);
      await doc.save();
      if (!applied || doc.isDirty) {
        throw new Error(`${path.basename(absPath)} could not be saved`);
      }
    } else {
      await this.writeToDisk(uri, payload);
    }
  }

  private async writeToDisk(uri: vscode.Uri, content: string): Promise<void> {
    this._onWillWriteFile.fire({ absPath: normalizePath(uri.fsPath), content });
    await vscode.workspace.fs.writeFile(uri, Buffer.from(content, 'utf8'));
  }

  private async deleteFile(absPath: string): Promise<void> {
    try {
      await vscode.workspace.fs.delete(vscode.Uri.file(absPath));
    } catch (err) {
      if (!isFileNotFound(err)) {
        throw err;
      }
    }
  }
}
