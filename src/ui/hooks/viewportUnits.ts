const ATTRIBUTE = 'data-viewport-units-zoomed';
/** Far from 1, so the two behaviours cannot be mistaken for each other at any Zoom setting. */
const PROBE_ZOOM = 4;

/**
 * Engines disagree on what `100vh` is inside a zoomed box: WebKitGTK 2.54 gives the window's height
 * before the zoom scales it, 2.52 (Ubuntu 24.04) has already divided it by the zoom. This measures
 * which it is and marks the root, for `--snowdrop-vh` and `--snowdrop-vw` in global.css. Run once at startup.
 */
export function markViewportUnits(doc: Document): void {
  const root = doc.documentElement;
  const probe = doc.createElement('div');
  probe.style.cssText = `position:fixed;visibility:hidden;height:100vh;zoom:${PROBE_ZOOM}`;
  root.append(probe);
  const height = probe.offsetHeight;
  probe.remove();
  const windowHeight = doc.defaultView?.innerHeight ?? 0;
  root.toggleAttribute(ATTRIBUTE, height > 0 && height < windowHeight * 0.75);
}
