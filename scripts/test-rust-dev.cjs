// Windows only. Uses the engine smoke profile model or downloads it with --download.
// Explicit --record uses real mic and loopback for ~3 s. Artifacts stay in ignored .validation.
// --setup runs setup, transcription and restart without audio hardware. Add --stable for Stable.
'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const net = require('node:net');
const { spawn } = require('node:child_process');
const { once } = require('node:events');
const { setTimeout: sleep } = require('node:timers/promises');

const root = path.resolve(__dirname, '..');
const stable = process.argv.includes('--stable');
const record = process.argv.includes('--record');
const exe = process.env.LMN_TEST_EXE ? path.resolve(process.env.LMN_TEST_EXE)
  : stable ? path.join(root, 'src-tauri', 'target', 'stable', 'LocalMeetingNotes.exe')
  : path.join(root, 'rust-dev', 'LocalMeetingNotesDev.exe');
const validation = path.join(root, '.validation');
const model = path.join(validation, 'engine-smoke', 'profile', 'rust-models', 'ggml-base.bin');
const fixture = path.join(root, 'src-tauri', 'resources', 'test.wav');
const json = file => JSON.parse(fs.readFileSync(file, 'utf8'));

async function waitFor(message, test, timeout = 15000) {
  const until = Date.now() + timeout;
  do {
    const value = await test();
    if (value) return value;
    await sleep(110);
  } while (Date.now() < until);
  throw Error('Timed out waiting for ' + message);
}

async function localPort() {
  const server = net.createServer();
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const { port } = server.address();
  await new Promise(resolve => server.close(resolve));
  return port;
}

// Limit DevTools to the WebView2 instance started for this test.
async function connect(port, child) {
  let probes = 0;
  console.log('child',child.pid, exe, fs.existsSync(exe), port);
  child.on('error', console.error);
  child.on('exit', (code,signal)=>console.log('exited',code,signal));
  const target = await waitFor('Tauri webview', async () => {
    if (child.exitCode !== null) throw Error('Test app exited. Close the running instance of this edition first.');
    const pages = await fetch('http://127.0.0.1:' + port + '/json/list', {
      signal: AbortSignal.timeout(1000), redirect: 'error',
    }).then(res => res.json()).catch(e => {if(probes%60===0)console.log('fetch failed',e.message,e.cause?.code);return [];});
    if (++probes % 60 === 0) {
      console.log('Waiting', pages.map(p => [p.type, p.url.slice(0, 80)]));
      if(probes===60)console.log(require('node:child_process').execFileSync(process.env.SystemRoot+'\\System32\\WindowsPowerShell\\v1.0\\powershell.exe', ['-NoProfile','-Command',[
        'Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes',
        '$app=Get-Process -Id '+child.pid,
        '$el=[Windows.Automation.AutomationElement]::FromHandle($app.MainWindowHandle)',
        '$el.Current.ClassName',
        '$el.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition) | Select-Object -First 15 | ForEach-Object { $_.Current.Name }',
        'Get-CimInstance Win32_Process | Where-Object { $_.ParentProcessId -eq '+child.pid+' -or $_.Name -match "webview" } | Select-Object Name,ProcessId,ParentProcessId,CommandLine | Format-List',
        'netstat -ano | Select-String ":'+port+' "',
        'exit 0'].join(';')], {encoding:'utf8'}));
      console.log(require('node:child_process').execFileSync(process.env.SystemRoot+'\\System32\\WindowsPowerShell\\v1.0\\powershell.exe', ['-NoProfile','-Command','Get-Process -Id '+child.pid+' | Format-List Name,Id,Path,Responding,MainWindowTitle,SessionId; Get-Process msedgewebview2,WerFault -ErrorAction SilentlyContinue | Select-Object Name,Id; Get-CimInstance Win32_Process -Filter "ProcessId='+child.pid+'" | Select-Object Name,ExecutablePath; exit 0'], {encoding:'utf8'}));
    }
    return pages.find(p => p.type === 'page' && /^https?:\/\/tauri\.localhost\//.test(p.url));
  }, 35000);
  const url = new URL(target.webSocketDebuggerUrl);
  assert.equal(url.protocol, 'ws:');
  assert.equal(Number(url.port), port);
  assert.ok(['127.0.0.1', 'localhost'].includes(url.hostname));
  url.hostname = '127.0.0.1';
  const socket = new WebSocket(url);
  const pending = new Map();
  let next = 0;
  await new Promise((resolve, reject) => {
    socket.onopen = resolve;
    socket.onerror = () => reject(Error('Could not reach WebView2 debugger'));
  });
  socket.onmessage = event => {
    const { id, result, error } = JSON.parse(event.data);
    const complete = pending.get(id);
    if (complete) complete(result, error);
  };
  socket.onclose = () => {
    for (const complete of pending.values()) complete(null, {message:'WebView closed'});
  };
  function call(method, params) {
    return new Promise((resolve, reject) => {
      const id = ++next;
      const timer = setTimeout(() => {
        pending.delete(id);
        reject(Error('No reply from ' + method));
      }, 10000);
      pending.set(id, (result, error) => {
        clearTimeout(timer);
        pending.delete(id);
        if (error) reject(Error(error.message));
        else resolve(result);
      });
      socket.send(JSON.stringify({ id, method, params }));
    });
  }
  async function evaluate(fn, ...args) {
    const expression = '(' + fn + ')(...' + JSON.stringify(args) + ')';
    const { result, exceptionDetails } = await call('Runtime.evaluate', { expression, returnByValue: true });
    if (exceptionDetails) throw Error(exceptionDetails.exception?.description || exceptionDetails.text);
    return result.value;
  }
  return { evaluate, call, close: () => socket.close() };
}

const rate = 48000;
const suffix = index => index ? '_' + String(index + 1).padStart(3, '0') : '';
const sources = ['mic', 'system'];
const wavName = (source, index) => source + suffix(index) + '.wav';

function checkTrack(file, channels) {
  const data = fs.readFileSync(file);
  assert.equal(data.toString('ascii', 0, 4), 'RIFF');
  assert.equal(data.toString('ascii', 8, 12), 'WAVE');
  assert.equal(data.readUInt32LE(4), data.length - 8);
  assert.equal(data.readUInt16LE(20), 1, 'PCM');
  assert.equal(data.readUInt16LE(22), channels);
  assert.equal(data.readUInt32LE(24), rate);
  assert.equal(data.readUInt16LE(34), 16);
  const offset = data.indexOf('data', 12);
  assert.ok(offset > 0);
  const size = data.readUInt32LE(offset + 4);
  assert.equal(size, data.length - offset - 8);
  assert.equal(size % (channels * 2), 0);
  return size / (channels * 2);
}

function checkRecording(output) {
  const names = fs.readdirSync(output);
  assert.equal(names.length, 1);
  const dir = path.join(output, names[0]);
  const meta = json(path.join(dir, 'metadata.json'));
  assert.ok(meta.recording_stopped_at && meta.duration_seconds >= 2.8);
  assert.ok(!fs.existsSync(path.join(dir, 'transcript.md')));
  assert.ok(meta.audio_parts.length >= 3, 'Expected at least two live rotations');
  const expected = [];
  let total = 0;
  for (const [index, part] of meta.audio_parts.entries()) {
    assert.equal(part.start_frame, total);
    for (const source of sources) {
      assert.equal(part[source], wavName(source, index));
      expected.push(part[source]);
    }
    const frames = checkTrack(path.join(dir, part.mic), 1);
    assert.equal(checkTrack(path.join(dir, part.system), 2), frames);
    assert.ok(frames > 0 && frames <= rate);
    if (index + 1 < meta.audio_parts.length) assert.equal(frames, rate);
    total += frames;
  }
  assert.deepEqual(fs.readdirSync(dir).filter(n => n.endsWith('.wav')).sort(), expected.sort());
  assert.equal(meta.audio_end_frame, total);
  assert.ok(Math.abs(total / rate - meta.duration_seconds) < 0.6);
  console.log('PASS synchronized mono/stereo PCM16 WAV parts', meta.audio_parts.length, total / rate);
}

// Six 2 s parts, with the speech fixture repeated so there is recognizable
// speech both across file boundaries and after the intentional gap.
function makeSplitFixture(folder) {
  fs.mkdirSync(folder);
  const original = fs.readFileSync(fixture);
  assert.equal(original.readUInt32LE(24), 16000);
  assert.equal(original.readUInt16LE(22), 1);
  assert.equal(original.readUInt16LE(34), 16);
  const offset = original.indexOf('data', 12);
  assert.ok(offset > 0);
  const pcm = original.subarray(offset + 8, offset + 8 + original.readUInt32LE(offset + 4));
  const parts = [];
  const frames = 2 * rate;
  for (let i = 0; i < 6; i++) {
    const part = {start_frame: i * frames, mic: wavName('mic', i), system: wavName('system', i)};
    parts.push(part);
    for (const source of sources) {
      const channels = source === 'mic' ? 1 : 2;
      const bytesPerFrame = channels * 2;
      const wav = Buffer.alloc(44 + frames * bytesPerFrame);
      wav.write('RIFF', 0);
      wav.writeUInt32LE(wav.length - 8, 4);
      wav.write('WAVEfmt ', 8);
      wav.writeUInt32LE(16, 16);
      wav.writeUInt16LE(1, 20);
      wav.writeUInt16LE(channels, 22);
      wav.writeUInt32LE(rate, 24);
      wav.writeUInt32LE(rate * bytesPerFrame, 28);
      wav.writeUInt16LE(bytesPerFrame, 32);
      wav.writeUInt16LE(16, 34);
      wav.write('data', 36);
      wav.writeUInt32LE(wav.length - 44, 40);
      for (let j = 0; j < frames; j++) {
        const k = 2 * Math.floor(((i % 3) * frames + j) / 3);
        if (k >= pcm.length) break;
        for (let ch = 0; ch < channels; ch++) {
          wav.writeInt16LE(pcm.readInt16LE(k), 44 + j * bytesPerFrame + ch * 2);
        }
      }
      fs.writeFileSync(path.join(folder, part[source]), wav);
    }
  }
  fs.writeFileSync(path.join(folder, 'metadata.json'), JSON.stringify({
    audio_parts: parts, audio_end_frame: frames * parts.length, duration_seconds: 12,
  }));
}

function controls(web, run) {
  const { evaluate, call } = web;
  const wait = (stage, test, timeout) => waitFor(stage, async () => {
    const error = await evaluate(() => document.querySelector('[role=alert]')?.innerText);
    if (error) throw Error(stage + ': ' + error);
    return test();
  }, timeout);
  const button = (text, click = true) => wait('button ' + text, () => evaluate((label, click) => {
    const scope = document.querySelector('dialog[open]') || document;
    const b = Array.from(scope.querySelectorAll('button')).find(node =>
      node.innerText.trim() === label && !node.disabled && node.getClientRects().length);
    if (b && click) b.click();
    return !!b;
  }, text, click));
  const field = (selector, value) => evaluate((selector, value) => {
    const el = document.querySelector(selector);
    if (!el || el.disabled) throw Error('Field unavailable: ' + selector);
    Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), 'value').set.call(el, value);
    el.dispatchEvent(new Event(el.tagName === 'SELECT' ? 'change' : 'input', { bubbles: true }));
  }, selector, value);
  const screenshot = async name => {
    const { data } = await call('Page.captureScreenshot', { format: 'png' });
    fs.writeFileSync(path.join(run, name + '.png'), Buffer.from(data, 'base64'));
  };
  const open = async folder => {
    await button('保存済み音声');
    await wait('saved audio folder input', () => evaluate(() => !!document.querySelector('#path:enabled')));
    await field('#path', folder);
    await button('録音を開く');
  };
  const promptText = () => evaluate(() => document.querySelector('textarea[aria-label="この録音のプロンプト"]')?.value);
  return { wait, button, field, screenshot, open, promptText };
}

async function exercise(web, run, profile, sample, split) {
  const { evaluate } = web;
  const { wait, button, field, screenshot, open, promptText } = controls(web, run);
  const output = path.join(profile, 'output');
  await button('セットアップを開始', false);
  const displayed = await evaluate(() => document.querySelector('#path').value);
  assert.equal(path.relative(output, displayed.replace(/^\\\\\?\\/, '')), '', 'Test profile was not selected');
  assert.equal(await evaluate(() => !!document.querySelector('.capture')), false);
  await field('.pair label:first-child select', 'base');
  await field('.pair label:nth-child(2) select', 'auto');
  await screenshot('setup');
  await button('セットアップを開始');
  await wait('successful setup', () => evaluate(() => !!document.querySelector('.recorder')), 600000);
  const settings = json(path.join(profile, 'settings.json'));
  assert.equal(settings.model, 'base');
  assert.equal(settings.transcribe_device, 'auto');
  const marker = json(path.join(profile, 'rust-setup-v1.json'));
  assert.ok(['cpu', 'cuda'].includes(marker.actual));
  console.log('PASS initial setup, effective device', marker.actual);
  await wait('both audio meters', () => evaluate(() => document.querySelectorAll('.meter').length === 2));
  await screenshot('ready');
  assert.equal(fs.readdirSync(output).length, 0, 'Preview wrote a recording');
  if (record) await exerciseRecording(web, run, output);
  await open(sample);
  await button('文字起こしを開始');
  const prompt = await wait('transcription and prompt', promptText, 120000);
  const promptPath = path.join(sample, 'chatgpt_prompt.md');
  const transcript = fs.readFileSync(path.join(sample, 'transcript.md'), 'utf8');
  assert.match(transcript, /\[\d+:\d+\] \[mic\].*(?:[ぁ-んァ-ヶ一-龯]|[a-z]{3})/iu);
  assert.equal(prompt, fs.readFileSync(promptPath, 'utf8'));
  assert.ok(prompt.includes(transcript));
  assert.ok(json(path.join(sample, 'mic_transcript.json')).segments.length > 0);
  assert.equal(json(path.join(sample, 'mic_transcript.json')).runtime_device, marker.actual);
  assert.deepEqual(fs.readFileSync(path.join(sample, 'mic.wav')), fs.readFileSync(fixture));
  await screenshot('transcript');
  const edited = prompt + '\n動作確認 🎙️';
  await field('textarea[aria-label="この録音のプロンプト"]', edited);
  await button('保存');
  await wait('edited prompt', () => fs.readFileSync(promptPath, 'utf8') === edited);
  await button('文字起こし');
  await wait('transcript tab', () => evaluate(() =>
    document.querySelector('textarea[aria-label="文字起こし"]')?.value).then(v => v === transcript));
  console.log('PASS saved audio under a Japanese path, transcript and prompt editing');
  await button('次の録音へ');
  await exerciseSplit(web, run, split);
}

async function exerciseRecording(web, run, output) {
  const { evaluate } = web;
  const { button, screenshot } = controls(web, run);
  await evaluate(() => {
    const toggle = document.querySelector('input[role=switch]');
    if (toggle.checked) toggle.click();
  });
  assert.equal(await evaluate(() => document.querySelector('input[role=switch]').checked), false);
  await button('録音を開始');
  await button('録音を停止', false);
  const start = Date.now();
  await sleep(1200);
  await screenshot('recording');
  await sleep(Math.max(0, 3000 - (Date.now() - start)));
  await button('録音を停止');
  await button('次の録音へ');
  checkRecording(output);
}

async function exerciseSplit(web, run, split) {
  const { wait, button, field, open, promptText } = controls(web, run);
  await open(split);
  await button('文字起こしを開始');
  const joined = await wait('split recording transcript', promptText, 120000);
  const manifest = json(path.join(split, 'metadata.json'));
  for (const source of sources) {
    const track = json(path.join(split, source + '_transcript.json'));
    assert.deepEqual(track.source_files, manifest.audio_parts.map(part => part[source]));
    assert.deepEqual(track.start_frames_48000, manifest.audio_parts.map(part => part.start_frame));
    assert.deepEqual(track.warnings, []);
    assert.ok(track.segments.some(s => s.end > 6), 'Speech past the third part was not detected');
    assert.match(track.segments.map(s => s.text).join(''), /[ぁ-んァ-ヶ一-龯]|[a-z]{3}/iu);
    assert.ok(joined.includes(wavName(source, 5)));
  }
  await field('textarea[aria-label="この録音のプロンプト"]', joined + '\n分割録音の確認 🎙️');
  await button('保存');
  await wait('split prompt saved', () => fs.readFileSync(path.join(split, 'chatgpt_prompt.md'), 'utf8').includes('分割録音の確認 🎙️'));
  await button('次の録音へ');
  await button('録音を開始', false);
  console.log('PASS contiguous split recording with all six mic and PC audio files per track');
}

async function exerciseMissing(web, run, split) {
  const { wait, button, screenshot, open, promptText } = controls(web, run);
  const files = ['mic_transcript.json', 'system_transcript.json', 'transcript.md', 'chatgpt_prompt.md'];
  const snapshot = dir => files.map(name => fs.readFileSync(path.join(dir, name), 'utf8'));
  const original = snapshot(split);
  const backups = () => fs.readdirSync(split).filter(name => name.startsWith('backup_'));
  const missing = 'mic_002.wav';
  const interval = '00:00:02〜00:00:04';
  await open(split);
  await wait('reopened split prompt', async () => await promptText() === original[3]);
  async function request() {
    await button('再度文字起こし');
    await wait('replace confirmation', () => web.evaluate(() => !!document.querySelector('dialog[open]')));
    await button('再度文字起こし');
    const warning = await wait('missing audio warning', () => web.evaluate(() =>
      document.querySelector('.missing-list')?.innerText));
    assert.ok(warning.includes(missing) && warning.includes(interval), warning);
    assert.deepEqual(snapshot(split), original);
  }
  await request();
  await screenshot('missing');
  await button('中止');
  await wait('cancel returned to original result', async () => await promptText() === original[3]);
  assert.deepEqual(snapshot(split), original);
  assert.deepEqual(backups(), []);
  await request();
  await button('残った音声で続行');
  await wait('partial prompt', async () => (await promptText())?.includes(interval), 120000);
  const [mic, system, transcript, prompt] = snapshot(split);
  for (const result of [transcript, prompt]) {
    assert.ok(result.includes(missing) && result.includes(interval));
  }
  const recovered = JSON.parse(mic);
  assert.deepEqual(recovered.start_frames_48000, [0, 4, 6, 8, 10].map(t => t * rate));
  assert.ok(recovered.segments.some(s => s.start >= 4), 'Missing original timestamps after the gap');
  assert.ok(!recovered.segments.some(s => s.start >= 2 && s.start < 4), 'Speech inserted into missing audio');
  assert.equal(JSON.parse(system).source_files.length, 6);
  assert.equal(backups().length, 1);
  assert.deepEqual(snapshot(path.join(split, backups()[0])), original);
  await button('次の録音へ', false);
  console.log('PASS split reopen, missing audio cancel/continue, timestamps, warnings and backups');
}

function cleanTestAudio(profile) {
  const output = path.join(profile, 'output');
  if (!fs.existsSync(output)) return;
  assert.equal(path.relative(fs.realpathSync(output), output), '');
  for (const entry of fs.readdirSync(output, {withFileTypes: true})) {
    if (!entry.isDirectory() || !/^\d{4}-\d\d-\d\d_\d\d-\d\d-\d\d_\d{6}$/.test(entry.name)) continue;
    for (const name of fs.readdirSync(path.join(output, entry.name))) {
      if (!/^(mic|system)(?:_\d{3,})?\.wav$/.test(name)) continue;
      const file = path.join(output, entry.name, name);
      if (!fs.existsSync(file)) continue;
      assert.equal(path.relative(fs.realpathSync(file), file), '');
      fs.unlinkSync(file);
    }
  }
}

async function main() {
  assert.equal(process.platform, 'win32');
  assert.notEqual(record, process.argv.includes('--setup'), 'Use either --setup or --record for three seconds of mic + loopback capture');
  const download = process.argv.includes('--download');
  if (!download) assert.equal(fs.statSync(model).size, 147951465);
  assert.ok(fs.readFileSync(exe).includes('.lmn-test'), 'Build with isolated profile support first');
  fs.mkdirSync(validation, { recursive: true });
  const run = fs.mkdtempSync(path.join(validation, 'rust-ui-'));
  const profile = path.join(run, 'profile');
  const sample = path.join(run, 'テスト 音声');
  const split = path.join(run, '分割 テスト');
  fs.mkdirSync(path.join(profile, 'rust-models'), { recursive: true });
  fs.writeFileSync(path.join(profile, '.lmn-test'), '');
  if (!download) fs.copyFileSync(model, path.join(profile, 'rust-models', 'ggml-base.bin'));
  fs.mkdirSync(sample);
  fs.copyFileSync(fixture, path.join(sample, 'mic.wav'));
  makeSplitFixture(split);
  console.log('Isolated validation folder:', run);
  await launch(run, profile, web => exercise(web, run, profile, sample, split));
  fs.renameSync(path.join(split, 'mic_002.wav'), path.join(run, 'removed-part.wav'));
  await launch(run, profile, async web => {
    await waitFor('ready after restart', () => web.evaluate(() => !!document.querySelector('.recorder')));
    assert.equal(await web.evaluate(() => document.querySelector('footer button')?.parentElement.title), path.join(profile,'output'));
    assert.ok(fs.readFileSync(path.join(sample, 'chatgpt_prompt.md'),'utf8').includes('動作確認 🎙️'));
    console.log('PASS restart skips setup, profile and prompt preserved');
    await exerciseMissing(web, run, split);
  });
}

async function launch(run, profile, exerciseApp) {
  const port = await localPort();
  const child = spawn(exe, ['--test-profile', profile], {
    cwd: path.dirname(exe), windowsHide: false, stdio: 'ignore',
    env: { ...process.env, LMN_TEST_SPLIT_FRAMES: String(rate), LMN_TEST_NO_PREVIEW: record ? '0' : '1',
      WEBVIEW2_USER_DATA_FOLDER: path.join(run, 'webview'),
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: '--remote-debugging-address=127.0.0.1 --remote-debugging-port=' + port },
  });
  const exit = once(child, 'exit');
  let web;
  try {
    web = await connect(port, child);
    const badge = await waitFor('edition badge', () => web.evaluate(() => {
      const node = document.querySelector('.brand small');
      return node && { edition: node.textContent, version: node.title };
    }));
    assert.equal(badge.edition, stable ? 'STABLE' : 'DEV');
    assert.equal(badge.version, 'バージョン ' + json(path.join(root, 'package.json')).version);
    console.log('PASS edition and version', badge);
    await exerciseApp(web);
    await web.evaluate(() => window.dispatchEvent(new Event('lmn-close'))).catch(() => {});
    await waitFor('normal application exit', async () => {
      if (child.exitCode !== null) return true;
      const dialog = await web.evaluate(() => document.querySelector('dialog[open]')?.innerText).catch(() => undefined);
      if (dialog) throw Error('Unexpected exit confirmation: ' + dialog);
      return false;
    });
    assert.equal((await exit)[0], 0);
    console.log('PASS normal exit');
  } finally {
    web?.close();
    // On failure stop only this test process, never an existing instance or any other app.
    if (child.exitCode === null && child.signalCode === null) {
      child.kill();
      await exit;
    }
    cleanTestAudio(profile);
  }
}

if (require.main === module) main().catch(err => { console.error(err); process.exitCode = 1; });
module.exports = { makeSplitFixture };
