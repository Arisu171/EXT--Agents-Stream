/**
 * code-explore: run executables and SQL files, and handle archives from the explorer for Easier Codex.
 * Copyright (c) 2026 orias <alongworkez@gmail.com>
 * SPDX-License-Identifier: MIT
 */

import * as vscode from 'vscode';
import { registerAgentBridge } from './explore/agentBridge';
import { registerArchiver } from './explore/archiver';
import { registerExeRunner } from './explore/exeRunner';
import { registerSqlRunner } from './explore/sqlRunner';
import { registerTerminal } from './explore/terminal';

export function activate(context: vscode.ExtensionContext): void {
  registerTerminal(context);
  registerExeRunner(context);
  registerSqlRunner(context);
  registerArchiver(context);
  registerAgentBridge(context);
}

export function deactivate(): void {
}
