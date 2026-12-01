const fs = require('node:fs');
const path = require('node:path');
const { execFileSync } = require('node:child_process');
const { packager } = require('@electron/packager');
const root = path.resolve(__dirname, '..');
const { edition } = require('../electron/edition.cjs');
const { parseMacUpdateKey } = require('../electron/mac-update.cjs');
const channel = edition(process.argv.includes('--dev'));
const { version } = require('../package.json');
const identity = !channel.dev && process.env.LMN_MAC_SIGN_IDENTITY;
const notary = process.env.LMN_MAC_NOTARY_PROFILE;
const notarized = Boolean(identity && notary);
const macUpdatePublicKey = !channel.dev && process.env.LMN_MAC_UPDATE_PUBLIC_KEY || undefined;
(async () => {
  if (identity && !notary) throw new Error('LMN_MAC_NOTARY_PROFILE is required for signed distribution.');
  if (macUpdatePublicKey) parseMacUpdateKey(macUpdatePublicKey);
  execFileSync('/bin/bash', [path.join(root, 'scripts/build-mac-icon.sh'), ...(channel.dev ? ['--dev'] : [])], { stdio: 'inherit' });
  const iconOutput = path.join(root, channel.dev ? 'build/mac-icon-dev' : 'build/mac-icon');
  const stage = path.join(root, 'build/mac-stage');
  fs.mkdirSync(path.join(stage, 'electron'), { recursive: true });
  fs.cpSync(path.join(root, 'electron'), path.join(stage, 'electron'), { recursive: true });
  fs.writeFileSync(path.join(stage, 'package.json'), JSON.stringify({
    name: channel.dev ? 'local-meeting-notes-dev' : 'local-meeting-notes',
    productName: channel.name, channel: channel.dev ? 'dev' : 'stable', version, macUpdatePublicKey, macNotarized: notarized,
    main: 'electron/main.cjs', description: 'ローカル議事録作成ツール', author: 'Local Meeting Notes'
  }, null, 2));
  const apps = await packager({
    dir: stage, name: channel.name, platform: 'darwin', arch: 'arm64',
    electronVersion: require('electron/package.json').version, out: path.join(root, 'release'),
    download: { cacheRoot: path.join(root, 'build/electron-cache') },
    ...(fs.existsSync(path.join(root, 'build/electron-zips', `electron-v${require('electron/package.json').version}-darwin-arm64.zip`))
      ? { electronZipDir: path.join(root, 'build/electron-zips') } : {}),
    icon: path.join(iconOutput, 'AppIcon.icns'), appVersion: version,
    overwrite: true, asar: true, appBundleId: channel.id,
    appCategoryType: 'public.app-category.productivity', darwinDarkModeSupport: true,
    extendInfo: { LSMinimumSystemVersion: '15.0',
      CFBundleIconFile: 'AppIcon.icns', CFBundleIconName: 'AppIcon',
      NSMicrophoneUsageDescription: '会議中の自分の発言を録音し、このMacで文字起こしします。',
      NSAudioCaptureUsageDescription: '会議相手の音声をMacの再生音から録音します。' }
  });
  for (const outputPath of apps) {
    const appPath = path.join(outputPath, channel.name + '.app');
    const resources = path.join(appPath, 'Contents/Resources');
    // Modern macOS uses the layered asset; macOS 15 uses the ICNS fallback.
    fs.copyFileSync(path.join(iconOutput, 'Assets.car'), path.join(resources, 'Assets.car'));
    fs.copyFileSync(path.join(iconOutput, 'AppIcon.icns'), path.join(resources, 'AppIcon.icns'));
    fs.copyFileSync(path.join(root, 'THIRD_PARTY_NOTICES.md'), path.join(resources, 'THIRD_PARTY_NOTICES.md'));
    fs.cpSync(path.join(root, 'build/mac-backend/LocalMeetingNotesBackend'), path.join(resources, 'backend'), { recursive: true, verbatimSymlinks: true });
    fs.cpSync(path.join(root, 'dist'), path.join(resources, 'dist'), { recursive: true });
    fs.mkdirSync(path.join(resources, 'vendor'), { recursive: true });
    fs.copyFileSync(path.join(root, 'vendor/MeetingAudio'), path.join(resources, 'vendor/MeetingAudio'));
    fs.chmodSync(path.join(resources, 'vendor/MeetingAudio'), 0o755);
    if (macUpdatePublicKey) {
      fs.copyFileSync(path.join(root, 'vendor/MeetingUpdate'), path.join(resources, 'vendor/MeetingUpdate'));
      fs.chmodSync(path.join(resources, 'vendor/MeetingUpdate'), 0o755);
    }
    execFileSync('/usr/bin/codesign', ['--force', '--deep', '--sign', identity || '-', ...(identity ? ['--timestamp', '--options', 'runtime'] : []), '--entitlements',
      path.join(root, 'native/macos/entitlements.plist'), appPath], { stdio: 'inherit' });
    execFileSync('/usr/bin/codesign', ['--verify', '--deep', '--strict', appPath], { stdio: 'inherit' });
    if (!channel.dev) {
      const stem = path.join(root, 'release', `LocalMeetingNotes-macos-arm64-${version}`);
      const zip = () => execFileSync('/usr/bin/ditto', ['-c', '-k', '--keepParent', appPath, stem + '.zip'], { stdio: 'inherit' });
      fs.rmSync(stem + '.zip', { force: true });
      zip();
      if (notarized) {
        execFileSync('/usr/bin/xcrun', ['notarytool', 'submit', stem + '.zip', '--keychain-profile', notary, '--wait'], { stdio: 'inherit' });
        execFileSync('/usr/bin/xcrun', ['stapler', 'staple', appPath], { stdio: 'inherit' });
        fs.rmSync(stem + '.zip');
        zip();
      }
      execFileSync('/usr/bin/hdiutil', ['create', '-ov', '-format', 'UDZO', '-volname', channel.name, '-srcfolder', outputPath, stem + '.dmg'], { stdio: 'inherit' });
      if (notarized) {
        execFileSync('/usr/bin/codesign', ['--force', '--timestamp', '--sign', identity, stem + '.dmg'], { stdio: 'inherit' });
        execFileSync('/usr/bin/xcrun', ['notarytool', 'submit', stem + '.dmg', '--keychain-profile', notary, '--wait'], { stdio: 'inherit' });
        execFileSync('/usr/bin/xcrun', ['stapler', 'staple', stem + '.dmg'], { stdio: 'inherit' });
      }
    }
    console.log(`Mac app: ${appPath}`);
  }
})().catch(error => { console.error(error); process.exit(1); });
