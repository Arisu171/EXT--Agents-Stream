import * as vscode from 'vscode';

const MAIN_FILE_NAME = 'launch-templates.json';
const SESSION_FILE_PREFIX = 'launch-templates.session-';
const SESSION_FILE_SUFFIX = '.json';
const LEGACY_TEMPLATES_KEY = 'agents-boxes.launchTemplates';

export interface LaunchTemplate {
  id: string;
  name: string;
  profileId: string;
  commands: string[];
}

export type LaunchTemplateInput = Omit<LaunchTemplate, 'id'> & { id?: string };

let storageDir: vscode.Uri | undefined;
let mainUri: vscode.Uri | undefined;
let sessionUri: vscode.Uri | undefined;
let sessionTemplates: LaunchTemplate[] = [];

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

async function fileExists(uri: vscode.Uri): Promise<boolean> {
  try {
    await vscode.workspace.fs.stat(uri);
    return true;
  } catch {
    return false;
  }
}

async function allocateSessionUri(dir: vscode.Uri): Promise<vscode.Uri> {
  let index = 1;
  while (index < 10_000) {
    const name = `${SESSION_FILE_PREFIX}${index}${SESSION_FILE_SUFFIX}`;
    const uri = vscode.Uri.joinPath(dir, name);
    if (!(await fileExists(uri))) {
      return uri;
    }
    index += 1;
  }
  throw new Error('Could not allocate a launch-templates session file');
}

async function loadMainTemplates(context: vscode.ExtensionContext, uri: vscode.Uri): Promise<LaunchTemplate[]> {
  if (await fileExists(uri)) {
    try {
      return normalizeTemplateList(await readJsonFile(uri));
    } catch (err: unknown) {
      console.error('[agents-boxes] failed to read launch-templates.json:', err);
    }
  }

  const legacy = normalizeTemplateList(context.globalState.get<unknown>(LEGACY_TEMPLATES_KEY));
  await writeJsonFile(uri, legacy);
  if (legacy.length > 0 || context.globalState.get(LEGACY_TEMPLATES_KEY) !== undefined) {
    await context.globalState.update(LEGACY_TEMPLATES_KEY, undefined);
  }
  return legacy;
}

async function persistSession(): Promise<void> {
  if (!sessionUri) {
    return;
  }
  await writeJsonFile(sessionUri, sessionTemplates);
}

export async function initLaunchTemplates(context: vscode.ExtensionContext): Promise<void> {
  storageDir = await ensureStorageDir(context);
  mainUri = vscode.Uri.joinPath(storageDir, MAIN_FILE_NAME);
  const mainTemplates = await loadMainTemplates(context, mainUri);
  sessionUri = await allocateSessionUri(storageDir);
  sessionTemplates = cloneTemplates(mainTemplates);
  await writeJsonFile(sessionUri, sessionTemplates);
}

export async function disposeLaunchTemplates(): Promise<void> {
  const uri = sessionUri;
  sessionUri = undefined;
  mainUri = undefined;
  storageDir = undefined;
  sessionTemplates = [];
  if (!uri) {
    return;
  }
  try {
    await vscode.workspace.fs.delete(uri, { useTrash: false });
  } catch {
  }
}

export function loadLaunchTemplates(): LaunchTemplate[] {
  return cloneTemplates(sessionTemplates);
}

export async function upsertLaunchTemplate(input: LaunchTemplateInput): Promise<LaunchTemplate> {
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
  await persistSession();
  return { ...next, commands: [...next.commands] };
}

export async function deleteLaunchTemplate(id: string): Promise<boolean> {
  const next = sessionTemplates.filter((t) => t.id !== id);
  if (next.length === sessionTemplates.length) {
    return false;
  }
  sessionTemplates = next;
  await persistSession();
  return true;
}

export async function commitLaunchTemplates(): Promise<void> {
  if (!mainUri) {
    throw new Error('Launch templates storage is not initialized');
  }
  await writeJsonFile(mainUri, sessionTemplates);
  await persistSession();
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
