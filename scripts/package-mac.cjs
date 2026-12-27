// Wrap the Tauri binary with the exact bundle/executable names expected by existing Mac updates.
const fs = require('node:fs');
const path = require('node:path');
const { execFileSync } = require('node:child_process');
const { edition } = require('../electron/edition.cjs');
const { macZipName, parseMacUpdateKey } = require('../electron/mac-update.cjs');
const { version } = require('../package.json');

process.chdir(path.resolve(__dirname, '..'));
const { name, id, dev } = edition(process.argv.includes('--dev'));
const binary = process.argv[2];
const identity = !dev && process.env.LMN_MAC_SIGN_IDENTITY;
const notary = process.env.LMN_MAC_NOTARY_PROFILE;
const key = !dev && process.env.LMN_MAC_UPDATE_PUBLIC_KEY;
const entitlements = 'native/macos/entitlements.plist';
const icons = dev ? 'build/mac-icon-dev' : 'build/mac-icon';
const destination = path.resolve('release', name + '-darwin-arm64');
const run = (file, ...args) => execFileSync(file, args, { stdio: 'inherit' });
function sign(file, audio = false) {
  run('/usr/bin/codesign', '--force', '--sign', identity || '-',
    ...(identity ? ['--timestamp', '--options', 'runtime'] : []),
    ...(audio ? ['--entitlements', entitlements] : []), file);
  run('/usr/bin/codesign', '--verify', '--deep', '--strict', file);
}

function build(staging) {
  if (identity && !notary) throw new Error('LMN_MAC_NOTARY_PROFILE is required for Developer ID builds.');
  if (key) {
    parseMacUpdateKey(key);
    if (!fs.readFileSync(binary).includes(key)) throw new Error('Missing compiled Mac update public key');
  }
  const app = path.join(staging, name + '.app');
  const contents = path.join(app, 'Contents');
  const resources = path.join(contents, 'Resources');
  const vendor = path.join(resources, 'vendor');
  const executable = path.join(contents, 'MacOS', name);
  fs.mkdirSync(path.dirname(executable), { recursive: true });
  fs.mkdirSync(vendor, { recursive: true });
  fs.copyFileSync(binary, executable);
  fs.chmodSync(executable, 0o755);
  const info = {
    CFBundleIdentifier: id, CFBundleDisplayName: name, CFBundleName: name,
    CFBundleExecutable: name, CFBundlePackageType: 'APPL', CFBundleInfoDictionaryVersion: '6.0',
    CFBundleVersion: version, CFBundleShortVersionString: version, CFBundleDevelopmentRegion: 'ja',
    CFBundleIconFile: 'AppIcon.icns', CFBundleIconName: 'AppIcon',
    LSMinimumSystemVersion: '15.0', LSApplicationCategoryType: 'public.app-category.productivity',
    NSHighResolutionCapable: true, NSPrincipalClass: 'NSApplication',
    NSMicrophoneUsageDescription: '会議中の自分の発言を録音し、このMacで文字起こしします。',
    NSAudioCaptureUsageDescription: '会議相手の音声をMacの再生音から録音します。'
  };
  execFileSync('/usr/bin/plutil', ['-convert', 'xml1', '-o', path.join(contents, 'Info.plist'), '-'],
    { input: JSON.stringify(info) });
  for (const file of ['AppIcon.icns', 'Assets.car']) {
    fs.copyFileSync(path.join(icons, file), path.join(resources, file));
  }
  fs.copyFileSync('THIRD_PARTY_NOTICES.md', path.join(resources, 'THIRD_PARTY_NOTICES.md'));
  run(process.execPath, 'scripts/prepare-notices.cjs', path.join(resources, 'notices'), 'aarch64-apple-darwin');
  const engine = path.join(resources, 'resources', 'mac');
  fs.mkdirSync(engine, { recursive: true });
  fs.copyFileSync('src-tauri/resources/test.wav', path.join(resources, 'resources/test.wav'));
  for (const file of ['whisper-cli', 'LICENSE-whisper.cpp.txt']) {
    fs.copyFileSync(path.join('src-tauri/resources/mac', file), path.join(engine, file));
  }
  sign(path.join(engine, 'whisper-cli'));
  for (const helper of !dev ? ['MeetingAudio', 'MeetingUpdate'] : ['MeetingAudio']) {
    const file = path.join(vendor, helper);
    fs.copyFileSync(path.join('vendor', helper), file);
    fs.chmodSync(file, 0o755);
    sign(file, helper === 'MeetingAudio');
  }
  sign(app, true);
  run(process.execPath, 'scripts/verify-mac-audio.cjs', path.join(vendor, 'MeetingAudio'));
  execFileSync(path.join(engine, 'whisper-cli'), ['--help'], {
    env: { PATH: '/usr/bin:/bin:/usr/sbin:/sbin' }, timeout: 15000, stdio: 'pipe'
  });
  if (!dev) {
    const zip = path.resolve('release', macZipName(version));
    const dmg = zip.replace(/\.zip$/, '.dmg');
    const archive = () => {
      fs.rmSync(zip, { force: true });
      run('/usr/bin/ditto', '-c', '-k', '--keepParent', app, zip);
    };
    const notarize = (file, target) => {
      run('/usr/bin/xcrun', 'notarytool', 'submit', file, '--keychain-profile', notary, '--wait');
      run('/usr/bin/xcrun', 'stapler', 'staple', target);
    };
    archive();
    if (identity) {
      notarize(zip, app);
      archive();
    }
    run('/usr/bin/hdiutil', 'create', '-ov', '-format', 'UDZO', '-volname', name, '-srcfolder', staging, dmg);
    if (identity) {
      sign(dmg);
      notarize(dmg, dmg);
    }
  }
  fs.rmSync(destination, { recursive: true, force: true });
  fs.renameSync(staging, destination);
  console.log('Mac app:', path.join(destination, name + '.app'));
}

fs.mkdirSync('release', { recursive: true });
const staging = fs.mkdtempSync(path.resolve('release', '.lmn-stage-'));
try {
  build(staging);
} finally {
  fs.rmSync(staging, { recursive: true, force: true });
}
