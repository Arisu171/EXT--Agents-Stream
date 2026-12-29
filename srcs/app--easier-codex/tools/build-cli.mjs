/**
 * Build this crate into repo-root build/debug and build/release.
 * Input: --debug or --release builds only that one. --install registers the release build as the `easier` command.
 */
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const crateRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const repoRoot = path.resolve(crateRoot, '../..');
const cacheDir = path.join(repoRoot, '.cache', 'cargo');
const fileName = process.platform === 'win32' ? 'easier.exe' : 'easier';
const outFile = (variant) => path.join(repoRoot, 'build', variant, fileName);

const options = process.argv.slice(2);
const unknown = options.filter((option) => !['--debug', '--release', '--install'].includes(option));
const chosen = ['debug', 'release'].filter((variant) => options.includes(`--${variant}`));
const variants = chosen.length > 0 ? chosen : ['debug', 'release'];
if (unknown.length > 0 || (options.includes('--install') && !variants.includes('release'))) {
  console.error(`[build-cli] ${unknown.length > 0 ? `unknown option ${unknown[0]}` : '--install needs the release build'}`);
  process.exit(1);
}

function run(command, args) {
  const result = spawnSync(command, args, { cwd: crateRoot, stdio: 'inherit' });
  if (result.error) { console.error(`[build-cli] ${command}: ${result.error.message}`); }
  if (result.status !== 0) { process.exit(result.status ?? 1); }
}

for (const variant of variants) {
  run('cargo', ['build', '--locked', '--target-dir', cacheDir, ...(variant === 'release' ? ['--release'] : [])]);
  fs.mkdirSync(path.dirname(outFile(variant)), { recursive: true });
  fs.copyFileSync(path.join(cacheDir, variant, fileName), outFile(variant));
  console.log(`[build-cli] ${outFile(variant)}`);
}
if (options.includes('--install')) { run(outFile('release'), ['install']); }
