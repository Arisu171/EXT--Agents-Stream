import os from 'node:os';
import path from 'node:path';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const pty = require(path.join(root, 'node_modules', 'node-pty'));

const shell = process.env.ComSpec || 'powershell.exe';
const isPs = /powershell|pwsh/i.test(shell);
const args = isPs ? ['-NoLogo', '-NoProfile'] : [];

function runProbe(label, bytes) {
  return new Promise((resolve) => {
    const chunks = [];
    let exited = false;
    const proc = pty.spawn(shell, args, {
      name: 'xterm-256color',
      cols: 80,
      rows: 24,
      cwd: os.homedir(),
      env: process.env,
    });
    const timer = setTimeout(() => {
      if (!exited) {
        try { proc.write('echo PROBE_ALIVE\r'); } catch {}
      }
    }, 400);
    const doneTimer = setTimeout(() => {
      const out = chunks.join('');
      let killed = false;
      try { proc.kill(); killed = true; } catch {}
      resolve({
        label,
        exited,
        killed,
        aliveEcho: /PROBE_ALIVE/.test(out),
        outTail: out.slice(-240).replace(/\x1b\[[0-9;?]*[a-zA-Z]/g, ''),
      });
    }, 1200);
    proc.onData((d) => chunks.push(d));
    proc.onExit(() => {
      exited = true;
      clearTimeout(timer);
      clearTimeout(doneTimer);
      resolve({
        label,
        exited: true,
        killed: false,
        aliveEcho: false,
        outTail: chunks.join('').slice(-240).replace(/\x1b\[[0-9;?]*[a-zA-Z]/g, ''),
      });
    });
    setTimeout(() => {
      try {
        proc.write('echo START\r');
        setTimeout(() => {
          try { proc.write(bytes); } catch {}
        }, 250);
      } catch {}
    }, 200);
  });
}

const results = [];
results.push(await runProbe('send_SUB_x1a', String.fromCharCode(0x1a)));
results.push(await runProbe('send_US_x1f', String.fromCharCode(0x1f)));
results.push(await runProbe('send_nothing', ''));
console.log(JSON.stringify({ shell, results }, null, 2));
