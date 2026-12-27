import * as fs from 'fs';
import * as os from 'os';
import * as path from 'path';
import * as vscode from 'vscode';

let externalRoots: string[] = [];

/**
 * Summary: Replaces the repositories outside the workspace that are watched for edits.
 * Input: `roots` are absolute repository roots.
 * Notice: Path rules resolve against these roots, so update them before scanning or watching.
 */
export function setExternalWatchRoots(roots: readonly string[]): void {
  externalRoots = roots.slice();
}

/**
 * Summary: Lists every watched root: workspace folders first, then external repositories.
 * Notice: None.
 */
export function getWatchRoots(): string[] {
  const folders = (vscode.workspace.workspaceFolders ?? []).map((folder) => folder.uri.fsPath);
  return [...folders, ...externalRoots];
}

export function isSameOrDescendant(candidatePath: string, parentPath: string): boolean {
  const relative = path.relative(parentPath, candidatePath);
  return relative === '' ||
    (!path.isAbsolute(relative) && relative !== '..' && !relative.startsWith(`..${path.sep}`));
}

/**
 * Summary: Splits a path into its deepest watched root and the segments below that root.
 * Output: undefined when the path is a root itself or lies outside every watched root.
 * Notice: None.
 */
export function splitByWatchRoot(absPath: string): { root: string; relParts: string[] } | undefined {
  let best: { root: string; relParts: string[] } | undefined;
  for (const root of getWatchRoots()) {
    if (!isSameOrDescendant(absPath, root)) { continue; }
    const rel = path.relative(root, absPath);
    if (!rel) { continue; }
    const relParts = rel.split(path.sep);
    if (!best || relParts.length < best.relParts.length) {
      best = { root, relParts };
    }
  }
  return best;
}

/**
 * Summary: Finds the git repository that contains a directory.
 * Output: The repository root, or undefined when there is none.
 * Notice: A repository at the home directory or a drive root is ignored, because watching it would scan
 * unrelated projects.
 */
export function findRepoRoot(directory: string): string | undefined {
  const home = os.homedir();
  for (let dir = path.resolve(directory); ; dir = path.dirname(dir)) {
    if (path.dirname(dir) === dir || path.relative(home, dir) === '') { return undefined; }
    if (fs.existsSync(path.join(dir, '.git'))) { return dir; }
  }
}

/**
 * Summary: Resolves the external repositories to watch for a set of working directories.
 * Input: `directories` are absolute paths; those inside a workspace folder are skipped.
 * Output: Distinct repository roots.
 * Notice: None.
 */
export function resolveExternalRepoRoots(directories: readonly string[]): string[] {
  const folders = (vscode.workspace.workspaceFolders ?? []).map((folder) => folder.uri.fsPath);
  const roots: string[] = [];
  for (const directory of directories) {
    if (folders.some((folder) => isSameOrDescendant(directory, folder))) { continue; }
    const root = findRepoRoot(directory);
    if (root && !roots.some((known) => path.relative(known, root) === '')) { roots.push(root); }
  }
  return roots;
}

/**
 * Summary: Builds the path shown for a pending file, with platform separators.
 * Output: Relative to its workspace folder; for other files, the repository name and the path inside it;
 * the bare file name when neither applies.
 * Notice: The pending tree and the next / previous file order both rely on this value to stay in step.
 */
export function pendingDisplayPath(filePath: string): string {
  const name = path.basename(filePath);
  const folder = vscode.workspace.getWorkspaceFolder(vscode.Uri.file(filePath));
  if (folder) { return path.relative(folder.uri.fsPath, filePath) || name; }
  const repo = findRepoRoot(path.dirname(filePath));
  return repo ? path.join(path.basename(repo), path.relative(repo, filePath)) : name;
}
