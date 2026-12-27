/** The waveform of a voice note, from its samples to its bars. */
import { test } from 'vitest';
import { barsOf, WaveformBuilder } from '@/ui/features/chat/voice/waveform';
import { golden, Random } from './golden';

interface Clip {
  /** Stretches of a wave, each so many samples long and so loud. */
  parts: { samples: number; loud: number }[];
  bars: number;
}

test('waveforms', () => {
  const random = new Random(11);
  const part = () => ({
    samples: random.pick([0, 1, 7, 60, 1000, 20_000]),
    loud: random.pick([0, 0.0005, 0.004, 0.06, 0.3, 1]),
  });
  const inputs: Clip[] = Array.from({ length: 60 }, () => ({
    parts: random.list(0, 6, part),
    bars: random.pick([1, 47, 64, 150]),
  }));
  golden('view', 'waveforms', inputs, ({ parts, bars }) => {
    const builder = new WaveformBuilder();
    for (const { samples, loud } of parts) {
      builder.push(Float32Array.from({ length: samples }, (_, i) => (i % 5 === 0 ? -loud : loud)));
    }
    const levels = builder.collect();
    return { levels, bars: barsOf(levels, bars) };
  });
});
