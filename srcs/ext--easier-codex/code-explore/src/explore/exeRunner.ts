/**
 * Derived from exe-runner (https://github.com/BrandonXLF/exe-runner).
 * Copyright (c) 2020 Brandon Fowler
 * Copyright (c) 2026 orias <alongworkez@gmail.com>
 * SPDX-License-Identifier: MIT
 */

import * as vscode from 'vscode';
import { dirname } from 'path';
import { EOL } from 'os';
import { buildRunCommand, getClearCommand, getShellKind } from './runCommand';
import { getTargetUri } from './target';

const TERMINAL_NAME = 'Code Explore';

let terminal: vscode.Terminal | undefined;

function getStartUpMessage(config: vscode.WorkspaceConfiguration, isWin: boolean): string {
  let msg = 'Code Explore | [Alt] to run with args | Current config:';

  msg += ` Change dir? ${config.get('runInFileDirectory') ? 'Y' : 'N'}`;
  msg += ` Clear? ${config.get('clearTerminal') ? 'Y' : 'N'}`;

  if (!isWin) {
    msg += ` Compat layer: ${config.get('compatibilityLayer')}`;
  }

  return msg + EOL;
}

/** Summary: Runs the target in the shared terminal, creating the terminal when there is none. */
async function runExe(extensionUri: vscode.Uri, uri?: vscode.Uri, withArgs = false): Promise<void> {
  const fileUri = getTargetUri(uri);

  if (!fileUri) {
    return;
  }

  const config = vscode.workspace.getConfiguration('code-explore');
  const filePath = fileUri.fsPath;
  const isWin = process.platform === 'win32';
  let args: string | undefined;

  if (withArgs) {
    args = await vscode.window.showInputBox({
      prompt: 'Arguments to run the executable with',
      placeHolder: '--name value -flag',
    });

    if (args === undefined) {
      return;
    }
  }

  const reused = terminal !== undefined;
  terminal ??= vscode.window.createTerminal({
    name: TERMINAL_NAME,
    message: getStartUpMessage(config, isWin),
    iconPath: vscode.Uri.joinPath(extensionUri, 'assets', 'icon.svg'),
  });

  terminal.show();

  const shellPath = (terminal.creationOptions as vscode.TerminalOptions).shellPath ?? vscode.env.shell;
  const shell = getShellKind(shellPath);

  if (reused && config.get('clearTerminal')) {
    terminal.sendText(getClearCommand(shell));
  }

  terminal.sendText(buildRunCommand({
    shell,
    filePath,
    directory: config.get('runInFileDirectory') ? dirname(filePath) : undefined,
    launcher: isWin ? undefined : config.get<string>('compatibilityLayer'),
    args,
  }));
}

/**
 * Summary: Registers the run commands.
 * Notice: A terminal restored by the editor after a reload is reused, found by its name.
 */
export function registerExeRunner(context: vscode.ExtensionContext): void {
  terminal = vscode.window.terminals.find((term) => term.name === TERMINAL_NAME);

  context.subscriptions.push(
    vscode.commands.registerCommand('code-explore.run', (uri?: vscode.Uri) => runExe(context.extensionUri, uri)),
    vscode.commands.registerCommand('code-explore.runWithArgs', (uri?: vscode.Uri) => runExe(context.extensionUri, uri, true)),
    vscode.window.onDidCloseTerminal((closedTerminal) => {
      if (closedTerminal === terminal) {
        terminal = undefined;
      }
    }),
  );
}
