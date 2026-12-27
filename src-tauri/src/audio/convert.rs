//! Convert complete, interleaved WASAPI frames on the recording worker.
//! A converter belongs to the input stream and survives WAV file changes.
use std::f64::consts::PI;

const RATE: u64 = 48_000;
const PHASES: usize = 256;
type Frame = [f32; 2];

pub(super) struct Converter {
    channels: usize,
    stereo: bool,
    rate: u64,
    filters: Vec<Vec<f32>>,
    pending: Vec<Frame>,
    // Position in the input, relative to the first pending FIR window.
    // Integer ticks avoid rounding the output duration once per packet.
    ticks: u64,
}

impl Converter {
    pub(super) fn new(rate: u32, channels: u16, stereo: bool) -> Result<Self, String> {
        if !(1_000..=768_000).contains(&rate) || channels == 0 {
            return Err("音声デバイスのサンプルレートまたはチャンネル数が不正です。".into());
        }
        let rate = u64::from(rate);
        Ok(Self {
            channels: usize::from(channels),
            stereo,
            rate,
            filters: if rate == RATE { vec![] } else { filters(rate) },
            pending: Vec::new(),
            ticks: 0,
        })
    }

    pub(super) fn convert(&mut self, samples: &[i16]) -> Vec<i16> {
        debug_assert!(samples.len().is_multiple_of(self.channels));
        if samples.is_empty() {
            return Vec::new();
        }
        let stereo = self.stereo;
        let mut frames = samples
            .chunks_exact(self.channels)
            .map(|frame| mix(frame, stereo));
        if self.rate == RATE {
            if self.channels == 1 + usize::from(stereo) {
                return samples.to_vec();
            }
            let mut out = Vec::with_capacity(frames.len() * (1 + usize::from(stereo)));
            for frame in frames {
                push(&mut out, frame, stereo);
            }
            return out;
        }
        if self.pending.is_empty() {
            if let Some(first) = frames.next() {
                // Extend the first frame to the left for a zero-delay start.
                self.pending.resize(self.filters[0].len() / 2, first);
            }
        }
        self.pending.extend(frames);
        self.render(false)
    }

    // Flush the filter at end of capture or before a break in WASAPI output.
    // Never flush merely because a new WAV file is being opened.
    pub(super) fn finish(&mut self) -> Vec<i16> {
        if self.pending.is_empty() {
            return Vec::new();
        }
        let tail = self.render(true);
        self.pending.clear();
        self.ticks = 0;
        tail
    }

    fn render(&mut self, last: bool) -> Vec<i16> {
        let width = self.filters[0].len();
        let half = width / 2;
        let mut end = u64::MAX;
        if last {
            // Round total output frames to the nearest integer, ties up.
            end = (self.pending.len() + 1 - half) as u64 * RATE;
            let final_frame = self.pending[self.pending.len() - 1];
            self.pending.resize(self.pending.len() + half, final_frame);
        }
        let mut out = Vec::new();
        while self.ticks + self.rate.div_ceil(2) <= end {
            let start = (self.ticks / RATE) as usize;
            let Some(window) = self.pending.get(start..start + width) else {
                break;
            };
            let phase = ((self.ticks % RATE) * PHASES as u64 + RATE / 2) / RATE;
            let mut frame = [0.; 2];
            for (input, scale) in window.iter().zip(&self.filters[phase as usize]) {
                frame[0] += input[0] * scale;
                frame[1] += input[1] * scale;
            }
            push(&mut out, frame, self.stereo);
            self.ticks += self.rate;
        }
        let consumed = (self.ticks / RATE) as usize;
        self.pending.drain(..consumed);
        self.ticks %= RATE;
        out
    }
}

// Normalized Blackman-windowed sinc, with the low-pass cutoff set by the
// smaller Nyquist frequency. Precompute once instead of per audio packet.
fn filters(rate: u64) -> Vec<Vec<f32>> {
    let ratio = (RATE as f64 / rate as f64).min(1.);
    let half = (16. / ratio).ceil() as usize;
    let cutoff = 0.88 * ratio;
    (0..=PHASES)
        .map(|phase| {
            let center = (half - 1) as f64 + phase as f64 / PHASES as f64;
            let mut taps: Vec<f32> = (0..2 * half)
                .map(|i| {
                    let angle = PI * (i as f64 - center);
                    let w = angle / half as f64;
                    let window = 0.42 + 0.5 * w.cos() + 0.08 * (2. * w).cos();
                    let sinc = if angle == 0. {
                        cutoff
                    } else {
                        (angle * cutoff).sin() / angle
                    };
                    (window * sinc) as f32
                })
                .collect();
            let sum: f32 = taps.iter().sum();
            for tap in &mut taps {
                *tap /= sum;
            }
            taps
        })
        .collect()
}

fn mix(frame: &[i16], stereo: bool) -> Frame {
    if !stereo || frame.len() == 1 {
        let mono = frame.iter().map(|&x| f32::from(x)).sum::<f32>() / frame.len() as f32;
        return [mono; 2];
    }
    // CPAL exposes the channel count, not the WASAPI speaker mask. Use
    // conventional Windows layouts for 3.0, quad, 5.0, 5.1, 6.1 and 7.1.
    // Keep the front pair at unity for headset outputs carrying only stereo.
    let mut out = [f32::from(frame[0]), f32::from(frame[1])];
    let surround = std::f32::consts::FRAC_1_SQRT_2;
    let offset = match frame.len() {
        2 => return out,
        4 => 2,
        n => {
            let mut shared = f32::from(frame[2]) * surround;
            if n >= 6 {
                shared += f32::from(frame[3]) * 0.5;
            }
            if n == 7 {
                shared += f32::from(frame[4]) * surround;
            }
            out[0] += shared;
            out[1] += shared;
            match n {
                3 | 5 => 3,
                7 => 5,
                _ => 4,
            }
        }
    };
    for (i, &sample) in frame[offset..].iter().enumerate() {
        out[i % 2] += f32::from(sample) * surround;
    }
    out
}

fn push(out: &mut Vec<i16>, frame: Frame, stereo: bool) {
    out.push(frame[0].round() as i16);
    if stereo {
        out.push(frame[1].round() as i16);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headset_front_pair_is_preserved_and_all_other_channels_contribute() {
        let mut converter = Converter::new(48000, 8, true).unwrap();
        assert_eq!(
            converter.convert(&[32767, -32768, 0, 0, 0, 0, 0, 0]),
            [32767, -32768]
        );
        for channel in 2..8 {
            let mut input = [0; 8];
            input[channel] = 10_000;
            let out = converter.convert(&input);
            assert!(out[channel % 2] > 0);
            assert_eq!(out[1 - channel % 2] > 0, channel < 4);
        }
        assert_eq!(converter.convert(&[32767; 8]), [32767; 2]);
        assert_eq!(converter.convert(&[-32768; 8]), [-32768; 2]);
        assert!(converter.finish().is_empty());
    }

    #[test]
    fn mono_stereo_and_quad() {
        assert_eq!(
            Converter::new(48000, 2, false)
                .unwrap()
                .convert(&[-20, 30, 400, 0]),
            [5, 200]
        );
        assert_eq!(
            Converter::new(48000, 1, true).unwrap().convert(&[200, 30]),
            [200, 200, 30, 30]
        );
        assert_eq!(
            Converter::new(48000, 4, true)
                .unwrap()
                .convert(&[0, 0, 1000, 0]),
            [707, 0]
        );
    }

    #[test]
    fn arbitrary_packet_sizes_and_flush_do_not_change_audio_or_duration() {
        for rate in [8000, 44100, 48000, 88200, 96000, 192000] {
            let mut conv = Converter::new(rate, 2, true).unwrap();
            let samples: Vec<_> = (0..12_346).map(|i| (i * 311) as i16).collect();
            let mut whole = conv.convert(&samples);
            whole.extend(conv.finish());
            assert!(conv.finish().is_empty());
            assert_eq!(whole.len(), 2 * ((6173 * 48000 + rate / 2) / rate) as usize);
            let mut parts = Vec::new();
            for packet in samples.chunks(34) {
                parts.extend(conv.convert(packet));
            }
            parts.extend(conv.finish());
            assert_eq!(parts, whole);
        }
    }

    #[test]
    fn short_packet_rounds_to_nearest_output_length() {
        let mut c = Converter::new(192000, 1, false).unwrap();
        for (n, expected) in [(1, 0), (2, 1), (3, 1), (5, 1), (6, 2)] {
            let mut out = c.convert(&vec![1000; n]);
            out.extend(c.finish());
            assert_eq!(out, vec![1000; expected]);
        }
    }

    #[test]
    fn downsampling_filters_above_nyquist_and_preserves_voice_band() {
        for hz in [1000., 36000.] {
            let samples: Vec<_> = (0..9600)
                .map(|i| (10000. * (2. * PI * hz * i as f64 / 96000.).sin()) as i16)
                .collect();
            let mut c = Converter::new(96000, 1, false).unwrap();
            let mut signal = c.convert(&samples);
            signal.extend(c.finish());
            let peak = signal[100..4700]
                .iter()
                .map(|x| x.unsigned_abs())
                .max()
                .unwrap();
            if hz == 1000. {
                assert!(peak > 9900);
            } else {
                assert!(peak < 20);
            }
        }
    }
}
