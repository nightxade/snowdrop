/**
 * A file or link dropped outside every drop zone is cancelled (no navigation); what a drop zone
 * handled, and text dropped into a text field, is left alone.
 */
import { afterEach, describe, expect, it } from 'vitest';
import { blockStrayDrops } from './strayDrops';

let remove: (() => void) | null = null;
afterEach(() => {
  remove?.();
  remove = null;
  document.body.replaceChildren();
});

function dragEvent(type: 'dragover' | 'drop', types: string[]): DragEvent {
  const event = new Event(type, { bubbles: true, cancelable: true });
  Object.defineProperty(event, 'dataTransfer', { value: { types, files: [], dropEffect: 'copy' } });
  return event as DragEvent;
}

const fire = (target: Element, type: 'dragover' | 'drop', types: string[]) => {
  const event = dragEvent(type, types);
  target.dispatchEvent(event);
  return event;
};

describe('blockStrayDrops', () => {
  it('cancels a dropped file and a dropped link over the page', () => {
    remove = blockStrayDrops(document);
    for (const types of [['Files'], ['text/uri-list', 'text/plain'], ['text/x-moz-url']]) {
      expect(fire(document.body, 'drop', types).defaultPrevented, types.join()).toBe(true);
      const over = fire(document.body, 'dragover', types);
      expect(over.defaultPrevented, types.join()).toBe(true);
      expect(over.dataTransfer?.dropEffect).toBe('none');
    }
  });

  it('leaves what a drop zone already handled alone', () => {
    remove = blockStrayDrops(document);
    const zone = document.createElement('div');
    zone.addEventListener('dragover', (e) => {
      e.preventDefault();
      const transfer = e.dataTransfer;
      if (transfer) transfer.dropEffect = 'copy';
    });
    document.body.append(zone);
    const over = fire(zone, 'dragover', ['Files']);
    expect(over.defaultPrevented).toBe(true);
    expect(over.dataTransfer?.dropEffect).toBe('copy');
  });

  it('ignores drags that carry neither files nor links, and text dropped into a field', () => {
    remove = blockStrayDrops(document);
    expect(fire(document.body, 'drop', ['text/plain']).defaultPrevented).toBe(false);
    expect(
      fire(document.body, 'drop', ['application/x-snowdrop-conversation']).defaultPrevented,
    ).toBe(false);
    const field = document.createElement('textarea');
    document.body.append(field);
    expect(fire(field, 'drop', ['text/uri-list', 'text/plain']).defaultPrevented).toBe(false);
    // A file is never taken by a text field.
    expect(fire(field, 'drop', ['Files']).defaultPrevented).toBe(true);
  });

  it('stops guarding once removed', () => {
    remove = blockStrayDrops(document);
    remove();
    remove = null;
    expect(fire(document.body, 'drop', ['Files']).defaultPrevented).toBe(false);
  });
});
