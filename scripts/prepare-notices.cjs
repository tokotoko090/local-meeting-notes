// Generate notices after the locked Rust and React builds without network access.
const fs = require('node:fs');
const path = require('node:path');
const { execFileSync } = require('node:child_process');
const root = path.join(__dirname, '..');
const [, , destination, target] = process.argv;
const read = filename => fs.readFileSync(filename, 'utf8').trim();
const metadata = JSON.parse(execFileSync('cargo', [
  'metadata', '--locked', '--offline', '--format-version', '1',
  '--filter-platform', target, '--manifest-path', 'src-tauri/Cargo.toml',
], { cwd: root, encoding: 'utf8', maxBuffer: 32 * 1024 * 1024 }));
const notices = [];
const extra = name => read(path.join(root, 'notices', name + '.txt'));
for (const name of ['react', 'react-dom', 'scheduler', 'lucide-react']) {
  const dir = path.join(root, 'node_modules', name);
  const pkg = JSON.parse(read(path.join(dir, 'package.json')));
  notices.push(name + ' ' + pkg.version + '\n\n' + read(path.join(dir, 'LICENSE')));
}
notices.push('OpenAI Whisper model weights (downloaded separately)\n\n' + extra('whisper'));
for (const pkg of metadata.packages) {
  if (!pkg.source) continue;
  const dir = path.dirname(pkg.manifest_path);
  const texts = fs.readdirSync(dir, { withFileTypes: true })
    .filter(f => f.isFile() && /^(?:licen[cs]e|copying|unlicense|notice)/i.test(f.name))
    .map(f => read(path.join(dir, f.name))).filter(Boolean);
  // Some monorepos omit the parent license file from the crate tarball.
  if (!texts.length) {
    if (pkg.license === 'MPL-2.0') {
      const css = metadata.packages.find(p => p.name === 'cssparser' && p.license === pkg.license);
      texts.push(read(path.join(path.dirname(css.manifest_path), 'LICENSE')));
    } else if (pkg.repository === 'https://github.com/madsmtm/objc2') {
      texts.push(extra('objc2'));
    } else {
      texts.push(extra(pkg.name.startsWith('webview2-com') ? 'webview2-com' : pkg.name));
    }
  }
  const source = 'https://crates.io/api/v1/crates/' + pkg.name + '/' + pkg.version + '/download';
  notices.push([pkg.name + ' ' + pkg.version + ' (' + pkg.license + ')', 'Unmodified source: ' + source,
    '', ...texts].join('\n'));
}
fs.mkdirSync(destination, { recursive: true });
fs.writeFileSync(path.join(destination, 'dependencies.txt'), notices.join('\n\n==================================================\n\n') + '\n');
console.log('Bundled third-party notices for ' + notices.length + ' packages.');
