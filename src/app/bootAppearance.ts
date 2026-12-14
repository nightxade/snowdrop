/**
 * Themes the pre-unlock screens (setup/unlock/unavailable) before any vault is open.
 *
 * - The browser build, and the desktop app until it has read its config folder, use
 *   `APPEARANCE_BOOT_KEY`: the plaintext `{ themeId, density }` mirror kept for exactly this
 *   (docs/ENCRYPTION.md, "Web cache"; `core/persistence/hydratedKeyValue.ts`).
 * - The desktop app then reads the config tier (docs/ENCRYPTION.md, "Two tiers"): plain files that
 *   need no vault key, so the unlock screen paints in the user's real look, accent, custom theme
 *   and CSS included, instead of flashing the default one.
 */
import type { ConfigTierPort } from '@/core/configTier';
import { createLogger } from '@/core/lib';
import { APPEARANCE_BOOT_KEY, defaultStorage } from '@/core/persistence';
import { defaultSettings } from '@/core/stores';
import {
  applyAppearance,
  BUILTIN_THEMES,
  parseThemeJson,
  sanitizeUserCss,
  toTheme,
  type ThemeDocument,
} from '@/core/themes';
import { parseConfigJson } from './configTier/configFile';

const log = createLogger('app');

export function applyBootAppearance(document: ThemeDocument): void {
  const settings = defaultSettings();
  const defaults = settings.appearance;
  let boot: { themeId: string; density: string; shell: string } = defaults;
  try {
    const raw = defaultStorage().getItem(APPEARANCE_BOOT_KEY);
    if (raw) {
      const parsed = JSON.parse(raw) as { themeId?: unknown; density?: unknown; shell?: unknown };
      boot = {
        themeId: typeof parsed.themeId === 'string' ? parsed.themeId : defaults.themeId,
        density: typeof parsed.density === 'string' ? parsed.density : defaults.density,
        shell: typeof parsed.shell === 'string' ? parsed.shell : defaults.shell,
      };
    }
  } catch {
    // Malformed boot mirror: fall back to defaults rather than block the screen.
    boot = defaults;
  }
  applyAppearance(document, {
    ...defaults,
    customCss: settings.customCss,
    themeId: boot.themeId,
    density: boot.density === 'compact' ? 'compact' : 'comfortable',
    shell: boot.shell === 'tui' ? 'tui' : 'standard',
  });
}

/**
 * Paints from the config folder, when there is a readable `config.json`. A missing folder, an
 * unreadable or a bad `config.json` leaves what `applyBootAppearance` painted. A theme `config.json`
 * names that has no (valid) file is Dusk.
 */
export async function applyConfigBootAppearance(
  document: ThemeDocument,
  port: ConfigTierPort,
): Promise<void> {
  try {
    const snapshot = await port.read();
    const config = snapshot.config;
    if (config.error !== null || config.text === null) return;
    const { data } = parseConfigJson(config.text);
    const themes = Object.values(snapshot.themes).flatMap((entry) => {
      if (entry.error !== null || entry.text === null) return [];
      const result = parseThemeJson(entry.text);
      return result.ok ? [toTheme(result.theme)] : [];
    });
    const known = (id: string): boolean =>
      BUILTIN_THEMES.some((t) => t.id === id) || themes.some((t) => t.id === id);
    const themeId = known(data.appearance.themeId) ? data.appearance.themeId : null;
    applyAppearance(document, {
      ...data.appearance,
      themeId: themeId ?? defaultSettings().appearance.themeId,
      customCss:
        snapshot.css.error === null && snapshot.css.text !== null
          ? sanitizeUserCss(snapshot.css.text).css
          : '',
      extraThemes: themes,
    });
  } catch (error) {
    // The look is best effort here: the booted app reads the folder again and says what is wrong.
    log.warn('could not read the config folder for the unlock screen', error);
  }
}
