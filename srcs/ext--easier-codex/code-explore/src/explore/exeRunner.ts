/**
 * Derived from exe-runner (https://github.com/BrandonXLF/exe-runner).
 * Copyright (c) 2020 Brandon Fowler
 * Copyright (c) 2026 orias <alongworkez@gmail.com>
 * SPDX-License-Identifier: MIT
 */

import * as vscode from 'vscode';
import { getTargetUri } from './target';
import { runInTerminal } from './terminal';

/** Summary: Runs the target in the shared terminal, asking for arguments when `withArgs` is set. */
async function runExe(extensionUri: vscode.Uri, uri?: vscode.Uri, withArgs = false): Promise<void> {
  const fileUri = getTargetUri(uri);

  if (!fileUri) {
    return;
  }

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

  const launcher = process.platform === 'win32'
    ? undefined
    : vscode.workspace.getConfiguration('code-explore').get<string>('compatibilityLayer');

  runInTerminal(extensionUri, fileUri, () => ({ executable: fileUri.fsPath, launcher, args }));
}

export function registerExeRunner(context: vscode.ExtensionContext): void {
  context.subscriptions.push(
    vscode.commands.registerCommand('code-explore.run', (uri?: vscode.Uri) => runExe(context.extensionUri, uri)),
    vscode.commands.registerCommand('code-explore.runWithArgs', (uri?: vscode.Uri) => runExe(context.extensionUri, uri, true)),
  );
}
