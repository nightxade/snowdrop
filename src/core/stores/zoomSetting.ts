import { stepZoom, zoomPercent } from '@/core/themes/zoom';
import type { SettingsStore } from './settings';
import type { UiStore } from './ui';

/**
 * Moves the Zoom setting one step in (1) or out (-1), or back to 100% (0), and flashes the level.
 * The zoom keys, the command palette and Ctrl+wheel all go through this one place.
 */
export function stepZoomSetting(
  stores: { settings: SettingsStore; ui: UiStore },
  direction: 1 | -1 | 0,
): void {
  const settings = stores.settings.getState();
  const next = direction === 0 ? 1 : stepZoom(settings.appearance.zoom, direction);
  settings.update('appearance', { zoom: next });
  stores.ui.getState().showZoomNotice(zoomPercent(next));
}
