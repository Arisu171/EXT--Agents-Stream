import { randomBytes } from 'crypto';
import * as fs from 'fs';
import * as path from 'path';
import * as vscode from 'vscode';
import type { TerminalSessionStore } from './terminalSessions';

const HOST_VARIABLE = 'EASIER_TERMINAL_HOST';
const HOST_ID_KEY = 'codex-agents.terminalHostId';

interface HostedTab {
  title: string;
  cwd: string;
  program: string;
  args: string[];
}

function parseTabs(text: string): HostedTab[] {
  const tabs = (JSON.parse(text) as { tabs?: unknown }).tabs;
  const isText = (value: unknown): value is string => typeof value === 'string';
  const isTab = (tab: Partial<HostedTab> | null): tab is HostedTab =>
    !!tab && isText(tab.title) && isText(tab.cwd) && isText(tab.program) && Array.isArray(tab.args) && tab.args.every(isText);
  return Array.isArray(tabs) ? tabs.filter(isTab) : [];
}

/**
 * Summary: Opens tabs for `easier` processes that run in a terminal of this window.
 * Input: `folder` receives one JSON file per request; `open` gets the tabs, the one to focus first.
 * Notice: Renaming the file accepts a request. `easier` deletes the file when it stops waiting, so only one
 * side ever acts on it.
 */
class TerminalHost implements vscode.Disposable {
  private readonly watcher: fs.FSWatcher;

  constructor(private readonly folder: string, private readonly open: (tabs: HostedTab[]) => void) {
    fs.rmSync(folder, { recursive: true, force: true });
    fs.mkdirSync(folder, { recursive: true });
    this.watcher = fs.watch(folder, () => this.takeRequests());
    this.watcher.on('error', () => this.watcher.close());
  }

  dispose(): void {
    this.watcher.close();
  }

  private takeRequests(): void {
    let names: string[] = [];
    try {
      names = fs.readdirSync(this.folder).filter((name) => name.endsWith('.json'));
    } catch {
      return;
    }
    for (const name of names) {
      const taken = path.join(this.folder, `${name}.taken`);
      try {
        fs.renameSync(path.join(this.folder, name), taken);
      } catch {
        continue;
      }
      try {
        this.open(parseTabs(fs.readFileSync(taken, 'utf8')));
      } catch (err: unknown) {
        const reason = err instanceof Error ? err.message : String(err);
        void vscode.window.showErrorMessage(`Could not open the tabs that easier asked for: ${reason}`);
      }
      fs.rmSync(taken, { force: true });
    }
  }
}

function openInTerminalPanel(tabs: HostedTab[]): void {
  tabs.forEach((tab, index) => {
    const terminal = vscode.window.createTerminal({
      name: tab.title,
      cwd: tab.cwd,
      shellPath: tab.program,
      shellArgs: tab.args,
    });
    if (index === 0) {
      terminal.show();
    }
  });
}

/**
 * Summary: Lets `easier` open its tabs in the terminal panel and in Codex Agents, wherever it was started.
 * Notice: The folder names stay the same for a workspace, because terminals survive a window reload with the
 * variables they were started with. They are not deleted on shutdown, which may overlap with the next start.
 */
export async function startTerminalHosts(
  context: vscode.ExtensionContext,
  sessions: TerminalSessionStore,
): Promise<vscode.Disposable> {
  let id = context.workspaceState.get<string>(HOST_ID_KEY);
  if (!id) {
    id = randomBytes(8).toString('hex');
    await context.workspaceState.update(HOST_ID_KEY, id);
  }
  const root = path.join(context.globalStorageUri.fsPath, 'terminal-hosts', id);
  const editorFolder = path.join(root, 'editor');
  const agentsFolder = path.join(root, 'agents');
  const editor = new TerminalHost(editorFolder, openInTerminalPanel);
  const agents = new TerminalHost(agentsFolder, (tabs) => {
    tabs.forEach((tab, index) => sessions.create({
      ...sessions.getActiveSize(),
      title: tab.title,
      cwd: tab.cwd,
      program: { path: tab.program, args: tab.args },
      isBackground: index > 0,
    }));
  });

  context.environmentVariableCollection.description = 'Lets the `easier` command open its tabs in this window';
  context.environmentVariableCollection.replace(HOST_VARIABLE, editorFolder);
  sessions.extraEnv = { [HOST_VARIABLE]: agentsFolder };
  return vscode.Disposable.from(editor, agents);
}
