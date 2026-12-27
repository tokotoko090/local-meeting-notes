const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const root = path.resolve(__dirname, '..');
const { edition } = require('../electron/edition.cjs');
const channel = edition(true);

function run(command, args, options = {}) {
  const result = spawnSync(command, args, { cwd: root, stdio: 'inherit', ...options });
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error(`Build or installation failed (${result.status}).`);
}

if (process.platform === 'win32') {
  const powershell = path.join(process.env.SystemRoot, 'System32/WindowsPowerShell/v1.0/powershell.exe');
  run(powershell, ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', 'scripts/build-rust-dev.ps1', '-Shortcut', ...process.argv.slice(2)]);
} else if (process.platform === 'darwin' && process.arch === 'arm64') {
  run('/bin/bash', ['scripts/build-mac.sh', '--dev']);
  const app = path.join(root, 'release', `${channel.name}-darwin-arm64`, channel.name + '.app');
  const applications = path.join(os.homedir(), 'Applications');
  fs.mkdirSync(applications, { recursive: true });
  const target = path.join(applications, channel.name + '.app');
  // Close through the application itself so a busy capture cannot be interrupted.
  const lookup = spawnSync('/usr/bin/pgrep', ['-f', `${target.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}/Contents/MacOS/`], { encoding: 'utf8' });
  if (lookup.status === 0) throw new Error('Dev app is open. Close it before reinstalling.');
  if (lookup.status !== 1) throw lookup.error || new Error('Cannot check whether Dev is running.');
  if (fs.existsSync(target)) {
    const installed = spawnSync('/usr/bin/plutil', ['-extract', 'CFBundleIdentifier', 'raw', '-o', '-',
      path.join(target, 'Contents/Info.plist')], { encoding: 'utf8' });
    if (fs.lstatSync(target).isSymbolicLink() || installed.status !== 0 || installed.stdout.trim() !== channel.id) {
      throw new Error('The existing application is not a Local Meeting Notes Dev bundle.');
    }
  }
  const staging = fs.mkdtempSync(path.join(applications, '.lmn-dev-'));
  const previous = path.join(staging, 'previous.app');
  const prepared = path.join(staging, 'prepared.app');
  run('/usr/bin/ditto', [app, prepared]);
  run('/usr/bin/codesign', ['--verify', '--strict', '--deep', prepared]);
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
