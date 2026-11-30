// Only point this tool at an isolated installed copy used by the clean verifier.
const fs = require('node:fs');
const path = require('node:path');
const asar = require('@electron/asar');
const [archive, staging] = process.argv.slice(2);

async function installFixture() {
  asar.extractAll(archive, staging);
  const manifest = path.join(staging, 'package.json');
  const current = JSON.parse(fs.readFileSync(manifest));
  fs.writeFileSync(manifest, JSON.stringify({ ...current, version: '1.0.1' }));
  fs.appendFileSync(path.join(staging, 'electron/updater.cjs'), `
const fixture = JSON.parse(require('node:fs').readFileSync(process.env.LMN_UPDATE_FIXTURE, 'utf8'));
const requestFixture = async url => url.startsWith('https://api.github.com/')
  ? Response.json([fixture.release])
  : new Response(Readable.toWeb(createReadStream(fixture.installer)));
module.exports.updater = options => updater({ ...options, request: requestFixture });
`);
  await asar.createPackage(staging, archive + '.fixture');
  fs.renameSync(archive + '.fixture', archive);
}

installFixture().catch(error => { console.error(error); process.exitCode = 1; });
