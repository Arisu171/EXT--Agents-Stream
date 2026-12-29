export type ShellKind = 'powershell' | 'cmd' | 'posix';

export interface RunCommandOptions {
  shell: ShellKind;
  /** Summary: Path of the executable, or its name when it is on the PATH. */
  executable: string;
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
 * Summary: Quotes one argument, such as a path, so the shell takes it literally.
 * Input: `value` must not contain double quotes, which cmd and Windows PowerShell cannot pass on.
 * Notice:
 * - PowerShell also accepts typographic single quotes as string delimiters, so those are doubled too.
 * - Windows paths cannot contain double quotes, so they never need escaping.
 */
export function quoteArgument(shell: ShellKind, value: string): string {
  switch (shell) {
    case 'powershell':
      return `'${value.replace(/['\u2018\u2019\u201a\u201b]/g, '$&$&')}'`;
    case 'cmd':
      return `"${value}"`;
    case 'posix':
      return `'${value.replace(/'/g, `'\\''`)}'`;
  }
}

/**
 * Summary: Runs a command line in a directory, or in the current one when it is undefined.
 * Notice:
 * - Windows PowerShell 5.1 has no `&&` operator, so its statements are separated by `;`.
 * - cmd only changes drive with `cd /d`.
 */
export function runInDirectory(shell: ShellKind, command: string, directory?: string): string {
  if (!directory) {
    return command;
  }

  const target = quoteArgument(shell, directory);
  switch (shell) {
    case 'powershell':
      return `Set-Location -LiteralPath ${target}; ${command}`;
    case 'cmd':
      return `cd /d ${target} && ${command}`;
    case 'posix':
      return `cd ${target} && ${command}`;
  }
}

/** Summary: Builds the command line that runs an executable in the given shell. */
export function buildRunCommand({ shell, executable, directory, launcher, args }: RunCommandOptions): string {
  const file = quoteArgument(shell, executable);
  const callOperator = shell === 'powershell' ? '& ' : '';
  const program = launcher ? `${launcher} ${file}` : `${callOperator}${file}`;
  return runInDirectory(shell, args ? `${program} ${args}` : program, directory);
}

/** Summary: Returns the command that clears the screen in the given shell. */
export function getClearCommand(shell: ShellKind): string {
  return shell === 'cmd' ? 'cls' : 'clear';
}
