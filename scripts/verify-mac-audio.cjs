// Check the bundled helper's PCM protocol without opening any input devices.
const assert = require('node:assert/strict');
const { execFileSync } = require('node:child_process');
const path = require('node:path');

const helper = path.resolve(process.argv[2] || 'vendor/MeetingAudio');
const output = execFileSync(helper, ['self-test-stream'], { encoding: 'utf8', timeout: 15000 });
const events = output.trim().split('\n').map(line => JSON.parse(line));
assert.equal(events.shift().event, 'stream_started');
assert.deepEqual(events.pop(), { event: 'stream_stopped', frame: 24000 });
assert.equal(events.length, 20);

for (const [source, start, channels] of [['mic', 4800, 1], ['system', 14400, 2]]) {
  const packets = events.filter(event => event.source === source);
  assert.equal(packets.length, 10);
  for (const [index, packet] of packets.entries()) {
    assert.equal(packet.event, 'pcm');
    assert.equal(packet.frame, start + index * 480);
    const bytes = Buffer.from(packet.data, 'base64');
    assert.equal(bytes.length, 480 * channels * 2);
    let peak = 0;
    for (let i = 0; i < bytes.length; i += 2 * channels) {
      const left = bytes.readInt16LE(i);
      peak = Math.max(peak, Math.abs(left));
      // The synthetic right channel has inverted polarity.
      if (channels === 2) assert.ok(Math.abs(left + bytes.readInt16LE(i + 2)) <= 2);
    }
    assert.ok(peak > 7800 && peak < 8600);
  }
}
console.log('PASS Mac 48 kHz PCM16 stream, mono mic resampling, stereo system audio and timestamps');
