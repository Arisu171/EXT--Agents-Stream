import * as vscode from 'vscode';
import { stat } from 'fs/promises';
import { basename, dirname } from 'path';
import {
  CancelledError,
  compress,
  extract,
  FORMATS,
  getArchiveLocation,
  getUniquePath,
  hasWritableExtension,
} from './archive';
import { getTargetUri } from './target';

const REVEAL_ACTION = 'Show in File Manager';

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/**
 * Summary: Runs a task with a cancellable notification, then offers to reveal the path it returns.
 * Notice:
 * - The final notification is not awaited, so the command ends even while it stays open.
 * - `tarPath` is only read from the user settings, because a project could set it through the `code-explore` group.
 */
async function runTask(
  title: string,
  doneMessage: string,
  task: (signal: AbortSignal, tarPath?: string) => Promise<string>,
): Promise<void> {
  const tarPath = vscode.workspace.getConfiguration('code-explore').inspect<string>('tarPath')?.globalValue;
  let result: string;

  try {
    result = await vscode.window.withProgress({
      location: vscode.ProgressLocation.Notification,
      title,
      cancellable: true,
    }, (_, token) => {
      const controller = new AbortController();
      token.onCancellationRequested(() => controller.abort());
      return task(controller.signal, tarPath);
    });
  } catch (error) {
    if (!(error instanceof CancelledError)) {
      void vscode.window.showErrorMessage(`${title} failed: ${errorText(error)}`);
    }

    return;
  }

  void vscode.window.showInformationMessage(`${doneMessage} ${basename(result)}`, REVEAL_ACTION).then((choice) => {
    if (choice === REVEAL_ACTION) {
      void vscode.commands.executeCommand('revealFileInOS', vscode.Uri.file(result));
    }
  });
}

/**
 * Summary: Compresses the selected files, asking for a format and destination when `withOptions` is set.
 * Notice: Only the explorer passes the selected files as an array. Editor menus pass other data, which is ignored.
 */
async function compressFiles(uri?: vscode.Uri, selection?: unknown, withOptions = false): Promise<void> {
  const fileUri = getTargetUri(uri);

  if (!fileUri) {
    return;
  }

  const uris: vscode.Uri[] = Array.isArray(selection) && selection.length ? selection : [fileUri];
  const sources = uris.map(({ fsPath }) => fsPath);
  let directory: string;
  let name: string;

  try {
    ({ directory, name } = getArchiveLocation(sources, (await stat(sources[0])).isDirectory()));
  } catch (error) {
    void vscode.window.showErrorMessage(`Compressing failed: ${errorText(error)}`);
    return;
  }

  let archive = getUniquePath(directory, name, '.zip');

  if (withOptions) {
    const format = await vscode.window.showQuickPick(FORMATS, { placeHolder: 'Archive format' });

    if (!format) {
      return;
    }

    const saveUri = await vscode.window.showSaveDialog({
      defaultUri: vscode.Uri.file(getUniquePath(directory, name, '.' + format)),
      saveLabel: 'Compress',
    });

    if (!saveUri) {
      return;
    }

    archive = saveUri.fsPath;

    if (!hasWritableExtension(archive)) {
      archive = getUniquePath(dirname(archive), basename(archive), '.' + format);
    }
  }

  await runTask(`Compressing ${basename(archive)}`, 'Created', async (signal, tarPath) => {
    await compress(sources, directory, archive, signal, tarPath);
    return archive;
  });
}

async function extractFile(uri?: vscode.Uri, chooseFolder = false): Promise<void> {
  const fileUri = getTargetUri(uri);

  if (!fileUri) {
    return;
  }

  let directory = dirname(fileUri.fsPath);

  if (chooseFolder) {
    const folders = await vscode.window.showOpenDialog({
      defaultUri: vscode.Uri.file(directory),
      canSelectFiles: false,
      canSelectFolders: true,
      openLabel: 'Extract Here',
    });

    if (!folders?.length) {
      return;
    }

    directory = folders[0].fsPath;
  }

  await runTask(`Extracting ${basename(fileUri.fsPath)}`, 'Extracted to', (signal, tarPath) =>
    extract(fileUri.fsPath, directory, signal, tarPath),
  );
}

export function registerArchiver(context: vscode.ExtensionContext): void {
  context.subscriptions.push(
    vscode.commands.registerCommand('code-explore.compress', (uri?: vscode.Uri, selection?: unknown) => compressFiles(uri, selection)),
    vscode.commands.registerCommand('code-explore.compressAs', (uri?: vscode.Uri, selection?: unknown) => compressFiles(uri, selection, true)),
    vscode.commands.registerCommand('code-explore.extract', (uri?: vscode.Uri) => extractFile(uri)),
    vscode.commands.registerCommand('code-explore.extractTo', (uri?: vscode.Uri) => extractFile(uri, true)),
  );
}
