const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const root = path.resolve(__dirname, '..');
const { version } = require('../package.json');
const { edition } = require('../electron/edition.cjs');
const channel = edition(true);

function run(command, args, options = {}) {
  const result = spawnSync(command, args, { cwd: root, stdio: 'inherit', ...options });
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error(`Build or installation failed (${result.status}).`);
}

if (process.platform === 'win32') {
  const powershell = path.join(process.env.SystemRoot, 'System32/WindowsPowerShell/v1.0/powershell.exe');
  run(powershell, ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', 'scripts/build-windows.ps1', '-Dev', ...process.argv.slice(2)]);
  run(path.join(root, 'release', `LocalMeetingNotesDevSetup-${version}.exe`), ['/S']);
} else if (process.platform === 'darwin' && process.arch === 'arm64') {
  run('/bin/bash', ['scripts/build-mac.sh', '--dev']);
  const app = path.join(root, 'release', `${channel.name}-darwin-arm64`, channel.name + '.app');
  const applications = path.join(os.homedir(), 'Applications');
  fs.mkdirSync(applications, { recursive: true });
  const target = path.join(applications, channel.name + '.app');
  const staging = fs.mkdtempSync(path.join(applications, '.lmn-dev-'));
  const previous = path.join(staging, 'previous.app');
  const prepared = path.join(staging, 'prepared.app');
  // Close through the application itself so a busy capture cannot be interrupted.
  const lookup = spawnSync('/usr/bin/pgrep', ['-f', `${target.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}/Contents/MacOS/`], { encoding: 'utf8' });
  if (lookup.status === 0) throw new Error('Dev app is open. Close it before reinstalling.');
  run('/usr/bin/ditto', [app, prepared]);
  if (fs.existsSync(target)) fs.renameSync(target, previous);
  try { fs.renameSync(prepared, target); }
  catch (error) {
    if (fs.existsSync(previous)) fs.renameSync(previous, target);
    throw error;
  }
  fs.rmSync(staging, { recursive: true, force: true });
  console.log(target);
} else {
  throw new Error('Windows x64 or Apple Silicon macOS is required.');
}
