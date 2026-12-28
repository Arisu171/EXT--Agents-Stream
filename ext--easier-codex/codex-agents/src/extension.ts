/**
 * codex-agents: embedded terminal / chat for Easier Codex.
 * Copyright (c) 2026 orias <alongworkez@gmail.com>
 * SPDX-License-Identifier: MIT
 */

import * as vscode from 'vscode';
import type { ReviewNote } from './agents/agentInput';
import { applyAltMenuFocus } from './agents/altMenuFocus';
import { ChatTerminalPanel, type CheckApi } from './agents/chatTerminalPanel';
import { disposeLaunchTemplates, initLaunchTemplates } from './agents/launchTemplates';
import { startTerminalHosts } from './agents/terminalHost';
import { TerminalSessionStore } from './agents/terminalSessions';

const LOG_PREFIX = '[codex-agents]';

export async function activate(
  context: vscode.ExtensionContext,
  checkApi?: CheckApi,
): Promise<void> {
  const channel = vscode.window.createOutputChannel('Codex Agents');
  context.subscriptions.push(channel);
  channel.appendLine(`${LOG_PREFIX} activate`);

  try {
    await initLaunchTemplates(context);
    context.subscriptions.push({ dispose: disposeLaunchTemplates });
  } catch (err: unknown) {
    channel.appendLine(
      `${LOG_PREFIX} initLaunchTemplates failed: ${err instanceof Error ? err.message : String(err)}`
    );
  }

  void applyAltMenuFocus(context).catch((err: unknown) => {
    channel.appendLine(`${LOG_PREFIX} altMenuFocus failed: ${err instanceof Error ? err.message : String(err)}`);
  });

  const sessions = new TerminalSessionStore();
  const panel = new ChatTerminalPanel(context, sessions, checkApi);
  try {
    context.subscriptions.push(await startTerminalHosts(context, sessions));
  } catch (err: unknown) {
    channel.appendLine(`${LOG_PREFIX} terminal host failed: ${err instanceof Error ? err.message : String(err)}`);
  }
  context.subscriptions.push(
    vscode.window.registerWebviewViewProvider(
      ChatTerminalPanel.viewType,
      panel,
      { webviewOptions: { retainContextWhenHidden: true } }
    ),
    { dispose: () => panel.dispose() },
    sessions,
    vscode.commands.registerCommand('codex-agents.focusTerminal', () => panel.focusTerminal()),
    vscode.commands.registerCommand('codex-agents.addReviewNote', (note: ReviewNote) => panel.addReviewNote(note)),
    vscode.commands.registerCommand('codex-agents.insertPaths', (paths: string[]) => panel.insertPaths(paths)),
    vscode.commands.registerCommand('codex-agents.openTerminalAt', (dir: string) => panel.openTerminalAt(dir)),
    vscode.workspace.onDidChangeConfiguration((e) => {
      if (e.affectsConfiguration('codex-agents.preventAltMenuFocus')) {
        void applyAltMenuFocus(context).catch((err: unknown) => {
          channel.appendLine(
            `${LOG_PREFIX} altMenuFocus failed: ${err instanceof Error ? err.message : String(err)}`
          );
        });
      }
    }),
  );

  const movedKey = 'codex-agents.movedToRight';
  if (!context.globalState.get<boolean>(movedKey)) {
    void context.globalState.update(movedKey, true);
    setTimeout(() => {
      void (async () => {
        try {
          await vscode.commands.executeCommand('codex-agents.terminal.focus');
          await vscode.commands.executeCommand('workbench.action.moveView', {
            viewId: ChatTerminalPanel.viewType,
            destinationId: 'workbench.view.auxiliarybar',
          });
        } catch {
        }
      })();
    }, 1500);
  }

  channel.appendLine(`${LOG_PREFIX} activate:complete`);
}

export function deactivate(): void {
  disposeLaunchTemplates();
}
