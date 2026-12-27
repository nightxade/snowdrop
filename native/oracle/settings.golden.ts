/** The pages of the settings, and what a search in them finds. */
import { test } from 'vitest';
import { searchSettings } from '@/ui/features/settings/search';
import { SETTINGS_PAGES } from '@/ui/features/settings/pages';
import { golden } from './golden';

test('settings', () => {
  golden(
    'view',
    'settings-pages',
    SETTINGS_PAGES.map((page) => page.id),
    (id) => {
      const { group, title, description, keywords, entries } = SETTINGS_PAGES.find(
        (page) => page.id === id,
      )!;
      return {
        group,
        title,
        description,
        keywords,
        entries: entries.map((e) => [e.id, e.label, e.description ?? '', e.keywords ?? []]),
      };
    },
  );
  const words = SETTINGS_PAGES.flatMap((page) => [
    page.title,
    ...(page.keywords ?? []),
    ...page.entries.flatMap((entry) => [entry.label, ...(entry.keywords ?? [])]),
  ]);
  const queries = [
    ...['', '   ', 'zebra', 'READ réceipts', 'receipts zebra', 'dark  theme', 'gas', 'css'],
    ...['focus message box', 'browser zoom', 'zoom shortcut', 'bigger text', 'upload image'],
    ...['animations', 'colours', 'profile pictures', 'font', 'a', 's', 'us', 'keys'],
    ...new Set(words),
  ];
  golden(
    'view',
    'settings-search',
    queries,
    (query) =>
      searchSettings(query, SETTINGS_PAGES)?.map((match) => [
        match.pageId,
        match.whole,
        [...match.entryIds].sort(),
      ]) ?? null,
  );
});
