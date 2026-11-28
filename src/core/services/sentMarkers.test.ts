import { describe, expect, it } from 'vitest';
import { createMemoryStorage } from '@/core/persistence';
import { withFrozenPrototype } from '@/test/frozenPrototype';
import { SENT_MARKERS_KEY_PREFIX, SentMarkers } from './sentMarkers';

const KEY = `${SENT_MARKERS_KEY_PREFIX}:demo`;

describe('SentMarkers', () => {
  it('remembers and forgets a marker', () => {
    const markers = new SentMarkers(createMemoryStorage(), () => 'demo');
    markers.set('n1', { sentAt: 5 });
    expect(markers.get('n1')).toEqual({ sentAt: 5 });
    markers.clear('n1');
    expect(markers.get('n1')).toBeUndefined();
  });

  it('reads stored keys that Object.prototype already has, under a frozen prototype', () => {
    const storage = createMemoryStorage({
      [KEY]: JSON.stringify({ v: 1, data: { constructor: { sentAt: 7 }, other: { sentAt: 8 } } }),
    });
    const markers = new SentMarkers(storage, () => 'demo');
    withFrozenPrototype(() => {
      expect(markers.get('constructor')).toEqual({ sentAt: 7 });
      expect(markers.get('other')).toEqual({ sentAt: 8 });
      // An inherited property is not a marker.
      expect(markers.get('toString')).toBeUndefined();
    });
  });
});
