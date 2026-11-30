const fs = require('node:fs');
const path = require('node:path');
const asar = require('@electron/asar');
const { Data, NtExecutable, NtExecutableResource, Resource } = require('resedit');

const root = path.resolve(__dirname, '..');
const build = path.join(root, 'dist-app');
const stage = path.join(build, 'desktop');
const resources = path.join(stage, 'resources');
const electron = require('electron');
const { version } = require('../package.json');
const { version: electronVersion } = require('electron/package.json');
const { edition } = require('../electron/edition.cjs');
const channel = edition(process.argv.includes('--dev'));

function walkFiles(directory) {
  return fs.readdirSync(directory, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))
    .flatMap(entry => {
      const target = path.join(directory, entry.name);
      return entry.isDirectory() ? walkFiles(target) : [target];
    });
}

function applyExecutableResources(executable, iconPath) {
  const image = NtExecutable.from(fs.readFileSync(executable));
  const resources = NtExecutableResource.from(image);
  const groups = Resource.IconGroupEntry.fromEntries(resources.entries);
  if (groups.length !== 1) throw new Error('Expected one icon group in the Electron executable.');
  const [group] = groups;
  const icons = Data.IconFile.from(fs.readFileSync(iconPath)).icons.map(icon => icon.data);
  Resource.IconGroupEntry.replaceIconsForResource(resources.entries, group.id, group.lang, icons);
  const [versionInfo] = Resource.VersionInfo.fromEntries(resources.entries);
  versionInfo.setFileVersion(version);
  versionInfo.setProductVersion(version);
  for (const language of versionInfo.getAllLanguagesForStringValues()) {
    versionInfo.setStringValues(language, {
      ProductName: channel.name,
      FileDescription: channel.name,
      InternalName: path.parse(channel.exe).name,
      OriginalFilename: channel.exe,
    });
  }
  versionInfo.outputToResourceEntries(resources.entries);
  resources.outputResource(image);
  fs.writeFileSync(executable, Buffer.from(image.generate()));
}

async function main() {
  if (process.platform !== 'win32' || process.arch !== 'x64') {
    throw new Error('The Windows installer requires an x64 Windows build host.');
  }
  const runtimeVersion = fs.readFileSync(path.join(path.dirname(electron), 'version'), 'utf8').trim();
  if (runtimeVersion.replace(/^v/, '') !== electronVersion) throw new Error('Electron runtime version mismatch.');

  fs.cpSync(path.dirname(electron), stage, {
    recursive: true, filter: target => path.basename(target) !== 'default_app.asar'
  });
  fs.copyFileSync(path.join(root, 'THIRD_PARTY_NOTICES.md'), path.join(stage, 'THIRD_PARTY_NOTICES.md'));
  const executable = path.join(stage, channel.exe);
  const iconPath = path.join(resources, 'AppIcon.ico');
  fs.renameSync(path.join(stage, 'electron.exe'), executable);
  fs.copyFileSync(path.join(build, 'AppIcon.ico'), iconPath);
  fs.copyFileSync(path.join(build, 'AppIcon.png'), path.join(resources, 'AppIcon.png'));
  applyExecutableResources(executable, iconPath);
  const shell = path.join(build, 'electron-shell');
  fs.mkdirSync(path.join(shell, 'electron'), { recursive: true });
  fs.cpSync(path.join(root, 'electron'), path.join(shell, 'electron'), { recursive: true });
  fs.writeFileSync(path.join(shell, 'package.json'), JSON.stringify({
    name: channel.dev ? 'local-meeting-notes-dev' : 'local-meeting-notes',
    productName: channel.name, channel: channel.dev ? 'dev' : 'stable', version, main: 'electron/main.cjs'
  }));
  await asar.createPackage(shell, path.join(resources, 'app.asar'));

  const backend = path.join(resources, 'backend');
  fs.cpSync(path.join(build, 'LocalMeetingNotesBackend'), backend, { recursive: true });
  const ffmpeg = path.join(backend, 'vendor', 'lmn-ffmpeg');
  fs.mkdirSync(ffmpeg, { recursive: true });
  for (const file of ['ffmpeg.exe', 'COPYING.LGPLv2.1', 'COPYING.LGPLv3', 'SHA256SUMS']) {
    fs.copyFileSync(path.join(root, 'vendor/ffmpeg-windows-x64', file), path.join(ffmpeg, file));
  }
  fs.cpSync(path.join(root, 'dist'), path.join(resources, 'dist'), { recursive: true });
  fs.copyFileSync(path.join(root, 'installer/apply-update.ps1'), path.join(resources, 'apply-update.ps1'));
  fs.writeFileSync(path.join(resources, 'update-files.txt'), [...fs.readdirSync(stage), 'Uninstall.exe'].join('\n'));

  const files = walkFiles(stage).map(file => path.relative(stage, file));
  const directories = new Set();
  for (const file of files) {
    for (let directory = path.dirname(file); directory !== '.'; directory = path.dirname(directory)) {
      directories.add(directory);
    }
  }
  const escape = name => name.replaceAll('$', () => '$$');
  const remove = files.map(file => `Delete "$INSTDIR\\${escape(file)}"`);
  remove.push(...[...directories].sort((a, b) => b.length - a.length)
    .map(directory => `RMDir "$INSTDIR\\${escape(directory)}"`));
  fs.writeFileSync(path.join(build, 'uninstall-desktop.nsh'), remove.join('\r\n') + '\r\n');
}

main().catch(error => { console.error(error); process.exitCode = 1; });
