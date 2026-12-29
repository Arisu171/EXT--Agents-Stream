import { quoteArgument, ShellKind } from './runCommand';
import { createExpander, DEFAULT_ENV_FILE, SettingsError, SqlSettings } from './sqlSettings';

const FILE_NAME = 'file';
const ARGUMENTS_NAME = 'arguments';
const SECRET_NAMES = ['password', 'url'];
const PLACEHOLDER_PATTERN = /^\{([^{}\s]+)\}/;
const ESCAPE_CHARACTERS: Record<ShellKind, string> = { powershell: '`', cmd: '^', posix: '\\' };

/**
 * Summary: What replaces a placeholder.
 * Notice: With `variable`, only a reference to that environment variable is written, so the value is not shown.
 */
interface Replacement {
  text: string;
  variable?: string;
  /** Summary: Whether the text is a part of the command line instead of one argument. */
  isRaw?: boolean;
}

export interface DirectCommand {
  /** Summary: Secrets that the terminal needs in its environment. */
  environment?: Record<string, string>;
  build(shell: ShellKind): string;
}

/** Summary: Writes a replacement so that the shell takes it literally at a place with the given open quote. */
function insert(shell: ShellKind, { text, variable, isRaw }: Replacement, quote: string): string {
  if (variable) {
    switch (shell) {
      case 'powershell':
        if (quote === `'`) {
          throw new SettingsError('PowerShell does not replace variables in single quotes. Use double quotes in "directCmd".');
        }
        return quote ? `\${env:${variable}}` : `"\${env:${variable}}"`;
      case 'cmd':
        return quote ? `%${variable}%` : `"%${variable}%"`;
      case 'posix':
        return quote === `'` ? `'"$${variable}"'` : quote ? `\${${variable}}` : `"$${variable}"`;
    }
  }

  if (isRaw) {
    return text;
  }

  if (shell === 'cmd' && text.includes('"')) {
    throw new SettingsError('The command prompt does not support double quotes in a value.');
  }

  if (!quote) {
    return /^[\w.+=:/-]+$/.test(text) ? text : quoteArgument(shell, text);
  }

  if (quote === `'`) {
    return quoteArgument(shell, text).slice(1, -1);
  }

  return shell === 'cmd' ? text : text.replace(shell === 'posix' ? /[\\$`"]/g : /[`$"\u201c\u201d\u201e]/g, `${ESCAPE_CHARACTERS[shell]}$&`);
}

/**
 * Summary: Replaces the placeholders of a command and tells whether it reads a file with `<`.
 * Notice: `{name}` without a replacement and `${name}`, which is syntax of the shell, stay as they are.
 */
function fill(template: string, replacements: Map<string, Replacement>, shell: ShellKind): { line: string; hasInput: boolean } {
  let line = '';
  let quote = '';
  let hasInput = false;

  for (let index = 0; index < template.length;) {
    const character = template[index];
    const [placeholder, name] = PLACEHOLDER_PATTERN.exec(template.slice(index)) ?? [];
    const replacement = name && template[index - 1] !== '$' ? replacements.get(name) : undefined;

    if (placeholder && replacement) {
      line += insert(shell, replacement, quote);
      index += placeholder.length;
      continue;
    }

    if (character === ESCAPE_CHARACTERS[shell] && quote !== `'` && !(shell === 'cmd' && quote)) {
      line += template.slice(index, index + 2);
      index += 2;
      continue;
    }

    if (character === quote) {
      quote = '';
    } else if (!quote && (character === '"' || (character === `'` && shell !== 'cmd'))) {
      quote = character;
    } else if (!quote && character === '<') {
      hasInput = true;
    }

    line += character;
    index += 1;
  }

  return { line, hasInput };
}

/**
 * Summary: Prepares the command that the user wrote in `directCmd`.
 * Input: `directory` is the project that a relative `envFile` belongs to; `extra` replaces `{arguments}`, or is added at
 *        the end when the command has no such placeholder.
 * Output: Throws a `SettingsError` when a field that the command uses is null, or its variable is missing.
 * Notice:
 * - Passwords, URLs, and values from an env file only appear as references to environment variables.
 * - PowerShell has no `<`, so such a command is handed to cmd, or to sh on other systems. The space in front of it keeps
 *   Windows PowerShell from taking a quoted program for an argument that already has its quotes.
 * - PowerShell only prints a quoted program at the start of a line, unless `&` precedes it.
 */
export async function prepareDirectCommand(
  settings: SqlSettings & { directCmd: string },
  directory: string,
  filePath: string,
  isWindows: boolean,
  extra?: string,
): Promise<DirectCommand> {
  const expand = createExpander(directory, settings.envFile || DEFAULT_ENV_FILE);
  const names = new Set([...settings.directCmd.matchAll(/(?<!\$)\{([^{}\s]+)\}/g)].map(([, name]) => name));
  const replacements = new Map<string, Replacement>([[FILE_NAME, { text: filePath }]]);
  const environment: Record<string, string> = {};

  for (const name of names) {
    if (name === FILE_NAME || name === 'directCmd' || !Object.prototype.hasOwnProperty.call(settings, name)) {
      continue;
    }

    const stored = settings[name];
    const usesVariable = String(stored).includes('${env:');

    if (name === ARGUMENTS_NAME) {
      if (extra === undefined && usesVariable) {
        throw new SettingsError('"arguments" cannot contain variables in "directCmd". Give the variable a field of its own.');
      }
      replacements.set(name, { text: extra ?? String(stored ?? ''), isRaw: true });
      continue;
    }

    if (stored === null || stored === undefined) {
      throw new SettingsError(`"directCmd" uses {${name}}, but "${name}" is null.`);
    }

    if (typeof stored === 'object') {
      throw new SettingsError(`"directCmd" uses {${name}}, but "${name}" is not a text or a number.`);
    }

    const text = await expand(String(stored)) ?? '';

    if (!usesVariable && !SECRET_NAMES.includes(name)) {
      replacements.set(name, { text });
      continue;
    }

    const base = `EASIER_SQL_${name.toUpperCase().replace(/[^A-Z\d]/g, '_')}`;
    const variable = base in environment ? `${base}_${Object.keys(environment).length}` : base;
    environment[variable] = text;
    replacements.set(name, { text, variable });
  }

  const template = extra && !names.has(ARGUMENTS_NAME) ? `${settings.directCmd} ${extra}` : settings.directCmd;

  return {
    environment: Object.keys(environment).length ? environment : undefined,
    build(shell) {
      const { line, hasInput } = fill(template.trim(), replacements, shell);

      if (shell !== 'powershell') {
        return line;
      }

      if (hasInput) {
        const inner = ` ${fill(template.trim(), replacements, isWindows ? 'cmd' : 'posix').line}`;
        return `${isWindows ? 'cmd /d /c' : 'sh -c'} ${quoteArgument(shell, inner)}`;
      }

      return /^["']/.test(line) ? `& ${line}` : line;
    },
  };
}
