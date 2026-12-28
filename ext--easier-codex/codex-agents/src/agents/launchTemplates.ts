import * as vscode from 'vscode';

const MAIN_FILE_NAME = 'launch-templates.json';
const LEGACY_TEMPLATES_KEY = 'codex-agents.launchTemplates';
const PREVIOUS_EXTENSION_ID = 'orias.agents-stream';

export interface LaunchTemplate {
  id: string;
  name: string;
  profileId: string;
  commands: string[];
}

export type LaunchTemplateInput = Omit<LaunchTemplate, 'id'> & { id?: string };

let mainUri: vscode.Uri | undefined;
/** Templates as last read from or written to the main file; differences to it are this session's edits. */
let storedTemplates: LaunchTemplate[] = [];
let sessionTemplates: LaunchTemplate[] = [];
let watcher: vscode.Disposable | undefined;
const changed = new vscode.EventEmitter<void>();

/** Summary: Fires after another program, such as `easier`, saved templates. */
export const onLaunchTemplatesChanged = changed.event;

function isNonEmptyString(value: unknown): value is string {
  return typeof value === 'string' && value.trim().length > 0;
}

function sanitizeCommands(raw: unknown): string[] {
  if (!Array.isArray(raw)) {
    return [];
  }
  return raw
    .filter((item): item is string => typeof item === 'string')
    .map((item) => item.trim())
    .filter((item) => item.length > 0);
}

function normalizeTemplate(raw: unknown): LaunchTemplate | undefined {
  if (!raw || typeof raw !== 'object') {
    return undefined;
  }
  const obj = raw as Record<string, unknown>;
  if (!isNonEmptyString(obj.id) || !isNonEmptyString(obj.name) || !isNonEmptyString(obj.profileId)) {
    return undefined;
  }
  return {
    id: obj.id.trim(),
    name: obj.name.trim(),
    profileId: obj.profileId.trim(),
    commands: sanitizeCommands(obj.commands),
  };
}

function normalizeTemplateList(raw: unknown): LaunchTemplate[] {
  if (!Array.isArray(raw)) {
    return [];
  }
  return raw.map(normalizeTemplate).filter((t): t is LaunchTemplate => !!t);
}

function newId(): string {
  return `tpl_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 8)}`;
}

function cloneTemplates(templates: LaunchTemplate[]): LaunchTemplate[] {
  return templates.map((t) => ({
    id: t.id,
    name: t.name,
    profileId: t.profileId,
    commands: [...t.commands],
  }));
}

async function ensureStorageDir(context: vscode.ExtensionContext): Promise<vscode.Uri> {
  const dir = context.globalStorageUri;
  await vscode.workspace.fs.createDirectory(dir);
  return dir;
}

async function readJsonFile(uri: vscode.Uri): Promise<unknown> {
  const bytes = await vscode.workspace.fs.readFile(uri);
  const text = new TextDecoder('utf8').decode(bytes);
  if (!text.trim()) {
    return [];
  }
  return JSON.parse(text) as unknown;
}

async function writeJsonFile(uri: vscode.Uri, value: unknown): Promise<void> {
  const text = `${JSON.stringify(value, null, 2)}\n`;
  await vscode.workspace.fs.writeFile(uri, new TextEncoder().encode(text));
}

function isSameTemplate(a: LaunchTemplate | undefined, b: LaunchTemplate | undefined): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

/**
 * Summary: Applies the edits of this session to the templates on disk.
 * Notice: A template that was not edited here follows the file, so saves from elsewhere are never undone.
 */
function mergeSessionEdits(disk: LaunchTemplate[]): LaunchTemplate[] {
  const byId = (list: LaunchTemplate[]) => new Map(list.map((t) => [t.id, t]));
  const stored = byId(storedTemplates);
  const session = byId(sessionTemplates);
  const onDisk = byId(disk);
  const isEdited = (t: LaunchTemplate) => !isSameTemplate(t, stored.get(t.id));
  const kept = disk
    .filter((t) => session.has(t.id) || !stored.has(t.id))
    .map((t) => {
      const own = session.get(t.id);
      return own && isEdited(own) ? own : t;
    });
  return cloneTemplates([...kept, ...sessionTemplates.filter((t) => !onDisk.has(t.id) && isEdited(t))]);
}

async function followMainFile(): Promise<void> {
  if (!mainUri) {
    return;
  }
  try {
    const disk = normalizeTemplateList(await readJsonFile(mainUri));
    if (JSON.stringify(disk) === JSON.stringify(storedTemplates)) {
      return;
    }
    sessionTemplates = mergeSessionEdits(disk);
    storedTemplates = disk;
    changed.fire();
  } catch (err: unknown) {
    console.error('[codex-agents] failed to reload launch-templates.json:', err);
  }
}

async function fileExists(uri: vscode.Uri): Promise<boolean> {
  try {
    await vscode.workspace.fs.stat(uri);
    return true;
  } catch {
    return false;
  }
}

/**
 * Summary: Reads the templates saved while this extension was published as Agents Stream.
 * Output: An empty list when there are none.
 * Notice: The editor keys global storage by extension id, so the rename moved it to a new sibling folder.
 */
async function readPreviousExtensionTemplates(dir: vscode.Uri): Promise<LaunchTemplate[]> {
  const uri = vscode.Uri.joinPath(dir, '..', PREVIOUS_EXTENSION_ID, MAIN_FILE_NAME);
  if (!(await fileExists(uri))) {
    return [];
  }
  try {
    return normalizeTemplateList(await readJsonFile(uri));
  } catch (err: unknown) {
    console.error('[codex-agents] failed to read templates of the previous extension:', err);
    return [];
  }
}

async function loadMainTemplates(context: vscode.ExtensionContext, uri: vscode.Uri): Promise<LaunchTemplate[]> {
  if (await fileExists(uri)) {
    try {
      return normalizeTemplateList(await readJsonFile(uri));
    } catch (err: unknown) {
      console.error('[codex-agents] failed to read launch-templates.json:', err);
    }
  }

  const legacy = normalizeTemplateList(context.globalState.get<unknown>(LEGACY_TEMPLATES_KEY));
  const templates = legacy.length > 0 ? legacy : await readPreviousExtensionTemplates(context.globalStorageUri);
  await writeJsonFile(uri, templates);
  if (legacy.length > 0 || context.globalState.get(LEGACY_TEMPLATES_KEY) !== undefined) {
    await context.globalState.update(LEGACY_TEMPLATES_KEY, undefined);
  }
  return templates;
}

export async function initLaunchTemplates(context: vscode.ExtensionContext): Promise<void> {
  const dir = await ensureStorageDir(context);
  mainUri = vscode.Uri.joinPath(dir, MAIN_FILE_NAME);
  storedTemplates = await loadMainTemplates(context, mainUri);
  sessionTemplates = cloneTemplates(storedTemplates);
  const files = vscode.workspace.createFileSystemWatcher(new vscode.RelativePattern(dir, MAIN_FILE_NAME));
  files.onDidCreate(() => void followMainFile());
  files.onDidChange(() => void followMainFile());
  watcher = files;
}

export function disposeLaunchTemplates(): void {
  watcher?.dispose();
  watcher = undefined;
  mainUri = undefined;
  storedTemplates = [];
  sessionTemplates = [];
}

export function loadLaunchTemplates(): LaunchTemplate[] {
  return cloneTemplates(sessionTemplates);
}

export function upsertLaunchTemplate(input: LaunchTemplateInput): LaunchTemplate {
  const id = isNonEmptyString(input.id) ? input.id.trim() : newId();
  const next: LaunchTemplate = {
    id,
    name: input.name.trim(),
    profileId: input.profileId.trim(),
    commands: sanitizeCommands(input.commands),
  };
  if (!next.name || !next.profileId) {
    throw new Error('Template name and terminal profile are required');
  }
  const idx = sessionTemplates.findIndex((t) => t.id === id);
  if (idx >= 0) {
    sessionTemplates[idx] = next;
  } else {
    sessionTemplates.push(next);
  }
  return { ...next, commands: [...next.commands] };
}

export function deleteLaunchTemplate(id: string): boolean {
  const next = sessionTemplates.filter((t) => t.id !== id);
  if (next.length === sessionTemplates.length) {
    return false;
  }
  sessionTemplates = next;
  return true;
}

export async function commitLaunchTemplates(): Promise<void> {
  if (!mainUri) {
    throw new Error('Launch templates storage is not initialized');
  }
  let disk = storedTemplates;
  try {
    disk = normalizeTemplateList(await readJsonFile(mainUri));
  } catch (err: unknown) {
    console.error('[codex-agents] launch-templates.json could not be read and is written again:', err);
  }
  const merged = mergeSessionEdits(disk);
  await writeJsonFile(mainUri, merged);
  storedTemplates = merged;
  sessionTemplates = cloneTemplates(merged);
}

export function findLaunchTemplate(id: string | undefined): LaunchTemplate | undefined {
  if (!id) {
    return undefined;
  }
  const found = sessionTemplates.find((t) => t.id === id);
  if (!found) {
    return undefined;
  }
  return { ...found, commands: [...found.commands] };
}
