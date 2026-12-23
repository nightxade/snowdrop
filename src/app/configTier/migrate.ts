/**
 * First run of the config tier on a desktop that already has settings: moves the config-tier
 * keys out of the encrypted store into the config folder (docs/agents/ENCRYPTION.md, "Two tiers").
 *
 * Safe to interrupt and idempotent, by order:
 *  1. themes and custom.css are written first (only where no file by that id or name exists);
 *  2. config.json is written last, so its existence means the rest is there;
 *  3. everything is read back and checked;
 *  4. only then are the config keys dropped from the encrypted store.
 * An interruption at any point leaves the encrypted store whole, and the next run carries on: if
 * config.json is already there with the same values it just finishes step 4 without a word.
 *
 * A config.json that is already there (a dotfiles repo) wins: its values replace the stored ones,
 * once, with a notice. Nothing is lost on the way: a theme or custom CSS the files lack is still
 * carried across.
 */
import { isRecord, type KeyValueStorage } from '@/core/persistence';
import {
  createSettingsSchema,
  selectPrivateSettingsData,
  settingsSchema,
  splitSettings,
  type SettingsParseOptions,
} from '@/core/stores';
import { exportTheme, parseThemeJson } from '@/core/themes';
import { loadVersioned } from '@/core/persistence';
import {
  NO_EXTRA,
  parseConfigJson,
  serializeConfigJson,
  stable,
  type ConfigSections,
} from './configFile';
import { CONFIG_REL, CSS_REL, themeRel, type ConfigSnapshot, type ConfigTierPort } from './types';

export interface PrepareOptions {
  port: ConfigTierPort;
  storage: KeyValueStorage;
  schemaOptions?: SettingsParseOptions;
}

export interface PrepareResult {
  /** The files as they are now: what the window boots from. */
  snapshot: ConfigSnapshot;
  /** One-time notices to show once the window is up. */
  notices: string[];
}

const CONFIG_KEYS = [
  'appearance',
  'notifications',
  'behaviour',
  'keybinds',
  'customCss',
  'quickCss',
  'customThemes',
];

/** Whether the encrypted settings still hold any config-tier key. */
export function hasLegacyConfigKeys(storage: KeyValueStorage): boolean {
  const raw = storage.getItem(settingsSchema.key);
  if (raw === null) return false;
  try {
    const envelope: unknown = JSON.parse(raw);
    const data = isRecord(envelope) ? envelope.data : null;
    if (!isRecord(data)) return false;
    if (CONFIG_KEYS.some((k) => k in data)) return true;
    return (
      isRecord(data.plugins) &&
      Object.values(data.plugins).some((p) => isRecord(p) && 'enabled' in p)
    );
  } catch {
    return false;
  }
}

function themeIds(snapshot: ConfigSnapshot): Set<string> {
  const ids = new Set<string>();
  for (const entry of Object.values(snapshot.themes)) {
    if (entry.text === null) continue;
    const result = parseThemeJson(entry.text);
    if (result.ok) ids.add(result.theme.id);
  }
  return ids;
}

async function flushStorage(storage: KeyValueStorage): Promise<void> {
  const flush = (storage as { flush?: () => Promise<void> }).flush;
  if (typeof flush === 'function') await flush.call(storage);
}

export async function prepareConfigTier({
  port,
  storage,
  schemaOptions,
}: PrepareOptions): Promise<PrepareResult> {
  const before = await port.read();
  if (!hasLegacyConfigKeys(storage)) return { snapshot: before, notices: [] };

  if (before.config.raw !== null && before.config.error !== null) {
    return {
      snapshot: before,
      notices: [
        `${CONFIG_REL} ${before.config.error}. Snowdrop keeps your settings stored in the app until it is fixed.`,
      ],
    };
  }

  const legacy = loadVersioned(storage, createSettingsSchema(schemaOptions));
  const { config } = splitSettings(legacy);
  const wanted: ConfigSections = {
    appearance: config.appearance,
    notifications: config.notifications,
    behaviour: config.behaviour,
    keybinds: config.keybinds,
    pluginEnabled: config.pluginEnabled,
  };
  const hasFile = before.config.raw !== null;

  // 1. Themes and CSS the files do not have yet.
  const haveIds = themeIds(before);
  const wroteThemes: string[] = [];
  for (const theme of config.customThemes) {
    if (haveIds.has(theme.id)) continue;
    const plain = `${theme.id}.json`;
    const file = plain in before.themes ? `${theme.id}-theme.json` : plain;
    await port.write(themeRel(file), exportTheme(theme), null);
    wroteThemes.push(theme.id);
  }
  let wroteCss = false;
  if (config.customCss !== '' && before.css.raw === null) {
    await port.write(CSS_REL, config.customCss, null);
    wroteCss = true;
  }
  // 2. config.json last.
  if (!hasFile) await port.write(CONFIG_REL, serializeConfigJson(wanted, NO_EXTRA), null);

  // 3. Read back.
  const after = await port.read();
  const parsed =
    after.config.text !== null && after.config.error === null
      ? parseConfigJson(after.config.text)
      : null;
  const ids = themeIds(after);
  const verified =
    parsed !== null &&
    (hasFile || stable(parsed.data) === stable(wanted)) &&
    (!wroteCss || after.css.text === config.customCss) &&
    wroteThemes.every((id) => ids.has(id));
  if (!verified) {
    return {
      snapshot: after,
      notices: [
        'Snowdrop could not move your settings to its config folder (the files did not read back correctly), so they stay where they were.',
      ],
    };
  }

  // 4. Only now drop the config keys from the encrypted store.
  storage.setItem(
    settingsSchema.key,
    JSON.stringify({ v: settingsSchema.version, data: selectPrivateSettingsData(legacy) }),
  );
  await flushStorage(storage);

  const notices: string[] = [];
  if (hasFile && stable(parsed.data) !== stable(wanted)) {
    notices.push(
      'Snowdrop found an existing config.json in its config folder. Its settings replaced the ones Snowdrop had stored.',
    );
  }
  return { snapshot: after, notices };
}
