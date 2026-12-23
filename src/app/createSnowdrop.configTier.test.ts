/**
 * The desktop's two tiers wired into the composition root (docs/agents/ENCRYPTION.md, "Two tiers"): the
 * config tier is what the settings store reads at boot and writes to, and the encrypted store keeps
 * only what is private.
 */
import { afterEach, describe, expect, it } from 'vitest';
import { ManualScheduler } from '@/core/lib';
import { createMemoryStorage } from '@/core/persistence';
import { clearAppearance, STYLE_IDS } from '@/core/themes';
import { createSnowdrop } from './createSnowdrop';
import { createMemoryConfigTier } from './configTier/memoryPort';
import type { ConfigTierPort } from './configTier/types';

const NOW = Date.UTC(2026, 8, 30, 15, 30);

async function boot(files: Record<string, string> = {}, notices: string[] = []) {
  const scheduler = new ManualScheduler(NOW);
  const storage = createMemoryStorage();
  const port = createMemoryConfigTier(files);
  const snowdrop = createSnowdrop({
    storage,
    document,
    clock: scheduler,
    scheduler,
    mockLatencyMs: 0,
    configTier: { port, snapshot: await port.read(), notices },
  });
  await snowdrop.start();
  const settle = async (ms = 400) => {
    scheduler.advance(ms);
    for (let i = 0; i < 10; i++) await Promise.resolve();
  };
  return { snowdrop, storage, port, scheduler, settle };
}

const storedData = (storage: ReturnType<typeof createMemoryStorage>): Record<string, unknown> => {
  const raw = storage.getItem('snowdrop.settings');
  return raw === null ? {} : (JSON.parse(raw) as { data: Record<string, unknown> }).data;
};

afterEach(() => {
  clearAppearance(document);
});

describe('createSnowdrop with the config tier', () => {
  it('boots from the config files and paints them', async () => {
    const { snowdrop } = await boot({
      // A density left in an old file is ignored, not an error.
      'config.json': JSON.stringify({ appearance: { density: 'compact', accent: '#ff0066' } }),
      'custom.css': '.x { color: red; }',
    });
    expect(snowdrop.stores.settings.getState().appearance.accent).toBe('#ff0066');
    expect(snowdrop.stores.settings.getState().appearance).not.toHaveProperty('density');
    expect(document.documentElement.hasAttribute('data-density')).toBe(false);
    expect(document.getElementById(STYLE_IDS.theme)?.textContent).toContain('#ff0066');
    expect(document.getElementById(STYLE_IDS.customCss)?.textContent).toContain('.x');
    await snowdrop.dispose();
  });

  it('repaints when an outside tool rewrites config.json', async () => {
    const { snowdrop, port } = await boot({ 'config.json': JSON.stringify({}) });
    expect(document.documentElement.hasAttribute('data-shell')).toBe(false);
    port.outside('config.json', JSON.stringify({ appearance: { shell: 'tui' } }));
    expect(document.documentElement.getAttribute('data-shell')).toBe('tui');
    await snowdrop.dispose();
  });

  it('writes a Settings change to config.json and keeps it out of the encrypted store', async () => {
    const { snowdrop, storage, port, settle } = await boot();
    snowdrop.stores.settings.getState().update('appearance', { accent: '#abcdef' });
    snowdrop.stores.settings.getState().update('connection', { account: '+15551234567' });
    await settle();
    expect(port.files.get('config.json')).toContain('#abcdef');
    const data = storedData(storage);
    expect(JSON.stringify(data)).toContain('+15551234567');
    expect(JSON.stringify(data)).not.toContain('#abcdef');
    expect(data).not.toHaveProperty('appearance');
    await snowdrop.dispose();
  });

  it('keeps a plugin’s own settings private and its on/off in config.json', async () => {
    const { snowdrop, storage, port, settle } = await boot();
    const s = snowdrop.stores.settings.getState();
    s.setPluginEnabled('keyword-alerts', true);
    s.setPluginSetting('keyword-alerts', 'keywords', 'dinner with Alice');
    await settle();
    expect(port.files.get('config.json')).toContain('keyword-alerts');
    expect(port.files.get('config.json')).not.toContain('dinner with Alice');
    expect(JSON.stringify(storedData(storage))).toContain('dinner with Alice');
    expect(JSON.stringify(storedData(storage))).not.toContain('"enabled"');
    await snowdrop.dispose();
  });

  it('shows the migration notices once the app is up', async () => {
    const { snowdrop } = await boot({}, ['Found an existing config.json.']);
    const toasts = snowdrop.stores.ui.getState().toasts.map((t) => t.message);
    expect(toasts).toContain('Found an existing config.json.');
    await snowdrop.dispose();
  });

  it('shows a bad file as a notice naming it, and keeps the look', async () => {
    const { snowdrop, port, settle } = await boot({
      'config.json': JSON.stringify({ appearance: { shell: 'tui' } }),
    });
    port.outside('config.json', '{ nope');
    await settle(1000);
    const toasts = snowdrop.stores.ui.getState().toasts.map((t) => t.message);
    expect(toasts.some((m) => m.includes('config.json'))).toBe(true);
    expect(document.documentElement.getAttribute('data-shell')).toBe('tui');
    await snowdrop.dispose();
  });

  it('persist() waits for the config write', async () => {
    const { snowdrop, port } = await boot();
    snowdrop.stores.settings.getState().update('appearance', { accent: '#abcdef' });
    await snowdrop.admin.persist();
    expect(port.files.get('config.json')).toContain('#abcdef');
    await snowdrop.dispose();
  });

  it('writes nothing to the config folder after persistence is stopped (erase)', async () => {
    const { snowdrop, port, settle } = await boot();
    snowdrop.admin.stopPersistence();
    snowdrop.stores.settings.getState().update('appearance', { accent: '#abcdef' });
    await settle();
    expect(port.calls).toEqual([]);
    await snowdrop.dispose();
  });

  it('stops listening on dispose', async () => {
    const { snowdrop, port } = await boot();
    await snowdrop.dispose();
    expect(port.listenerCount()).toBe(0);
  });
});

describe('createSnowdrop without the config tier (the browser build)', () => {
  it('keeps every setting in storage, as before, and touches no files', async () => {
    const scheduler = new ManualScheduler(NOW);
    const storage = createMemoryStorage();
    const snowdrop = createSnowdrop({
      storage,
      document,
      clock: scheduler,
      scheduler,
      mockLatencyMs: 0,
    });
    await snowdrop.start();
    snowdrop.stores.settings.getState().update('appearance', { accent: '#abcdef' });
    expect(storedData(storage)).toHaveProperty('appearance');
    expect(JSON.stringify(storedData(storage))).toContain('#abcdef');
    await snowdrop.dispose();
  });
});

// Typing: the option takes a port.
const _port: ConfigTierPort = createMemoryConfigTier();
expect(_port).toBeDefined();
