/**
 * Build this crate into repo-root build/, and register the `easier` command with --install.
 */
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const crateRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const fileName = process.platform === 'win32' ? 'easier.exe' : 'easier';
const outFile = path.resolve(crateRoot, '../build', fileName);

function run(command, args) {
  const result = spawnSync(command, args, { cwd: crateRoot, stdio: 'inherit' });
  if (result.error) { console.error(`[build-cli] ${command}: ${result.error.message}`); }
  if (result.status !== 0) { process.exit(result.status ?? 1); }
}

run('cargo', ['build', '--release', '--locked']);
fs.mkdirSync(path.dirname(outFile), { recursive: true });
fs.copyFileSync(path.join(crateRoot, 'target', 'release', fileName), outFile);
console.log(`[build-cli] ${outFile}`);
if (process.argv.includes('--install')) { run(outFile, ['install']); }
