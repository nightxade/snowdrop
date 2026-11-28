/**
 * G4: signal-cli keeps an attachment backfill request pending longer than the UI waits for it, so a
 * Retry after the UI gave up resends. The two numbers live in two languages; this reads the patch's.
 */
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { ATTACHMENT_BACKFILL_TIMEOUT_MS } from './useAttachmentUrl';

describe('attachment backfill timing (G4)', () => {
  const patch = readFileSync(
    join(process.cwd(), 'patches', 'signal-cli', '0014-attachment-backfill.patch'),
    'utf8',
  );

  it('keeps a request pending in signal-cli for longer than the UI waits, and not for ever', () => {
    const match = /MAX_AGE_MILLIS = TimeUnit\.MINUTES\.toMillis\((\d+)\)/u.exec(patch);
    expect(match, 'the patch names the pending window').not.toBeNull();
    const pendingMs = Number(match?.[1]) * 60_000;
    expect(pendingMs).toBeGreaterThan(ATTACHMENT_BACKFILL_TIMEOUT_MS);
    expect(pendingMs).toBeLessThanOrEqual(10 * 60_000);
  });

  it('is two minutes in the UI, as the patch documents', () => {
    expect(ATTACHMENT_BACKFILL_TIMEOUT_MS).toBe(2 * 60_000);
    expect(patch).toMatch(/gives up waiting after 2 minutes \(ATTACHMENT_BACKFILL_TIMEOUT_MS\)/u);
  });
});
