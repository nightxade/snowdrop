//! How loud a voice note is along its length. Signal sends none, so every app works out its own.

use std::time::Duration;

/// Levels a finished waveform has at most.
const BINS: usize = 100;

/// Anything quieter, in dB, is silence.
const FLOOR: f64 = -60.0;

/// What is known of a sound once it was listened through.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wave {
    /// From silence (0) to as loud as can be (255). None if the sound is too long, or unreadable.
    pub levels: Vec<u8>,
    pub length: Option<Duration>,
}

/// How loud these samples are, from 0 to 255.
pub fn loudness(samples: &[f32]) -> u8 {
    let squares: f64 = samples.iter().map(|s| f64::from(*s).powi(2)).sum();
    #[allow(clippy::cast_precision_loss, reason = "a mean")]
    let mean = squares / samples.len().max(1) as f64;
    level(mean)
}

fn level(power: f64) -> u8 {
    if power <= 0.0 {
        return 0;
    }
    let above = (10.0 * power.log10() - FLOOR) / -FLOOR;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "from 0 to 255"
    )]
    let level = (above.clamp(0.0, 1.0) * 255.0).round() as u8;
    level
}

/// Takes any number of samples and keeps no more than [`BINS`] sums: once they are all in use, each
/// two become one that covers twice as many.
#[derive(Clone, Debug)]
pub struct Levels {
    bins: Vec<Bin>,
    /// Samples in a full one.
    size: u64,
}

#[derive(Clone, Copy, Debug, Default)]
struct Bin {
    squares: f64,
    samples: u64,
}

impl Default for Levels {
    fn default() -> Self {
        Self {
            bins: Vec::new(),
            size: 1,
        }
    }
}

impl Levels {
    pub fn push(&mut self, samples: &[f32]) {
        for sample in samples {
            if self.bins.last().is_none_or(|bin| bin.samples >= self.size) {
                if self.bins.len() >= BINS {
                    self.halve();
                } else {
                    self.bins.push(Bin::default());
                }
            }
            if let Some(bin) = self.bins.last_mut() {
                bin.squares += f64::from(*sample).powi(2);
                bin.samples += 1;
            }
        }
    }

    fn halve(&mut self) {
        let two = |two: &[Bin]| Bin {
            squares: two.iter().map(|bin| bin.squares).sum(),
            samples: two.iter().map(|bin| bin.samples).sum(),
        };
        self.bins = self.bins.chunks(2).map(two).collect();
        self.size *= 2;
    }

    /// The levels so far.
    pub fn finish(&self) -> Vec<u8> {
        #[allow(clippy::cast_precision_loss, reason = "a mean")]
        let mean = |bin: &Bin| bin.squares / bin.samples as f64;
        self.bins.iter().map(|bin| level(mean(bin))).collect()
    }
}

/// The levels as so many bars, each from 0 to 1.
pub fn bars(levels: &[u8], count: usize) -> Vec<f64> {
    if levels.is_empty() {
        return vec![0.0; count];
    }
    let edge = |bar: usize| bar * levels.len() / count;
    #[allow(clippy::cast_precision_loss, reason = "a mean of a few")]
    let bar = |at: usize| {
        let from = edge(at);
        let covered = &levels[from..edge(at + 1).max(from + 1)];
        let sum: f64 = covered.iter().map(|level| f64::from(*level)).sum();
        sum / covered.len() as f64 / 255.0
    };
    (0..count).map(bar).collect()
}
