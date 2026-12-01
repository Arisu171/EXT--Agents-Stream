import esbuild from 'esbuild';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const scriptDir = path.dirname(fileURLToPath(import.meta.url));
const streamRoot = path.resolve(scriptDir, '..');
const outDir = path.join(streamRoot, 'out');

async function bundlePackage(name) {
  const packageDir = path.join(outDir, name);
  const entryPoint = path.join(packageDir, 'extension.js');
  const bundlePath = path.join(outDir, `${name}.bundle.js`);

  await esbuild.build({
    entryPoints: [entryPoint],
    outfile: bundlePath,
    bundle: true,
    minify: true,
    platform: 'node',
    target: 'node18',
    format: 'cjs',
    external: ['vscode', 'node-pty'],
  });

  fs.rmSync(packageDir, { recursive: true, force: true });
  fs.mkdirSync(packageDir, { recursive: true });
  fs.renameSync(bundlePath, path.join(packageDir, 'extension.js'));
}

await bundlePackage('check');
await bundlePackage('boxes');
