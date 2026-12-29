/**
 * Build this crate into repo-root build/debug/ and build/release/easier-codex-<version>/.
 * Input: --debug or --release builds only that one. --install registers the release build as the `easier` command.
 * Notice: A new version gets a new release folder, so older versions stay. The same version is replaced.
 */
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const crateRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const repoRoot = path.resolve(crateRoot, '../..');
const cacheDir = path.join(repoRoot, '.cache', 'cargo');
const suffix = process.platform === 'win32' ? '.exe' : '';
const version = /^version = "(.+)"$/m.exec(fs.readFileSync(path.join(crateRoot, 'Cargo.toml'), 'utf8'))[1];
const outDirs = { debug: 'debug', release: path.join('release', `easier-codex-${version}`) };
const outFile = (variant) => path.join(repoRoot, 'build', outDirs[variant], `easier-codex${suffix}`);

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
  fs.copyFileSync(path.join(cacheDir, variant, `easier${suffix}`), outFile(variant));
  console.log(`[build-cli] ${outFile(variant)}`);
}
if (options.includes('--install')) { run(outFile('release'), ['install']); }
