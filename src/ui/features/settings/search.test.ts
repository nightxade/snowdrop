import { describe, expect, it } from 'vitest';
import { SETTINGS_PAGES } from './pages';
import { searchSettings } from './search';

describe('settings search', () => {
  it('returns null (no filtering) for an empty query', () => {
    expect(searchSettings('   ', SETTINGS_PAGES)).toBeNull();
  });

  it('finds rows by label, description and keywords across pages', () => {
    const result = searchSettings('photos', SETTINGS_PAGES)!;
    const appearance = result.find((m) => m.pageId === 'appearance')!;
    expect(appearance.whole).toBe(false);
    expect([...appearance.entryIds]).toContain('appearance.showAvatars');
    expect(appearance.entryIds.has('appearance.density')).toBe(false);
    expect(appearance.entryIds.has('appearance.theme')).toBe(false);
  });

  it('shows a whole page when its title matches', () => {
    const [match] = searchSettings('keybinds', SETTINGS_PAGES)!;
    expect(match).toMatchObject({ pageId: 'keybinds', whole: true });
  });

  it('requires every term and ignores case and accents', () => {
    expect(searchSettings('READ réceipts', SETTINGS_PAGES)!.map((m) => m.pageId)).toEqual([
      'privacy',
    ]);
    expect(searchSettings('receipts zebra', SETTINGS_PAGES)).toEqual([]);
  });

  it('every entry id is unique so rows can be targeted', () => {
    const ids = SETTINGS_PAGES.flatMap((p) => p.entries.map((e) => e.id));
    expect(new Set(ids).size).toBe(ids.length);
  });

  it.each([
    ['tray', 'behaviour', 'behaviour.closeToTray'],
    ['focus message box', 'behaviour', 'behaviour.focusComposerOnOpen'],
    ['tui', 'appearance', 'appearance.shell'],
    ['show read receipts', 'privacy', 'privacy.showReceipts'],
    ['sync contacts', 'connection', 'connection.syncContactsAndGroups'],
    ['upload image', 'custom-emoji', 'customEmoji.upload'],
    // What people type for the size settings, by the obvious name rather than the label.
    ['browser zoom', 'appearance', 'appearance.zoom'],
    ['magnify', 'appearance', 'appearance.zoom'],
    ['zoom shortcut', 'appearance', 'appearance.zoom'],
    ['text size', 'appearance', 'appearance.fontSize'],
    ['bigger text', 'appearance', 'appearance.fontSize'],
    ['dark mode', 'appearance', 'appearance.theme'],
    ['wallpaper', 'appearance', 'appearance.theme'],
    ['pywal', 'appearance', 'appearance.theme'],
    ['grey', 'accessibility', 'a11y.saturation'],
    // A plural finds the singular a label or keyword uses.
    ['colours', 'appearance', 'appearance.accent'],
    ['animations', 'accessibility', 'a11y.motion'],
    ['profile pictures', 'appearance', 'appearance.showAvatars'],
  ])('finds "%s" on %s (%s)', (query, pageId, entryId) => {
    const match = searchSettings(query, SETTINGS_PAGES)!.find((m) => m.pageId === pageId);
    expect(match?.entryIds.has(entryId)).toBe(true);
  });
});
