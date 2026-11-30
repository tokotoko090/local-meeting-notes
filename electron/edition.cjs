const path = require('node:path');
const os = require('node:os');

function edition(dev, platform = process.platform) {
  const name = dev ? 'Local Meeting Notes (Dev)' : 'Local Meeting Notes';
  const id = dev ? 'com.localmeetingnotes.desktop.dev' : 'com.localmeetingnotes.desktop';
  const stableRoot = platform === 'win32'
    ? path.join(process.env.LOCALAPPDATA || os.homedir(), 'LocalMeetingNotes')
    : path.join(os.homedir(), 'Library', 'Application Support', 'Local Meeting Notes');
  return {
    name, id, dev, stableRoot,
    dataRoot: dev ? (platform === 'win32' ? stableRoot + 'Dev' : path.join(path.dirname(stableRoot), name)) : stableRoot,
    exe: dev ? 'LocalMeetingNotesDev.exe' : 'LocalMeetingNotes.exe',
  };
}

module.exports = { edition };
