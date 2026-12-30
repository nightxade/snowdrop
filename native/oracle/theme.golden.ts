import { readFileSync } from 'node:fs';
import { test } from 'vitest';
import {
  accentContext,
  ACCENT_PRESETS,
  adjustLightness,
  applyAppearance,
  BUILTIN_THEMES,
  compositeOver,
  contrastRatio,
  cssUnescape,
  DEFAULT_THEME_ID,
  deriveAccentText,
  deriveAccentTokens,
  effectiveZoom,
  exportTheme,
  FONT_SIZES,
  groupThemesByFamily,
  isValidTokenValue,
  nearestFontSize,
  nearestZoom,
  PALETTE_META,
  parseColor,
  parseHex,
  parseThemeJson,
  parseTokenBlock,
  removedSummary,
  resolvedThemeTokens,
  type Rgb,
  rgbToOklch,
  sanitizeUserCss,
  stepZoom,
  STYLE_HOOKS,
  THEME_CREDITS,
  tokenKind,
  TOKEN_NAMES,
  toTheme,
  withAlpha,
  ZOOM_STEPS,
  zoomPercent,
  type AppearanceInput,
  type Theme,
  type ThemeDocument,
} from '@/core/themes';
import type { CustomThemeData } from '@/core/stores';
import { golden, Random } from './golden';

const CRATE = 'theme';
const HEX = '0123456789abcdefABCDEF';

const hex = (r: Random, digits = 6) =>
  `#${Array.from({ length: digits }, () => HEX[r.int(0, HEX.length - 1)]).join('')}`;

function colour(r: Random): string {
  const n = () => r.pick([0, 1, 12, 127, 128, 254, 255, 300, 12.5, r.int(0, 255)]);
  const a = () => r.pick(['0', '1', '0.5', '.25', '50%', '2', '100%', '0.04', '1.2.3']);
  return r.pick([
    () => hex(r),
    () => hex(r),
    () => hex(r, 3),
    () => hex(r).slice(1),
    () => `  ${hex(r)}\n`,
    () => hex(r, r.pick([1, 2, 4, 5, 7, 8])),
    () => `rgb(${n()}, ${n()}, ${n()})`,
    () => `rgba(${n()}, ${n()}, ${n()}, ${a()})`,
    () => `RGB(${n()} ${n()} ${n()} / ${a()})`,
    () => `rgb( ${n()},${n()} ${n()} )`,
    () => r.pick(['', 'red', 'nope', 'rgb(., 1, 1)', 'rgba(1.2.3, 0, 0, 0.5)', 'hsl(1 2% 3%)']),
    () => r.pick(['#000000', '#ffffff', '#fff', '#808080']),
  ])();
}

/** A plain object keeps the order tokens were set in; pairs say so in the file too. */
const pairs = (o: object) => Object.entries(o);
const themeOut = (t: Theme) => ({
  id: t.id,
  name: t.name,
  description: t.description,
  family: t.family ?? null,
  kind: t.kind,
  tokens: pairs(t.tokens),
  css: t.css ?? '',
  preview: t.preview,
});

test('colour', () => {
  const r = new Random(11);
  const inputs = Array.from({ length: 2500 }, () => ({
    a: colour(r),
    b: colour(r),
    delta: r.pick([0.05, -0.06, 0.01, -0.3, 0.6, 1, -1, 0, r.int(-100, 100) / 200]),
    alpha: r.pick([0.16, 0.1, 0.22, 0.05, 0, 1, 0.72]),
  }));
  // The last digits are another with another version of Node.
  const rounded = (value: number) => Number(value.toFixed(10));
  const near = <T>(value: T): T =>
    JSON.parse(JSON.stringify(value), (_, part: unknown) =>
      typeof part === 'number' ? rounded(part) : part,
    ) as T;
  // What has no colour has no hue either: only noise.
  const polar = (rgb: Rgb) => {
    const { l, c, h } = rgbToOklch(rgb);
    return { l, c, h: rounded(c) < 1e-6 ? 0 : h };
  };
  golden(CRATE, 'color', inputs, ({ a, b, delta, alpha }) => {
    const rgb = parseHex(a);
    return near({
      hex: rgb,
      parsed: parseColor(a),
      adjusted: adjustLightness(a, delta),
      faded: withAlpha(a, alpha),
      contrast: contrastRatio(a, b),
      over: compositeOver(a, b),
      oklch: rgb ? polar(rgb) : null,
    });
  });
});

test('zoom', () => {
  const r = new Random(12);
  const inputs = [
    ...ZOOM_STEPS,
    ...FONT_SIZES,
    ...[0, 0.2, 0.85, 0.95, 1.2, 3, 19, 22, 30, -1, 1.05, 0.9500000001, 11, 12.5],
    ...Array.from({ length: 400 }, () => r.int(0, 3000) / 1000),
    ...Array.from({ length: 100 }, () => r.int(0, 3000) / 100),
  ];
  golden(CRATE, 'zoom', inputs, (v) => ({
    effective: effectiveZoom(v),
    percent: zoomPercent(v),
    nearest: nearestZoom(v),
    up: stepZoom(v, 1),
    down: stepZoom(v, -1),
    fontSize: nearestFontSize(v),
  }));
});

test('builtins', () => {
  golden(CRATE, 'builtins', ['all'], () => ({
    themes: BUILTIN_THEMES.map(themeOut),
    families: groupThemesByFamily(BUILTIN_THEMES).map((g) => [g.family, g.themes.map((t) => t.id)]),
    palettes: Object.entries(PALETTE_META).map(([id, m]) => [id, m]),
    credits: THEME_CREDITS,
    presets: ACCENT_PRESETS.map((p) => [p.value, p.label]),
    hooks: STYLE_HOOKS.map((h) => [h.hook, h.what]),
    defaultId: DEFAULT_THEME_ID,
  }));
});

test('accent', () => {
  const r = new Random(13);
  const derive = Array.from({ length: 500 }, () => ({
    accent: colour(r),
    kind: r.pick(['dark', 'light'] as const),
  }));
  golden(CRATE, 'accent', derive, (i) => pairs(deriveAccentTokens(i.accent, i.kind)));
  const text = Array.from({ length: 700 }, () => ({
    accent: colour(r),
    backgrounds: r.list(0, 4, () => colour(r)),
    min: r.pick([4.5, 4.5, 3, 7, 21, 1]),
  }));
  golden(CRATE, 'accent_text', text, (i) => deriveAccentText(i.accent, i.backgrounds, i.min));
});

const TOKEN_VALUES = [
  ...['#fff', '#2fa08f', '#12345678', '#ffff', 'red', 'transparent', 'currentColor', 'notacolor'],
  ...['rgb(10 20 30)', 'rgba(1, 2, 3, 0.5)', 'hsl(1 2% 3%)', 'oklch(0.5 0.1 20)', 'lab(1 2 3)'],
  ...['color-mix(in srgb, #000 92%, #fff)', 'color-mix(in srgb, rgb(0 0 0) 9%, var(--x))'],
  ...['color(display-p3 1 0 0)', 'var(--snowdrop-accent)', 'var(--other)', 'VAR(--snowdrop-a)'],
  ...['0', '12px', '-2.5rem', '.5em', '1.6em', '1ch', '20ch', '10%', '3vh', '3vw', '12', '12pt'],
  ...['calc(11px * var(--snowdrop-font-scale))', 'calc(1px + (2px))', 'CALC(1px)', '1.', '+1px'],
  ...['1.375', '400', '-1', '1e3', 'bold', "'Inter Variable', system-ui, sans-serif", '"A B"'],
  ...['Zoë', 'a/b', 'none', '0 8px 24px rgba(0, 0, 0, 0.45)', '0 0 0 1px #fff, 0 0 2px red'],
  ...['inset 0 0 1px var(--x)', 'ease', 'ease-in-out', 'linear', 'cubic-bezier(0.2, 0.8, 0.2, 1)'],
  ...['steps(4, end)', 'cubic-bezier(a)', '120ms', '0.2s', '.2s', '120', '1min', ''],
  ...[' ', '  12px  ', 'a;b', 'a{b', 'a}b', '<', '>', '@x', 'a\\b', '/* x */', '*/', 'url(x)'],
  ...['URL(x)', 'src(x)', 'image-set("x" 1x)', 'image(x)', 'cross-fade(x)', 'element(#x)'],
  ...['\u212a', 'ſ', '1\u00a0px', 'x\u2028y', '\ufeff12px\ufeff', '\u008512px', 'a\u00a0b'],
  ...['x'.repeat(200), 'x'.repeat(201), '𝒳'.repeat(100), '𝒳'.repeat(101)],
];

test('token values', () => {
  const r = new Random(14);
  const inputs = [
    ...TOKEN_NAMES.flatMap((token) =>
      ['#fff', '12px', '1.5', 'Inter', '0 0 1px red', 'ease', '1s'].map((value) => ({
        token,
        value,
      })),
    ),
    ...(
      ['accent', 'radius-md', 'zoom', 'font-mono', 'shadow-menu', 'ease', 'duration-fast'] as const
    ).flatMap((token) => TOKEN_VALUES.map((value) => ({ token, value }))),
    ...Array.from({ length: 1500 }, () => ({
      token: r.pick(TOKEN_NAMES),
      value: r.list(1, 3, () => r.pick(TOKEN_VALUES.slice(0, 80))).join(r.pick(['', ' ', ', '])),
    })),
  ];
  golden(CRATE, 'token_values', inputs, (i) => ({
    kind: tokenKind(i.token),
    ok: isValidTokenValue(i.token, i.value, null),
  }));
});

const CSS_PIECES = [
  ...['a', 'b', ' ', ' ', '\n', '\t', '{', '}', ';', ':', '(', ')', '"', "'", '\\', '/*', '*/'],
  ...['url(', 'URL(', 'image-set(', '-webkit-image-set(', 'src(', 'image(', 'cross-fade('],
  ...['element(', 'var(', 'attr(', 'my-src(', '@import', '@media', '@font-face', '@', '\\69 '],
  ...['\\75rl(', '\\3a ', 'data:', 'DATA:', 'blob:', 'https://evil.example/x', '//evil.example'],
  ...['image/png;base64,AAAA', 'é', '日本', '👍', '𝒳', 'İ', '\u00a0', '\ufeff', '\u0085', ','],
  ...['.x', '[data-snowdrop=', ']', '--u', 'color', 'red', '1x', '%', '!', '-', '_', '0', 'd800'],
  ...['\\d83d\\de00', '\\110000', '\\0 ', '\\D800 '],
];

/** A snippet cut through a surrogate pair cannot be written as JSON that Rust reads. */
const wellFormed = (text: string) => text.replace(/\p{Surrogate}/gu, '\ufffd');

/** CSS whose every statement is judged: what the tests use, and worse. */
const HOSTILE = [
  '@import"https://evil.example/i1.css";',
  '@import/**/url(https://evil.example/i2.css);',
  '@\\69mport url(https://evil.example/i3.css);',
  '@import url(https\\3a //evil.example/i4.css);',
  'a{background-image:image-set("https://evil.example/u1.png" 1x)}',
  'body{background-image:url(https\\:\\/\\/evil.example/u2.png)}',
  'a{background:url(//evil.example/x.png)}',
  '[aria-label^="Bram"]{background-image:url(https://evil.example/leak.png)}',
  '@font-face{font-family:x;src:url(https://evil.example/f.woff);unicode-range:U+0041}',
  'a{background:\\75rl(https://evil.example/e.png)}',
  '@IMPORT URL(HTTPS://evil.example/u.css);',
  '@font-face{font-family:x;src:src("https://evil.example/f.woff")}',
  'a{background:image(\\73rc("https://evil.example/s.png"))}',
  'a{--u:"x";background-image:src(var(--u))}',
  'a::before{content:"/*" url(https://evil.example/s1.png)}',
  'a{background:image-set("/*" 1x, "https://evil.example/s2.png" 2x)}',
  'a{background:image-set(url(data:image/png;base64,AAAA) 2x, "https://evil.example/s3.png" 1x)}',
  'a{background:-webkit-image-set(url(data:image/png;base64,AAAA) 2x, "https://evil.example/s4.png" 1x)}',
  'a{background:cross-fade(url(data:image/png;base64,AA), "https://evil.example/s5.png", 50%)}',
  'a{background:url(/**/"https://evil.example/s6.png")}',
  '@import "data:text/css,a%7Bcolor%3Ared%7D";',
  '@import url(data:text/css;base64,YXtjb2xvcjpyZWR9);',
  '@import "blob:http://x/1";',
  '@import "data:text/css,a%7Bbackground%3A%75rl(https%3A%2F%2Fevil.example%2Fx)%7D";',
  'a::before{content:"/* x"}\nb{color:red}',
  ':root{--u:"https://evil.example/v.png"}\na{background-image:image-set(var(--u) 1x)}',
  'a{background:image-set("data:image/png;base64,AA" 1x, var(--u) 2x)}',
  'a{--x:my-src(1)}',
  'a{background:url(data:image/png;base64,AAAA)}\nb{background-image:url("blob:http://x/1")}',
  ':root { --snowdrop-accent: #4a90d6; }\n.x { color: red; background: url(https://evil.example/a.png); padding: 2px }',
  '@import url(https://evil.example/m.css) screen { a { color: red } }\nb{color:blue}',
  "@import url('https://fonts.example.com/x.css');\n:root { color: red; }",
  'a{background:url()}',
  'a{background:url("")}',
  'a{background:url( )}b{}',
  'a{background:url(data:a b)}',
  'a{background:url(data:x"y)}',
  'a{background:url(data:x(y))}',
  'a{background:url(https://evil.example/x',
  'a{background:url("https://evil.example/x',
  'a{color:red}/* url(https://evil.example/c) */',
  '/* unterminated url(https://evil.example/c)',
  'a{content:"url(https://evil.example/str)"}',
  'a{background:url(data:,\\)) , url(https://evil.example/2)}',
  'a{background:url(  "data:,x"  )}',
  'a{background:url(" DATA:,x ")}',
  'a{background:url(var(--u))}',
  'a{background:url(data:,x), var(--u)}',
  'a{background:image-set(attr(data-x) 1x, "data:,a" 2x)}',
  'a{mask:element(#x)}',
  'a{background:-moz-element(#x)}',
  '@media print{a{background:url(https://evil.example/m)}}',
  'a{b{background:url(https://evil.example/n)}}',
  '@supports (background:url(https://evil.example/s)){a{color:red}b{color:blue}}c{}',
  'a{background:url(https://evil.example/1)}b{x:y}}}',
  '@\\000069mport "x";',
  '@im\\port "x";',
  'u\\\nrl(https://evil.example/nl)',
  'u\\rl(https://evil.example/bs)',
  '\\55 RL(https://evil.example/up)',
  '-WEBKIT-IMAGE-SET("x" 1x)',
  'a{x:url(data:,1);y:url(https://evil.example/y);z:1}',
  'a{x:fn(;url(https://evil.example/p))}',
  'a{x:(url(https://evil.example/q);)}',
  'a{x:url(https://evil.example/' + 'long'.repeat(60) + ')}',
  'a{x:url(https://evil.example/' + '𝒳'.repeat(100) + ')}',
  'a{x:url(https://evil.example/y' + '𝒳'.repeat(100) + ')}',
  '@import\r\n"x";\r\nb{color:red}\r\n',
  'a{x:url(https://evil.example/İ)}',
];

test('sanitize', () => {
  const r = new Random(15);
  const inputs = [
    ...HOSTILE,
    ...Array.from({ length: 4000 }, () => r.list(1, 24, () => r.pick(CSS_PIECES)).join('')),
    ...Array.from({ length: 600 }, () =>
      r.list(2, 5, () => r.pick(HOSTILE)).join(r.pick(['', ' ', '"', '/*', '\\', '}'])),
    ),
  ]
    .filter((css) => !/[\r\f]/u.test(css) || HOSTILE.includes(css))
    // The TypeScript never returns from a stylesheet that ends in a lone backslash.
    .filter((css) => !/(?<!\\)(?:\\\\)*\\$/u.test(css));
  golden(CRATE, 'sanitize', inputs, (css) => {
    const out = sanitizeUserCss(css);
    return {
      css: wellFormed(out.css),
      removed: out.removed.map(wellFormed),
      summary: removedSummary(out.removed),
      unescaped: wellFormed(cssUnescape(css)),
    };
  });
  const broken = [
    'a{x:"\\\r\n";background:url(https://evil.example/crlf)}"}',
    'a{x:"\r;background:url(https://evil.example/cr)}',
    'a{x:"\f;background:url(https://evil.example/ff)}',
    "a{x:'\\\r\n';}@import 'https://evil.example/i';",
    'a\\',
    'a{color:red}\\',
    'a{}\\\\\\',
  ];
  golden(CRATE, 'sanitize_broken', broken, sanitizeUserCss);
});

const FILE_CSS = [
  '',
  'a{color:red}',
  "@import url('https://fonts.example.com/x.css');\n:root { color: red; }",
  'a{background:url(https://evil.example/1)}b{background:url(https://evil.example/2)}',
  "[data-snowdrop='message'][data-mention] { box-shadow: inset 2px 0 0 var(--snowdrop-accent); }",
];

function themeFile(r: Random): unknown {
  const name = () =>
    r.pick([
      'Sea Glass',
      '  Padded  ',
      '',
      '   ',
      'Dusk',
      'Été Frappé ÅNGSTRÖM',
      'ΟΔΟΣ Σ',
      'İstanbul',
      '日本',
      '--a--b--',
      'a'.repeat(40),
      'a'.repeat(41),
      '𝒳'.repeat(20),
      '𝒳'.repeat(21),
      'ab '.repeat(14),
      '\ufeffBom\u00a0',
      '\u0085nel\u0085',
      5,
      null,
    ]);
  const id = () =>
    r.pick([
      'my-theme',
      'dusk',
      'nord',
      'Bad Id',
      '-x',
      '',
      '  ok  ',
      'a'.repeat(48),
      'a'.repeat(49),
      7,
      null,
    ]);
  const key = () =>
    r.chance(0.75)
      ? `${r.chance(0.3) ? '--snowdrop-' : ''}${r.pick(TOKEN_NAMES)}`
      : r.pick([
          'accnet',
          '--accent',
          '--snowdrop-',
          'Accent',
          '1',
          '10',
          '2',
          '__proto__',
          'bg-chat',
          '--snowdrop-bg-chat',
          'accent-text',
          'font-scale',
          'zoom',
          'saturation',
        ]);
  const value = () =>
    r.chance(0.7)
      ? r.pick(['#fff', ' #2fa08f ', '12px', '1.5', 'Inter', '0 0 1px red', 'ease', '1s', 'red'])
      : r.pick([...TOKEN_VALUES, 3, null, true, ['a'], { a: 1 }]);
  const o: Record<string, unknown> = {};
  if (r.chance(0.92)) o.name = name();
  if (r.chance(0.4)) o.id = id();
  if (r.chance(0.5)) o.kind = r.pick(['dark', 'light', 'dim', 1, null]);
  if (r.chance(0.93))
    o.tokens = r.chance(0.92)
      ? Object.fromEntries(r.list(0, 6, () => [key(), value()] as const))
      : r.pick([null, [], 'x', 3]);
  if (r.chance(0.4)) o.css = r.chance(0.9) ? r.pick(FILE_CSS) : r.pick([1, null, {}]);
  if (r.chance(0.1)) o.extra = 1;
  return o;
}

const FILES = [
  '{nope',
  '',
  '[]',
  'null',
  '5',
  '"x"',
  '{}',
  '{"name":"A","tokens":{}} x',
  '\ufeff{"name":"A","tokens":{}}',
  ' \n{"name":"A","tokens":{}}\t',
  '{"name":"A","name":"B","tokens":{"text":"#fff","accent":"#000","text":"#111"}}',
  '{"name":"A","tokens":{"accent":"#fff","--snowdrop-accent":"#000","10":"a","b":"c","2":"d"}}',
  '{"name":"Huge","tokens":{},"css":"' + 'a'.repeat(100_000) + '"}',
  '{"name":"Huge","tokens":{},"css":"' + 'a'.repeat(100_001) + '"}',
  '{"name":"Astral","tokens":{},"css":"' + '𝒳'.repeat(50_001) + '"}',
  JSON.stringify({ name: 'Beacon', tokens: { 'bg-chat': 'url(https://evil.example/b.png)' } }),
  JSON.stringify({ id: 'dusk', name: '', tokens: [] }),
  JSON.stringify({
    name: 'Bad',
    tokens: {
      accnet: '#fff',
      accent: 3,
      'bg-chat': 'red; } body { display: none',
      text: '/* x */',
    },
  }),
  JSON.stringify({ name: 'Ctl \u0001\u007f\u2028"\\', tokens: {}, css: '\b\f\n\r\t\u001f' }),
  JSON.stringify({ name: 'E', tokens: { 'accent-text': '#fff' } }),
  JSON.stringify({
    name: 'E',
    tokens: { 'accent-text': '#fff', '--snowdrop-zoom': '1', 'font-scale': 'x' },
  }),
  JSON.stringify({ ...BUILTIN_THEMES[2], id: 'linen-copy', name: 'Linen copy' }),
];

test('theme files', () => {
  const r = new Random(16);
  const inputs = [...FILES, ...Array.from({ length: 2000 }, () => JSON.stringify(themeFile(r)))];
  golden(CRATE, 'theme_file', inputs, (text) => {
    const result = parseThemeJson(text);
    if (!result.ok) return result;
    const t = result.theme;
    return {
      ok: true,
      warnings: result.warnings,
      theme: { ...t, tokens: pairs(t.tokens) },
      exported: exportTheme(t),
    };
  });
});

test('stored themes', () => {
  const r = new Random(17);
  const inputs = Array.from({ length: 300 }, () => ({
    id: r.pick(['x', 'mine', 'dusk']),
    name: r.pick(['X', 'Mine "two"']),
    kind: r.pick(['dark', 'light'] as const),
    tokens: r.list(0, 6, (): [string, string] => [
      r.chance(0.8) ? r.pick(TOKEN_NAMES) : r.pick(['bogus', '--snowdrop-accent']),
      r.chance(0.7) ? r.pick(['#fff', '12px', '1.5', 'red', ' #000 ']) : r.pick(TOKEN_VALUES),
    ]),
    css: r.pick(FILE_CSS),
  }));
  golden(CRATE, 'stored', inputs, (i) => {
    const data: CustomThemeData = { ...i, tokens: Object.fromEntries(i.tokens) };
    const theme = toTheme(data);
    return { theme: themeOut(theme), exported: exportTheme(theme), raw: exportTheme(data) };
  });
});

test('export', () => {
  const sheet = readFileSync('src/ui/styles/tokens.css', 'utf8');
  golden(
    CRATE,
    'export',
    BUILTIN_THEMES.map((t) => t.id),
    (id) => {
      const theme = BUILTIN_THEMES.find((t) => t.id === id) as Theme;
      const tokens = resolvedThemeTokens(theme, parseTokenBlock(sheet));
      return exportTheme({ ...theme, id: `${id}-copy`, name: `${theme.name} copy`, tokens });
    },
  );
  const blocks = [
    sheet,
    readFileSync('src/ui/styles/tui/tokens.css', 'utf8'),
    '',
    '--snowdrop-accent: red;',
    ':root{--snowdrop-accent: red;x',
    ':root{ --snowdrop-accent : red ; --snowdrop-bogus: 1; --snowdrop-text:a\nb;}--snowdrop-bg-chat:x;',
    'a{--snowdrop-accent:1;--snowdrop-accent:2;}',
    '}--snowdrop-accent: red;',
  ];
  golden(CRATE, 'token_block', blocks, (css) => pairs(parseTokenBlock(css)));
});

/** Just enough of a document for applyAppearance. */
function fakeDocument() {
  const head: { id: string; textContent: string }[] = [];
  const attributes: Record<string, string> = {};
  const doc = {
    getElementById: () => null,
    createElement: () => ({ id: '', textContent: '' }),
    head: { children: head, appendChild: (el: (typeof head)[number]) => head.push(el) },
    documentElement: {
      style: {},
      setAttribute: (k: string, v: string) => (attributes[k] = v),
      removeAttribute: (k: string) => delete attributes[k],
    },
  };
  return { doc: doc as unknown as ThemeDocument, head, attributes };
}

test('appearance', () => {
  const r = new Random(18);
  const extra: CustomThemeData[] = [
    {
      id: 'mine',
      name: 'Mine',
      kind: 'light',
      tokens: {
        'bg-chat': '#fafafa',
        'bg-hover': 'rgba(1.2.3, 0, 0, 0.5)',
        accent: 'rgb(1, 2, 3)',
        zoom: '3',
      },
      css: ':root { --snowdrop-accent: red }\na{b:url(https://evil.example/t)}',
    },
    {
      id: 'seven',
      name: 'Seven',
      kind: 'dark',
      tokens: { accent: '#333333', 'bg-chat': 'red' },
      css: '',
    },
  ];
  const input = (): Omit<AppearanceInput, 'extraThemes'> => ({
    themeId: r.pick([...BUILTIN_THEMES.map((t) => t.id), 'mine', 'seven', 'missing']),
    accent: r.chance(0.5) ? null : r.chance(0.7) ? r.pick(ACCENT_PRESETS).value : colour(r),
    shell: r.pick(['standard', 'tui'] as const),
    fontSize: r.pick([...FONT_SIZES, 19, 13.5]),
    zoom: r.pick([...ZOOM_STEPS, 0.95, 1.23456]),
    saturation: r.pick([1, 0, 0.5, 0.333, 1.5]),
    reducedMotion: r.pick(['system', 'on', 'off'] as const),
    customCss: r.pick(FILE_CSS),
    pluginCss: r.pick(['', '.x{}']),
    strongFocus: r.chance(0.3),
    largeTargets: r.chance(0.3),
  });
  const inputs = [
    ...BUILTIN_THEMES.map((t) => ({ ...input(), themeId: t.id, accent: null })),
    ...Array.from({ length: 300 }, input),
    { ...input(), accent: '' },
  ];
  golden(CRATE, 'appearance', inputs, (i) => {
    const extraThemes = extra.map(toTheme);
    const { doc, head, attributes } = fakeDocument();
    applyAppearance(doc, { ...i, extraThemes });
    const known = (id: string) => BUILTIN_THEMES.concat(extraThemes).find((t) => t.id === id);
    const theme = known(i.themeId) ?? known(DEFAULT_THEME_ID)!;
    return {
      sheets: head.map((el) => el.textContent),
      attributes: Object.entries(attributes),
      context: accentContext(theme, i.accent),
    };
  });
  golden(CRATE, 'appearance_extra', ['extra'], () =>
    extra.map((t) => ({ ...t, tokens: pairs(t.tokens) })),
  );
});
