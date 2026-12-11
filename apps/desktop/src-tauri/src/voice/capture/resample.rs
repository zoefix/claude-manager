//! A streaming windowed-sinc resampler for mono audio: the device's rate to the 16 kHz speech
//! recognition takes. Going down it low-passes below the new Nyquist frequency, so a 48 kHz
//! microphone's 8–24 kHz content does not fold into the speech band. The kernel is a Blackman
//! window over a sinc, read from a table with linear interpolation.

use std::collections::VecDeque;
use std::f64::consts::PI;

/// Sinc lobes on each side of the centre, at the cutoff frequency.
const ZERO_CROSSINGS: f64 = 16.0;
/// Table entries per input sample of kernel position.
const TABLE_STEPS: f64 = 256.0;
/// The cutoff, as a share of the lower of the two Nyquist frequencies.
const CUTOFF: f64 = 0.92;

pub(crate) struct Resampler {
    /// Input samples per output sample.
    step: f64,
    /// The same rate: samples pass unchanged.
    is_passthrough: bool,
    /// Half the kernel's width, in input samples.
    half_width: f64,
    /// The kernel from its centre outwards, every `1 / TABLE_STEPS` input samples.
    table: Vec<f32>,
    /// Input later outputs still reach; `history[0]` is input sample number `first`.
    history: VecDeque<f32>,
    first: u64,
    /// Where the next output sits, in input samples from the start: `produced × step`, never
    /// a running sum, so ten minutes of audio do not drift.
    next: f64,
    produced: u64,
    /// Input samples taken so far.
    taken: u64,
}

impl Resampler {
    /// `None` for a rate of zero.
    pub(crate) fn new(from_rate: u32, to_rate: u32) -> Option<Self> {
        if from_rate == 0 || to_rate == 0 {
            return None;
        }
        let step = f64::from(from_rate) / f64::from(to_rate);
        // Cycles per input sample.
        let cutoff = 0.5 * CUTOFF * step.recip().min(1.0);
        let half_width = (ZERO_CROSSINGS / (2.0 * cutoff)).ceil();
        let entries = (half_width * TABLE_STEPS) as usize + 2;
        let table = (0..entries)
            .map(|index| kernel(index as f64 / TABLE_STEPS, cutoff, half_width) as f32)
            .collect();
        Some(Self {
            step,
            is_passthrough: from_rate == to_rate,
            half_width,
            table,
            history: VecDeque::new(),
            first: 0,
            next: 0.0,
            produced: 0,
            taken: 0,
        })
    }

    /// Appends what `input` yields to `output`.
    pub(crate) fn process(&mut self, input: &[f32], output: &mut Vec<f32>) {
        if self.is_passthrough {
            output.extend_from_slice(input);
            return;
        }
        self.history.extend(input);
        self.taken += input.len() as u64;
        // Every output whose kernel lies within what came so far.
        while self.next + self.half_width < self.taken as f64 {
            output.push(self.sample_at(self.next));
            self.advance();
        }
        let oldest_needed = (self.next - self.half_width).floor().max(0.0) as u64;
        while self.first < oldest_needed && !self.history.is_empty() {
            self.history.pop_front();
            self.first += 1;
        }
    }

    /// The outputs left before the end of the input, as if silence followed.
    pub(crate) fn flush(&mut self, output: &mut Vec<f32>) {
        while self.next < self.taken as f64 {
            output.push(self.sample_at(self.next));
            self.advance();
        }
        self.history.clear();
        self.first = self.taken;
    }

    fn advance(&mut self) {
        self.produced += 1;
        self.next = self.produced as f64 * self.step;
    }

    /// Input past what came counts as silence.
    fn sample_at(&self, at: f64) -> f32 {
        let lowest = (at - self.half_width).ceil().max(0.0) as u64;
        let highest = (at + self.half_width).floor() as u64;
        let mut sum = 0.0f32;
        for index in lowest.max(self.first)..=highest {
            let Some(&value) = self.history.get((index - self.first) as usize) else {
                break;
            };
            sum += value * self.weight((at - index as f64).abs());
        }
        sum
    }

    fn weight(&self, distance: f64) -> f32 {
        let position = distance * TABLE_STEPS;
        let index = position as usize;
        let Some(&low) = self.table.get(index) else {
            return 0.0;
        };
        let high = self.table.get(index + 1).copied().unwrap_or(0.0);
        let fraction = (position - index as f64) as f32;
        low + (high - low) * fraction
    }
}

/// The low-pass kernel at `x` input samples from its centre.
fn kernel(x: f64, cutoff: f64, half_width: f64) -> f64 {
    if x >= half_width {
        return 0.0;
    }
    let sinc = if x == 0.0 {
        1.0
    } else {
        let phase = 2.0 * PI * cutoff * x;
        phase.sin() / phase
    };
    // Blackman, centred: 1 at x = 0, 0 at the edges.
    let position = 0.5 + 0.5 * x / half_width;
    let window = 0.42 - 0.5 * (2.0 * PI * position).cos() + 0.08 * (4.0 * PI * position).cos();
    2.0 * cutoff * sinc * window
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(frequency: f64, rate: u32, seconds: f64) -> Vec<f32> {
        let count = (f64::from(rate) * seconds) as usize;
        (0..count)
            .map(|index| (2.0 * PI * frequency * index as f64 / f64::from(rate)).sin() as f32)
            .collect()
    }

    fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
        let mut resampler = Resampler::new(from, to).unwrap();
        let mut output = Vec::new();
        resampler.process(input, &mut output);
        resampler.flush(&mut output);
        output
    }

    fn rms(samples: &[f32]) -> f64 {
        let sum: f64 = samples.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
        (sum / samples.len() as f64).sqrt()
    }

    /// The middle, away from the edges where the kernel runs into silence.
    fn middle(samples: &[f32]) -> &[f32] {
        &samples[samples.len() / 4..samples.len() * 3 / 4]
    }

    #[test]
    fn keeps_one_output_per_step_of_input() {
        for (from, to) in [
            (48_000, 16_000),
            (44_100, 16_000),
            (8_000, 16_000),
            (16_000, 16_000),
        ] {
            let input = vec![0.25f32; from as usize];
            let output = resample(&input, from, to);
            let expected = f64::from(to);
            assert!(
                (output.len() as f64 - expected).abs() <= 1.0,
                "{from} → {to}: {} samples",
                output.len()
            );
        }
    }

    #[test]
    fn passes_a_constant_level_unchanged() {
        for from in [48_000, 44_100, 22_050, 16_000, 8_000] {
            let output = resample(&vec![0.5f32; from as usize / 2], from, 16_000);
            for &sample in middle(&output) {
                assert!((sample - 0.5).abs() < 0.002, "{from}: {sample}");
            }
        }
    }

    #[test]
    fn same_rate_is_exact() {
        let input = sine(440.0, 16_000, 0.1);
        let output = resample(&input, 16_000, 16_000);
        assert_eq!(output.len(), input.len());
        for (index, (a, b)) in input.iter().zip(&output).enumerate().skip(20) {
            assert!((a - b).abs() < 1e-5, "sample {index}: {a} vs {b}");
        }
    }

    #[test]
    fn keeps_speech_frequencies_and_matches_the_ideal_signal() {
        for (from, frequency) in [(48_000, 440.0), (44_100, 1_000.0), (48_000, 4_000.0)] {
            let output = resample(&sine(frequency, from, 0.5), from, 16_000);
            let ideal = sine(frequency, 16_000, 0.5);
            assert_eq!(output.len(), ideal.len(), "{frequency} Hz from {from}");
            let error: Vec<f32> = middle(&output)
                .iter()
                .zip(middle(&ideal))
                .map(|(a, b)| a - b)
                .collect();
            assert!(
                rms(&error) < 0.01,
                "{frequency} Hz from {from}: {}",
                rms(&error)
            );
        }
    }

    #[test]
    fn removes_what_would_fold_back_below_eight_kilohertz() {
        // 12 kHz would alias to 4 kHz at 16 kHz.
        let output = resample(&sine(12_000.0, 48_000, 0.5), 48_000, 16_000);
        assert!(rms(middle(&output)) < 0.01, "{}", rms(middle(&output)));
        let output = resample(&sine(10_000.0, 44_100, 0.5), 44_100, 16_000);
        assert!(rms(middle(&output)) < 0.01, "{}", rms(middle(&output)));
    }

    #[test]
    fn pieces_give_what_the_whole_gives() {
        let input = sine(700.0, 44_100, 0.3);
        let whole = resample(&input, 44_100, 16_000);
        let mut resampler = Resampler::new(44_100, 16_000).unwrap();
        let mut pieces = Vec::new();
        for piece in input.chunks(333) {
            resampler.process(piece, &mut pieces);
        }
        resampler.flush(&mut pieces);
        assert_eq!(pieces.len(), whole.len());
        for (a, b) in pieces.iter().zip(&whole) {
            assert!((a - b).abs() < 1e-6);
        }
    }

    #[test]
    fn refuses_a_rate_of_zero() {
        assert!(Resampler::new(0, 16_000).is_none());
        assert!(Resampler::new(48_000, 0).is_none());
    }

    #[test]
    fn holds_only_the_kernel_of_history() {
        let mut resampler = Resampler::new(48_000, 16_000).unwrap();
        let mut output = Vec::new();
        for _ in 0..100 {
            resampler.process(&[0.1; 4_800], &mut output);
        }
        assert!(resampler.history.len() < 4_800 + 2 * resampler.half_width as usize + 4);
    }
}
