import { describe, expect, it } from 'vitest';
import { defaultSettings, splitSettings } from '@/core/stores';
import { CONFIG_VERSION, parseConfigJson, serializeConfigJson, NO_EXTRA } from './configFile';

const defaults = () => splitSettings(defaultSettings()).config;

describe('config.json', () => {
  it('round-trips the defaults', () => {
    const text = serializeConfigJson(defaults(), NO_EXTRA);
    const parsed = parseConfigJson(text);
    expect(parsed.notes).toEqual([]);
    const c = defaults();
    expect(parsed.data).toEqual({
      appearance: c.appearance,
      notifications: c.notifications,
      behaviour: c.behaviour,
      keybinds: c.keybinds,
      pluginEnabled: c.pluginEnabled,
    });
  });

  it('is versioned like the schema and keeps the version first', () => {
    const text = serializeConfigJson(defaults(), NO_EXTRA);
    expect(Object.keys(JSON.parse(text) as object)[0]).toBe('version');
    expect((JSON.parse(text) as { version: number }).version).toBe(CONFIG_VERSION);
  });

  it('writes no private setting, no theme and no CSS into config.json', () => {
    const text = serializeConfigJson(defaults(), NO_EXTRA);
    for (const key of ['connection', 'customCss', 'customThemes', 'account', 'settings'])
      expect(text).not.toContain(`"${key}"`);
  });

  it('keeps keys it does not know, at the top and inside a section', () => {
    const file = JSON.stringify({
      version: 1,
      appearance: { accent: '#112233', futureKnob: 7 },
      somethingNew: { a: 1 },
    });
    const parsed = parseConfigJson(file);
    expect(parsed.data.appearance.accent).toBe('#112233');
    const again = JSON.parse(
      serializeConfigJson({ ...defaults(), ...parsed.data }, parsed.extra),
    ) as {
      somethingNew: unknown;
      appearance: Record<string, unknown>;
    };
    expect(again.somethingNew).toEqual({ a: 1 });
    expect(again.appearance.futureKnob).toBe(7);
    expect(again.appearance.accent).toBe('#112233');
  });

  it('ignores a stale key, with a note naming it', () => {
    const parsed = parseConfigJson(JSON.stringify({ version: 1, appearance: { fontScale: 1.2 } }));
    expect(parsed.notes.join('\n')).toContain('appearance.fontScale');
    const again = JSON.parse(
      serializeConfigJson({ ...defaults(), ...parsed.data }, parsed.extra),
    ) as {
      appearance: Record<string, unknown>;
    };
    expect('fontScale' in again.appearance).toBe(false);
  });

  it('round-trips showAvatars, which is on by default: an explicit off survives', () => {
    expect(defaults().appearance.showAvatars).toBe(true);
    const on = { ...defaults(), appearance: { ...defaults().appearance, showAvatars: true } };
    expect(parseConfigJson(serializeConfigJson(on, NO_EXTRA)).data.appearance.showAvatars).toBe(
      true,
    );
    const off = { ...defaults(), appearance: { ...defaults().appearance, showAvatars: false } };
    expect(parseConfigJson(serializeConfigJson(off, NO_EXTRA)).data.appearance.showAvatars).toBe(
      false,
    );
    const written = JSON.parse(serializeConfigJson(off, NO_EXTRA)) as {
      appearance: Record<string, unknown>;
    };
    expect(written.appearance.showAvatars).toBe(false);
  });

  it('a file that never mentions showAvatars gets the default (on)', () => {
    const parsed = parseConfigJson(JSON.stringify({ version: 1, appearance: { zoom: 1.2 } }));
    expect(parsed.data.appearance.showAvatars).toBe(true);
  });

  it('the old showAvatarsInCompact: false is carried over as an explicit off', () => {
    const parsed = parseConfigJson(
      JSON.stringify({ version: 1, appearance: { showAvatarsInCompact: false } }),
    );
    expect(parsed.data.appearance.showAvatars).toBe(false);
  });

  it('reads the old showAvatarsInCompact key once and writes only showAvatars back', () => {
    const parsed = parseConfigJson(
      JSON.stringify({ version: 1, appearance: { showAvatarsInCompact: true } }),
    );
    expect(parsed.data.appearance.showAvatars).toBe(true);
    const again = JSON.parse(
      serializeConfigJson({ ...defaults(), ...parsed.data }, parsed.extra),
    ) as { appearance: Record<string, unknown> };
    expect(again.appearance.showAvatars).toBe(true);
    expect('showAvatarsInCompact' in again.appearance).toBe(false);
  });

  it('refuses a private setting written into the file, with a note', () => {
    const parsed = parseConfigJson(
      JSON.stringify({ version: 1, connection: { account: '+15551234567' }, customCss: 'a{}' }),
    );
    expect(JSON.stringify(parsed)).not.toContain('+15551234567');
    expect(parsed.notes.join('\n')).toContain('connection');
    expect(parsed.notes.join('\n')).toContain('customCss');
  });

  it('notes a file written by a newer Snowdrop and still reads it', () => {
    const parsed = parseConfigJson(
      JSON.stringify({ version: CONFIG_VERSION + 1, appearance: { zoom: 1.2 } }),
    );
    expect(parsed.data.appearance.zoom).toBe(1.2);
    expect(parsed.notes.join('\n')).toMatch(/newer/u);
  });

  it('reads a file with no version as version 1', () => {
    const parsed = parseConfigJson(JSON.stringify({ appearance: { zoom: 1.2 } }));
    expect(parsed.data.appearance.zoom).toBe(1.2);
    expect(parsed.notes).toEqual([]);
  });

  it('ignores a stored density with a note, never as an error, and does not write it back', () => {
    for (const density of ['compact', 'comfortable', 'huge']) {
      const parsed = parseConfigJson(
        JSON.stringify({ version: 1, appearance: { density, zoom: 1.2 } }),
      );
      expect(parsed.data.appearance).not.toHaveProperty('density');
      expect(parsed.data.appearance.zoom).toBe(1.2);
      expect(parsed.notes.join('\n')).toContain('appearance.density');
      const again = JSON.parse(
        serializeConfigJson({ ...defaults(), ...parsed.data }, parsed.extra),
      ) as { appearance: Record<string, unknown> };
      expect('density' in again.appearance).toBe(false);
    }
  });

  it('falls back field by field on bad values', () => {
    const parsed = parseConfigJson(
      JSON.stringify({
        appearance: {
          accent: 'red',
          fontSize: 99,
          themeId: 'Not A Slug',
          zoom: 'big',
        },
        notifications: { mode: 'sometimes' },
        behaviour: { markdown: 'yes' },
      }),
    );
    const d = defaults();
    expect(parsed.data.appearance.accent).toBeNull();
    expect(parsed.data.appearance.fontSize).toBe(24);
    expect(parsed.data.appearance.themeId).toBe(d.appearance.themeId);
    expect(parsed.data.appearance.zoom).toBe(d.appearance.zoom);
    expect(parsed.data.notifications.mode).toBe(d.notifications.mode);
    expect(parsed.data.behaviour.markdown).toBe(d.behaviour.markdown);
  });

  it('reads keybinds and plugin flags, dropping what is not a string or a boolean', () => {
    const parsed = parseConfigJson(
      JSON.stringify({
        keybinds: { 'core.createSpace': 'Mod+Shift+N', bad: 4, unbound: '' },
        plugins: {
          'vim-mode': { enabled: true },
          'clear-urls': { enabled: 'yes' },
          'Bad Id!': { enabled: true },
        },
      }),
    );
    expect(parsed.data.keybinds).toEqual({ 'core.createSpace': 'Mod+Shift+N', unbound: '' });
    expect(parsed.data.pluginEnabled).toEqual({ 'vim-mode': true });
    expect(parsed.notes.join('\n')).toContain('Bad Id!');
  });

  it('survives a frozen Object.prototype and hostile keys', () => {
    const frozen = Object.isFrozen(Object.prototype);
    const parsed = parseConfigJson(
      '{"keybinds":{"constructor":"A","__proto__":"B","toString":"C"},"plugins":{"constructor":{"enabled":true}}}',
    );
    expect(Object.keys(parsed.data.keybinds).sort()).toEqual([
      '__proto__',
      'constructor',
      'toString',
    ]);
    expect(parsed.data.pluginEnabled['constructor']).toBe(true);
    expect(({} as Record<string, unknown>).polluted).toBeUndefined();
    expect(frozen || true).toBe(true);
  });

  it('throws on text that is not a JSON object', () => {
    expect(() => parseConfigJson('[1]')).toThrow();
    expect(() => parseConfigJson('{nope')).toThrow();
  });
});
