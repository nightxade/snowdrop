import { test, vi } from 'vitest';
import {
  avatarHueIndex,
  colorForId,
  fuzzyFilter,
  fuzzyMatch,
  initialsFor,
  type GalleryItem,
  type Message,
} from '@/core/domain';
import { attachment, DAY_MS, maybe, message, preview, seqValue } from './fixtures';
import { golden, Random } from './golden';

const many = <T>(n: number, make: () => T): T[] => Array.from({ length: n }, make);

const ZONES = [
  'UTC',
  'Europe/London',
  'America/New_York',
  'Asia/Kathmandu',
  'Australia/Lord_Howe',
  'America/Santiago',
  'America/Havana',
  'Asia/Beirut',
  'Pacific/Apia',
];
const LOCALES = [
  ...['en-GB', 'en-US', 'en-CA', 'en-IN', 'de-DE', 'de-CH', 'fr-FR', 'fr-CA', 'es-ES', 'es-MX'],
  ...['it-IT', 'pt-BR', 'pt-PT', 'nl-NL', 'sv-SE', 'nb-NO', 'da-DK', 'fi-FI', 'pl-PL', 'cs-CZ'],
  ...['hu-HU', 'ro-RO', 'el-GR', 'tr-TR', 'ru-RU', 'uk-UA', 'he-IL', 'ar-EG', 'ar-SA', 'fa-IR'],
  ...['hi-IN', 'bn-BD', 'th-TH', 'vi-VN', 'id-ID', 'ja-JP', 'ko-KR', 'zh-CN', 'zh-TW', 'lt-LT'],
];

const utc = Date.UTC;
/**
 * Instants where zones do odd things. All before 2026: after it the answer depends on which
 * release of the time zone data each side has.
 */
const EDGES = [
  utc(2025, 2, 30, 1), // Europe's spring
  utc(2025, 9, 26, 1),
  utc(2025, 2, 9, 7), // New York
  utc(2025, 10, 2, 6),
  utc(2025, 8, 7, 4), // Santiago skips midnight
  utc(2025, 3, 6, 3),
  utc(2025, 2, 9, 5), // Havana
  utc(2025, 10, 2, 5),
  utc(2025, 2, 29, 22), // Beirut
  utc(2011, 11, 30, 10), // Apia skips a day
  utc(2025, 3, 5, 15), // Lord Howe
];
const FAR = [utc(9999, 11, 31, 23), utc(10000, 0, 1), utc(12345, 6, 7, 8), 8.64e15 - 2 * DAY_MS];

function instant(random: Random): number {
  if (random.chance(0.3))
    return random.pick(EDGES) + random.int(-30, 30) * 3_600_000 + random.pick([0, -1, 1]);
  return random.int(0, utc(2025, 11, 1) / 1000) * 1000 + random.int(0, 999);
}

/** The time module reading `zone`: its formatters keep the zone they were made in. */
async function timeIn(zone: string) {
  process.env['TZ'] = zone;
  vi.resetModules();
  return await import('@/core/domain/time');
}

interface Moment {
  zone: string;
  ts: number;
  now: number;
  h24: boolean;
}

test('clocks and days', { timeout: 120_000 }, async () => {
  const random = new Random(50);
  const moment = (zone: string): Moment => {
    const ts = instant(random);
    const gap = random.pick([
      ...[0, 1, 59_999, 60_000, 3_599_999, 3_600_000, DAY_MS - 1, DAY_MS, 7 * DAY_MS - 1],
      ...[7 * DAY_MS, -5000, -DAY_MS, random.int(0, 3 * DAY_MS), random.int(0, 30) * DAY_MS],
    ]);
    return { zone, ts, now: ts + gap, h24: random.chance(0.5) };
  };
  const cases = ZONES.flatMap((zone) => many(300, () => moment(zone)));
  for (const zone of ZONES) {
    for (const ts of [...FAR, 0, -1, -DAY_MS, 8.64e15 + 1, -8.64e15 - 1])
      cases.push({ zone, ts, now: utc(2026, 8, 29), h24: true });
    cases.push({ zone, ts: utc(2026, 8, 29), now: 9e15, h24: false });
  }
  const answers = new Map<Moment, unknown>();
  for (const zone of ZONES) {
    const time = await timeIn(zone);
    for (const it of cases.filter((c) => c.zone === zone)) {
      const days = time.calendarDaysBetween(it.ts, it.now);
      answers.set(it, {
        clock: time.formatClock(it.ts, { clock24h: it.h24 }),
        day: time.dayKey(it.ts),
        same: time.isSameDay(it.ts, it.now),
        days: Number.isNaN(days) ? null : days,
      });
    }
  }
  process.env['TZ'] = 'UTC';
  golden('domain', 'clock', cases, (it) => answers.get(it));
});

test('dates', { timeout: 120_000 }, async () => {
  const random = new Random(51);
  const zones = ['UTC', 'America/New_York', 'Asia/Kathmandu'];
  const cases = zones.flatMap((zone) =>
    LOCALES.flatMap((locale) =>
      many(zone === 'UTC' ? 14 : 4, () => {
        const ts = instant(random);
        const now = ts + random.pick([0, DAY_MS, 3 * DAY_MS, 40 * DAY_MS, 400 * DAY_MS]);
        return { zone, locale, ts, now, h24: random.chance(0.5) };
      }),
    ),
  );
  // The far future, which a sender can claim, and nonsense.
  for (const locale of ['en-GB', 'en-US', 'de-DE', 'ja-JP'])
    for (const ts of [...FAR, 0, -DAY_MS, 9e15])
      cases.push({ zone: 'UTC', locale, ts, now: utc(2026, 8, 29), h24: true });
  const answers = new Map<object, unknown>();
  for (const zone of zones) {
    const time = await timeIn(zone);
    for (const it of cases.filter((c) => c.zone === zone)) {
      const opts = { clock24h: it.h24 };
      answers.set(it, {
        divider: time.formatDayDivider(it.ts, it.locale),
        full: time.formatFullTimestamp(it.ts, opts, it.locale),
        message: time.formatMessageTimestamp(it.ts, it.now, opts, it.locale),
        relative: time.formatRelative(it.ts, it.now, it.locale),
      });
    }
  }
  process.env['TZ'] = 'UTC';
  golden('domain', 'dates', cases, (it) => answers.get(it));
});

test('spans', async () => {
  const { formatDuration, formatRemaining, isSentTime, isValidTimestamp } = await timeIn('UTC');
  const random = new Random(52);
  const units = [1, 60, 3600, 86_400, 604_800];
  const seconds = [
    ...[-5, 0, 1, 30, 59, 60, 61, 90, 3600, 3601, 86_400, 259_200, 604_800, 1_209_600],
    ...many(600, () => random.pick(units) * random.int(1, 70) + random.pick([0, 0, 1, 60])),
  ];
  golden('domain', 'duration', seconds, formatDuration);
  golden(
    'domain',
    'remaining',
    [
      ...[-5, 0, 999, 1000, 1001, 59_999, 60_000, 90_000, 3_620_000, 691_200_000],
      ...seconds.map((s) => s * 1000 + random.pick([0, 1, 999])),
    ],
    formatRemaining,
  );
  const stamps = [0, -1, 1, 8.64e15, 8.64e15 + 1, -8.64e15, -8.64e15 - 1, 1_790_000_000_000];
  golden('domain', 'timestamp_checks', stamps, (ts) => ({
    valid: isValidTimestamp(ts),
    sent: isSentTime(ts),
  }));
});

const LABELS = [
  ...['', 'work', 'workshop', 'team work', 'hwoarrk', 'Climbing Club', 'Recycle centre', 'accent'],
  ...['Emma Moss', 'abc b', 'Mark Rogers', 'Steam Team x', '😀a b', 'Lucía Fenwick', 'camelCase'],
  ...[
    'a-b_c.d/e#f@g:h',
    'İstanbul',
    'ΟΔΟΣ',
    'ǅz',
    '한글 방',
    'がっこう',
    'ß SS',
    'ﬁn',
    'e\u0301cole',
  ],
  ...[
    '🇫🇮 flags 🇸🇪',
    '👨‍👩‍👧 family',
    '🎉 Party Crew',
    'mira',
    '  ',
    'A\u00a0B\u0085C\ufeffD',
    '\u0301x',
  ],
  ...['ab\u200bcd', 'ǈ ǋ ǲ', 'ŉ ǰ', 'ⅷ ⓐ', '\u{1e943}\u{10428}'],
];

test('fuzzy and colour', { timeout: 60_000 }, () => {
  const random = new Random(53);
  const label = () =>
    random.chance(0.4)
      ? random.pick(LABELS)
      : random
          .list(0, 10, () =>
            random.pick([...'abcABC 12-_./#@:é', 'É', '\u0301', '한', 'İ', '😀', 'ß', 'Σ', 'ss']),
          )
          .join('');
  const queryFor = (text: string) => {
    if (random.chance(0.25)) return random.pick(LABELS);
    const chars = Array.from(text).filter(() => random.chance(0.4));
    const query = chars.join('');
    return random.pick([query, query.toUpperCase(), ` ${query} `, text, query + 'z']);
  };
  const pairs = [
    ...LABELS.flatMap((a) => [
      [a, a],
      ['', a],
      ['  ', a],
    ]),
    ...[
      ['ma', 'Emma Moss'],
      ['bc', 'abc b'],
      ['clb', 'Climbing Club'],
      ['ar', 'Mark Rogers'],
    ],
    ...[
      ['team', 'Steam Team x'],
      ['ab', '😀a b'],
      ['lucia', 'Lucía Fenwick'],
      ['\u0301', 'x'],
    ],
    ...many(3000, () => {
      const text = label();
      return [queryFor(text), text];
    }),
  ] as [string, string][];
  golden('domain', 'fuzzy', pairs, ([q, c]) => fuzzyMatch(q, c));
  golden(
    'domain',
    'fuzzy_filter',
    many(400, () => ({
      query: random.pick(['', 'a', 'cc', 'ab', 'é']),
      items: random.list(0, 8, label),
    })),
    (it) => fuzzyFilter(it.query, it.items, (x) => x).map((hit) => hit.item),
  );
  const ids = [
    ...['', 'alice', 'x', '+15550100', '😀', 'é'],
    ...many(600, () =>
      random.list(1, 36, () => random.pick([...'0123456789abcdef-', '€', '𝒳'])).join(''),
    ),
  ];
  golden('domain', 'color', ids, (id) => ({ hue: avatarHueIndex(id), color: colorForId(id) }));
  golden(
    'domain',
    'initials',
    [...LABELS, 'Ines Okafor', ...many(500, () => `${label()} ${label()}`)],
    initialsFor,
  );
});

async function zoned(zone: string) {
  process.env['TZ'] = zone;
  vi.resetModules();
  return {
    ...(await import('@/core/domain/groupMessages')),
    ...(await import('@/core/domain/gallery')),
  };
}

test('grouping and gallery', { timeout: 60_000 }, async () => {
  const random = new Random(54);
  const zones = ['UTC', 'America/Santiago', 'Asia/Kathmandu'];
  const base = utc(2025, 8, 7, 3);
  const timeline = (): Message[] => {
    let at = base + random.int(-48, 48) * 3_600_000;
    return random.list(0, 9, () => {
      at += random.pick([0, 1000, 419_999, 420_000, 420_001, -1000, 3_600_000, DAY_MS]);
      const m = message(random);
      m.authorId = random.pick(['me', 'ana', 'ana']);
      m.sentAt = at;
      if (random.chance(0.8)) m.kind = 'normal';
      if (random.chance(0.8)) delete m.deleted;
      if (random.chance(0.8)) delete m.quote;
      return m;
    });
  };
  const groups = zones.flatMap((zone) =>
    many(250, () => {
      const options: { gapMs?: number; readCursor?: number; selfId?: string } = {};
      maybe(random, options, 'gapMs', () => random.pick([0, 1000, 60_000]));
      maybe(random, options, 'readCursor', () => seqValue(random), 0.6);
      maybe(random, options, 'selfId', () => 'me', 0.7);
      return { zone, messages: timeline(), options };
    }),
  );
  // A read cursor a hair below, at and above a placed message.
  for (const off of [-(2 ** -20), 0, 2 ** -20]) {
    const placed = message(random);
    placed.kind = 'normal';
    delete placed.deleted;
    placed.authorId = 'ana';
    placed.seq = -7 + 2 ** -20;
    groups.push({ zone: 'UTC', messages: [placed], options: { readCursor: placed.seq + off } });
  }
  const galleryMessage = (now: number): Message => {
    const m = message(random);
    m.attachments = random.list(0, 3, () => attachment(random));
    m.previews = random.list(0, 2, () => preview(random));
    if (random.chance(0.85)) m.kind = 'normal';
    if (random.chance(0.85)) delete m.deleted;
    const midnight = now - (now % DAY_MS);
    m.receivedAt = random.pick([
      now - random.int(0, 9) * DAY_MS - random.int(0, DAY_MS),
      midnight - random.pick([0, 1, 6, 7, 8, 13, 14, 30]) * DAY_MS + random.pick([-1, 0, 1]),
      now - random.int(0, 900) * DAY_MS,
    ]);
    return m;
  };
  const galleries = zones.flatMap((zone) =>
    many(120, () => {
      const now = utc(2026, 9, random.pick([1, 7, 14, 28]), random.int(0, 23));
      return {
        zone,
        now,
        locale: random.pick(['en-GB', 'de-DE', 'fr-FR', 'ja-JP']),
        kind: random.pick(['media', 'audio', 'files', 'links'] as const),
        messages: random.list(0, 8, () => galleryMessage(now)),
      };
    }),
  );
  // The day Santiago skips midnight starts after the gap: either side of it, and of that week.
  const start = utc(2025, 8, 7, 4);
  for (const days of [0, 1, 7]) {
    const now = start + days * DAY_MS + 12 * 3_600_000;
    for (const off of [-3_600_000, -1, 0, 1]) {
      const m = galleryMessage(now);
      m.kind = 'normal';
      delete m.deleted;
      m.attachments = [{ id: 'edge', contentType: 'image/png' }];
      m.receivedAt = start + off;
      galleries.push({
        zone: 'America/Santiago',
        now,
        locale: 'en-GB',
        kind: 'media',
        messages: [m],
      });
    }
  }
  const answers = new Map<object, unknown>();
  for (const zone of zones) {
    const m = await zoned(zone);
    for (const it of groups.filter((g) => g.zone === zone))
      answers.set(it, m.groupMessages(it.messages, it.options));
    for (const it of galleries.filter((g) => g.zone === zone)) {
      const items: GalleryItem[] = it.messages.flatMap((x) => m.galleryItemsOf(x, it.kind));
      answers.set(it, {
        has: it.messages.map((x) => m.hasGalleryItems(x, it.kind)),
        keys: items.map((i) => i.key),
        sections: m.groupGalleryByDate(items, it.now, it.locale).map((s) => ({
          key: s.key,
          kind: s.kind,
          label: s.label,
          items: s.items.map((i) => i.key),
        })),
      });
    }
  }
  process.env['TZ'] = 'UTC';
  golden('domain', 'group_messages', groups, (it) => answers.get(it));
  golden('domain', 'gallery', galleries, (it) => answers.get(it));
});
