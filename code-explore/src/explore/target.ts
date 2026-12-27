/**
 * Derived from exe-runner (https://github.com/BrandonXLF/exe-runner).
 * Copyright (c) 2020 Brandon Fowler
 * Copyright (c) 2026 orias <alongworkez@gmail.com>
 * SPDX-License-Identifier: MIT
 */

import * as vscode from 'vscode';

/**
 * Summary: Resolves the local file a command was invoked on.
 * Output: The file URI, or undefined after showing an error when there is no local file.
 * Notice: Menus pass the URI and the command palette does not, so the active tab is the fallback.
 */
export function getTargetUri(fileUri?: vscode.Uri): vscode.Uri | undefined {
  if (!fileUri) {
    const tabInput = vscode.window.tabGroups.activeTabGroup.activeTab?.input;

    if (
      tabInput instanceof vscode.TabInputText ||
      tabInput instanceof vscode.TabInputCustom
    ) {
      fileUri = tabInput.uri;
    }
  }

  if (fileUri?.scheme !== 'file') {
    void vscode.window.showErrorMessage('Selected file is an invalid local file.');
    return undefined;
  }

  return fileUri;
}
