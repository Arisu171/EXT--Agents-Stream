/**
 * Package easier-codex into repo-root build/debug/ and build/release/easier-codex-<version>/.
 * Input: --debug or --release packages only that one.
 * Notice: Packages the current out/, so compile first. The debug package also holds the source maps. A new version
 * gets a new release folder, so older versions stay. The same version is replaced.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const projectRoot = path.resolve(__dirname, '../..');
const repoRoot = path.resolve(projectRoot, '../..');
const shellRoot = path.join(projectRoot, 'easier-codex');
const cacheDir = path.join(repoRoot, '.cache');
const vsce = path.join(shellRoot, 'node_modules', '@vscode', 'vsce', 'vsce');
const releaseIgnore = path.join(shellRoot, '.vscodeignore');

const options = process.argv.slice(2);
const unknown = options.find((option) => !['--debug', '--release'].includes(option));
if (unknown) {
  console.error(`[package] unknown option ${unknown}`);
  process.exit(1);
}
const chosen = ['debug', 'release'].filter((variant) => options.includes(`--${variant}`));
const variants = chosen.length > 0 ? chosen : ['debug', 'release'];

function writeDebugIgnore() {
  const rules = fs.readFileSync(releaseIgnore, 'utf8').split(/\r?\n/);
  const kept = rules.filter((rule) => !rule.endsWith('.map') || rule.startsWith('node_modules/'));
  const file = path.join(cacheDir, 'debug.vscodeignore');
  fs.mkdirSync(cacheDir, { recursive: true });
  fs.writeFileSync(file, kept.join('\n'));
  return file;
}

function packageVariant(variant) {
  const pkg = JSON.parse(fs.readFileSync(path.join(shellRoot, 'package.json'), 'utf8'));
  const outDir = variant === 'debug' ? 'debug' : path.join('release', `${pkg.name}-${pkg.version}`);
  const outFile = path.join(repoRoot, 'build', outDir, `${pkg.name}.vsix`);
  const ignoreFile = variant === 'debug' ? writeDebugIgnore() : releaseIgnore;
  fs.mkdirSync(path.dirname(outFile), { recursive: true });
  const args = [vsce, 'package', '--allow-missing-repository', '--follow-symlinks', '--ignoreFile', ignoreFile, '--out', outFile];
  return new Promise((resolve) => {
    spawn(process.execPath, args, { cwd: shellRoot, stdio: 'inherit' }).on('close', (code) => {
      console.log(code === 0 ? `[package] wrote ${outFile}` : `[package] ${variant} failed`);
      resolve(code === 0);
    });
  });
}

const results = await Promise.all(variants.map(packageVariant));
process.exit(results.every(Boolean) ? 0 : 1);
