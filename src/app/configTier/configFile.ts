/**
 * `config.json`: the config-tier settings as a plain, versioned file
 * (docs/agents/ENCRYPTION.md, "Two tiers"). Themes live in `themes/*.json` and custom CSS in
 * `custom.css`; neither is in this file.
 *
 * The file is read as untrusted input: every field is checked like a stored setting, a field that
 * fails falls back to its default, keys this version does not know are kept (and written back),
 * and a key that used to exist and no longer does is ignored with a note.
 */
import { emptyRecord, isRecord } from '@/core/persistence';
import {
  parseAppearance,
  parseBehaviour,
  parseKeybinds,
  parseNotifications,
  type ConfigData,
} from '@/core/stores';

export const CONFIG_VERSION = 1;

/** The part of `ConfigData` that lives in config.json. */
export type ConfigSections = Pick<
  ConfigData,
  'appearance' | 'notifications' | 'behaviour' | 'keybinds' | 'pluginEnabled'
>;

const SECTIONS = ['appearance', 'notifications', 'behaviour'] as const;
type SectionName = (typeof SECTIONS)[number];

/** What the file held that this version does not manage, to be written back as it was. */
export interface ConfigExtra {
  top: Record<string, unknown>;
  sections: Record<SectionName, Record<string, unknown>>;
}

export const NO_EXTRA: ConfigExtra = {
  top: {},
  sections: { appearance: {}, notifications: {}, behaviour: {} },
};

export interface ParsedConfig {
  data: ConfigSections;
  extra: ConfigExtra;
  /** Things worth telling the user: ignored keys, a newer file. */
  notes: string[];
}

/** Keys that used to be settings and no longer are, with what replaced them. */
const STALE: Record<string, string> = {
  'appearance.fontScale': 'replaced by appearance.fontSize',
  'appearance.density': 'there is one message layout now',
  'appearance.showAvatarsInCompact':
    'replaced by appearance.showAvatars (its value was carried over)',
};

/** Settings that are not config-tier: themes and CSS have their own files, the rest is private. */
const NOT_CONFIG: Record<string, string> = {
  connection: 'is private and is never read from a file',
  customCss: 'lives in custom.css',
  customThemes: 'live in the themes folder',
};

const MANAGED_TOP = new Set(['version', ...SECTIONS, 'keybinds', 'plugins']);
const PLUGIN_ID = /^[a-z0-9][a-z0-9._-]{0,63}$/u;
const KEYBIND_ID = /^[\w.:-]{1,100}$/u;

/** JSON with sorted keys, so two equal settings compare equal whatever order they were built in. */
export function stable(value: unknown): string {
  return JSON.stringify(value, (_key, v: unknown) =>
    typeof v === 'object' && v !== null && !Array.isArray(v)
      ? Object.fromEntries(Object.entries(v).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)))
      : v,
  );
}

export class ConfigParseError extends Error {
  override readonly name = 'ConfigParseError';
}

function section(
  root: Record<string, unknown>,
  name: SectionName,
  known: ReadonlySet<string>,
  notes: string[],
): { value: Record<string, unknown>; extra: Record<string, unknown> } {
  const raw = root[name];
  const value = isRecord(raw) ? raw : {};
  const extra: Record<string, unknown> = {};
  for (const [key, v] of Object.entries(value)) {
    if (known.has(key)) continue;
    const stale = STALE[`${name}.${key}`];
    if (stale !== undefined) notes.push(`Ignored ${name}.${key}: ${stale}.`);
    else extra[key] = v;
  }
  return { value, extra };
}

export function parseConfigJson(text: string): ParsedConfig {
  let root: unknown;
  try {
    root = JSON.parse(text);
  } catch (error) {
    throw new ConfigParseError(error instanceof Error ? error.message : 'not valid JSON');
  }
  if (!isRecord(root)) throw new ConfigParseError('not a JSON object');
  const notes: string[] = [];

  const version = typeof root.version === 'number' ? root.version : 1;
  if (version > CONFIG_VERSION)
    notes.push(
      `This file was written by a newer Snowdrop (version ${String(version)}); settings this version does not know are kept as they are.`,
    );

  const defaults = {
    appearance: new Set(Object.keys(parseAppearance({}))),
    notifications: new Set(Object.keys(parseNotifications({}))),
    behaviour: new Set(Object.keys(parseBehaviour({}))),
  };
  const a = section(root, 'appearance', defaults.appearance, notes);
  const n = section(root, 'notifications', defaults.notifications, notes);
  const b = section(root, 'behaviour', defaults.behaviour, notes);

  const pluginEnabled = emptyRecord<boolean>();
  if (isRecord(root.plugins)) {
    for (const [id, entry] of Object.entries(root.plugins)) {
      if (!PLUGIN_ID.test(id)) {
        notes.push(`Ignored the plugin "${id}": not a plugin id.`);
        continue;
      }
      if (isRecord(entry) && typeof entry.enabled === 'boolean') pluginEnabled[id] = entry.enabled;
    }
  }
  const keybinds = emptyRecord<string>();
  for (const [id, kb] of Object.entries(parseKeybinds(root.keybinds))) {
    if (KEYBIND_ID.test(id) && kb.length <= 64) keybinds[id] = kb;
  }

  const top: Record<string, unknown> = {};
  for (const [key, v] of Object.entries(root)) {
    if (MANAGED_TOP.has(key)) continue;
    const why = NOT_CONFIG[key];
    if (why !== undefined) notes.push(`Ignored ${key}: it ${why}.`);
    else top[key] = v;
  }

  return {
    data: {
      appearance: parseAppearance(a.value),
      notifications: parseNotifications(n.value),
      behaviour: parseBehaviour(b.value),
      keybinds: { ...keybinds },
      pluginEnabled: { ...pluginEnabled },
    },
    extra: { top, sections: { appearance: a.extra, notifications: n.extra, behaviour: b.extra } },
    notes,
  };
}

export function serializeConfigJson(data: ConfigSections, extra: ConfigExtra): string {
  const plugins: Record<string, { enabled: boolean }> = {};
  for (const [id, enabled] of Object.entries(data.pluginEnabled)) plugins[id] = { enabled };
  const out: Record<string, unknown> = {
    version: CONFIG_VERSION,
    appearance: { ...extra.sections.appearance, ...data.appearance },
    notifications: { ...extra.sections.notifications, ...data.notifications },
    behaviour: { ...extra.sections.behaviour, ...data.behaviour },
    keybinds: data.keybinds,
    plugins,
  };
  // Unknown keys go after the known ones and can never shadow one.
  for (const [key, v] of Object.entries(extra.top)) if (!MANAGED_TOP.has(key)) out[key] = v;
  return `${JSON.stringify(out, null, 2)}\n`;
}
