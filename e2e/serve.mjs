// The browser tests' server: writes the test world (tests/e2e_world.rs) into e2e/.world,
// then runs `smt serve` on it with its MudPlay set. Playwright starts and stops it.
import { spawn, spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

const port = process.argv[2] ?? '8472';
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const out = path.join(root, 'e2e', '.world');

// SQLite, whatever the shell says
const env = { ...process.env, SMT_E2E_OUT: out };
delete env.SILVERMERE_DATABASE_URL;

const write = spawnSync(
  'cargo',
  ['test', '--locked', '--test', 'e2e_world', '--', '--ignored', '--exact', 'write_e2e_world'],
  { cwd: root, env, stdio: ['ignore', 'ignore', 'inherit'] },
);
if (write.status !== 0) {
  console.error('writing the test world failed');
  process.exit(1);
}

const serve = spawn(
  'cargo',
  ['run', '--locked', '--quiet', '--', '--config', path.join(out, 'smt.toml'), 'serve',
    '--listen', `127.0.0.1:${port}`, '--mudplay-set', path.join(out, 'set'), '--scripts', path.join(out, 'scripts'), '--reload', '0', '--edit'],
  { cwd: root, env, stdio: ['ignore', 'inherit', 'inherit'] },
);
const stop = () => serve.kill();
process.on('SIGINT', stop);
process.on('SIGTERM', stop);
serve.on('exit', (code) => process.exit(code ?? 0));
