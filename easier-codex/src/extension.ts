/**
 * Easier Codex: unified shell that activates Explore, Check, then Agents.
 * Copyright (c) 2026 orias <alongworkez@gmail.com>
 * SPDX-License-Identifier: MIT
 */

import * as vscode from 'vscode';

interface CheckExports {
  activate(context: vscode.ExtensionContext): Promise<unknown>;
  deactivate?(): void;
}

interface AgentsExports {
  activate(context: vscode.ExtensionContext, checkApi?: unknown): Promise<void>;
  deactivate?(): void;
}

interface ExploreExports {
  activate(context: vscode.ExtensionContext): void;
  deactivate?(): void;
}

let exploreMod: ExploreExports | undefined;
let checkMod: CheckExports | undefined;
let agentsMod: AgentsExports | undefined;

/**
 * Summary: Activates every module in this extension host and returns the Check API.
 * Notice: Explore depends on no other module, so it goes first and keeps working if Check or Agents fails.
 */
export async function activate(context: vscode.ExtensionContext): Promise<unknown> {
  exploreMod = require('./explore/extension') as ExploreExports;
  exploreMod.activate(context);

  checkMod = require('./check/extension') as CheckExports;
  agentsMod = require('./agents/extension') as AgentsExports;

  const checkApi = await checkMod.activate(context);
  await agentsMod.activate(context, checkApi);
  return checkApi;
}

export function deactivate(): void {
  try {
    agentsMod?.deactivate?.();
  } catch {
  }
  try {
    checkMod?.deactivate?.();
  } catch {
  }
  try {
    exploreMod?.deactivate?.();
  } catch {
  }
}
