/**
 * G5: the launch flags and temp folder signal-cli ships with, read from the patches that set them.
 * A flag lost in a re-squash would otherwise only show as a daemon that runs out of memory on a
 * large attachment.
 */
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

const patch = (name: string) =>
  readFileSync(join(process.cwd(), 'patches', 'signal-cli', name), 'utf8');

describe('signal-cli memory limits (G5)', () => {
  const jvm = patch('0015-jvm-footprint.patch');
  const added = jvm
    .split('\n')
    .filter((l) => l.startsWith('+') && !l.startsWith('+++'))
    .filter((l) => !l.trim().slice(1).trim().startsWith('//'))
    .join('\n');

  it('caps the heap by a share of the machine RAM, never a fixed size', () => {
    expect(added).toContain('"-XX:MaxRAMPercentage=50"');
    expect(added).not.toMatch(/-Xmx/u);
    expect(added).not.toMatch(/MaxHeapSize/u);
  });

  it('returns idle memory with periodic G1 cycles', () => {
    expect(added).toMatch(/"-XX:G1PeriodicGCInterval=\d+"/u);
  });

  it('streams attachments into a private folder under the config dir, never /tmp', () => {
    const streamed = patch('0025-streamed-get-attachment.patch');
    expect(streamed).toContain('IOUtils.setPrivateTempDir(new File(settingsPath, "snowdrop-tmp"))');
    expect(streamed).toContain('(mode 0700)');
  });
});
