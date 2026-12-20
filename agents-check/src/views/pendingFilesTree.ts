export type PendingViewMode = 'list' | 'tree';

export interface PendingFileSummary {
  path: string;
  name: string;
  relativePath: string;
  additions: number;
  deletions: number;
}

export interface PendingTreeFolderNode {
  kind: 'folder';
  id: string;
  name: string;
  fullPath: string;
  children: PendingTreeNode[];
  additions: number;
  deletions: number;
  filePaths: string[];
}

export interface PendingTreeFileNode {
  kind: 'file';
  id: string;
  file: PendingFileSummary;
}

export type PendingTreeNode = PendingTreeFolderNode | PendingTreeFileNode;

const nameCollator = new Intl.Collator(undefined, { sensitivity: 'base' });

interface MutableFolder {
  name: string;
  fullPath: string;
  folders: Map<string, MutableFolder>;
  files: PendingFileSummary[];
}

function splitRelativeSegments(file: PendingFileSummary): { dirs: string[]; fileName: string } {
  const normalized = String(file.relativePath || file.name || file.path || '')
    .replace(/\\/g, '/')
    .replace(/^\/+/, '');
  const parts = normalized.split('/').filter(Boolean);
  if (parts.length === 0) {
    return { dirs: [], fileName: file.name || file.path };
  }
  const fileName = file.name || parts[parts.length - 1];
  return { dirs: parts.slice(0, -1), fileName };
}

function compactAndFinalize(folder: MutableFolder): PendingTreeFolderNode {
  let current = folder;
  const compactedNames = [current.name];

  while (current.files.length === 0 && current.folders.size === 1) {
    const next = current.folders.values().next().value as MutableFolder;
    compactedNames.push(next.name);
    current = next;
  }

  const childFolders = Array.from(current.folders.values())
    .map(compactAndFinalize)
    .sort((a, b) => nameCollator.compare(a.name, b.name));

  const childFiles: PendingTreeFileNode[] = current.files
    .slice()
    .sort((a, b) => nameCollator.compare(a.name || a.path, b.name || b.path))
    .map((file) => ({ kind: 'file', id: file.path, file }));

  const children: PendingTreeNode[] = [...childFolders, ...childFiles];
  let additions = 0;
  let deletions = 0;
  const filePaths: string[] = [];

  for (const child of children) {
    if (child.kind === 'folder') {
      additions += child.additions;
      deletions += child.deletions;
      filePaths.push(...child.filePaths);
    } else {
      additions += child.file.additions || 0;
      deletions += child.file.deletions || 0;
      filePaths.push(child.file.path);
    }
  }

  const fullPath = current.fullPath;
  return {
    kind: 'folder',
    id: fullPath,
    name: compactedNames.join('/'),
    fullPath,
    children,
    additions,
    deletions,
    filePaths,
  };
}

/**
 * Summary: Builds a VS Code Source Control-style compacted folder tree from pending file summaries.
 * Input: files is the list of pending file summaries with workspace-relative paths.
 * Output: Root-level tree nodes with folders sorted before files and single-child folders compacted.
 * Notice: None.
 */
export function buildPendingTree(files: PendingFileSummary[]): PendingTreeNode[] {
  const root: MutableFolder = {
    name: '',
    fullPath: '',
    folders: new Map(),
    files: [],
  };

  for (const file of files) {
    const { dirs, fileName } = splitRelativeSegments(file);
    let cursor = root;
    let builtPath = '';
    for (const segment of dirs) {
      builtPath = builtPath ? `${builtPath}/${segment}` : segment;
      let next = cursor.folders.get(segment);
      if (!next) {
        next = {
          name: segment,
          fullPath: builtPath,
          folders: new Map(),
          files: [],
        };
        cursor.folders.set(segment, next);
      }
      cursor = next;
    }
    cursor.files.push({ ...file, name: file.name || fileName });
  }

  const topFolders = Array.from(root.folders.values())
    .map(compactAndFinalize)
    .sort((a, b) => nameCollator.compare(a.name, b.name));

  const topFiles: PendingTreeFileNode[] = root.files
    .slice()
    .sort((a, b) => nameCollator.compare(a.name || a.path, b.name || b.path))
    .map((file) => ({ kind: 'file', id: file.path, file }));

  return [...topFolders, ...topFiles];
}
