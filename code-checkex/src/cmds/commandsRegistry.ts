import * as path from 'path';
import * as vscode from 'vscode';
import { DiffManager } from '../check/diffManager';
import { IAiRunner } from '../runner/aiRunner';
import { createRunner } from '../runner/runnerFactory';
import { notify } from '../utils/notify';

export interface CommandDeps {
  diffManager: DiffManager;
  context: vscode.ExtensionContext;
  getRunner(): IAiRunner | undefined;
  setRunner(runner: IAiRunner): void;
  openPendingFileInAgent?(filePath: string): boolean;
}

export function registerAllCommands(deps: CommandDeps): void {
  const { diffManager, context } = deps;

  function getActiveDiffFilePath(): string | undefined {
    return diffManager.getActiveFilePath() ?? diffManager.getPendingFiles()[0];
  }

  async function ensureRunner(): Promise<IAiRunner | undefined> {
    if (deps.getRunner()) {
      return deps.getRunner();
    }

    try {
      const result = await createRunner(diffManager);
      deps.setRunner(result.runner);
      return result.runner;
    } catch (err: unknown) {
      vscode.window.showErrorMessage(err instanceof Error ? err.message : String(err));
      return undefined;
    }
  }

  context.subscriptions.push(
    vscode.commands.registerCommand('code-checkex.startSession', async () => {
      const workingDir = vscode.workspace.workspaceFolders?.[0]?.uri.fsPath ?? process.cwd();
      const runner = await ensureRunner();
      if (!runner) {
        return;
      }

      const toolLabel = runner.toolName.charAt(0).toUpperCase() + runner.toolName.slice(1);
      const prompt = await vscode.window.showInputBox({
        title: `Code Checkex: Start ${toolLabel} Session`,
        prompt: `Enter a prompt for ${toolLabel}`,
        placeHolder: 'e.g. "Add JSDoc comments to all functions"',
        ignoreFocusOut: true,
      });
      if (!prompt) {
        return;
      }

      await vscode.window.withProgress(
        { location: vscode.ProgressLocation.Notification, title: `Code Checkex (${toolLabel})`, cancellable: false },
        async (progress) => {
          progress.report({ message: 'Starting session...' });
          const onProgress = (step: string): void => {
            progress.report({ message: step });
          };

          try {
            await runner.run(prompt, workingDir, () => {}, onProgress);
            notify(`${toolLabel} session complete.`);
          } catch (err: unknown) {
            const message = err instanceof Error ? err.message : String(err);
            vscode.window.showErrorMessage(`${toolLabel} session failed: ${message}`);
          }
        }
      );
    })
  );

  context.subscriptions.push(
    vscode.commands.registerCommand('code-checkex.openPendingFile', async (filePath?: string) => {
      if (!filePath || typeof filePath !== 'string') {
        return;
      }

      try {
        if (deps.openPendingFileInAgent?.(filePath)) {
          return;
        }
        await diffManager.openDiff(filePath);
      } catch (err: unknown) {
        const message = err instanceof Error ? err.message : String(err);
        vscode.window.showErrorMessage(`Code Checkex: could not open file - ${message}`);
      }
    })
  );

  context.subscriptions.push(
    vscode.commands.registerCommand('code-checkex.acceptAllHunks', async () => {
      const filePath = getActiveDiffFilePath();
      if (!filePath) {
        notify('No active inline diff.');
        return;
      }
      await diffManager.acceptAndAdvance(filePath);
      notify(`Accepted all changes: ${path.basename(filePath)}`);
    })
  );

  context.subscriptions.push(
    vscode.commands.registerCommand('code-checkex.acceptAllChanges', async (underRoot?: string) => {
      const total = await diffManager.acceptAllPending(
        typeof underRoot === 'string' && underRoot.trim() ? underRoot : undefined
      );
      if (total === 0) {
        notify('No pending changes to accept.');
        return;
      }
      notify(`Accepted all changes in ${total} file(s).`);
    })
  );

  context.subscriptions.push(
    vscode.commands.registerCommand('code-checkex.acceptFile', async (filePath?: string) => {
      if (!filePath || typeof filePath !== 'string') {
        return;
      }
      if (!diffManager.hasPendingDiff(filePath)) {
        notify('No pending changes for that file.');
        return;
      }
      await diffManager.acceptAndAdvance(filePath);
      notify(`Accepted all changes: ${path.basename(filePath)}`);
    })
  );

  context.subscriptions.push(
    vscode.commands.registerCommand('code-checkex.getPendingSummaries', async (underRoot?: string) => {
      return diffManager.getPendingSummaries(
        typeof underRoot === 'string' && underRoot.trim() ? underRoot : undefined
      );
    })
  );

  context.subscriptions.push(
    vscode.commands.registerCommand('code-checkex.revertAllHunks', async () => {
      const filePath = getActiveDiffFilePath();
      if (!filePath) {
        notify('No active inline diff.');
        return;
      }
      await diffManager.revertAndAdvance(filePath);
      notify(`Reverted all changes: ${path.basename(filePath)}`);
    })
  );

  context.subscriptions.push(
    vscode.commands.registerCommand('code-checkex.undoReview', async () => {
      const filePath = diffManager.getActiveFilePath();
      if (!diffManager.getUndoLabels(filePath).file) {
        notify('No review to undo.');
        return;
      }
      await diffManager.undoFile(filePath);
    })
  );

}
