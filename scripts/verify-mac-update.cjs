// Exercise a copied DMG app on an ephemeral Apple Silicon runner.
const assert = require('node:assert/strict');
const { execFile, spawn } = require('node:child_process');
const { createHash, createPrivateKey, createPublicKey } = require('node:crypto');
const { createReadStream } = require('node:fs');
const fs = require('node:fs/promises');
const os = require('node:os');
const path = require('node:path');
const { setTimeout: sleep } = require('node:timers/promises');
const { promisify } = require('node:util');
const asar = require('@electron/asar');
const { macZipName, manifestName, signMacUpdate } = require('../electron/mac-update.cjs');

const exec = promisify(execFile);
const name = 'Local Meeting Notes';
const old = '0.0.1';
const { version } = require('../package.json');
const appName = name + '.app';

async function poll(check, failure, timeout = 120_000) {
  const end = Date.now() + timeout;
  while (Date.now() < end) {
    const result = await check();
    if (result) return result;
    await sleep(250);
  }
  throw new Error(failure);
}

async function sha(file) {
  const hash = createHash('sha256');
  for await (const chunk of createReadStream(file)) hash.update(chunk);
  return hash.digest('hex');
}

function appFixture() {
  app.once('browser-window-created', (_event, window) => {
    window.webContents.once('did-finish-load', async () => {
      const { setTimeout } = require('node:timers/promises');
      const marker = JSON.parse(fs.readFileSync(process.env.LMN_MAC_UPDATE_FIXTURE)).check;
      try {
        const deadline = Date.now() + 90_000;
        while (Date.now() < deadline) {
          const status = await window.webContents.executeJavaScript('window.meetingDesktop.updateStatus()');
          if (status?.stage === 'error') throw new Error('The Electron app rejected the test release.');
          if (status?.stage === 'ready') {
            await window.webContents.executeJavaScript("document.documentElement.dataset.promptDirty = 'true'");
            await window.webContents.executeJavaScript("window.meetingDesktop.updateCommand('install')");
            await setTimeout(600);
            if (fs.existsSync(applying) || window.isDestroyed()) throw new Error('A dirty edit allowed an update.');
            await window.webContents.executeJavaScript("delete document.documentElement.dataset.promptDirty");
            fs.writeFileSync(marker, 'ready');
            await window.webContents.executeJavaScript("window.meetingDesktop.updateCommand('install')");
            return;
          }
          await setTimeout(200);
        }
        throw new Error('The Electron app did not prepare the Mac update.');
      } catch (error) {
        fs.writeFileSync(marker, error.stack);
        app.exit(1);
      }
    });
  });
}

async function stageOldApp(bundle, archive, directory, key) {
  const source = path.join(directory, 'old-asar');
  asar.extractAll(archive, source);
  const pkg = path.join(source, 'package.json');
  const payload = JSON.parse(await fs.readFile(pkg, 'utf8'));
  assert.ok(payload.macUpdatePublicKey, 'The CI DMG has no embedded update key.');
  await fs.writeFile(pkg, JSON.stringify({ ...payload, version: old, macUpdatePublicKey: key }));
  await fs.appendFile(path.join(source, 'electron/main.cjs'), '\n(' + appFixture.toString() + ')();\n');
  await fs.appendFile(path.join(source, 'electron/updater.cjs'), [
    '',
    "const fixture = JSON.parse(require('node:fs').readFileSync(process.env.LMN_MAC_UPDATE_FIXTURE));",
    "const requestFixture = async url => url.startsWith('https://api.github.com/')",
    '  ? Response.json([fixture.release])',
    "  : url.endsWith('/macos-update.json') ? new Response(fixture.manifest)",
    '  : new Response(Readable.toWeb(createReadStream(fixture.zip)));',
    'module.exports.updater = options => updater({ ...options, request: requestFixture });',
    '',
  ].join('\n'));
  await asar.createPackage(source, archive + '.old');
  await fs.rename(archive + '.old', archive);
  const hash = createHash('sha256').update(asar.getRawHeader(archive).headerString).digest('hex');
  const info = path.join(bundle, 'Contents/Info.plist');
  const plist = '/usr/libexec/PlistBuddy';
  await exec(plist, ['-c', 'Set :CFBundleShortVersionString ' + old, info]);
  await exec(plist, ['-c', 'Set :CFBundleVersion ' + old, info]);
  await exec(plist, ['-c', 'Set :ElectronAsarIntegrity:Resources/app.asar:hash ' + hash, info]);
  await exec('/usr/bin/codesign', ['--force', '--deep', '--sign', '-', '--entitlements',
    path.resolve('native/macos/entitlements.plist'), bundle]);
  await exec('/usr/bin/codesign', ['--verify', '--strict', '--deep', bundle]);
}

async function verifyAudio(backend, root, env) {
  const samples = Buffer.alloc(44 + 48_000 * 2);
  samples.write('RIFF');
  samples.writeUInt32LE(samples.length - 8, 4);
  samples.write('WAVEfmt ', 8);
  samples.writeUInt32LE(16, 16);
  samples.writeUInt16LE(1, 20); // PCM
  samples.writeUInt16LE(1, 22);
  samples.writeUInt32LE(48_000, 24);
  samples.writeUInt32LE(96_000, 28);
  samples.writeUInt16LE(2, 32);
  samples.writeUInt16LE(16, 34);
  samples.write('data', 36);
  samples.writeUInt32LE(48_000 * 2, 40);
  for (let i = 0; i < 48_000; i++) samples.writeInt16LE(Math.round(1600 * Math.sin(i / 11)), 44 + i * 2);
  await fs.writeFile(path.join(root, 'mic.wav'), samples);
  // On hosted runners the MLX inference can fail after PCM conversion.
  await exec(backend, ['--backend', 'generate', root, '--transcribe', '--model', 'base'], { env, timeout: 60_000 })
    .catch(error => { if (error.code !== 2) throw error; });
  const wav = await fs.readFile(path.join(root, 'mic_whisper.wav'));
  assert.deepEqual([wav.readUInt32LE(24), wav.readUInt16LE(22), wav.readUInt16LE(34)], [16_000, 1, 16]);
  assert.ok(wav.length > 30_000 && wav.subarray(44).some(sample => sample !== 0));
  console.log('PASS packaged 48 kHz audio conversion without development tools');
}

async function verifyWorkerRejectsTampering(bundle, archive, directory) {
  const state = path.join(directory, 'invalid-update');
  const workerDir = path.join(state, 'mac-worker-validation');
  await fs.mkdir(workerDir, { recursive: true });
  const helper = path.join(workerDir, 'MeetingUpdate');
  await fs.copyFile(path.join(bundle, 'Contents/Resources/vendor/MeetingUpdate'), helper);
  await fs.chmod(helper, 0o700);
  const bad = path.join(state, 'update.zip');
  const expected = Buffer.from('original');
  await fs.writeFile(bad, 'modified');
  const previous = await sha(archive);
  const digest = createHash('sha256').update(expected).digest('hex');
  const exitedPid = '2000000000';
  await assert.rejects(exec(helper, [bad, digest, String(expected.length), version, bundle, exitedPid, exitedPid, 'adhoc']),
    /Mac update SHA-256 mismatch/);
  assert.equal(await sha(archive), previous);
  assert.match(await fs.readFile(path.join(state, 'update-error.txt'), 'utf8'), /Mac update SHA-256 mismatch/);
  console.log('PASS update worker rejected altered bytes and preserved the installed Mac app');
}

async function installedHealth(log, offset) {
  const lines = (await fs.readFile(log, 'utf8').catch(() => '')).slice(offset).split('\n');
  const ready = lines.findLast(line => line.includes('"server_ready"'));
  if (!ready) return undefined;
  const { url } = JSON.parse(ready.slice(ready.indexOf('{')));
  const health = await fetch(url + '/api/health', { signal: AbortSignal.timeout(3000) }).then(r => r.json()).catch(() => null);
  if (health?.ok) return { url, health };
}

async function main() {
  assert.equal(process.env.GITHUB_ACTIONS, 'true', 'The smoke test targets an ephemeral runner install directory.');
  assert.equal(process.platform, 'darwin');
  assert.equal(process.arch, 'arm64');
  const install = path.join(os.homedir(), 'Applications');
  const bundle = path.join(install, appName);
  await assert.rejects(fs.lstat(bundle), { code: 'ENOENT' });
  const directory = await fs.mkdtemp(path.join(os.tmpdir(), 'lmn-mac-update-'));
  const profiles = path.join(directory, 'profile');
  const mount = path.join(directory, 'dmg');
  const recordings = path.join(directory, '日本語 録音');
  const resources = path.join(bundle, 'Contents/Resources');
  const archive = path.join(resources, 'app.asar');
  const executable = path.join(bundle, 'Contents/MacOS', name);
  const log = path.join(profiles, 'desktop/electron.log');
  const failure = path.join(profiles, 'updates/update-error.txt');
  const zip = path.resolve('release', macZipName(version));
  const dmg = path.resolve('release', macZipName(version).replace(/\.zip$/, '.dmg'));
  const settings = path.join(profiles, 'settings.json');
  const fixturePath = path.join(directory, 'fixture.json');
  const check = path.join(directory, 'fixture-status');
  const env = { ...process.env, LOCAL_MEETING_NOTES_DATA_ROOT: profiles,
    PATH: '/usr/bin:/bin:/usr/sbin:/sbin', HF_HUB_OFFLINE: '1', LMN_MAC_UPDATE_FIXTURE: fixturePath };
  let child;
  let installed = false;
  function start() {
    child = spawn(executable, [], { env, stdio: ['ignore', 'inherit', 'inherit'] });
    return new Promise((resolve, reject) => {
      child.once('error', reject);
      child.once('exit', (code, signal) => code === 0 ? resolve() : reject(new Error('App exited: ' + (signal || code))));
    });
  }
  try {
    await fs.mkdir(install, { recursive: true });
    await Promise.all([profiles, mount, recordings].map(item => fs.mkdir(item)));
    await exec('/usr/bin/hdiutil', ['attach', '-readonly', '-nobrowse', '-mountpoint', mount, dmg], { timeout: 90_000 });
    try {
      installed = true;
      await exec('/usr/bin/ditto', [path.join(mount, appName), bundle], { timeout: 90_000 });
    } finally {
      await exec('/usr/bin/hdiutil', ['detach', mount], { timeout: 30_000 });
    }
    await verifyAudio(path.join(resources, 'backend/LocalMeetingNotesBackend'), recordings, env);
    await fs.writeFile(settings, JSON.stringify({ output_root: recordings, prompt_template: '日本語の設定' }));
    const before = await Promise.all([settings, path.join(recordings, 'mic.wav')].map(sha));
    const installedHash = await sha(archive);
    const privateKey = createPrivateKey(await fs.readFile(process.env.LMN_MAC_TEST_PRIVATE_KEY));
    const key = createPublicKey(privateKey).export({ format: 'der', type: 'spki' }).toString('base64');
    const asset = { version, name: path.basename(zip), size: (await fs.stat(zip)).size, digest: 'sha256:' + await sha(zip) };
    const manifest = signMacUpdate(asset, privateKey);
    const url = 'https://github.com/tokotoko090/local-meeting-notes/releases/download/v' + version + '/';
    const release = { tag_name: 'v' + version, draft: false, prerelease: false, assets: [
      { ...asset, state: 'uploaded', browser_download_url: url + asset.name },
      { name: manifestName, state: 'uploaded', browser_download_url: url + manifestName, size: Buffer.byteLength(manifest) },
    ] };
    await fs.writeFile(fixturePath, JSON.stringify({ zip, release, manifest, check }));
    await stageOldApp(bundle, archive, directory, key);
    assert.notEqual(await sha(archive), installedHash);
    await verifyWorkerRejectsTampering(bundle, archive, directory);
    const exit = start();
    exit.catch(() => {});
    await poll(async () => {
      const status = await fs.readFile(check, 'utf8').catch(() => '');
      if (status && status !== 'ready') throw new Error(status);
      return status;
    }, 'The installed app did not reach update readiness.');
    await Promise.race([exit, sleep(40_000, undefined, { ref: false }).then(() => { throw new Error('Old app did not quit.'); })]);
    await poll(async () => {
      const error = await fs.readFile(failure, 'utf8').catch(() => '');
      if (error) throw new Error(error);
      return !(await fs.stat(path.join(profiles, 'updates/applying')).catch(() => null)) && await sha(archive) === installedHash;
    }, 'The Mac update did not replace the bundle.');
    await exec('/usr/bin/codesign', ['--verify', '--strict', '--deep', bundle]);
    const offset = (await fs.readFile(log, 'utf8')).length;
    const reopened = start();
    reopened.catch(() => {});
    const { url: backend, health } = await poll(() => installedHealth(log, offset), 'Updated Mac app did not restart.');
    assert.equal(health.server_version, version);
    assert.deepEqual(await Promise.all([settings, path.join(recordings, 'mic.wav')].map(sha)), before);
    await fetch(backend + '/api/shutdown', { method: 'POST', body: '{}', headers: { 'Content-Type': 'application/json' } });
    await Promise.race([reopened, sleep(30_000, undefined, { ref: false }).then(() => { throw new Error('New app did not quit.'); })]);
    console.log('PASS DMG install, signed in-app update, dirty edit guard, restart, settings and audio preservation');
  } catch (error) {
    console.error(await fs.readFile(log, 'utf8').catch(() => ''));
    throw error;
  } finally {
    child?.kill();
    if (installed) await fs.rm(bundle, { recursive: true, force: true });
    await fs.rm(directory, { recursive: true, force: true });
  }
}

main().catch(error => { console.error(error); process.exitCode = 1; });
