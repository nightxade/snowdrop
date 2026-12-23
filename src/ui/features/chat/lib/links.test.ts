import LinkifyIt from 'linkify-it';
import { describe, expect, it } from 'vitest';
import { explicitUrls, findLinks } from './links';
import { firstUrlInText, previewUrlInText } from './linkPreviews';

const texts = (s: string) => findLinks(s).map((l) => l.text);

describe('explicitUrls', () => {
  it('keeps a closing bracket that matches an opener in the address', () => {
    expect(explicitUrls('https://en.wikipedia.org/wiki/Foo_(bar)')[0]?.href).toBe(
      'https://en.wikipedia.org/wiki/Foo_(bar)',
    );
    expect(explicitUrls('https://x.org/a[1]')[0]?.href).toBe('https://x.org/a[1]');
  });

  it('leaves a bracket that closes surrounding prose outside', () => {
    expect(explicitUrls('(see https://x.org)')[0]?.href).toBe('https://x.org');
    expect(explicitUrls('[https://x.org/a]')[0]?.href).toBe('https://x.org/a');
    expect(explicitUrls('(https://x.org/Foo_(bar)).')[0]?.href).toBe('https://x.org/Foo_(bar)');
  });

  it('drops trailing punctuation and ignores bare domains', () => {
    expect(explicitUrls('go to https://x.org/a?b=1.')[0]?.href).toBe('https://x.org/a?b=1');
    expect(explicitUrls('example.com and www.example.com')).toEqual([]);
  });
});

describe('findLinks', () => {
  it('links bare domains with an https href and the text as typed', () => {
    const [a] = findLinks('visit example.com now');
    expect(a).toMatchObject({ text: 'example.com', href: 'https://example.com' });
    expect(findLinks('www.example.com/path')[0]?.href).toBe('https://www.example.com/path');
    expect(texts('sub.example.co.uk, ok')).toEqual(['sub.example.co.uk']);
  });

  it('keeps explicit and bare links together, in order', () => {
    expect(texts('a.com then https://b.org/x then c.net')).toEqual([
      'a.com',
      'https://b.org/x',
      'c.net',
    ]);
  });

  it('does not link emails, IPs, file names or non-http schemes', () => {
    expect(texts('mail me@example.com')).toEqual([]);
    expect(texts('1.2.3.4 and notes.txt')).toEqual([]);
    expect(texts('mailto:a@b.com ftp://x.com/f')).toEqual([]);
  });
});

describe('bidi controls and closing punctuation', () => {
  it('stops an explicit address at a bidi control', () => {
    expect(texts('https://evil.com/\u202Efdp.exe')).toEqual(['https://evil.com/']);
    expect(texts('https://a.org/x\u200Bmore')).toEqual(['https://a.org/x']);
  });

  it('drops a bare-domain match that contains a bidi control', () => {
    expect(texts('x\u202Eexample.com')).not.toContain('x\u202Eexample.com');
    for (const text of texts('x\u202Eexample.com y\u2066foo.org')) {
      expect(text).not.toMatch(/[\u200B-\u200F\u202A-\u202E\u2066-\u2069]/u);
    }
  });

  it('trims closing quotes, CJK punctuation and an ellipsis after an explicit address', () => {
    for (const end of [
      '\u201D',
      '\u2019',
      '\u00BB',
      '\u300D',
      '\uFF09',
      '\u3002',
      '\u3001',
      '\u2026',
    ]) {
      expect(texts(`see https://x.org/a${end}`)).toEqual(['https://x.org/a']);
    }
  });
});

describe('link previews', () => {
  it('only consider explicit http(s) urls', () => {
    expect(firstUrlInText('see example.com')).toBeUndefined();
    expect(firstUrlInText('see (https://x.org/Foo_(bar))')).toBe('https://x.org/Foo_(bar)');
  });

  it('require the preview url to still appear in the text', () => {
    const preview = { url: 'https://x.org/Foo_(bar)' } as Parameters<typeof previewUrlInText>[0];
    expect(previewUrlInText(preview, 'read https://x.org/Foo_(bar)')).toBe(true);
    expect(previewUrlInText(preview, 'read x.org/Foo_(bar)')).toBe(false);
  });
});

describe('trailing closers', () => {
  it('trims a huge run of closers in linear time', () => {
    const text = 'https://a.com/x' + ')'.repeat(60_000);
    const started = performance.now();
    const found = explicitUrls(text);
    expect(performance.now() - started).toBeLessThan(200);
    expect(found.map((l) => l.text)).toEqual(['https://a.com/x']);
  });

  it('keeps balanced brackets and trims the surplus, mixed with punctuation', () => {
    expect(explicitUrls('https://a.com/x_(y))').map((l) => l.text)).toEqual([
      'https://a.com/x_(y)',
    ]);
    expect(explicitUrls('https://a.com/x_(y)).').map((l) => l.text)).toEqual([
      'https://a.com/x_(y)',
    ]);
    expect(explicitUrls('https://a.com/[1]]').map((l) => l.text)).toEqual(['https://a.com/[1]']);
    expect(explicitUrls('https://a.com/a)(b)').map((l) => l.text)).toEqual(['https://a.com/a)(b']);
  });
});

/**
 * A hostile 64 KiB body must not cost much more than four times a 16 KiB one. WebKitGTK's regex
 * engine is about 200 times slower here than the one these tests run on: a quadratic scan that
 * reads as a second here freezes the app for minutes.
 */
describe('findLinks on a hostile message', () => {
  const KIB = 1024;
  const cost = (unit: string, size: number) => {
    const text = unit.repeat(Math.ceil(size / unit.length)).slice(0, size);
    let best = Infinity;
    for (let i = 0; i < 2; i++) {
      const start = performance.now();
      findLinks(text);
      best = Math.min(best, performance.now() - start);
    }
    return best;
  };

  it.each(['x.co/(', 'x.co/[', 'x.co/{', 'x.co/(a[b{', 'mailto:', 'www.', 'a.com ', 'x.co/"'])(
    'grows no worse than linearly on %j repeated',
    (unit) => {
      const small = cost(unit, 16 * KIB);
      expect(cost(unit, 64 * KIB)).toBeLessThan(8 * Math.max(small, 5));
    },
    60_000,
  );
});

describe('findLinks and brackets', () => {
  it('links what linkify-it itself would, however the brackets and quotes pair up', () => {
    const linkify = new LinkifyIt({ fuzzyLink: true, fuzzyEmail: false, fuzzyIP: false });
    const plain = (text: string) =>
      (linkify.match(text) ?? []).filter((m) => m.schema === '').map((m) => [m.index, m.text]);
    const parts = ['x.co', '/', '(', ')', '[', ']', '{', '}', ' ', '\n', 'a', '.', '"', "'", ':'];
    let texts = [''];
    const differ: string[] = [];
    for (let length = 1; length <= 4; length++) {
      texts = texts.flatMap((t) => parts.map((p) => t + p));
      for (const tail of texts) {
        for (const text of [tail, `x.co/${tail}`]) {
          const ours = findLinks(text).map((l) => [l.start, l.text]);
          if (JSON.stringify(ours) !== JSON.stringify(plain(text))) differ.push(text);
        }
      }
    }
    expect(differ).toEqual([]);
  }, 60_000);
});
