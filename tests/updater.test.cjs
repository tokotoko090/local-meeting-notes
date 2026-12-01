const { test } = require('node:test');
const assert = require('node:assert/strict');
const { createHash, generateKeyPairSync } = require('node:crypto');
const { execFile } = require('node:child_process');
const { promisify } = require('node:util');
const { setTimeout: delay } = require('node:timers/promises');
const fs = require('node:fs/promises');
const os = require('node:os');
const path = require('node:path');
const { selectRelease, updater, verifyAsset } = require('../electron/updater.cjs');
const { macZipName, manifestName, signMacUpdate } = require('../electron/mac-update.cjs');

const payload = Buffer.from('verified installer bytes');
const digest = 'sha256:' + createHash('sha256').update(payload).digest('hex');
function release(tag, options = {}) {
  const version = tag.split('v').at(-1);
  const name = `LocalMeetingNotesSetup-${version}.exe`;
  return {
    tag_name: tag, draft: false, prerelease: false,
    assets: [{
      name, digest, state: 'uploaded', size: payload.length,
      browser_download_url: `https://github.com/tokotoko090/local-meeting-notes/releases/download/${tag}/${name}`
    }],
    ...options
  };
}

function macAssets(releaseInfo, manifest) {
  const version = releaseInfo.tag_name.split('v').at(-1);
  const base = `https://github.com/tokotoko090/local-meeting-notes/releases/download/${releaseInfo.tag_name}/`;
  const [windows] = releaseInfo.assets;
  return [windows, { ...windows, name: macZipName(version), browser_download_url: base + macZipName(version) }, {
    name: manifestName, state: 'uploaded', size: Buffer.byteLength(manifest), browser_download_url: base + manifestName
  }];
}

test('selects the newest official release for its own platform', () => {
  const common = release('v1.2.0');
  common.assets = macAssets(common, '{}');
  const historical = release('macos-v3.0.0');
  historical.assets = macAssets(historical, '{}').slice(1);
  const releases = [
    release('v2.0.0', { draft: true }), historical, common,
    release('v2.1.0', { prerelease: true }), release('v1.10.0'), release('v9.1.0', { assets: [] }),
  ];
  assert.equal(selectRelease(releases, 'win32', '1.1.0').version, '1.10.0');
  assert.equal(selectRelease(releases, 'darwin', '1.0.0').version, '1.2.0');
  assert.equal(selectRelease(releases, 'darwin', '1.2.0'), undefined);
  assert.equal(selectRelease(releases, 'win32', '1.10.0'), undefined);
});

test('Mac requires the embedded key and exact signed release metadata before downloading or applying', async t => {
  const directory = await fs.mkdtemp(path.join(os.tmpdir(), 'lmn-mac-signature-'));
  t.after(() => fs.rm(directory, { recursive: true, force: true }));
  const { publicKey, privateKey } = generateKeyPairSync('ed25519');
  const wrongKey = generateKeyPairSync('ed25519').privateKey;
  const asset = { version: '1.2.0', name: macZipName('1.2.0'), size: payload.length, digest };
  const candidate = release('v1.2.0');
  const correct = signMacUpdate(asset, privateKey);
  let manifest = correct;
  let zipRequests = 0;
  const request = async url => {
    candidate.assets = macAssets(candidate, manifest);
    if (url.startsWith('https://api.github.com/')) return Response.json([candidate]);
    if (url.endsWith('/' + manifestName)) return new Response(manifest);
    zipRequests++;
    return new Response(payload);
  };
  const macUpdatePublicKey = publicKey.export({ format: 'der', type: 'spki' }).toString('base64');
  const service = updater({ version: '1.1.0', platform: 'darwin', directory, macUpdatePublicKey, request });
  for (const invalid of [signMacUpdate(asset, wrongKey), signMacUpdate({ ...asset, version: '1.3.0' }, privateKey),
    signMacUpdate({ ...asset, digest: 'sha256:' + '0'.repeat(64) }, privateKey)]) {
    manifest = invalid;
    assert.equal((await service.run('check', true)).stage, 'error');
    assert.equal(service.prepared(), undefined);
  }
  assert.equal(zipRequests, 0);
  manifest = correct;
  assert.equal((await service.run('check', true)).stage, 'ready');
  assert.equal(zipRequests, 1);
  const update = service.prepared();
  await service.verifyPrepared(update);
  await fs.writeFile(update.file, 'x'.repeat(payload.length));
  await assert.rejects(service.verifyPrepared(update), /SHA-256/);
});

test('checks, downloads and verifies on startup, rejecting tampered and untrusted files', async t => {
  const directory = await fs.mkdtemp(path.join(os.tmpdir(), 'lmn-update-'));
  t.after(() => fs.rm(directory, { recursive: true, force: true }));
  const candidate = release('v1.2.0');
  let bytes = payload;
  let host = 'release-assets.githubusercontent.com';
  const request = async url => {
    if (url.startsWith('https://api.github.com/')) return Response.json([candidate]);
    if (url.startsWith('https://github.com/')) return Response.redirect(`https://${host}/file`);
    return new Response(bytes);
  };
  const service = updater({ version: '1.1.0', platform: 'win32', directory, request });
  assert.equal((await service.run('check', true)).stage, 'ready');
  const { file, asset } = service.prepared();
  await verifyAsset(file, asset);
  await fs.writeFile(file, 'x'.repeat(payload.length));
  await assert.rejects(verifyAsset(file, asset), /SHA-256/);
  bytes = Buffer.from('x'.repeat(payload.length));
  assert.equal((await service.run('check', true)).stage, 'error');
  assert.equal(service.prepared(), undefined);
  assert.equal((await fs.readdir(directory)).some(name => name.endsWith('.part')), false);
  host = 'github.com.example.test';
  assert.equal((await service.run('check', true)).stage, 'error');
  await service.setEnabled(false);
  const restarted = updater({ version: '1.1.0', platform: 'win32', directory, request });
  await restarted.load();
  assert.equal((await restarted.run('check', true)).stage, 'idle');
  assert.equal((await restarted.run('check')).stage, 'available');
});

test('Windows update worker survives parent exit and restores a failed installation', {
  skip: process.platform !== 'win32',
}, async t => {
  const root = await fs.mkdtemp(path.join(os.tmpdir(), 'lmn-worker-'));
  t.after(() => fs.rm(root, { recursive: true, force: true }));
  const installDir = path.join(root, '日本語 アプリ');
  const resources = path.join(installDir, 'resources');
  const directory = path.join(root, '更新');
  const deployed = path.join(installDir, 'LocalMeetingNotes.exe');
  const marker = path.join(directory, 'applying');
  await fs.mkdir(resources, { recursive: true });
  await fs.mkdir(directory);
  await fs.writeFile(deployed, 'previous executable');
  await fs.writeFile(path.join(resources, 'update-files.txt'), 'resources\nLocalMeetingNotes.exe\n');
  await fs.copyFile(path.join(__dirname, '../installer/apply-update.ps1'), path.join(resources, 'apply-update.ps1'));
  await fs.writeFile(marker, 'queued');
  const file = path.join(process.env.SystemRoot, 'System32/whoami.exe');
  const bytes = await fs.readFile(file);
  const asset = { size: bytes.length, digest: 'sha256:' + createHash('sha256').update(bytes).digest('hex') };
  const helper = require.resolve('../electron/updater.cjs');
  const args = [{ file, asset }, { backendPid: 2147000000, installDir, directory, resources }];
  const bootstrap = `require(${JSON.stringify(helper)}).launchWindowsUpdate(...${JSON.stringify(args)})` +
    '.catch(error => { console.error(error.message); process.exitCode = 1; });';
  await promisify(execFile)(process.execPath, ['-e', bootstrap], { timeout: 20000, windowsHide: true });
  const deadline = Date.now() + 20000;
  while (Date.now() < deadline) {
    if (!(await fs.stat(marker).catch(() => null))) break;
    await delay(100);
  }
  await assert.rejects(fs.stat(marker), { code: 'ENOENT' });
  assert.match(await fs.readFile(path.join(directory, 'update-error.txt'), 'utf8'), /Installer failed with exit code/);
  assert.equal(await fs.readFile(deployed, 'utf8'), 'previous executable');
  assert.equal(await fs.readFile(path.join(resources, 'update-files.txt'), 'utf8'), 'resources\nLocalMeetingNotes.exe\n');
});
