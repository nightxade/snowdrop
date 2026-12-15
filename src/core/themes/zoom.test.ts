import { describe, expect, it } from 'vitest';
import {
  effectiveZoom,
  FONT_SIZES,
  nearestFontSize,
  nearestZoom,
  stepZoom,
  ZOOM_BASE,
  ZOOM_STEPS,
  zoomPercent,
} from './zoom';

describe('the zoom base scale', () => {
  it('renders the new 100% as the old 90%', () => {
    expect(ZOOM_BASE).toBe(0.9);
    expect(effectiveZoom(1)).toBe(0.9);
  });

  it('multiplies the stored zoom without floating-point noise', () => {
    expect(effectiveZoom(1.1)).toBe(0.99);
    expect(effectiveZoom(1.25)).toBe(1.125);
    expect(effectiveZoom(2)).toBe(1.8);
    expect(effectiveZoom(0.67)).toBe(0.603);
  });

  it('names a stored zoom as a whole percent', () => {
    expect(zoomPercent(1)).toBe(100);
    expect(zoomPercent(0.67)).toBe(67);
    expect(zoomPercent(1.1)).toBe(110);
  });
});

describe('the zoom steps', () => {
  it('are the agreed set, ascending, with the default among them', () => {
    expect([...ZOOM_STEPS].map(zoomPercent)).toEqual([
      67, 75, 80, 90, 100, 110, 125, 150, 175, 200,
    ]);
    expect(ZOOM_STEPS).toContain(1);
  });

  it('steps up and down one at a time, and stops at the ends', () => {
    expect(stepZoom(1, 1)).toBe(1.1);
    expect(stepZoom(1, -1)).toBe(0.9);
    expect(stepZoom(2, 1)).toBe(2);
    expect(stepZoom(0.67, -1)).toBe(0.67);
  });

  it('walks the whole list', () => {
    let zoom: number = ZOOM_STEPS[0];
    const seen = [zoom];
    for (let i = 0; i < ZOOM_STEPS.length; i++) {
      zoom = stepZoom(zoom, 1);
      seen.push(zoom);
    }
    expect([...new Set(seen)]).toEqual([...ZOOM_STEPS]);
  });

  it('shows a stored value that is not a step as the nearest step', () => {
    expect(nearestZoom(1)).toBe(1);
    expect(nearestZoom(1.2)).toBe(1.25);
    expect(nearestZoom(0.85)).toBe(0.8);
    expect(nearestZoom(0.95)).toBe(0.9);
    expect(nearestZoom(3)).toBe(2);
    expect(nearestZoom(0.2)).toBe(0.67);
  });

  it('steps from the nearest step', () => {
    // 0.95 reads as 90%: in goes to 100%, out to 80%.
    expect(stepZoom(0.95, 1)).toBe(1);
    expect(stepZoom(0.95, -1)).toBe(0.8);
    expect(stepZoom(1.2, 1)).toBe(1.5);
    expect(stepZoom(3, -1)).toBe(1.75);
  });
});

describe('the font sizes', () => {
  it('are the agreed set and include the default', () => {
    expect([...FONT_SIZES]).toEqual([12, 13, 14, 15, 16, 17, 18, 20, 24]);
    expect(FONT_SIZES).toContain(15);
  });

  it('show a stored size that is not one of them as the nearest', () => {
    expect(nearestFontSize(15)).toBe(15);
    expect(nearestFontSize(19)).toBe(18);
    expect(nearestFontSize(22)).toBe(20);
    expect(nearestFontSize(30)).toBe(24);
  });
});
