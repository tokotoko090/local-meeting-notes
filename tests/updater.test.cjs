const { test } = require('node:test');
const assert = require('node:assert/strict');
const { createHash } = require('node:crypto');
const fs = require('node:fs/promises');
const os = require('node:os');
const path = require('node:path');
const { selectRelease, updater, verifyAsset } = require('../electron/updater.cjs');

const payload = Buffer.from('verified installer bytes');
const digest = 'sha256:' + createHash('sha256').update(payload).digest('hex');
function release(tag, options = {}) {
  const mac = tag.startsWith('macos-');
  const version = tag.split('v').at(-1);
  const name = mac ? `LocalMeetingNotes-macos-arm64-${version}.zip` : `LocalMeetingNotesSetup-${version}.exe`;
  return {
    tag_name: tag, draft: false, prerelease: false,
    assets: [{
      name, digest, state: 'uploaded', size: payload.length,
      browser_download_url: `https://github.com/tokotoko090/local-meeting-notes/releases/download/${tag}/${name}`
    }],
    ...options
  };
}

test('selects the newest official release for its own platform', () => {
  const releases = [
    release('v2.0.0', { draft: true }), release('macos-v3.0.0'), release('v1.2.0'),
    release('v2.1.0', { prerelease: true }), release('v1.10.0'), release('v9.1.0', { assets: [] }),
  ];
  assert.equal(selectRelease(releases, 'win32', '1.1.0').version, '1.10.0');
  assert.equal(selectRelease(releases, 'darwin', '1.0.0').version, '3.0.0');
  assert.equal(selectRelease(releases, 'win32', '1.10.0'), undefined);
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
