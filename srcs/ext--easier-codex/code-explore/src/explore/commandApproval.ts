import * as vscode from 'vscode';
import { createHash } from 'crypto';
import { getCommandFields, SqlSettings } from './sqlSettings';

const STATE_KEY = 'code-explore.approvedCommands';
const MAX_APPROVALS = 500;
const ALLOW_ACTION = 'Allow and Run';

let state: vscode.Memento | undefined;

export function registerCommandApproval(context: vscode.ExtensionContext): void {
  state = context.globalState;
}

/** Notice: Only a hash is kept, because the user may have written a password into the command. */
function getKey(directory: string, fields: Record<string, string>): string {
  return createHash('sha256').update(JSON.stringify([directory, fields])).digest('hex');
}

/** Summary: Remembers what the settings run, because the user chose it here. */
export async function rememberApproval(directory: string, settings: SqlSettings): Promise<void> {
  const key = getKey(directory, getCommandFields(settings));
  const approved = state?.get<string[]>(STATE_KEY, []).filter((entry) => entry !== key) ?? [];
  await state?.update(STATE_KEY, [...approved, key].slice(-MAX_APPROVALS));
}

/**
 * Summary: Asks before a project runs a command, client, or client options for the first time, or after they changed.
 * Output: False when the user does not allow it.
 * Notice: The project config comes with a cloned repository, so someone else can have written it.
 */
export async function approveCommand(directory: string, settings: SqlSettings): Promise<boolean> {
  const fields = getCommandFields(settings);

  if (!Object.keys(fields).length || state?.get<string[]>(STATE_KEY, []).includes(getKey(directory, fields))) {
    return true;
  }

  const isSecret = (name: string, value: string) => ['password', 'url'].includes(name) && !/^\$\{env:[^}]+\}$/.test(value);
  const lines = Object.entries(fields).map(([name, value]) => `${name}: ${isSecret(name, value) ? '(hidden)' : value}`);
  const answer = await vscode.window.showWarningMessage('Allow this project to run its own command?', {
    modal: true,
    detail: `${lines.join('\n')}\n\nProject: ${directory}\n\nOnly allow it when you wrote it or trust its author. You are asked again when it changes.`,
  }, ALLOW_ACTION);

  if (answer !== ALLOW_ACTION) {
    return false;
  }

  await rememberApproval(directory, settings);
  return true;
}
