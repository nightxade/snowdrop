/**
 * Zoom and text size, as the Appearance page, the zoom keys and the engine share them.
 *
 * The stored `appearance.zoom` is the number the user sees (1 = "100%"); the page is scaled by that
 * times `ZOOM_BASE`, so the user-facing 100% is what used to be 90% (DECISIONS H18b).
 */

/** The scale under the user's zoom: 100% in the UI renders as the old 90%. */
export const ZOOM_BASE = 0.9;

/**
 * The zoom steps (Appearance, Ctrl+=, Ctrl+-, Ctrl+wheel): the browser set from 67% to 200%, without the
 * 25/33/50% steps nobody reads at, and without the 250% and up that no window this app is laid out for
 * can hold. 80% and 110% stay because small steps either side of 100% are what people adjust by.
 */
export const ZOOM_STEPS = [0.67, 0.75, 0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2] as const;

export const ZOOM_MIN = ZOOM_STEPS[0];
export const ZOOM_MAX = ZOOM_STEPS[ZOOM_STEPS.length - 1] as number;

/**
 * The message text sizes (px; default 15): one pixel apart through the range people read at, then two
 * and six pixels apart for the large sizes, where a single pixel is no change worth a menu entry.
 */
export const FONT_SIZES = [12, 13, 14, 15, 16, 17, 18, 20, 24] as const;

/** The step (of a sorted list) nearest `value`; the lower one on a tie. */
function nearest<T extends number>(steps: readonly T[], value: number): T {
  let best = steps[0] as T;
  for (const s of steps) if (Math.abs(s - value) < Math.abs(best - value) - 1e-9) best = s;
  return best;
}

/** The zoom the page is actually scaled by (the CSS `zoom`), rounded so 1.1 gives 0.99, not 0.9900000000000001. */
export function effectiveZoom(zoom: number): number {
  return Math.round(zoom * ZOOM_BASE * 10000) / 10000;
}

/** 1.25 → 125. */
export function zoomPercent(zoom: number): number {
  return Math.round(zoom * 100);
}

/** The step a stored zoom shows as (a hand-edited 0.95 reads as 90%); the stored value keeps working. */
export function nearestZoom(zoom: number): number {
  return nearest(ZOOM_STEPS, zoom);
}

/** One step up (1) or down (-1) from the step nearest `current`; the end of the list stays put. */
export function stepZoom(current: number, direction: 1 | -1): number {
  const i = ZOOM_STEPS.indexOf(nearestZoom(current) as (typeof ZOOM_STEPS)[number]);
  const next = Math.min(ZOOM_STEPS.length - 1, Math.max(0, i + direction));
  return ZOOM_STEPS[next] as number;
}

/** The size a stored text size shows as in the dropdown. */
export function nearestFontSize(size: number): number {
  return nearest(FONT_SIZES, size);
}
