const { createHash, createPrivateKey, createPublicKey } = require('node:crypto');
const fs = require('node:fs/promises');
const { createReadStream } = require('node:fs');
const path = require('node:path');
const { macZipName, parseMacUpdateKey, signMacUpdate, verifyMacUpdate } = require('../electron/mac-update.cjs');

async function main() {
  const [operation, version, zip, manifest, privateKeyFile] = process.argv.slice(2);
  if (!/^\d+\.\d+\.\d+$/.test(version) || !zip || path.basename(zip) !== macZipName(version) || !manifest) {
    throw new Error('Usage: node scripts/sign-mac-update.cjs sign|verify VERSION MAC_ZIP MANIFEST [PRIVATE_KEY_FILE]');
  }
  const publicKey = parseMacUpdateKey(process.env.LMN_MAC_UPDATE_PUBLIC_KEY);
  const hash = createHash('sha256');
  let size = 0;
  for await (const chunk of createReadStream(zip)) {
    size += chunk.length;
    hash.update(chunk);
  }
  if (!size || size > 1024 ** 3) throw new Error('Mac update ZIP size is outside the supported range');
  const asset = { version, name: path.basename(zip), size, digest: 'sha256:' + hash.digest('hex') };
  if (operation === 'verify') {
    verifyMacUpdate(await fs.readFile(manifest, 'utf8'), asset, publicKey);
  } else if (operation === 'sign' && privateKeyFile) {
    const privateKey = createPrivateKey(await fs.readFile(privateKeyFile));
    if (!createPublicKey(privateKey).equals(publicKey)) throw new Error('The signing key does not match the Mac public key');
    const signed = signMacUpdate(asset, privateKey);
    verifyMacUpdate(signed, asset, publicKey);
    await fs.writeFile(manifest, signed, { flag: 'wx' });
  } else {
    throw new Error('Specify verify, or sign with a private key file');
  }
}

main().catch(error => { console.error(error.message); process.exitCode = 1; });
