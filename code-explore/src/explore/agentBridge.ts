import * as vscode from 'vscode';
import { getTargetUri } from './target';

async function runAgentsCommand(command: string, argument: unknown): Promise<void> {
  try {
    await vscode.commands.executeCommand(command, argument);
  } catch (error) {
    void vscode.window.showErrorMessage(
      `Could not reach Codex Agents: ${error instanceof Error ? error.message : String(error)}`,
    );
  }
}

/**
 * Summary: Registers the commands that hand explorer items to the Codex Agents terminal.
 * Notice: Only the explorer passes the selected files as an array. Editor menus pass other data, which is ignored.
 */
export function registerAgentBridge(context: vscode.ExtensionContext): void {
  context.subscriptions.push(
    vscode.commands.registerCommand('code-explore.sendToAgents', async (uri?: vscode.Uri, selection?: unknown) => {
      const target = getTargetUri(uri);
      if (!target) {
        return;
      }
      const uris: vscode.Uri[] = Array.isArray(selection) && selection.length ? selection : [target];
      await runAgentsCommand('codex-agents.insertPaths', uris.map(({ fsPath }) => fsPath));
    }),
    vscode.commands.registerCommand('code-explore.openInAgents', async (uri?: vscode.Uri) => {
      const target = getTargetUri(uri);
      if (target) {
        await runAgentsCommand('codex-agents.openTerminalAt', target.fsPath);
      }
    }),
  );
}
