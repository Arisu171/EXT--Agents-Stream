/**
 * code-explore: run executables and handle archives from the explorer for Easier Codex.
 * Copyright (c) 2026 orias <alongworkez@gmail.com>
 * SPDX-License-Identifier: MIT
 */

import * as vscode from 'vscode';
import { registerAgentBridge } from './explore/agentBridge';
import { registerArchiver } from './explore/archiver';
import { registerExeRunner } from './explore/exeRunner';

export function activate(context: vscode.ExtensionContext): void {
  registerExeRunner(context);
  registerArchiver(context);
  registerAgentBridge(context);
}

export function deactivate(): void {
}
