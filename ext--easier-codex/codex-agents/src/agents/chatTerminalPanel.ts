import * as path from 'path';
import * as vscode from 'vscode';
import { buildChatTerminalHtml } from './chatTerminalHtml';
import { TerminalSessionStore } from './terminalSessions';
import { listIdeTerminalProfiles } from './terminalProfiles';
import { isAbsoluteFsPath } from './cwdTracker';
import { formatPaths, formatReviewNote, type ReviewNote } from './agentInput';
import {
  commitLaunchTemplates,
  deleteLaunchTemplate,
  findLaunchTemplate,
  loadLaunchTemplates,
  onLaunchTemplatesChanged,
  upsertLaunchTemplate,
} from './launchTemplates';
import {
  BurstDetectionSettings,
  DEFAULT_BURST_DETECTION_SETTINGS,
  DEFAULT_FILE_LIMIT_SETTINGS,
  DEFAULT_FOCUS_SETTINGS,
  DEFAULT_SETTINGS,
  FileLimitSettings,
  FocusSettings,
  IncomingMessage,
  MAX_FILE_LINES_CEILING,
  TerminalSettings,
  TerminalSettingsPayload,
  ThemePreset,
} from './terminalTypes';
import { THEME_PRESET_IDS } from './terminalThemes';

const SETTINGS_KEY = 'codex-agents.terminal.settings';
const CHECK_EXTENSION_ID = 'orias.code-checkex';
const TERMINAL_FOCUS_CONTEXT = 'codex-agents.terminalFocus';

export type PendingSummary = {
  path: string;
  name: string;
  relativePath: string;
  additions: number;
  deletions: number;
};

export interface CheckApi {
  getPendingSummaries(underRoot?: string): Promise<PendingSummary[]>;
  acceptFile(filePath: string): Promise<void>;
  rejectFile(filePath: string): Promise<void>;
  acceptAllPending(underRoot?: string): Promise<number>;
  openPendingFile(filePath: string): Promise<void>;
  watchDirectories?(directories: string[]): void;
}

export class ChatTerminalPanel implements vscode.WebviewViewProvider {
  public static readonly viewType = 'codex-agents.terminal';

  private view?: vscode.WebviewView;
  private webview?: vscode.Webview;
  private messageSub?: vscode.Disposable;
  private disposeSub?: vscode.Disposable;
  private readonly sessionSubs: vscode.Disposable[] = [];
  private restoreQueue: unknown[] | undefined;

  constructor(
    private readonly context: vscode.ExtensionContext,
    private readonly sessions: TerminalSessionStore,
    private readonly injectedCheckApi?: CheckApi,
  ) {
    this.sessionSubs.push(
      onLaunchTemplatesChanged(() => this.postLaunchMenu()),
      sessions.onCreated((session) => this.postSession({ type: 'sessionCreated', ...session })),
      sessions.onClosed((id) => {
        this.postSession({ type: 'sessionClosed', id });
        void this.syncWatchedDirectories();
      }),
      sessions.onData(({ id, data }) => this.postSession({ type: 'data', id, data })),
      sessions.onExit(({ id, code }) => this.postSession({ type: 'exit', id, code })),
      sessions.onError(({ id, message }) => this.postSession({ type: 'error', id, message })),
      sessions.onCwd(({ id }) => {
        void this.syncWatchedDirectories();
        if (id === this.sessions.activeId) {
          void this.postPendingSummaries();
        }
      }),
    );
  }

  resolveWebviewView(webviewView: vscode.WebviewView): void {
    this.view = webviewView;
    this.attach(webviewView.webview);
    this.disposeSub?.dispose();
    this.disposeSub = vscode.Disposable.from(
      webviewView.onDidDispose(() => {
        if (this.view === webviewView) {
          this.detach();
        }
      }),
      webviewView.onDidChangeVisibility(() => {
        if (!webviewView.visible) {
          this.setTerminalFocusContext(false);
        }
      }),
    );
  }

  focusTerminal(): void {
    if (!this.view) {
      void vscode.commands.executeCommand(`${ChatTerminalPanel.viewType}.focus`);
      return;
    }
    this.view.show(false);
    this.post({ type: 'focusTerminal' });
  }

  /** Summary: Adds a note about a change block to the prompt of the active terminal. */
  addReviewNote(note: ReviewNote): boolean {
    return this.insertIntoPrompt((cwd) => formatReviewNote(note, cwd));
  }

  /** Summary: Adds file and folder paths to the prompt of the active terminal. */
  insertPaths(filePaths: readonly string[]): boolean {
    return this.insertIntoPrompt((cwd) => formatPaths(filePaths, cwd));
  }

  private insertIntoPrompt(format: (cwd: string) => string): boolean {
    const inserted = this.sessions.insertIntoPrompt(format);
    this.focusTerminal();
    if (!inserted) {
      void vscode.window.showInformationMessage('Start an agent in the Codex Agents terminal, then try again.');
    }
    return inserted;
  }

  /** Summary: Asks for a terminal profile or launch template and opens it in the given directory. */
  async openTerminalAt(directory: string): Promise<void> {
    type LaunchItem = vscode.QuickPickItem & { profileId?: string; templateId?: string };
    const profiles = listIdeTerminalProfiles().slice().sort((a, b) => Number(b.isDefault) - Number(a.isDefault));
    const items: LaunchItem[] = [
      ...loadLaunchTemplates().map((t) => ({ label: t.name, description: 'template', templateId: t.id })),
      ...profiles.map((p) => ({ label: p.label, description: p.isDefault ? 'default' : '', profileId: p.id })),
    ];
    const picked = await vscode.window.showQuickPick(items, { placeHolder: `Open in ${directory}` });
    if (!picked) {
      return;
    }
    const template = findLaunchTemplate(picked.templateId);
    this.sessions.create({
      ...this.sessions.getActiveSize(),
      profileId: template?.profileId ?? picked.profileId,
      commands: template?.commands,
      title: template?.name,
      cwd: directory,
    });
    this.focusTerminal();
  }

  dispose(): void {
    for (const d of this.sessionSubs) {
      d.dispose();
    }
    this.detach();
  }

  private setTerminalFocusContext(focused: boolean): void {
    void vscode.commands.executeCommand('setContext', TERMINAL_FOCUS_CONTEXT, focused);
  }

  private detach(): void {
    this.setTerminalFocusContext(false);
    this.messageSub?.dispose();
    this.messageSub = undefined;
    this.disposeSub?.dispose();
    this.disposeSub = undefined;
    this.webview = undefined;
    this.view = undefined;
    this.restoreQueue = undefined;
  }

  private attach(webview: vscode.Webview): void {
    this.webview = webview;
    const assetsRoot = vscode.Uri.joinPath(this.context.extensionUri, 'assets');
    webview.options = {
      enableScripts: true,
      localResourceRoots: [assetsRoot],
    };
    this.messageSub?.dispose();
    this.messageSub = webview.onDidReceiveMessage((msg: IncomingMessage) => {
      void this.onMessage(msg);
    });
    webview.html = buildChatTerminalHtml({
      webview,
      extensionUri: this.context.extensionUri,
    });
  }

  private async onMessage(msg: IncomingMessage): Promise<void> {
    if (!msg || typeof msg !== 'object') {
      return;
    }
    switch (msg.type) {
      case 'ready':
        await this.restoreSessions(msg.cols, msg.rows);
        this.postDiffExtensionState();
        await this.postPendingSummaries();
        return;
      case 'createSession': {
        const template = findLaunchTemplate(msg.templateId);
        this.sessions.create({
          cols: msg.cols,
          rows: msg.rows,
          profileId: template?.profileId ?? msg.profileId,
          commands: template?.commands,
          title: template?.name,
        });
        return;
      }
      case 'requestLaunchMenu':
        this.postLaunchMenu();
        return;
      case 'closeSession':
        this.sessions.close(msg.id);
        return;
      case 'input':
        this.sessions.write(msg.id, msg.data);
        return;
      case 'terminalFocusState':
        this.setTerminalFocusContext(!!msg.focused);
        return;
      case 'clipboardWrite': {
        const text = typeof msg.text === 'string' ? msg.text : '';
        if (text) {
          await vscode.env.clipboard.writeText(text);
        }
        return;
      }
      case 'clipboardPaste': {
        const text = await vscode.env.clipboard.readText();
        this.post({ type: 'clipboardPasteResult', id: msg.id, text: text ?? '' });
        return;
      }
      case 'openLink':
        await this.openExternalLink(msg.url);
        return;
      case 'openTerminalFile':
        await this.openTerminalFileLink(msg.path, msg.line, msg.col, msg.id);
        return;
      case 'resize':
        this.sessions.resize(msg.id, msg.cols, msg.rows);
        return;
      case 'activeSession':
        this.sessions.activeId = msg.id;
        await this.postPendingSummaries();
        return;
      case 'restart':
        this.sessions.restart(msg.id);
        return;
      case 'getSettings':
        this.post({
          type: 'settings',
          settings: this.loadSettingsPayload(),
          templates: loadLaunchTemplates(),
        });
        return;
      case 'updateSettings':
        await this.saveAdvanced(msg.settings);
        this.post({
          type: 'settings',
          settings: this.loadSettingsPayload(),
          templates: loadLaunchTemplates(),
        });
        return;
      case 'upsertTemplate':
        try {
          upsertLaunchTemplate(msg.template);
          this.postLaunchMenu();
          this.post({
            type: 'settings',
            settings: this.loadSettingsPayload(),
            templates: loadLaunchTemplates(),
          });
        } catch (err: unknown) {
          void vscode.window.showErrorMessage(
            `Could not apply template: ${err instanceof Error ? err.message : String(err)}`
          );
        }
        return;
      case 'deleteTemplate':
        deleteLaunchTemplate(msg.id);
        this.postLaunchMenu();
        this.post({
          type: 'settings',
          settings: this.loadSettingsPayload(),
          templates: loadLaunchTemplates(),
        });
        return;
      case 'commitTemplates':
        try {
          if (msg.template) {
            upsertLaunchTemplate(msg.template);
          }
          await commitLaunchTemplates();
          this.postLaunchMenu();
          this.post({
            type: 'settings',
            settings: this.loadSettingsPayload(),
            templates: loadLaunchTemplates(),
          });
        } catch (err: unknown) {
          void vscode.window.showErrorMessage(
            `Could not save templates: ${err instanceof Error ? err.message : String(err)}`
          );
        }
        return;
      case 'acceptAllChanges': {
        const cwd = this.sessions.getActiveCwd();
        await this.review('accept', (api) =>
          api.acceptAllPending(cwd && isAbsoluteFsPath(cwd) ? cwd : undefined));
        return;
      }
      case 'requestPendingSummaries':
        await this.postPendingSummaries();
        return;
      case 'acceptPendingFile':
        await this.review('accept', (api) => api.acceptFile(msg.path));
        return;
      case 'rejectPendingFile':
        await this.review('reject', (api) => api.rejectFile(msg.path));
        return;
      case 'openPendingFile':
        await this.review('open', (api) => api.openPendingFile(msg.path));
        return;
      default:
        return;
    }
  }

  /** Summary: Runs a pending-file action, reports a failure to the user, and refreshes the footer. */
  private async review(verb: string, run: (api: CheckApi) => Promise<unknown>): Promise<void> {
    const api = await this.resolveCheckApi();
    if (!api) {
      void vscode.window.showInformationMessage(`Install “Code Checkex” to ${verb} pending diffs from this footer.`);
      return;
    }
    try {
      await run(api);
    } catch (err: unknown) {
      const message = err instanceof Error ? err.message : String(err);
      void vscode.window.showErrorMessage(`Codex Agents: could not ${verb} pending files - ${message}`);
    }
    await this.postPendingSummaries();
  }

  private async postPendingSummaries(): Promise<void> {
    const api = await this.resolveCheckApi();
    if (!api) {
      this.post({ type: 'pendingSummaries', available: false, files: [] });
      return;
    }
    const underRoot = this.sessions.getActiveCwd();
    try {
      const all = await api.getPendingSummaries();
      const list = Array.isArray(all) ? all : [];
      const files = filterPendingUnderRoot(list, underRoot);
      this.post({
        type: 'pendingSummaries',
        available: true,
        files,
        cwd: underRoot,
      });
    } catch (err: unknown) {
      console.error('[codex-agents] getPendingSummaries failed:', err);
      this.post({ type: 'pendingSummaries', available: false, files: [] });
    }
  }

  private async syncWatchedDirectories(): Promise<void> {
    const api = await this.resolveCheckApi();
    try {
      api?.watchDirectories?.(this.sessions.getCwds());
    } catch (err: unknown) {
      console.error('[codex-agents] watchDirectories failed:', err);
    }
  }

  private postDiffExtensionState(): void {
    void this.resolveCheckApi().then((api) => {
      this.post({ type: 'diffExtensionState', available: !!api });
    });
  }

  private async resolveCheckApi(): Promise<CheckApi | undefined> {
    if (this.injectedCheckApi && typeof this.injectedCheckApi.getPendingSummaries === 'function') {
      return this.injectedCheckApi;
    }
    const ext = vscode.extensions.getExtension(CHECK_EXTENSION_ID);
    if (!ext) {
      return undefined;
    }
    try {
      const exports = ext.isActive ? ext.exports : await ext.activate();
      if (!exports || typeof exports.getPendingSummaries !== 'function') {
        return undefined;
      }
      return exports as CheckApi;
    } catch (err: unknown) {
      console.error('[codex-agents] activate Code Checkex failed:', err);
      return undefined;
    }
  }

  private postLaunchMenu(): void {
    const profiles = listIdeTerminalProfiles().map((p) => ({
      id: p.id,
      label: p.label,
      isDefault: p.isDefault,
    }));
    this.post({
      type: 'launchMenu',
      profiles,
      templates: loadLaunchTemplates(),
    });
  }

  private postSession(msg: unknown): void {
    if (this.restoreQueue) {
      this.restoreQueue.push(msg);
      return;
    }
    this.post(msg);
  }

  private post(msg: unknown): void {
    try {
      void this.webview?.postMessage(msg);
    } catch {
    }
  }

  private async openExternalLink(rawUrl: string): Promise<void> {
    if (typeof rawUrl !== 'string' || !rawUrl.trim()) {
      return;
    }
    let uri: vscode.Uri;
    try {
      uri = vscode.Uri.parse(rawUrl.trim(), true);
    } catch {
      return;
    }
    const scheme = uri.scheme.toLowerCase();
    if (scheme === 'file') {
      await this.openUriInEditor(uri);
      return;
    }
    if (scheme !== 'http' && scheme !== 'https' && scheme !== 'mailto') {
      return;
    }
    await vscode.env.openExternal(uri);
  }

  private async openTerminalFileLink(
    rawPath: string,
    line?: number,
    col?: number,
    sessionId?: string,
  ): Promise<void> {
    if (typeof rawPath !== 'string' || !rawPath.trim()) {
      return;
    }
    const cleaned = rawPath.trim().replace(/^["']|["']$/g, '');
    const candidates: string[] = [];
    if (isAbsoluteFsPath(cleaned)) {
      candidates.push(cleaned);
    } else {
      const cwd = this.sessions.getCwd(sessionId);
      if (cwd && isAbsoluteFsPath(cwd)) {
        candidates.push(path.resolve(cwd, cleaned));
      }
      for (const folder of vscode.workspace.workspaceFolders ?? []) {
        const resolved = path.resolve(folder.uri.fsPath, cleaned);
        if (!candidates.includes(resolved)) {
          candidates.push(resolved);
        }
      }
    }

    for (const candidate of candidates) {
      const uri = vscode.Uri.file(candidate);
      try {
        const stat = await vscode.workspace.fs.stat(uri);
        if ((stat.type & vscode.FileType.Directory) !== 0) {
          await vscode.commands.executeCommand('revealInExplorer', uri);
          return;
        }
        await this.openUriInEditor(uri, line, col);
        return;
      } catch {
      }
    }
    void vscode.window.showWarningMessage(`Could not find file: ${cleaned}`);
  }

  private async openUriInEditor(uri: vscode.Uri, line?: number, col?: number): Promise<void> {
    const showOptions: vscode.TextDocumentShowOptions = { preview: false };
    if (typeof line === 'number' && Number.isFinite(line) && line >= 1) {
      const zeroLine = Math.floor(line) - 1;
      const zeroCol = typeof col === 'number' && Number.isFinite(col) && col >= 1
        ? Math.floor(col) - 1
        : 0;
      const pos = new vscode.Position(zeroLine, zeroCol);
      showOptions.selection = new vscode.Range(pos, pos);
    }
    await vscode.window.showTextDocument(uri, showOptions);
  }

  private async restoreSessions(cols?: number, rows?: number): Promise<void> {
    if (this.sessions.size === 0) {
      const safeCols = typeof cols === 'number' && Number.isFinite(cols) && cols >= 20 ? Math.floor(cols) : 80;
      const safeRows = typeof rows === 'number' && Number.isFinite(rows) && rows >= 5 ? Math.floor(rows) : 24;
      this.sessions.create({ cols: safeCols, rows: safeRows });
      return;
    }
    this.restoreQueue = [];
    try {
      const sessions = await this.sessions.snapshot();
      this.post({ type: 'restoreSessions', sessions, activeId: this.sessions.activeId });
    } finally {
      const queued = this.restoreQueue ?? [];
      this.restoreQueue = undefined;
      for (const msg of queued) {
        this.post(msg);
      }
    }
  }

  private loadSettings(): TerminalSettings {
    const stored = this.context.globalState.get<Partial<TerminalSettings>>(SETTINGS_KEY);
    if (!stored || typeof stored !== 'object') {
      return { ...DEFAULT_SETTINGS, customColors: { ...DEFAULT_SETTINGS.customColors } };
    }
    const presets: string[] = ['vscode', 'custom', ...THEME_PRESET_IDS];
    let themePreset = presets.includes(stored.themePreset as string)
      ? (stored.themePreset as ThemePreset)
      : DEFAULT_SETTINGS.themePreset;
    if (themePreset === 'ubuntu') {
      themePreset = 'vscode';
    }
    const fontFamilyRaw =
      typeof stored.fontFamily === 'string' && stored.fontFamily.trim()
        ? stored.fontFamily
        : DEFAULT_SETTINGS.fontFamily;
    const migratedFromUbuntu =
      stored.themePreset === 'ubuntu' || /ubuntu mono/i.test(fontFamilyRaw);
    const settings: TerminalSettings = {
      fontFamily: /ubuntu mono/i.test(fontFamilyRaw) ? DEFAULT_SETTINGS.fontFamily : fontFamilyRaw,
      fontSize: typeof stored.fontSize === 'number' ? stored.fontSize : DEFAULT_SETTINGS.fontSize,
      themePreset,
      customColors: {
        background:
          migratedFromUbuntu
            ? DEFAULT_SETTINGS.customColors.background
            : (stored.customColors?.background ?? DEFAULT_SETTINGS.customColors.background),
        foreground:
          migratedFromUbuntu
            ? DEFAULT_SETTINGS.customColors.foreground
            : (stored.customColors?.foreground ?? DEFAULT_SETTINGS.customColors.foreground),
        cursor:
          migratedFromUbuntu
            ? DEFAULT_SETTINGS.customColors.cursor
            : (stored.customColors?.cursor ?? DEFAULT_SETTINGS.customColors.cursor),
      },
      cursorStyle: stored.cursorStyle ?? DEFAULT_SETTINGS.cursorStyle,
      cursorBlink: typeof stored.cursorBlink === 'boolean' ? stored.cursorBlink : DEFAULT_SETTINGS.cursorBlink,
    };
    if (migratedFromUbuntu) {
      void this.context.globalState.update(SETTINGS_KEY, settings);
    }
    return settings;
  }

  private loadSettingsPayload(): TerminalSettingsPayload {
    const config = vscode.workspace.getConfiguration('code-checkex');
    const chatConfig = vscode.workspace.getConfiguration('codex-agents');
    const burst: BurstDetectionSettings = {
      burstDetectionEnabled: config.get('burstDetectionEnabled', DEFAULT_BURST_DETECTION_SETTINGS.burstDetectionEnabled),
      burstDetectionWindowMs: config.get('burstDetectionWindowMs', DEFAULT_BURST_DETECTION_SETTINGS.burstDetectionWindowMs),
      burstDetectionThreshold: config.get('burstDetectionThreshold', DEFAULT_BURST_DETECTION_SETTINGS.burstDetectionThreshold),
      burstDetectionHoldMs: config.get('burstDetectionHoldMs', DEFAULT_BURST_DETECTION_SETTINGS.burstDetectionHoldMs),
    };
    const limits: FileLimitSettings = {
      maxFileLines: config.get('maxFileLines', DEFAULT_FILE_LIMIT_SETTINGS.maxFileLines),
    };
    const focus: FocusSettings = {
      preventAltMenuFocus: chatConfig.get('preventAltMenuFocus', DEFAULT_FOCUS_SETTINGS.preventAltMenuFocus),
    };
    return { ...this.loadSettings(), ...burst, ...limits, ...focus };
  }

  private async saveAdvanced(incoming: TerminalSettingsPayload): Promise<void> {
    const config = vscode.workspace.getConfiguration('code-checkex');
    const chatConfig = vscode.workspace.getConfiguration('codex-agents');
    await Promise.all([
      this.context.globalState.update(SETTINGS_KEY, this.loadSettings()),
      config.update('burstDetectionEnabled', !!incoming.burstDetectionEnabled, vscode.ConfigurationTarget.Global),
      config.update(
        'burstDetectionWindowMs',
        Math.min(5000, Math.max(50, Number(incoming.burstDetectionWindowMs) || 300)),
        vscode.ConfigurationTarget.Global
      ),
      config.update(
        'burstDetectionThreshold',
        Math.min(500, Math.max(2, Number(incoming.burstDetectionThreshold) || 8)),
        vscode.ConfigurationTarget.Global
      ),
      config.update(
        'burstDetectionHoldMs',
        Math.min(10000, Math.max(500, Number(incoming.burstDetectionHoldMs) || 2000)),
        vscode.ConfigurationTarget.Global
      ),
      config.update(
        'maxFileLines',
        Math.min(MAX_FILE_LINES_CEILING, Math.max(0, Math.floor(Number(incoming.maxFileLines) || 0))),
        vscode.ConfigurationTarget.Global
      ),
      chatConfig.update('preventAltMenuFocus', !!incoming.preventAltMenuFocus, vscode.ConfigurationTarget.Global),
    ]);
  }
}

function normalizeRoot(root: string): string {
  const fsPath = vscode.Uri.file(root).fsPath.replace(/[/\\]+$/, '');
  return process.platform === 'win32' ? fsPath.toLowerCase() : fsPath;
}

function isUnderRoot(filePath: string, rootNorm: string): boolean {
  const fileNorm = process.platform === 'win32'
    ? vscode.Uri.file(filePath).fsPath.toLowerCase()
    : vscode.Uri.file(filePath).fsPath;
  return fileNorm === rootNorm
    || fileNorm.startsWith(rootNorm + path.sep)
    || fileNorm.startsWith(rootNorm + '/');
}

function filterPendingUnderRoot(files: PendingSummary[], underRoot: string | undefined): PendingSummary[] {
  if (!underRoot || !isAbsoluteFsPath(underRoot)) {
    return files;
  }
  const rootNorm = normalizeRoot(underRoot);
  const rootFs = vscode.Uri.file(underRoot).fsPath;
  return files
    .filter((f) => isUnderRoot(f.path, rootNorm))
    .map((f) => ({
      ...f,
      relativePath: (path.relative(rootFs, f.path) || f.name).split(path.sep).join('/'),
    }));
}
