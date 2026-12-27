export type ShellKind = 'powershell' | 'cmd' | 'posix';

export interface RunCommandOptions {
  shell: ShellKind;
  filePath: string;
  /** Summary: Directory to change to before running, or undefined to stay in the current one. */
  directory?: string;
  /** Summary: Program that runs the executable, such as wine, or undefined to run it natively. */
  launcher?: string;
  /** Summary: Arguments exactly as typed by the user, left for the shell to interpret. */
  args?: string;
}

/** Summary: Tells which command syntax a shell executable understands. Unknown shells count as POSIX. */
export function getShellKind(shellPath: string): ShellKind {
  const name = (shellPath.split(/[\\/]/).pop() ?? '').toLowerCase();
  if (name.startsWith('powershell') || name.startsWith('pwsh')) {
    return 'powershell';
  }
  return name === 'cmd' || name === 'cmd.exe' ? 'cmd' : 'posix';
}

/**
 * Summary: Quotes a path so the shell takes it literally.
 * Notice:
 * - PowerShell also accepts typographic single quotes as string delimiters, so those are doubled too.
 * - Windows paths cannot contain double quotes, so cmd needs no escaping for them.
 */
function quotePath(shell: ShellKind, path: string): string {
  switch (shell) {
    case 'powershell':
      return `'${path.replace(/['\u2018\u2019\u201a\u201b]/g, '$&$&')}'`;
    case 'cmd':
      return `"${path}"`;
    case 'posix':
      return `'${path.replace(/'/g, `'\\''`)}'`;
  }
}

/**
 * Summary: Builds the command line that runs an executable in the given shell.
 * Notice:
 * - Windows PowerShell 5.1 has no `&&` operator, so its statements are separated by `;`.
 * - cmd only changes drive with `cd /d`.
 */
export function buildRunCommand({ shell, filePath, directory, launcher, args }: RunCommandOptions): string {
  const file = quotePath(shell, filePath);
  const callOperator = shell === 'powershell' ? '& ' : '';
  const program = launcher ? `${launcher} ${file}` : `${callOperator}${file}`;
  const command = args ? `${program} ${args}` : program;

  if (!directory) {
    return command;
  }

  const target = quotePath(shell, directory);
  switch (shell) {
    case 'powershell':
      return `Set-Location -LiteralPath ${target}; ${command}`;
    case 'cmd':
      return `cd /d ${target} && ${command}`;
    case 'posix':
      return `cd ${target} && ${command}`;
  }
}

/** Summary: Returns the command that clears the screen in the given shell. */
export function getClearCommand(shell: ShellKind): string {
  return shell === 'cmd' ? 'cls' : 'clear';
}
