// Run on an Apple Silicon Mac. No installed app, real profile or release key is used.
const assert = require('node:assert/strict');
const { execFile } = require('node:child_process');
const { createHash, generateKeyPairSync } = require('node:crypto');
const { createReadStream } = require('node:fs');
const fs = require('node:fs/promises');
const os = require('node:os');
const path = require('node:path');
const exec = require('node:util').promisify(execFile);
const { macZipName, signMacUpdate } = require('../electron/mac-update.cjs');
const { version } = require('../package.json');

async function sha(file) {
  const hash = createHash('sha256');
  for await (const chunk of createReadStream(file)) hash.update(chunk);
  return hash.digest('hex');
}

async function verify(root) {
  const name = 'Local Meeting Notes';
  const install = path.join(root, '日本語 Applications');
  const bundle = path.join(install, name + '.app');
  const mount = path.join(root, 'mount');
  const updates = path.join(root, 'updates');
  const plist = path.join(bundle, 'Contents/Info.plist');
  const executable = path.join(bundle, 'Contents/MacOS', name);
  const helper = path.join(bundle, 'Contents/Resources/vendor/MeetingUpdate');
  const zip = path.resolve('release', macZipName(version));
  const dmg = zip.replace(/\.zip$/, '.dmg');
  await Promise.all([install, mount, updates].map(dir => fs.mkdir(dir)));
  await exec('/usr/bin/hdiutil', ['verify', dmg]);
  await exec('/usr/bin/hdiutil', ['attach', '-readonly', '-nobrowse', '-mountpoint', mount, dmg]);
  try {
    await exec('/usr/bin/ditto', [path.join(mount, name + '.app'), bundle]);
  } finally {
    await exec('/usr/bin/hdiutil', ['detach', mount]);
  }
  const check = () => exec('/usr/bin/codesign', ['--verify', '--strict', '--deep', bundle]);
  await check();
  const resources = path.join(bundle, 'Contents/Resources');
  const notices = await fs.readFile(path.join(resources, 'notices/dependencies.txt'), 'utf8');
  for (const dependency of ['tauri', 'block2', 'objc2', 'react']) {
    assert.ok(notices.includes(dependency + ' '), 'Missing notice for ' + dependency);
  }
  assert.equal(await sha(path.join(resources, 'resources/mac/LICENSE-whisper.cpp.txt')),
    await sha('src-tauri/resources/mac/LICENSE-whisper.cpp.txt'));
  // Keep simulated legacy data next to the update directory, outside the app.
  const settings = path.join(root, 'settings.json');
  const recording = path.join(root, 'output', 'テスト', 'mic.wav');
  await fs.mkdir(path.dirname(recording), { recursive: true });
  await fs.copyFile(path.join(resources, 'resources/test.wav'), recording);
  await fs.writeFile(settings, JSON.stringify({ model: 'base', transcribe_device: 'mlx' }));
  const before = await Promise.all([sha(settings), sha(recording)]);
  const original = await sha(executable);
  const infoHash = await sha(plist);
  const publicKey = process.env.LMN_MAC_UPDATE_PUBLIC_KEY;
  if (publicKey) assert.ok((await fs.readFile(executable)).includes(publicKey), 'Missing compiled update key');
  const { privateKey, publicKey: testKey } = generateKeyPairSync('ed25519');
  const key = testKey.export({ format: 'der', type: 'spki' }).toString('base64');
  const asset = { version, name: path.basename(zip), size: (await fs.stat(zip)).size, digest: 'sha256:' + await sha(zip) };
  const manifest = signMacUpdate(asset, privateKey);
  const metadata = [manifest, key, version, String(asset.size), asset.digest];
  await exec(helper, ['--verify', ...metadata]);
  const invalid = JSON.parse(manifest);
  invalid.signature = Buffer.alloc(64).toString('base64');
  await assert.rejects(exec(helper, ['--verify', JSON.stringify(invalid), ...metadata.slice(1)]));
  await assert.rejects(exec(helper, ['--verify', manifest, key, '0.0.1', ...metadata.slice(3)]));
  console.log('PASS signed update manifest, mismatched version and invalid signature');

  // Exercise the real replacement logic with only the allowed installation path changed.
  const testHelper = path.join(root, 'MeetingUpdate');
  await exec('/usr/bin/xcrun', ['swiftc', '-swift-version', '5', '-D', 'LMN_UPDATE_TEST',
    '-target', 'arm64-apple-macos15.0', '-module-cache-path', path.resolve('build/mac-module-cache'),
    'native/macos/MeetingUpdate.swift', '-o', testHelper]);
  const archive = path.join(updates, asset.name);
  async function apply(source) {
    const workerDir = await fs.mkdtemp(path.join(updates, 'mac-worker-'));
    const worker = path.join(workerDir, 'MeetingUpdate');
    await fs.copyFile(source, worker);
    await fs.chmod(worker, 0o700);
    return exec(worker, ['--apply', ...metadata, archive, bundle, '2000000000', 'adhoc'],
      { env: { ...process.env, LMN_TEST_INSTALL_DIR: install }, timeout: 90000 });
  }

  await fs.copyFile(zip, archive);
  await assert.rejects(apply(testHelper), /already up to date/);
  assert.equal(await sha(plist), infoHash);
  await exec('/usr/libexec/PlistBuddy', ['-c', 'Set :CFBundleShortVersionString 0.0.1', plist]);
  await exec('/usr/bin/codesign', ['--force', '--sign', '-', bundle]);
  const previous = await sha(plist);
  assert.notEqual(previous, infoHash);
  // Production must ignore the test override and refuse to touch an unsupported directory.
  await assert.rejects(apply(helper), /outside a supported installation directory/);
  assert.equal(await sha(plist), previous);
  const handle = await fs.open(archive, 'r+');
  try {
    await handle.write(Buffer.from([0]), 0, 1, 0);
  } finally {
    await handle.close();
  }
  await assert.rejects(apply(testHelper), /SHA-256/);
  assert.equal(await sha(plist), previous);
  await fs.copyFile(zip, archive);
  await apply(testHelper);
  await check();
  assert.equal(await sha(plist), infoHash);
  assert.equal(await sha(executable), original);
  assert.deepEqual(await Promise.all([sha(settings), sha(recording)]), before);
  for (const file of [archive, path.join(updates, 'applying'), path.join(updates, 'update-error.txt')]) {
    await assert.rejects(fs.stat(file), { code: 'ENOENT' });
  }
  console.log('PASS DMG, production path guard, altered ZIP rejection and signed replacement');
}

async function main() {
  assert.equal(process.platform, 'darwin');
  assert.equal(process.arch, 'arm64');
  const root = await fs.mkdtemp(path.join(os.tmpdir(), 'lmn-mac-update-'));
  try {
    await verify(root);
  } finally {
    await fs.rm(root, { recursive: true, force: true });
  }
}
main().catch(error => { console.error(error); process.exitCode = 1; });
