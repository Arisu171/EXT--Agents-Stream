/**
 * code-checkex: diff review for Easier Codex.
 * Copyright (c) 2026 orias <alongworkez@gmail.com>
 * SPDX-License-Identifier: MIT
 */

import * as vscode from 'vscode';
import { DiffManager } from './check/diffManager';
import { DiffEditorProvider, DIFF_EDITOR_VIEW_TYPE } from './check/diffWebviewPanel';
import { IAiRunner } from './runner/aiRunner';
import { WorkspaceWatcher } from './watcher/workspaceWatcher';
import { migrateLegacyTextFileSettings, refreshTextFileRules } from './watcher/fileTypeRules';
import { refreshFileSizeLimit } from './watcher/fileSizeLimit';
import { isExcludedPathSegment, refreshPathExclusions } from './watcher/pathExclusions';
import { GitBranchWatcher } from './watcher/gitBranchWatcher';
import { registerAllCommands } from './cmds/commandsRegistry';
import { NavigationManager } from './check/navigationManager';
import { PendingFilesPanel } from './views/pendingFilesPanel';
import { coalesce } from './utils/coalesce';

const LOG_PREFIX = '[code-checkex]';

let diagnosticChannel: vscode.OutputChannel | undefined;

function debugLog(message: string): void {
  const line = `${LOG_PREFIX} ${new Date().toISOString()} ${message}`;
  console.log(line);
  diagnosticChannel?.appendLine(line);
}

function debugError(message: string, error?: unknown): void {
  const detail = error instanceof Error ? `${error.name}: ${error.message}\n${error.stack ?? ''}` : String(error ?? '');
  const line = `${LOG_PREFIX} ${new Date().toISOString()} ${message} ${detail}`;
  console.error(line, error ?? '');
  diagnosticChannel?.appendLine(line);
}

/**
 * Summary: Contract that Code Checkex exposes to Codex Agents.
 * Notice: `watchDirectories` replaces the previous set. Directories outside the workspace make their git
 * repository watched for edits; the others are ignored.
 */
export interface CodeCheckexApi {
  getPendingSummaries(underRoot?: string): Promise<Array<{
    path: string;
    name: string;
    relativePath: string;
    additions: number;
    deletions: number;
  }>>;
  acceptFile(filePath: string): Promise<void>;
  rejectFile(filePath: string): Promise<void>;
  acceptAllPending(underRoot?: string): Promise<number>;
  openPendingFile(filePath: string): Promise<void>;
  watchDirectories(directories: string[]): void;
}

export async function activate(context: vscode.ExtensionContext): Promise<CodeCheckexApi> {
  diagnosticChannel = vscode.window.createOutputChannel('Code Checkex');
  context.subscriptions.push(diagnosticChannel);

  try {
    return await activateExtension(context);
  } catch (error: unknown) {
    debugError('activate:failed', error);
    void vscode.window.showErrorMessage(
      `Code Checkex failed to activate: ${error instanceof Error ? error.message : String(error)}`
    );
    throw error;
  }
}

async function activateExtension(context: vscode.ExtensionContext): Promise<CodeCheckexApi> {
  debugLog(`activate:start mode=${context.extensionMode}`);

  await migrateLegacyTextFileSettings();
  refreshTextFileRules();
  refreshFileSizeLimit();
  refreshPathExclusions();

  const diffManager = new DiffManager(context);
  const workspaceWatcher = new WorkspaceWatcher(diffManager);
  const gitBranchWatcher = new GitBranchWatcher(diffManager, context.workspaceState, workspaceWatcher);
  const navigationManager = new NavigationManager(diffManager);
  context.subscriptions.push({ dispose: () => diffManager.flushPendingSave() });

  const diffEditorProvider = new DiffEditorProvider(context.extensionUri, diffManager);
  context.subscriptions.push(
    vscode.window.registerCustomEditorProvider(
      DIFF_EDITOR_VIEW_TYPE,
      diffEditorProvider,
      {
        webviewOptions: { retainContextWhenHidden: true },
        supportsMultipleEditorsPerDocument: false,
      }
    )
  );

  const pendingFilesPanel = new PendingFilesPanel(context.extensionUri, diffManager, context.globalState);
  context.subscriptions.push(
    vscode.window.registerWebviewViewProvider(
      PendingFilesPanel.viewType,
      pendingFilesPanel,
      { webviewOptions: { retainContextWhenHidden: true } }
    ),
    { dispose: () => pendingFilesPanel.dispose() },
    diffManager.onDidChangeDiffs(() => pendingFilesPanel.scheduleRefresh()),
    vscode.commands.registerCommand('code-checkex.pendingFiles.viewAsTree', () => pendingFilesPanel.setViewMode('tree')),
    vscode.commands.registerCommand('code-checkex.pendingFiles.viewAsList', () => pendingFilesPanel.setViewMode('list')),
  );

  let activeRunner: IAiRunner | undefined;

  context.subscriptions.push(
    { dispose: () => diffManager.disposeAll() },
    { dispose: () => workspaceWatcher.dispose() },
    { dispose: () => gitBranchWatcher.dispose() },
    { dispose: () => activeRunner?.cancel?.() }
  );

  context.subscriptions.push(
    vscode.workspace.onDidChangeConfiguration((e) => {
      if (e.affectsConfiguration('code-checkex.supportedFileDetectionMode') ||
          e.affectsConfiguration('code-checkex.includedPaths') ||
          e.affectsConfiguration('code-checkex.supportedFileExtensions') ||
          e.affectsConfiguration('code-checkex.supportedFilenames') ||
          e.affectsConfiguration('code-checkex.supportedFilenamePatterns')) {
        refreshTextFileRules();
        workspaceWatcher.rebuildBaselineAfterRuleChange();
      }
      if (e.affectsConfiguration('code-checkex.maxFileLines')) {
        refreshFileSizeLimit();
      }
      if (e.affectsConfiguration('code-checkex.excludedPaths') ||
          e.affectsConfiguration('code-checkex.respectGitignore')) {
        refreshPathExclusions();
        workspaceWatcher.rebuildBaselineAfterRuleChange();
      }
    })
  );

  const gitignoreWatcher = vscode.workspace.createFileSystemWatcher('**/.gitignore');
  const onGitignoreChange = (uri: vscode.Uri): void => {
    if (!isExcludedPathSegment(uri.fsPath)) { workspaceWatcher.scheduleIgnoreRulesRefresh(); }
  };
  context.subscriptions.push(
    gitignoreWatcher,
    gitignoreWatcher.onDidCreate(onGitignoreChange),
    gitignoreWatcher.onDidChange(onGitignoreChange),
    gitignoreWatcher.onDidDelete(onGitignoreChange),
  );

  workspaceWatcher.start();
  gitBranchWatcher.start();

  registerAllCommands({
    diffManager,
    context,
    getRunner: () => activeRunner,
    setRunner: (r) => { activeRunner = r; },
  });

  context.subscriptions.push(
    vscode.commands.registerCommand('code-checkex.nextFile', () => navigationManager.nextFile()),
    vscode.commands.registerCommand('code-checkex.prevFile', () => navigationManager.prevFile()),
  );

  function updatePendingContext(): void {
    const has = diffManager.getPendingCount() > 0;
    void vscode.commands.executeCommand('setContext', 'code-checkex.hasPendingDiff', has);
  }

  const pendingContextSoon = coalesce(updatePendingContext, 150, 800);
  context.subscriptions.push(
    { dispose: () => pendingContextSoon.dispose() },
    diffManager.onDidChangeDiffs(() => pendingContextSoon.schedule()),
    vscode.window.tabGroups.onDidChangeTabs(() => pendingContextSoon.schedule())
  );

  const autoRouting = new Set<string>();

  const autoRouteTab = (tab: vscode.Tab): void => {
    if (!(tab.input instanceof vscode.TabInputText)) { return; }
    if (tab.isDirty) { return; }
    const fsPath = tab.input.uri.fsPath;
    if (!diffManager.hasPendingDiff(fsPath)) { return; }
    if (autoRouting.has(fsPath)) { return; }
    autoRouting.add(fsPath);
    void (async () => {
      try {
        await vscode.window.tabGroups.close(tab);
        await diffManager.openDiff(fsPath);
      } catch (err) {
        console.error('[code-checkex] auto-route failed:', err);
      } finally {
        autoRouting.delete(fsPath);
      }
    })();
  };

  context.subscriptions.push(
    vscode.window.tabGroups.onDidChangeTabs((e) => {
      for (const tab of e.opened) { autoRouteTab(tab); }
    })
  );

  for (const group of vscode.window.tabGroups.all) {
    for (const tab of group.tabs) { autoRouteTab(tab); }
  }

  updatePendingContext();
  debugLog('activate:complete (diff-only)');

  const api: CodeCheckexApi = {
    getPendingSummaries: (underRoot?: string) => diffManager.getPendingSummaries(underRoot),
    acceptFile: async (filePath: string) => { await diffManager.acceptAndAdvance(filePath); },
    rejectFile: async (filePath: string) => { await diffManager.revertAndAdvance(filePath); },
    acceptAllPending: (underRoot?: string) => diffManager.acceptAllPending(underRoot),
    openPendingFile: async (filePath: string) => { await diffManager.openDiff(filePath); },
    watchDirectories: (directories: string[]) => {
      workspaceWatcher.setExternalDirectories(directories);
      gitBranchWatcher.syncRoots();
    },
  };
  return api;
}

export function deactivate(): void {
}
