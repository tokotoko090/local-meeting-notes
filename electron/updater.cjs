const fs = require('node:fs/promises');
const { createReadStream } = require('node:fs');
const path = require('node:path');
const { createHash } = require('node:crypto');
const { Readable, Transform } = require('node:stream');
const { pipeline } = require('node:stream/promises');
const { execFile, spawn } = require('node:child_process');
const { setTimeout: delay } = require('node:timers/promises');
const { promisify } = require('node:util');
const { macZipName, manifestName, manifestLimit, parseMacUpdateKey, verifyMacUpdate } = require('./mac-update.cjs');

const repository = 'tokotoko090/local-meeting-notes';
const repoURL = `https://github.com/${repository}`;
const apiURL = `https://api.github.com/repos/${repository}/releases`;
const maxAssetSize = 1024 ** 3;

function selectRelease(releases, platform, current) {
  const mac = platform === 'darwin';
  const pattern = /^v(\d+\.\d+\.\d+)$/;
  const compare = (a, b) => {
    const right = b.split('.').map(Number);
    return a.split('.').map(Number).reduce((result, part, i) => result || part - right[i], 0);
  };
  const matching = [];
  for (const release of releases) {
    const version = pattern.exec(release.tag_name)?.[1];
    if (!version || release.draft !== false || release.prerelease !== false || compare(version, current) <= 0) continue;
    const name = mac ? macZipName(version) : `LocalMeetingNotesSetup-${version}.exe`;
    const asset = release.assets?.find(item => item.name === name);
    const manifest = mac ? release.assets?.find(item => item.name === manifestName) : undefined;
    if (!asset || (mac && !manifest)) continue;
    const base = `${repoURL}/releases/download/${release.tag_name}/`;
    const url = base + name;
    matching.push({
      version, name, url, size: asset.size, digest: asset.digest,
      valid: asset.state === 'uploaded' && asset.browser_download_url === url &&
        Number.isSafeInteger(asset.size) && asset.size > 0 && asset.size <= maxAssetSize &&
        /^sha256:[0-9a-f]{64}$/.test(asset.digest) &&
        (!mac || manifest.state === 'uploaded' && manifest.browser_download_url === base + manifestName &&
          Number.isSafeInteger(manifest.size) && manifest.size > 0 && manifest.size <= manifestLimit),
      ...(mac ? { manifestURL: base + manifestName, manifestSize: manifest.size } : {}),
      releaseURL: `${repoURL}/releases/tag/${release.tag_name}`,
    });
  }
  return matching.sort((a, b) => compare(b.version, a.version))[0];
}

async function verifyAsset(file, asset) {
  if ((await fs.stat(file)).size !== asset.size) throw new Error('Release asset size mismatch');
  const hash = createHash('sha256');
  for await (const bytes of createReadStream(file)) hash.update(bytes);
  if (`sha256:${hash.digest('hex')}` !== asset.digest) throw new Error('Release asset SHA-256 mismatch');
}

async function requestAsset(url, request, signal) {
  let target = new URL(url);
  for (let count = 0; count < 5; count++) {
    if (!['github.com', 'release-assets.githubusercontent.com', 'objects.githubusercontent.com'].includes(target.hostname) ||
        target.protocol !== 'https:' || target.port || target.username || target.password) throw new Error('Unexpected release asset host');
    const response = await request(target.href, { redirect: 'manual', signal });
    if (response.status >= 300 && response.status < 400) {
      const location = response.headers.get('location');
      await response.body?.cancel();
      if (!location) break;
      target = new URL(location, target);
    } else {
      if (!response.ok || !response.body) throw new Error(`GitHub HTTP ${response.status}`);
      return response.body;
    }
  }
  throw new Error('Could not resolve the release download URL');
}

function updater({ version, directory, platform = process.platform, macUpdatePublicKey, request = fetch, log = () => {} }) {
  const macKey = platform === 'darwin' && macUpdatePublicKey ? parseMacUpdateKey(macUpdatePublicKey) : undefined;
  let enabled = true;
  let state = { stage: 'idle', version, enabled };
  let candidate, ready, active, controller;
  const preferences = path.join(directory, 'preferences.json');
  const snapshot = () => ({ ...state, enabled });
  const show = (stage, details = {}) => { state = { stage, version, ...details }; };

  async function load() {
    try { enabled = JSON.parse(await fs.readFile(preferences, 'utf8')).enabled !== false; }
    catch (error) { if (error.code !== 'ENOENT') log(error.message); }
  }

  async function setEnabled(value) {
    if (typeof value !== 'boolean') throw new Error('Invalid update preference');
    await fs.mkdir(directory, { recursive: true });
    await fs.writeFile(preferences + '.tmp', JSON.stringify({ enabled: value }), { mode: 0o600 });
    await fs.rename(preferences + '.tmp', preferences);
    enabled = value;
    if (!value) controller?.abort();
    return snapshot();
  }

  async function find(signal) {
    let url = apiURL + '?per_page=100';
    let newest;
    while (url) {
      const response = await request(url, {
        headers: { Accept: 'application/vnd.github+json', 'User-Agent': `LocalMeetingNotes/${version}` },
        redirect: 'error', signal,
      });
      if (!response.ok) throw new Error(`GitHub HTTP ${response.status}`);
      const releases = await response.json();
      const next = /<([^>]+)>; rel="next"/.exec(response.headers.get('link') || '')?.[1];
      const match = selectRelease(releases, platform, newest?.version || version);
      if (match) newest = match;
      url = next?.startsWith(apiURL + '?') ? next : null;
    }
    if (newest?.manifestURL) {
      if (!newest.valid) throw new Error('GitHub release asset lacks valid integrity metadata');
      const stream = await requestAsset(newest.manifestURL, request, signal);
      const chunks = [];
      let received = 0;
      for await (const chunk of Readable.fromWeb(stream)) {
        received += chunk.length;
        if (received > newest.manifestSize) throw new Error('Mac update manifest is larger than advertised');
        chunks.push(chunk);
      }
      if (received !== newest.manifestSize) throw new Error('Mac update manifest size mismatch');
      newest.manifest = Buffer.concat(chunks).toString('utf8');
      verifyMacUpdate(newest.manifest, newest, macKey);
    }
    return newest;
  }

  async function download(signal) {
    if (!candidate.valid) throw new Error('GitHub release asset lacks valid integrity metadata');
    await fs.mkdir(directory, { recursive: true });
    const file = path.join(directory, candidate.name);
    try { await verifyAsset(file, candidate); }
    catch {
      const partial = file + '.part';
      await fs.rm(partial, { force: true });
      let received = 0;
      try {
        const stream = await requestAsset(candidate.url, request, signal);
        const measure = new Transform({
          transform(chunk, encoding, callback) {
            received += chunk.length;
            if (received > candidate.size) return callback(new Error('Release asset is larger than advertised'));
            show('downloading', { latest: candidate.version, releaseURL: candidate.releaseURL, progress: Math.floor(received * 100 / candidate.size) });
            callback(null, chunk);
          }
        });
        await pipeline(Readable.fromWeb(stream), measure, (await fs.open(partial, 'wx', 0o600)).createWriteStream(), { signal });
        await verifyAsset(partial, candidate);
        await fs.rename(partial, file);
      } finally { await fs.rm(partial, { force: true }); }
    }
    if (signal.aborted) throw signal.reason;
    ready = { file, asset: candidate };
    show('ready', { latest: candidate.version, releaseURL: candidate.releaseURL });
  }

  function run(action, automatic = false) {
    if (active || (automatic && !enabled)) return active || Promise.resolve(snapshot());
    controller = new AbortController();
    const signal = AbortSignal.any([controller.signal, AbortSignal.timeout(10 * 60 * 1000)]);
    active = (async () => {
      try {
        if (action === 'check' || !candidate) {
          show('checking');
          ready = undefined;
          candidate = await find(AbortSignal.any([signal, AbortSignal.timeout(15000)]));
        }
        if (!candidate) show('current');
        else if (automatic || action === 'download') {
          show('downloading', { latest: candidate.version, releaseURL: candidate.releaseURL, progress: 0 });
          await download(signal);
        } else show('available', { latest: candidate.version, releaseURL: candidate.releaseURL });
      } catch (error) {
        log(error.message);
        show(controller.signal.aborted ? 'idle' : 'error', { latest: candidate?.version, releaseURL: candidate?.releaseURL });
      } finally {
        active = undefined;
        controller = undefined;
      }
      return snapshot();
    })();
    return active;
  }

  async function verifyPrepared(update) {
    if (platform === 'darwin') verifyMacUpdate(update.asset.manifest, update.asset, macKey);
    await verifyAsset(update.file, update.asset);
  }

  return { snapshot, setEnabled, load, run, prepared: () => ready, verifyPrepared };
}

function detach(executable, args, directory) {
  return new Promise((resolve, reject) => {
    const worker = spawn(executable, args, { cwd: directory, detached: true, stdio: 'ignore' });
    worker.once('error', reject);
    worker.once('spawn', () => { worker.unref(); resolve(); });
  });
}

async function launchWindowsUpdate(update, { backendPid, installDir, directory, resources }) {
  const powershell = path.join(process.env.SystemRoot || 'C:\\Windows', 'System32/WindowsPowerShell/v1.0/powershell.exe');
  const helper = path.join(directory, 'apply-update.ps1');
  const quote = value => "'" + String(value).replaceAll("'", "''") + "'";
  const encode = command => Buffer.from(command, 'utf16le').toString('base64');
  // Copy the worker away from the installation it will replace.
  await fs.copyFile(path.join(resources, 'apply-update.ps1'), helper);
  const options = ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-EncodedCommand'];
  const run = `& ${quote(helper)} ${quote(update.file)} ${quote(update.asset.digest.slice(7))} ${update.asset.size} ${quote(installDir)} ${process.pid} ${backendPid}`;
  // Windows PowerShell can exit without running its command when launched
  // with DETACHED_PROCESS. Bootstrap it normally and let Start-Process detach.
  const bootstrap = `Start-Process -FilePath ${quote(powershell)} -ArgumentList ${quote([...options, encode(run)].join(' '))} ` +
    `-WorkingDirectory ${quote(directory)} -WindowStyle Hidden -ErrorAction Stop ` +
    `-RedirectStandardError ${quote(path.join(directory, 'update-worker.log'))}`;
  await promisify(execFile)(powershell, [...options, encode(bootstrap)], { cwd: directory, windowsHide: true, timeout: 8000 });
  const deadline = Date.now() + 10000;
  const marker = path.join(directory, 'applying');
  while (Date.now() < deadline) {
    if (/^\d+$/.test((await fs.readFile(marker, 'utf8')).trim())) return;
    await delay(100);
  }
  throw new Error('The update worker did not acknowledge startup. See update-worker.log.');
}

async function launchMacUpdate(update, { backendPid, bundle, directory, resources, notarized }) {
  const working = await fs.mkdtemp(path.join(directory, 'mac-worker-'));
  const helper = path.join(working, 'MeetingUpdate');
  try {
    await fs.copyFile(path.join(resources, 'vendor', 'MeetingUpdate'), helper);
    await fs.chmod(helper, 0o700);
    await detach(helper, [update.file, update.asset.digest.slice(7), String(update.asset.size),
      update.asset.version, bundle, String(process.pid), String(backendPid), notarized ? 'notarized' : 'adhoc'], directory);
  } catch (error) {
    await fs.rm(working, { recursive: true, force: true });
    throw error;
  }
}

module.exports = { updater, selectRelease, verifyAsset, launchWindowsUpdate, launchMacUpdate };
