//! Safe five-band peaking equalizer for the native Symphonia/CPAL path.
//! Gains are clamped to +-12 dB, coefficients stay finite, and output is clamped to [-1, 1].

use std::f32::consts::PI;

pub const BAND_FREQUENCIES: [f32; 5] = [60.0, 230.0, 910.0, 3600.0, 14000.0];
pub const BAND_Q: f32 = 1.0;
pub const MAX_GAIN_DB: i8 = 12;

#[derive(Clone, Debug)]
struct Band {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: [f32; 2],
    z2: [f32; 2],
}

impl Band {
    fn flat() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1: [0.0; 2],
            z2: [0.0; 2],
        }
    }

    fn peaking(sample_rate: f32, frequency: f32, gain_db: f32) -> Option<Self> {
        if !sample_rate.is_finite()
            || sample_rate <= 0.0
            || frequency <= 0.0
            || frequency >= sample_rate / 2.0
            || gain_db == 0.0
        {
            return None;
        }
        let a = 10.0_f32.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * frequency / sample_rate;
        let alpha = w0.sin() / (2.0 * BAND_Q);
        let a0 = 1.0 + alpha / a;
        if !a0.is_finite() || a0.abs() < f32::EPSILON {
            return None;
        }
        let b0 = (1.0 + alpha * a) / a0;
        let b1 = (-2.0 * w0.cos()) / a0;
        let b2 = (1.0 - alpha * a) / a0;
        let a1 = (-2.0 * w0.cos()) / a0;
        let a2 = (1.0 - alpha / a) / a0;
        if [b0, b1, b2, a1, a2].iter().any(|value| !value.is_finite()) {
            return None;
        }
        Some(Self {
            b0,
            b1,
            b2,
            a1,
            a2,
            z1: [0.0; 2],
            z2: [0.0; 2],
        })
    }

    fn process(&mut self, channel: usize, sample: f32) -> f32 {
        let channel = channel.min(1);
        let x = if sample.is_finite() { sample } else { 0.0 };
        let y = self.b0 * x + self.z1[channel];
        self.z1[channel] = self.b1 * x - self.a1 * y + self.z2[channel];
        self.z2[channel] = self.b2 * x - self.a2 * y;
        if y.is_finite() {
            y
        } else {
            self.z1[channel] = 0.0;
            self.z2[channel] = 0.0;
            0.0
        }
    }
}

#[derive(Clone, Debug)]
pub struct Equalizer {
    sample_rate: f32,
    channels: usize,
    bands: [Band; 5],
    active: bool,
}

impl Equalizer {
    pub fn new(sample_rate: u32, channels: usize, gains: [i8; 5]) -> Self {
        let mut eq = Self {
            sample_rate: sample_rate as f32,
            channels: channels.clamp(1, 2),
            bands: [
                Band::flat(),
                Band::flat(),
                Band::flat(),
                Band::flat(),
                Band::flat(),
            ],
            active: false,
        };
        eq.set_gains(gains);
        eq
    }

    pub fn set_gains(&mut self, gains: [i8; 5]) {
        let clamped = gains.map(|gain| gain.clamp(-MAX_GAIN_DB, MAX_GAIN_DB));
        self.active = false;
        for (index, band) in self.bands.iter_mut().enumerate() {
            let gain = clamped[index] as f32;
            if gain == 0.0 {
                *band = Band::flat();
                continue;
            }
            match Band::peaking(self.sample_rate, BAND_FREQUENCIES[index], gain) {
                Some(filtered) => {
                    *band = filtered;
                    self.active = true;
                }
                None => {
                    *band = Band::flat();
                }
            }
        }
    }

    /// Process one sample at its interleaved index, maintaining channel alignment after a seek.
    pub fn process_sample(&mut self, index: usize, sample: f32) -> f32 {
        if !self.active {
            return if sample.is_finite() {
                sample.clamp(-1.0, 1.0)
            } else {
                0.0
            };
        }
        let channel = index % self.channels;
        let mut value = if sample.is_finite() { sample } else { 0.0 };
        for band in self.bands.iter_mut() {
            value = band.process(channel, value);
        }
        value.clamp(-1.0, 1.0)
    }

    /// Test helper for processing complete interleaved buffers.
    #[cfg(test)]
    fn process_interleaved(&mut self, samples: &mut [f32]) {
        if !self.active {
            return;
        }
        for (index, sample) in samples.iter_mut().enumerate() {
            *sample = self.process_sample(index, *sample);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(frequency: f32, sample_rate: f32, frames: usize, amplitude: f32) -> Vec<f32> {
        (0..frames)
            .map(|frame| {
                let value = amplitude * (2.0 * PI * frequency * frame as f32 / sample_rate).sin();
                (value, value)
            })
            .flat_map(|(left, right)| [left, right])
            .collect()
    }

    fn peak(samples: &[f32]) -> f32 {
        samples
            .iter()
            .skip(4000)
            .fold(0.0_f32, |max, value| max.max(value.abs()))
    }

    #[test]
    fn flat_preset_passes_samples_through_unchanged() {
        let mut eq = Equalizer::new(48_000, 2, [0; 5]);
        let original = sine(100.0, 48_000.0, 1000, 0.5);
        let mut processed = original.clone();
        eq.process_interleaved(&mut processed);
        assert_eq!(processed, original);
    }

    #[test]
    fn bass_preset_boosts_low_band_more_than_high_band() {
        let gains = [6, 4, 1, -1, -2];
        let mut low = Equalizer::new(48_000, 2, gains);
        let mut bass = sine(60.0, 48_000.0, 8000, 0.2);
        low.process_interleaved(&mut bass);
        let mut high = Equalizer::new(48_000, 2, gains);
        let mut treble = sine(3000.0, 48_000.0, 8000, 0.2);
        high.process_interleaved(&mut treble);
        assert!(peak(&bass) > 0.3);
        assert!(peak(&bass) > peak(&treble));
    }

    #[test]
    fn large_boost_and_noise_stay_clamped_and_finite() {
        let mut eq = Equalizer::new(48_000, 2, [12; 5]);
        let mut samples = sine(230.0, 48_000.0, 4000, 0.9);
        samples[0] = f32::NAN;
        samples[1] = f32::INFINITY;
        eq.process_interleaved(&mut samples);
        assert!(samples
            .iter()
            .all(|sample| sample.is_finite() && sample.abs() <= 1.0));
    }

    #[test]
    fn band_above_nyquist_is_safely_ignored() {
        let mut eq = Equalizer::new(22_050, 1, [0, 0, 0, 0, 12]);
        let original = sine(440.0, 22_050.0, 512, 0.4);
        let mut mono: Vec<f32> = original.iter().step_by(2).copied().collect();
        let before = mono.clone();
        eq.process_interleaved(&mut mono);
        assert_eq!(mono, before);
    }
}
