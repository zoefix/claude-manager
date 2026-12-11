//! From the microphone's samples to what the daemon takes: one channel, 16 kHz, PCM16
//! little-endian in chunks of about 160 ms, plus the loudness every 50 ms for the capsule.

use super::resample::Resampler;

pub(crate) const RATE: u32 = 16_000;
/// 160 ms at 16 kHz.
pub(crate) const CHUNK_SAMPLES: usize = 2_560;
// A chunk is well under the protocol's 64 KiB.
const _: () = assert!(CHUNK_SAMPLES * 2 <= cm_proto::MAX_VOICE_CHUNK_BYTES);
/// 50 ms at 16 kHz.
const LEVEL_SAMPLES: usize = 800;
/// The quietest level the meter shows, in dBFS.
const FLOOR_DB: f32 = -60.0;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Output {
    /// PCM16 LE, mono, 16 kHz: [`CHUNK_SAMPLES`] samples, the last chunk fewer.
    Chunk(Vec<u8>),
    /// 0–1: −60 dBFS and below is 0, full scale 1.
    Level(f32),
    /// The first samples came, silent or not: the microphone delivers. Noise-suppressing
    /// virtual microphones send exact zeros in a quiet room, which still counts.
    Heard,
}

pub(crate) struct Pipeline {
    resampler: Resampler,
    resampled: Vec<f32>,
    pending: Vec<u8>,
    level_sum: f64,
    level_count: usize,
    has_heard: bool,
}

impl Pipeline {
    /// `None` for a device rate of zero.
    pub(crate) fn new(device_rate: u32) -> Option<Self> {
        Some(Self {
            resampler: Resampler::new(device_rate, RATE)?,
            resampled: Vec::new(),
            pending: Vec::with_capacity(CHUNK_SAMPLES * 2),
            level_sum: 0.0,
            level_count: 0,
            has_heard: false,
        })
    }

    /// Takes mono samples at the device's rate.
    pub(crate) fn push(&mut self, mono: &[f32], out: &mut impl FnMut(Output)) {
        let mut resampled = std::mem::take(&mut self.resampled);
        resampled.clear();
        self.resampler.process(mono, &mut resampled);
        self.take(&resampled, out);
        self.resampled = resampled;
    }

    /// The end of the recording: what the resampler still holds and the last, short chunk.
    pub(crate) fn finish(&mut self, out: &mut impl FnMut(Output)) {
        let mut rest = Vec::new();
        self.resampler.flush(&mut rest);
        self.take(&rest, out);
        if !self.pending.is_empty() {
            out(Output::Chunk(std::mem::take(&mut self.pending)));
        }
    }

    fn take(&mut self, samples: &[f32], out: &mut impl FnMut(Output)) {
        for &sample in samples {
            let value = pcm16(sample);
            if !self.has_heard {
                self.has_heard = true;
                out(Output::Heard);
            }
            self.pending.extend_from_slice(&value.to_le_bytes());
            if self.pending.len() == CHUNK_SAMPLES * 2 {
                let chunk =
                    std::mem::replace(&mut self.pending, Vec::with_capacity(CHUNK_SAMPLES * 2));
                out(Output::Chunk(chunk));
            }
            let normalized = f64::from(value) / f64::from(i16::MAX);
            self.level_sum += normalized * normalized;
            self.level_count += 1;
            if self.level_count == LEVEL_SAMPLES {
                let rms = (self.level_sum / LEVEL_SAMPLES as f64).sqrt() as f32;
                out(Output::Level(level(rms)));
                self.level_sum = 0.0;
                self.level_count = 0;
            }
        }
    }
}

/// The loudest channel of interleaved frames into `out`. An interface with the microphone on
/// input 1 sends silence on the others, which an average would halve it by; a stereo or array
/// microphone sends nearly the same on each, so any one of them is the voice.
pub(crate) fn loudest_channel(interleaved: &[f32], channels: usize, out: &mut Vec<f32>) {
    if channels <= 1 {
        out.extend_from_slice(interleaved);
        return;
    }
    let frames = interleaved.chunks_exact(channels);
    let mut energy = vec![0.0f32; channels];
    for frame in frames.clone() {
        for (sum, sample) in energy.iter_mut().zip(frame) {
            *sum += sample * sample;
        }
    }
    let loudest = energy
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map_or(0, |(channel, _)| channel);
    out.extend(frames.map(|frame| frame[loudest]));
}

/// −1…1 to a 16-bit sample, clipped.
pub(crate) fn pcm16(sample: f32) -> i16 {
    if sample.is_nan() {
        return 0;
    }
    (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16
}

/// The meter's 0–1 for an RMS of full-scale samples.
pub(crate) fn level(rms: f32) -> f32 {
    if rms <= 0.0 {
        return 0.0;
    }
    let decibels = 20.0 * rms.log10();
    ((decibels - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(pipeline: &mut Pipeline, input: &[f32], finish: bool) -> Vec<Output> {
        let mut outputs = Vec::new();
        pipeline.push(input, &mut |output| outputs.push(output));
        if finish {
            pipeline.finish(&mut |output| outputs.push(output));
        }
        outputs
    }

    fn chunks(outputs: &[Output]) -> Vec<&Vec<u8>> {
        outputs
            .iter()
            .filter_map(|output| match output {
                Output::Chunk(bytes) => Some(bytes),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn cuts_160_ms_chunks_and_a_short_last_one() {
        let mut pipeline = Pipeline::new(RATE).unwrap();
        // One second and 100 samples.
        let outputs = run(&mut pipeline, &vec![0.1; 16_100], true);
        let chunks = chunks(&outputs);
        assert_eq!(chunks.len(), 7);
        assert!(
            chunks[..6]
                .iter()
                .all(|chunk| chunk.len() == CHUNK_SAMPLES * 2)
        );
        assert_eq!(chunks[6].len(), (16_100 - 6 * CHUNK_SAMPLES) * 2);
        let total: usize = chunks.iter().map(|chunk| chunk.len()).sum();
        assert_eq!(total, 16_100 * 2);
    }

    #[test]
    fn chunks_hold_little_endian_samples_in_order() {
        let mut pipeline = Pipeline::new(RATE).unwrap();
        let input: Vec<f32> = (0..CHUNK_SAMPLES).map(|i| i as f32 / 32_767.0).collect();
        let outputs = run(&mut pipeline, &input, false);
        let chunk = chunks(&outputs)[0];
        let samples: Vec<i16> = chunk
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| i16::from_le_bytes(*pair))
            .collect();
        assert_eq!(samples[..4], [0, 1, 2, 3]);
        assert_eq!(samples[CHUNK_SAMPLES - 1], (CHUNK_SAMPLES - 1) as i16);
    }

    #[test]
    fn resamples_a_48_khz_device_to_16_khz() {
        let mut pipeline = Pipeline::new(48_000).unwrap();
        let outputs = run(&mut pipeline, &vec![0.2; 48_000], true);
        let total: usize = chunks(&outputs).iter().map(|chunk| chunk.len()).sum();
        assert_eq!(total, 16_000 * 2);
    }

    #[test]
    fn reports_the_level_every_50_ms() {
        let mut pipeline = Pipeline::new(RATE).unwrap();
        let outputs = run(&mut pipeline, &vec![0.5; 1_600], false);
        let levels: Vec<f32> = outputs
            .iter()
            .filter_map(|output| match output {
                Output::Level(level) => Some(*level),
                _ => None,
            })
            .collect();
        assert_eq!(levels.len(), 2);
        // 0.5 of full scale is about −6 dBFS.
        assert!((levels[0] - 0.9).abs() < 0.01, "{levels:?}");
    }

    #[test]
    fn reports_the_first_samples_once_even_when_silent() {
        let mut pipeline = Pipeline::new(RATE).unwrap();
        assert!(run(&mut pipeline, &[], false).is_empty());
        // A noise-suppressed microphone in a quiet room: exact zeros, but it delivers.
        let silent = run(&mut pipeline, &[0.0; 100], false);
        assert_eq!(silent.iter().filter(|o| **o == Output::Heard).count(), 1);
        let again = run(&mut pipeline, &[0.3; 100], false);
        assert!(!again.contains(&Output::Heard));
    }

    #[test]
    fn takes_the_loudest_channel() {
        let mut mono = Vec::new();
        // An interface with the microphone on input 1 and nothing on input 2.
        loudest_channel(&[0.5, 0.0, -0.25, 0.0, 0.1, 0.0], 2, &mut mono);
        assert_eq!(mono, [0.5, -0.25, 0.1]);
        mono.clear();
        // On input 2.
        loudest_channel(&[0.0, 0.4, 0.01, -0.4], 2, &mut mono);
        assert_eq!(mono, [0.4, -0.4]);
        mono.clear();
        loudest_channel(&[0.25, 0.5], 1, &mut mono);
        assert_eq!(mono, [0.25, 0.5]);
        mono.clear();
        // A partial frame at the end is dropped.
        loudest_channel(&[0.3, 0.3, 0.3, 0.9, 0.9], 3, &mut mono);
        assert_eq!(mono.len(), 1);
    }

    #[test]
    fn clips_and_rounds_into_16_bits() {
        assert_eq!(pcm16(0.0), 0);
        assert_eq!(pcm16(1.0), i16::MAX);
        assert_eq!(pcm16(2.5), i16::MAX);
        assert_eq!(pcm16(-1.0), -i16::MAX);
        assert_eq!(pcm16(-3.0), -i16::MAX);
        assert_eq!(pcm16(f32::NAN), 0);
        assert_eq!(pcm16(0.5), 16_384);
    }

    #[test]
    fn maps_loudness_from_minus_60_dbfs_to_full_scale() {
        assert_eq!(level(0.0), 0.0);
        assert_eq!(level(0.0001), 0.0);
        assert!((level(1.0) - 1.0).abs() < 1e-6);
        assert!((level(0.031_62) - 0.5).abs() < 0.01);
    }
}
