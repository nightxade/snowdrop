import { afterEach, expect, it, vi } from 'vitest';
import { markViewportUnits } from './viewportUnits';

afterEach(() => {
  vi.restoreAllMocks();
  document.documentElement.removeAttribute('data-viewport-units-zoomed');
});

function boxHeight(px: number) {
  vi.spyOn(HTMLElement.prototype, 'offsetHeight', 'get').mockReturnValue(px);
}

it('marks an engine whose window units already follow the zoom', () => {
  boxHeight(window.innerHeight / 4);
  markViewportUnits(document);
  expect(document.documentElement.hasAttribute('data-viewport-units-zoomed')).toBe(true);
  expect(document.documentElement.children).toHaveLength(2); // the probe is gone
});

it('leaves an engine whose window units ignore the zoom alone', () => {
  boxHeight(window.innerHeight);
  markViewportUnits(document);
  expect(document.documentElement.hasAttribute('data-viewport-units-zoomed')).toBe(false);
});

it('changes nothing where there is no layout to measure', () => {
  boxHeight(0);
  markViewportUnits(document);
  expect(document.documentElement.hasAttribute('data-viewport-units-zoomed')).toBe(false);
});
