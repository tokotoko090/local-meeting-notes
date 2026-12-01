const { createPublicKey, sign, verify } = require('node:crypto');

const manifestName = 'macos-update.json';
const manifestLimit = 16 * 1024;
const macZipName = version => `LocalMeetingNotes-macos-arm64-${version}.zip`;

function parseMacUpdateKey(encoded) {
  const key = createPublicKey({ key: Buffer.from(encoded, 'base64'), format: 'der', type: 'spki' });
  if (key.asymmetricKeyType !== 'ed25519') throw new Error('The Mac update key must be Ed25519');
  return key;
}

function manifestPayload({ version, name, size, digest }) {
  return { schema: 1, platform: 'darwin', arch: 'arm64', version, name, size, digest };
}

function signMacUpdate(asset, key) {
  if (key.asymmetricKeyType !== 'ed25519') throw new Error('The Mac signing key must be Ed25519');
  const payload = Buffer.from(JSON.stringify(manifestPayload(asset)));
  return JSON.stringify({
    payload: payload.toString('base64'),
    signature: sign(null, payload, key).toString('base64'),
  });
}

function verifyMacUpdate(manifest, asset, key) {
  if (!key || typeof manifest !== 'string' || Buffer.byteLength(manifest) > manifestLimit) {
    throw new Error('Missing or invalid Mac update signature');
  }
  const { payload, signature } = JSON.parse(manifest);
  if (typeof payload !== 'string' || typeof signature !== 'string') {
    throw new Error('Invalid Mac update signature format');
  }
  const bytes = Buffer.from(payload, 'base64');
  const decodedSignature = Buffer.from(signature, 'base64');
  if (decodedSignature.length !== 64 || !verify(null, bytes, key, decodedSignature)) {
    throw new Error('Mac update signature could not be verified');
  }
  const metadata = JSON.parse(bytes);
  for (const [field, expected] of Object.entries(manifestPayload(asset))) {
    if (metadata?.[field] !== expected) throw new Error(`Signed Mac update metadata does not match ${field}`);
  }
}

module.exports = { macZipName, manifestName, manifestLimit, parseMacUpdateKey, signMacUpdate, verifyMacUpdate };
