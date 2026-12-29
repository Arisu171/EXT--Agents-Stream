/**
 * Derived from exe-runner (https://github.com/BrandonXLF/exe-runner).
 * Copyright (c) 2020 Brandon Fowler
 * Copyright (c) 2026 orias <alongworkez@gmail.com>
 * SPDX-License-Identifier: MIT
 */

import * as vscode from 'vscode';
import { dirname } from 'path';
import { EOL } from 'os';
import { buildRunCommand, getClearCommand, getShellKind, runInDirectory, RunCommandOptions, ShellKind } from './runCommand';

const TERMINAL_NAME = 'Code Explore';
const SECRET_TERMINAL_NAME = 'Code Explore SQL';

let terminal: vscode.Terminal | undefined;
let secretTerminal: { terminal: vscode.Terminal; environment: string } | undefined;

function getStartUpMessage(config: vscode.WorkspaceConfiguration): string {
  let msg = 'Code Explore | [Alt] to run with args | Current config:';

  msg += ` Change dir? ${config.get('runInFileDirectory') ? 'Y' : 'N'}`;
  msg += ` Clear? ${config.get('clearTerminal') ? 'Y' : 'N'}`;

  if (process.platform !== 'win32') {
    msg += ` Compat layer: ${config.get('compatibilityLayer')}`;
  }

  return msg + EOL;
}

/**
 * Summary: Returns the terminal to run in, and whether it was used before.
 * Notice:
 * - A password gets a terminal of its own, so executables do not inherit it.
 * - The environment of a terminal cannot be changed, so another password opens a new one. The old one may still be busy.
 * - That terminal is transient, because the editor would otherwise store its environment to restore it.
 */
function getTerminal(options: vscode.TerminalOptions, env?: Record<string, string>): [vscode.Terminal, boolean] {
  if (!env) {
    const reused = terminal !== undefined;
    terminal ??= vscode.window.createTerminal({ ...options, name: TERMINAL_NAME });
    return [terminal, reused];
  }

  const environment = JSON.stringify(env);
  const reused = secretTerminal?.environment === environment;

  if (!secretTerminal || !reused) {
    secretTerminal = {
      terminal: vscode.window.createTerminal({ ...options, name: SECRET_TERMINAL_NAME, env, isTransient: true }),
      environment,
    };
  }

  return [secretTerminal.terminal, reused];
}

/**
 * Summary: Runs a command in the shared terminal, creating the terminal when there is none.
 * Input: `fileUri` is the file the user invoked, whose folder is used when `runInFileDirectory` is set;
 *        `getCommand` returns what to run, or a whole command line, quoted for the shell it is given; `env` holds secrets for the command.
 */
export function runInTerminal(
  extensionUri: vscode.Uri,
  fileUri: vscode.Uri,
  getCommand: (shell: ShellKind) => string | Pick<RunCommandOptions, 'executable' | 'launcher' | 'args'>,
  env?: Record<string, string>,
): void {
  const config = vscode.workspace.getConfiguration('code-explore', fileUri);
  const [target, reused] = getTerminal({
    message: getStartUpMessage(config),
    iconPath: vscode.Uri.joinPath(extensionUri, 'assets', 'icon.svg'),
  }, env);

  target.show();

  const shellPath = (target.creationOptions as vscode.TerminalOptions).shellPath ?? vscode.env.shell;
  const shell = getShellKind(shellPath);

  if (reused && config.get('clearTerminal')) {
    target.sendText(getClearCommand(shell));
  }

  const command = getCommand(shell);
  const directory = config.get('runInFileDirectory') ? dirname(fileUri.fsPath) : undefined;

  target.sendText(typeof command === 'string'
    ? runInDirectory(shell, command, directory)
    : buildRunCommand({ ...command, shell, directory }));
}

/**
 * Summary: Tracks the shared terminal until the extension is deactivated.
 * Notice: A terminal restored by the editor after a reload is reused, found by its name.
 */
export function registerTerminal(context: vscode.ExtensionContext): void {
  terminal = vscode.window.terminals.find((term) => term.name === TERMINAL_NAME);

  context.subscriptions.push(
    vscode.window.onDidCloseTerminal((closedTerminal) => {
      if (closedTerminal === terminal) {
        terminal = undefined;
      } else if (closedTerminal === secretTerminal?.terminal) {
        secretTerminal = undefined;
      }
    }),
  );
}
