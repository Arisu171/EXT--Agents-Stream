/**
 * Compile Check + Agents + Explore + shell, stage out/, then sync assets links.
 * Notice: Every out/ is emptied first, or the output of deleted sources would still be packaged.
 */
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const assetsRoot = path.resolve(__dirname, '..');
const projectRoot = path.resolve(assetsRoot, '..');
const shellRoot = path.join(projectRoot, 'easier-codex');
const MODULES = [
  { root: path.join(projectRoot, 'code-checkex'), stage: 'check' },
  { root: path.join(projectRoot, 'codex-agents'), stage: 'agents' },
  { root: path.join(projectRoot, 'code-explore'), stage: 'explore' },
];

function run(cwd, command, args) {
  let exe = command;
  let spawnArgs = args;

  if (command === 'npm') {
    const npmCli = process.env.npm_execpath;
    if (npmCli) {
      exe = process.execPath;
      spawnArgs = [npmCli, ...args];
    } else if (process.platform === 'win32') {
      exe = process.env.ComSpec || 'cmd.exe';
      spawnArgs = ['/d', '/s', '/c', `npm.cmd ${args.join(' ')}`];
    }
  } else if (command === 'node') {
    exe = process.execPath;
  }

  console.log(`[assemble] ${cwd}: ${exe} ${spawnArgs.join(' ')}`);
  const result = spawnSync(exe, spawnArgs, {
    cwd,
    stdio: 'inherit',
  });
  if (result.status !== 0) {
    process.exit(result.status ?? 1);
  }
}

function rmrf(target) {
  fs.rmSync(target, { recursive: true, force: true });
}

/** Notice: Source maps name their sources relative to themselves, so these paths change with the folder. */
function stageDir(src, dest) {
  fs.cpSync(src, dest, { recursive: true });
  for (const name of fs.readdirSync(src, { recursive: true }).filter((file) => file.endsWith('.js.map'))) {
    const map = JSON.parse(fs.readFileSync(path.join(src, name), 'utf8'));
    const from = path.dirname(path.join(src, name));
    const to = path.dirname(path.join(dest, name));
    map.sources = map.sources.map((source) => path.relative(to, path.resolve(from, source)).replaceAll('\\', '/'));
    fs.writeFileSync(path.join(dest, name), JSON.stringify(map));
  }
}

function main() {
  const missing = MODULES.filter(({ root }) => !fs.existsSync(root)).map(({ root }) => path.basename(root));
  if (missing.length > 0) {
    console.error(`[assemble] ${missing.join(' / ')} not found next to easier-codex`);
    process.exit(1);
  }

  for (const { root } of MODULES) {
    rmrf(path.join(root, 'out'));
    run(root, 'npm', ['run', 'compile']);
  }
  const outDir = path.join(shellRoot, 'out');
  rmrf(outDir);
  run(shellRoot, 'npm', ['run', 'compile:shell']);

  for (const { root, stage } of MODULES) {
    stageDir(path.join(root, 'out'), path.join(outDir, stage));
  }

  run(projectRoot, 'node', [path.join(__dirname, 'sync-assets.mjs')]);

  console.log(`[assemble] staged ${MODULES.map(({ stage }) => `out/${stage}`).join(', ')}; assets/ linked`);
}

main();
