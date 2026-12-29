/**
 * Link each package assets/ directory to the shared assets/, copy the repo-root LICENSE and NOTICE, and link README.md.
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const assetsRoot = path.resolve(__dirname, '..');
const projectRoot = path.resolve(assetsRoot, '..');
const repoRoot = path.resolve(projectRoot, '../..');

const PACKAGES = ['code-checkex', 'codex-agents', 'code-explore', 'easier-codex'];

function rmrf(target) {
  fs.rmSync(target, { recursive: true, force: true });
}

function ensureHardLink(linkPath, targetAbs) {
  if (!fs.existsSync(targetAbs)) {
    throw new Error(`[sync-assets] missing target: ${targetAbs}`);
  }

  let alreadyLinked = false;
  try {
    const linkStat = fs.statSync(linkPath);
    const targetStat = fs.statSync(targetAbs);
    alreadyLinked =
      linkStat.dev === targetStat.dev &&
      linkStat.ino === targetStat.ino &&
      linkStat.size === targetStat.size;
  } catch {
    alreadyLinked = false;
  }

  if (alreadyLinked) {
    return;
  }

  fs.rmSync(linkPath, { force: true });
  fs.linkSync(targetAbs, linkPath);
}

function ensureLink(linkPath, targetAbs) {
  if (!fs.existsSync(targetAbs)) {
    throw new Error(`[sync-assets] missing target: ${targetAbs}`);
  }

  let alreadyOk = false;
  try {
    const st = fs.lstatSync(linkPath);
    if (st.isSymbolicLink()) {
      const resolved = fs.realpathSync(linkPath);
      alreadyOk = path.resolve(resolved) === path.resolve(targetAbs);
    }
  } catch {
    alreadyOk = false;
  }

  if (alreadyOk) {
    return;
  }

  rmrf(linkPath);
  fs.mkdirSync(path.dirname(linkPath), { recursive: true });

  const type = process.platform === 'win32' ? 'junction' : 'dir';
  fs.symlinkSync(targetAbs, linkPath, type);
}

function main() {
  if (!fs.existsSync(assetsRoot)) {
    console.error('[sync-assets] missing assets/ in ext--easier-codex');
    process.exit(1);
  }

  const licenseSrc = path.join(repoRoot, 'LICENSE');
  if (!fs.existsSync(licenseSrc)) {
    console.error('[sync-assets] missing LICENSE at the repository root');
    process.exit(1);
  }

  for (const pkg of PACKAGES) {
    const pkgRoot = path.join(projectRoot, pkg);
    if (!fs.existsSync(pkgRoot)) {
      console.warn(`[sync-assets] skip missing package: ${pkg}`);
      continue;
    }
    ensureLink(path.join(pkgRoot, 'assets'), assetsRoot);
    fs.copyFileSync(licenseSrc, path.join(pkgRoot, 'LICENSE'));
  }

  fs.copyFileSync(path.join(repoRoot, 'NOTICE'), path.join(projectRoot, 'easier-codex', 'NOTICE'));
  ensureHardLink(
    path.join(projectRoot, 'easier-codex', 'README.md'),
    path.join(repoRoot, 'README.md'),
  );

  console.log('[sync-assets] linked package assets/; README hardlinked; LICENSE copied');
}

main();
