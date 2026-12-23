/**
 * Built-in themes ported from popular palettes: Rosé Pine, Catppuccin, Gruvbox, Nord, Everforest,
 * Tokyo Night, Dracula and Kanagawa (19 themes). Raw colours are allowed here, in builtin.ts and in
 * tokens.css only (docs/agents/ARCHITECTURE.md, "Code conventions").
 *
 * The palette objects below are the upstream values, verbatim (sources and licences: credits.ts and
 * THIRD_PARTY_NOTICES.md). Each theme's `Spec` maps palette roles onto Snowdrop's tokens the way the
 * palette's own app ports do (rail → sidebar → chat → elevated → floating/input, from its darkest to
 * its lightest surface for dark themes, the reverse for light ones); `build` turns a spec into tokens.
 *
 * Three kinds of token value come out, and PALETTE_META records which is which:
 *  - a palette colour used as is;
 *  - derived from palette colours with color.ts (alpha tints for hover/border/scrollbar/shadow, accent
 *    hover/active/soft as the engine derives them, a surface step the palette lacks via `mix`/`lift`,
 *    text-strong, the 12 avatar hues when a palette has fewer accents);
 *  - contrast-adjusted: a palette colour whose own pair fails WCAG 4.5:1, moved along OKLCH lightness
 *    (away from the backgrounds) by the least amount that passes, and recorded in `adjusted`.
 */
import type { Theme, ThemeKind } from './builtin';
import {
  adjustLightness,
  compositeOver,
  contrastRatio,
  parseHex,
  relativeLuminance,
  rgbToOklch,
  withAlpha,
} from './color';
import type { TokenName, TokenOverrides } from './tokens';

type Palette = Readonly<Record<string, string>>;

// ───────────────────────────── Palettes (upstream values) ─────────────────────────────

const ROSE_PINE = {
  nc: '#16141f',
  base: '#191724',
  surface: '#1f1d2e',
  overlay: '#26233a',
  muted: '#6e6a86',
  subtle: '#908caa',
  text: '#e0def4',
  love: '#eb6f92',
  gold: '#f6c177',
  rose: '#ebbcba',
  pine: '#31748f',
  foam: '#9ccfd8',
  iris: '#c4a7e7',
  leaf: '#95b1ac',
  highlightLow: '#21202e',
  highlightMed: '#403d52',
  highlightHigh: '#524f67',
};
const ROSE_PINE_MOON = {
  nc: '#1f1d30',
  base: '#232136',
  surface: '#2a273f',
  overlay: '#393552',
  muted: '#6e6a86',
  subtle: '#908caa',
  text: '#e0def4',
  love: '#eb6f92',
  gold: '#f6c177',
  rose: '#ea9a97',
  pine: '#3e8fb0',
  foam: '#9ccfd8',
  iris: '#c4a7e7',
  leaf: '#95b1ac',
  highlightLow: '#2a283e',
  highlightMed: '#44415a',
  highlightHigh: '#56526e',
};
const ROSE_PINE_DAWN = {
  nc: '#f8f0e7',
  base: '#faf4ed',
  surface: '#fffaf3',
  overlay: '#f2e9e1',
  muted: '#9893a5',
  subtle: '#797593',
  text: '#464261',
  love: '#b4637a',
  gold: '#ea9d34',
  rose: '#d7827e',
  pine: '#286983',
  foam: '#56949f',
  iris: '#907aa9',
  leaf: '#6d8f89',
  highlightLow: '#f4ede8',
  highlightMed: '#dfdad9',
  highlightHigh: '#cecacd',
};

const LATTE = {
  rosewater: '#dc8a78',
  flamingo: '#dd7878',
  pink: '#ea76cb',
  mauve: '#8839ef',
  red: '#d20f39',
  maroon: '#e64553',
  peach: '#fe640b',
  yellow: '#df8e1d',
  green: '#40a02b',
  teal: '#179299',
  sky: '#04a5e5',
  sapphire: '#209fb5',
  blue: '#1e66f5',
  lavender: '#7287fd',
  text: '#4c4f69',
  subtext1: '#5c5f77',
  subtext0: '#6c6f85',
  overlay2: '#7c7f93',
  overlay1: '#8c8fa1',
  overlay0: '#9ca0b0',
  surface2: '#acb0be',
  surface1: '#bcc0cc',
  surface0: '#ccd0da',
  base: '#eff1f5',
  mantle: '#e6e9ef',
  crust: '#dce0e8',
};
const FRAPPE = {
  rosewater: '#f2d5cf',
  flamingo: '#eebebe',
  pink: '#f4b8e4',
  mauve: '#ca9ee6',
  red: '#e78284',
  maroon: '#ea999c',
  peach: '#ef9f76',
  yellow: '#e5c890',
  green: '#a6d189',
  teal: '#81c8be',
  sky: '#99d1db',
  sapphire: '#85c1dc',
  blue: '#8caaee',
  lavender: '#babbf1',
  text: '#c6d0f5',
  subtext1: '#b5bfe2',
  subtext0: '#a5adce',
  overlay2: '#949cbb',
  overlay1: '#838ba7',
  overlay0: '#737994',
  surface2: '#626880',
  surface1: '#51576d',
  surface0: '#414559',
  base: '#303446',
  mantle: '#292c3c',
  crust: '#232634',
};
const MACCHIATO = {
  rosewater: '#f4dbd6',
  flamingo: '#f0c6c6',
  pink: '#f5bde6',
  mauve: '#c6a0f6',
  red: '#ed8796',
  maroon: '#ee99a0',
  peach: '#f5a97f',
  yellow: '#eed49f',
  green: '#a6da95',
  teal: '#8bd5ca',
  sky: '#91d7e3',
  sapphire: '#7dc4e4',
  blue: '#8aadf4',
  lavender: '#b7bdf8',
  text: '#cad3f5',
  subtext1: '#b8c0e0',
  subtext0: '#a5adcb',
  overlay2: '#939ab7',
  overlay1: '#8087a2',
  overlay0: '#6e738d',
  surface2: '#5b6078',
  surface1: '#494d64',
  surface0: '#363a4f',
  base: '#24273a',
  mantle: '#1e2030',
  crust: '#181926',
};
const MOCHA = {
  rosewater: '#f5e0dc',
  flamingo: '#f2cdcd',
  pink: '#f5c2e7',
  mauve: '#cba6f7',
  red: '#f38ba8',
  maroon: '#eba0ac',
  peach: '#fab387',
  yellow: '#f9e2af',
  green: '#a6e3a1',
  teal: '#94e2d5',
  sky: '#89dceb',
  sapphire: '#74c7ec',
  blue: '#89b4fa',
  lavender: '#b4befe',
  text: '#cdd6f4',
  subtext1: '#bac2de',
  subtext0: '#a6adc8',
  overlay2: '#9399b2',
  overlay1: '#7f849c',
  overlay0: '#6c7086',
  surface2: '#585b70',
  surface1: '#45475a',
  surface0: '#313244',
  base: '#1e1e2e',
  mantle: '#181825',
  crust: '#11111b',
};

const GRUVBOX_DARK = {
  dark0Hard: '#1d2021',
  dark0: '#282828',
  dark0Soft: '#32302f',
  dark1: '#3c3836',
  dark2: '#504945',
  dark3: '#665c54',
  dark4: '#7c6f64',
  gray: '#928374',
  light0: '#fbf1c7',
  light1: '#ebdbb2',
  light2: '#d5c4a1',
  light3: '#bdae93',
  light4: '#a89984',
  red: '#fb4934',
  green: '#b8bb26',
  yellow: '#fabd2f',
  blue: '#83a598',
  purple: '#d3869b',
  aqua: '#8ec07c',
  orange: '#fe8019',
  neutralRed: '#cc241d',
  neutralGreen: '#98971a',
  neutralYellow: '#d79921',
  neutralBlue: '#458588',
  neutralPurple: '#b16286',
  neutralAqua: '#689d6a',
  neutralOrange: '#d65d0e',
};
const GRUVBOX_LIGHT = {
  light0Hard: '#f9f5d7',
  light0: '#fbf1c7',
  light0Soft: '#f2e5bc',
  light1: '#ebdbb2',
  light2: '#d5c4a1',
  light3: '#bdae93',
  light4: '#a89984',
  gray: '#928374',
  dark0: '#282828',
  dark1: '#3c3836',
  dark2: '#504945',
  dark3: '#665c54',
  dark4: '#7c6f64',
  red: '#9d0006',
  green: '#79740e',
  yellow: '#b57614',
  blue: '#076678',
  purple: '#8f3f71',
  aqua: '#427b58',
  orange: '#af3a03',
  neutralRed: '#cc241d',
  neutralGreen: '#98971a',
  neutralYellow: '#d79921',
  neutralBlue: '#458588',
  neutralPurple: '#b16286',
  neutralAqua: '#689d6a',
  neutralOrange: '#d65d0e',
};

const NORD = {
  nord0: '#2e3440',
  nord1: '#3b4252',
  nord2: '#434c5e',
  nord3: '#4c566a',
  nord4: '#d8dee9',
  nord5: '#e5e9f0',
  nord6: '#eceff4',
  nord7: '#8fbcbb',
  nord8: '#88c0d0',
  nord9: '#81a1c1',
  nord10: '#5e81ac',
  nord11: '#bf616a',
  nord12: '#d08770',
  nord13: '#ebcb8b',
  nord14: '#a3be8c',
  nord15: '#b48ead',
};

const EVERFOREST_DARK = {
  bgDim: '#232a2e',
  bg0: '#2d353b',
  bg1: '#343f44',
  bg2: '#3d484d',
  bg3: '#475258',
  bg4: '#4f585e',
  bg5: '#56635f',
  fg: '#d3c6aa',
  red: '#e67e80',
  orange: '#e69875',
  yellow: '#dbbc7f',
  green: '#a7c080',
  aqua: '#83c092',
  blue: '#7fbbb3',
  purple: '#d699b6',
  grey0: '#7a8478',
  grey1: '#859289',
  grey2: '#9da9a0',
};
const EVERFOREST_LIGHT = {
  bgDim: '#efebd4',
  bg0: '#fdf6e3',
  bg1: '#f4f0d9',
  bg2: '#efebd4',
  bg3: '#e6e2cc',
  bg4: '#e0dcc7',
  bg5: '#bdc3af',
  fg: '#5c6a72',
  red: '#f85552',
  orange: '#f57d26',
  yellow: '#dfa000',
  green: '#8da101',
  aqua: '#35a77c',
  blue: '#3a94c5',
  purple: '#df69ba',
  grey0: '#a6b0a0',
  grey1: '#939f91',
  grey2: '#829181',
};

const TOKYO_STORM = {
  bg: '#24283b',
  bgDark: '#1f2335',
  bgHighlight: '#292e42',
  fg: '#c0caf5',
  fgDark: '#a9b1d6',
  comment: '#565f89',
  blue: '#7aa2f7',
  cyan: '#7dcfff',
  magenta: '#bb9af7',
  purple: '#9d7cd8',
  orange: '#ff9e64',
  yellow: '#e0af68',
  green: '#9ece6a',
  red: '#f7768e',
  teal: '#1abc9c',
  terminalBlack: '#414868',
  fgGutter: '#3b4261',
  dark3: '#545c7e',
  dark5: '#737aa2',
  selection: '#2e3c64',
};
const TOKYO_NIGHT = {
  ...TOKYO_STORM,
  bg: '#1a1b26',
  bgDark: '#16161e',
  bgDark1: '#0c0e14',
  selection: '#283457',
};
const TOKYO_DAY = {
  background: '#e1e2e7',
  foreground: '#3760bf',
  selection: '#b7c1e3',
  url: '#387068',
  activeTab: '#2e7de9',
  tabFg: '#d0d5e3',
  inactiveBg: '#c4c8da',
  inactiveFg: '#8990b3',
  color0: '#b4b5b9',
  red: '#f52a65',
  green: '#587539',
  yellow: '#8c6c3e',
  blue: '#2e7de9',
  magenta: '#9854f1',
  cyan: '#007197',
  color7: '#6172b0',
  color8: '#a1a6c5',
  orange: '#b15c00',
  red2: '#c64343',
};

const DRACULA = {
  background: '#282a36',
  foreground: '#f8f8f2',
  selection: '#44475a',
  comment: '#6272a4',
  red: '#ff5555',
  orange: '#ffb86c',
  yellow: '#f1fa8c',
  green: '#50fa7b',
  purple: '#bd93f9',
  cyan: '#8be9fd',
  pink: '#ff79c6',
};

const KANAGAWA_WAVE = {
  sumiInk0: '#16161d',
  sumiInk2: '#1a1a22',
  sumiInk3: '#1f1f28',
  sumiInk4: '#2a2a37',
  sumiInk5: '#363646',
  sumiInk6: '#54546d',
  fujiWhite: '#dcd7ba',
  oldWhite: '#c8c093',
  springViolet1: '#938aa9',
  springViolet2: '#9cabca',
  oniViolet: '#957fb8',
  crystalBlue: '#7e9cd8',
  springBlue: '#7fb4ca',
  waveAqua2: '#7aa89f',
  springGreen: '#98bb6c',
  carpYellow: '#e6c384',
  autumnYellow: '#dca561',
  roninYellow: '#ff9e3b',
  surimiOrange: '#ffa066',
  sakuraPink: '#d27e99',
  waveRed: '#e46876',
  peachRed: '#ff5d62',
  autumnRed: '#c34043',
};
const KANAGAWA_DRAGON = {
  dragonBlack0: '#0d0c0c',
  dragonBlack1: '#12120f',
  dragonBlack3: '#181616',
  dragonBlack4: '#282727',
  dragonBlack5: '#393836',
  dragonBlack6: '#625e5a',
  dragonWhite: '#c5c9c5',
  dragonGray: '#a6a69c',
  dragonGray2: '#9e9b93',
  dragonGray3: '#7a8382',
  dragonGreen2: '#8a9a7b',
  dragonPink: '#a292a3',
  dragonOrange: '#b6927b',
  dragonBlue2: '#8ba4b0',
  dragonViolet: '#8992a7',
  dragonRed: '#c4746e',
  dragonAqua: '#8ea4a2',
  dragonAsh: '#737c73',
  dragonTeal: '#949fb5',
  dragonYellow: '#c4b28a',
};
const KANAGAWA_LOTUS = {
  lotusInk1: '#545464',
  lotusInk2: '#43436c',
  lotusGray3: '#8a8980',
  lotusWhite0: '#d5cea3',
  lotusWhite2: '#e5ddb0',
  lotusWhite3: '#f2ecbc',
  lotusViolet1: '#a09cac',
  lotusViolet2: '#766b90',
  lotusViolet4: '#624c83',
  lotusBlue4: '#4d699b',
  lotusBlue5: '#5d57a3',
  lotusGreen: '#6f894e',
  lotusPink: '#b35b79',
  lotusOrange: '#cc6d00',
  lotusYellow: '#77713f',
  lotusYellow2: '#836f4a',
  lotusRed: '#c84053',
  lotusAqua: '#597b75',
  lotusAqua2: '#5e857a',
  lotusTeal1: '#4e8ca2',
  lotusTeal3: '#5a7785',
};

// ───────────────────────────── Colour helpers ─────────────────────────────

const MIN_CONTRAST = 4.5;
const lc = (c: string): string => c.toLowerCase();

/** `a` laid over `b` at opacity `t`: a surface step between two palette colours. */
const mix = (a: string, b: string, t: number): string => compositeOver(withAlpha(a, t), b) ?? a;
/** A palette colour moved along OKLCH lightness (hue kept). */
const lift = adjustLightness;

const lum = (c: string): number => relativeLuminance(parseHex(c) ?? { r: 0, g: 0, b: 0 });

function hardest(
  color: string,
  backgrounds: readonly string[],
): { ratio: number; against: string } {
  let ratio = Infinity;
  let against = backgrounds[0] as string;
  for (const bg of backgrounds) {
    const r = contrastRatio(color, bg);
    if (r < ratio) {
      ratio = r;
      against = bg;
    }
  }
  return { ratio, against };
}

/**
 * Moves `color` along OKLCH lightness (`dir` 1 = lighter, -1 = darker) by the smallest 0.005 step
 * count that reaches 4.5:1 on every background; unchanged when it already does.
 */
function fitAway(color: string, backgrounds: readonly string[], dir: 1 | -1): string {
  if (hardest(color, backgrounds).ratio >= MIN_CONTRAST) return color;
  for (let step = 1; step <= 200; step++) {
    const next = adjustLightness(color, dir * 0.005 * step);
    if (hardest(next, backgrounds).ratio >= MIN_CONTRAST) return next;
  }
  return dir > 0 ? '#ffffff' : '#000000';
}

/** Of `candidates`, the colour that reads best (worst-case contrast) on every one of `backgrounds`. */
function bestOn(backgrounds: readonly string[], candidates: readonly string[]): string {
  let best = candidates[0] as string;
  let bestRatio = -1;
  for (const c of candidates) {
    const { ratio } = hardest(c, backgrounds);
    if (ratio > bestRatio) {
      best = c;
      bestRatio = ratio;
    }
  }
  return best;
}

// ───────────────────────────── Specs and builder ─────────────────────────────

interface Spec {
  id: string;
  name: string;
  description: string;
  family: string;
  kind: ThemeKind;
  palette: Palette;
  /** Rail → sidebar → chat → elevated → floating, and the composer/input surface. */
  rail: string;
  sidebar: string;
  chat: string;
  elevated: string;
  floating: string;
  input: string;
  text: string;
  /** Defaults to `text` moved 0.06 lighter (dark) or 0.08 darker (light). */
  strong?: string;
  muted: string;
  faint: string;
  link: string;
  accent: string;
  danger: string;
  success: string;
  warning: string;
  info: string;
  /** The block that hides spoiler text. */
  spoiler: string;
  /** Palette accents in hue order; fewer than 12 are filled up with mixes of neighbours. */
  avatars: readonly string[];
}

export interface PaletteAdjustment {
  token: TokenName;
  /** The palette (or derived) colour before the contrast fit. */
  from: string;
  to: string;
  /** The background it is held against at 4.5:1 (the hardest one). */
  against: string;
}

export interface PaletteMeta {
  /** Every colour of the source palette (lowercase hex). */
  palette: readonly string[];
  /** Tokens whose value is derived from palette colours (alpha tints, steps, mixes). */
  derived: readonly TokenName[];
  /** Tokens moved off their palette colour to reach 4.5:1, with before/after. */
  adjusted: readonly PaletteAdjustment[];
}

const AVATAR_COUNT = 12;

function fillAvatars(colors: readonly string[]): string[] {
  const out = [...colors];
  for (let i = 0; out.length < AVATAR_COUNT; i++) {
    out.push(
      mix(colors[i % colors.length] as string, colors[(i + 1) % colors.length] as string, 0.5),
    );
  }
  return out.slice(0, AVATAR_COUNT);
}

function build(spec: Spec): { theme: Theme; meta: PaletteMeta } {
  const dark = spec.kind === 'dark';
  const dir: 1 | -1 = dark ? 1 : -1;
  const tokens: TokenOverrides = {};
  const adjusted: PaletteAdjustment[] = [];
  const set = (name: TokenName, value: string): void => {
    tokens[name] = value;
  };
  const fit = (name: TokenName, base: string, backgrounds: readonly string[], d: 1 | -1): void => {
    const to = fitAway(base, backgrounds, d);
    if (to !== lc(base)) {
      adjusted.push({ token: name, from: lc(base), to, against: hardest(to, backgrounds).against });
    }
    set(name, to);
  };

  // Surfaces and the tints painted over them.
  const surfaces = [
    spec.rail,
    spec.sidebar,
    spec.chat,
    spec.elevated,
    spec.floating,
    spec.input,
  ].map(lc);
  set('bg-rail', lc(spec.rail));
  set('bg-sidebar', lc(spec.sidebar));
  set('bg-chat', lc(spec.chat));
  set('bg-elevated', lc(spec.elevated));
  set('bg-floating', lc(spec.floating));
  set('bg-input', lc(spec.input));
  const text = lc(spec.text);
  const hover = withAlpha(text, 0.05);
  const active = withAlpha(text, dark ? 0.09 : 0.08);
  const selected = withAlpha(text, dark ? 0.12 : 0.1);
  set('bg-hover', hover);
  set('bg-active', active);
  set('bg-selected', selected);
  set('bg-overlay', dark ? withAlpha(spec.rail, 0.72) : withAlpha(text, 0.45));
  set('border', withAlpha(text, dark ? 0.08 : 0.1));
  set('border-strong', withAlpha(text, dark ? 0.16 : 0.18));
  set('code-bg', lc(dark ? spec.rail : spec.sidebar));
  set('spoiler-bg', lc(spec.spoiler));

  // Every opaque colour text sits on (what textSurfaces() in the engine computes), plus code blocks.
  const onSurfaces = new Set<string>([...surfaces, tokens['code-bg'] as string]);
  for (const [name, base] of [
    ['bg-chat', spec.chat],
    ['bg-sidebar', spec.sidebar],
    ['bg-elevated', spec.elevated],
    ['bg-floating', spec.floating],
  ] as const) {
    const tints = name === 'bg-chat' || name === 'bg-sidebar' ? [hover, selected] : [hover];
    for (const tint of tints) {
      const mixed = compositeOver(tint, lc(base));
      if (mixed) onSurfaces.add(mixed);
    }
  }
  const S = [...onSurfaces];

  // Text scale and links.
  fit('text', text, S, dir);
  const fittedText = tokens.text as string;
  fit('text-strong', lc(spec.strong ?? lift(fittedText, dark ? 0.06 : -0.08)), S, dir);
  fit('text-muted', lc(spec.muted), S, dir);
  fit('text-faint', lc(spec.faint), S, dir);
  // Keep the scale readable as a scale: the contrast fit can squeeze muted and faint together on a
  // light/hovered surface, so muted moves further toward the text colour until it clearly leads faint
  // on the chat surface (never past text itself).
  const chatBg = tokens['bg-chat'] as string;
  const onChat = (name: TokenName): number => contrastRatio(tokens[name] as string, chatBg);
  let muted = tokens['text-muted'] as string;
  for (let i = 0; i < 40 && contrastRatio(muted, chatBg) < onChat('text-faint') + 0.6; i++) {
    const next = adjustLightness(muted, dir * 0.005);
    if (contrastRatio(next, chatBg) > onChat('text') - 0.3) break;
    muted = next;
  }
  if (muted !== tokens['text-muted']) {
    const from = adjusted.find((a) => a.token === 'text-muted')?.from ?? lc(spec.muted);
    const record: PaletteAdjustment = {
      token: 'text-muted',
      from,
      to: muted,
      against: hardest(muted, S).against,
    };
    const at = adjusted.findIndex((a) => a.token === 'text-muted');
    if (at >= 0) adjusted[at] = record;
    else adjusted.push(record);
    set('text-muted', muted);
  }
  fit('text-link', lc(spec.link), S, dir);

  // Accent family, derived from the accent the way the engine derives it from an override.
  const accent = lc(spec.accent);
  set('accent', accent);
  set('accent-hover', lift(accent, 0.05 * dir));
  set('accent-active', lift(accent, -0.06 * dir));
  set('accent-soft', withAlpha(accent, 0.16));
  set('mention-bg', withAlpha(accent, 0.1));
  set('mention-bar', accent);
  set('mention-pill-bg', withAlpha(accent, 0.22));
  set('focus-ring', accent);
  const pills = [spec.chat, spec.sidebar, spec.elevated, spec.floating]
    .map((b) => compositeOver(withAlpha(accent, 0.22), lc(b)))
    .filter((c): c is string => c !== null);
  fit('mention-pill-text', tokens['text-strong'] as string, pills, dir);

  // Status colours (text on every surface) and the filled danger button.
  fit('danger', lc(spec.danger), S, dir);
  fit('success', lc(spec.success), S, dir);
  fit('warning', lc(spec.warning), S, dir);
  fit('info', lc(spec.info), S, dir);
  set('danger-soft', withAlpha(spec.danger, 0.14));
  set('highlight-bg', withAlpha(spec.warning, dark ? 0.14 : 0.25));
  set('scrollbar-thumb', withAlpha(text, dark ? 0.16 : 0.22));

  // Text on filled accent / danger / avatars: whichever of the palette's darkest and lightest
  // colours reads best; adjusted only when none reaches 4.5:1.
  const inks = [spec.rail, spec.chat, spec.elevated, spec.text].map(lc);
  const onFill = (name: TokenName, fill: string): void => {
    const best = bestOn([fill], inks);
    if (hardest(best, [fill]).ratio >= MIN_CONTRAST) {
      set(name, best);
      return;
    }
    // Neither end of the palette reaches 4.5:1 on a mid-tone fill: take the smaller lightness move,
    // lighter or darker, that does.
    const lighter = fitAway(best, [fill], 1);
    const darker = fitAway(best, [fill], -1);
    const ok = (c: string) => hardest(c, [fill]).ratio >= MIN_CONTRAST;
    const l = (c: string) => rgbToOklch(parseHex(c) ?? { r: 0, g: 0, b: 0 }).l;
    const to =
      ok(lighter) && (!ok(darker) || l(lighter) - l(best) <= l(best) - l(darker))
        ? lighter
        : darker;
    adjusted.push({ token: name, from: best, to, against: fill });
    set(name, to);
  };
  onFill('text-on-accent', accent);
  if (dark) {
    const dangerFill = lc(spec.danger);
    set('danger-strong', dangerFill);
    onFill('text-on-danger', dangerFill);
  } else {
    // Light themes: the palette's lightest surface as the label, on the red deepened until it holds.
    const label = lc(spec.elevated);
    set('text-on-danger', label);
    fit('danger-strong', lc(spec.danger), [label], -1);
  }

  const avatars = fillAvatars(spec.avatars).map(lc);
  const onAvatar = bestOn(avatars, inks);
  set('text-on-avatar', onAvatar);
  const avatarDir: 1 | -1 = lum(onAvatar) > lum(avatars[0] as string) ? -1 : 1;
  avatars.forEach((hue, i) => {
    fit(`avatar-${i + 1}` as TokenName, hue, [onAvatar], avatarDir);
  });

  if (!dark) {
    // Light themes: shadows tinted with the text colour instead of black (as Linen does).
    set('shadow-menu', `0 8px 24px ${withAlpha(text, 0.14)}, 0 0 0 1px ${withAlpha(text, 0.08)}`);
    set(
      'shadow-popout',
      `0 12px 32px ${withAlpha(text, 0.16)}, 0 0 0 1px ${withAlpha(text, 0.08)}`,
    );
    set('shadow-modal', `0 24px 64px ${withAlpha(text, 0.22)}, 0 0 0 1px ${withAlpha(text, 0.08)}`);
  }

  const palette = Object.values(spec.palette).map(lc);
  const paletteSet = new Set(palette);
  const adjustedNames = new Set(adjusted.map((a) => a.token));
  const derived = (Object.entries(tokens) as [TokenName, string][])
    .filter(([name, value]) => !adjustedNames.has(name) && !paletteSet.has(lc(value)))
    .map(([name]) => name);

  const theme: Theme = {
    id: spec.id,
    name: spec.name,
    description: spec.description,
    family: spec.family,
    kind: spec.kind,
    tokens,
    preview: [
      tokens['bg-rail'] as string,
      tokens['bg-chat'] as string,
      tokens.text as string,
      tokens.accent as string,
    ],
  };
  return { theme, meta: { palette, derived, adjusted } };
}

// ───────────────────────────── The 19 themes ─────────────────────────────

const rosePine = (
  p: typeof ROSE_PINE,
  id: string,
  name: string,
  description: string,
  kind: ThemeKind,
): Spec => ({
  id,
  name,
  description,
  family: 'Rosé Pine',
  kind,
  palette: p,
  ...(kind === 'dark'
    ? {
        rail: p.nc,
        sidebar: mix(p.nc, p.base, 0.5),
        chat: p.base,
        elevated: p.surface,
        floating: p.surface,
        input: p.surface,
      }
    : {
        rail: p.overlay,
        sidebar: p.nc,
        chat: p.base,
        elevated: p.surface,
        floating: p.surface,
        input: p.highlightLow,
      }),
  text: p.text,
  muted: p.subtle,
  faint: p.muted,
  link: kind === 'dark' ? p.foam : p.pine,
  accent: p.iris,
  danger: p.love,
  success: p.leaf,
  warning: p.gold,
  info: p.foam,
  spoiler: p.highlightMed,
  avatars: [p.love, p.gold, p.rose, p.leaf, p.pine, p.foam, p.iris],
});

const catppuccin = (
  p: typeof MOCHA,
  id: string,
  name: string,
  description: string,
  kind: ThemeKind,
): Spec => ({
  id,
  name,
  description,
  family: 'Catppuccin',
  kind,
  palette: p,
  rail: p.crust,
  sidebar: p.mantle,
  chat: p.base,
  elevated: kind === 'dark' ? p.surface0 : lift(p.base, 0.02),
  floating: kind === 'dark' ? p.surface0 : lift(p.base, 0.02),
  input: kind === 'dark' ? p.surface0 : p.mantle,
  text: p.text,
  muted: p.subtext0,
  faint: p.overlay2,
  link: p.blue,
  accent: p.mauve,
  danger: p.red,
  success: p.green,
  warning: p.yellow,
  info: p.sapphire,
  spoiler: p.surface1,
  avatars: [
    p.red,
    p.peach,
    p.yellow,
    p.green,
    p.teal,
    p.sky,
    p.blue,
    p.lavender,
    p.mauve,
    p.pink,
    p.flamingo,
    p.maroon,
  ],
});

const SPECS: readonly Spec[] = [
  rosePine(
    ROSE_PINE,
    'rose-pine',
    'Rosé Pine',
    'All natural pine, faux fur and a bit of soho vibes: dusky violets with an iris accent.',
    'dark',
  ),
  rosePine(
    ROSE_PINE_MOON,
    'rose-pine-moon',
    'Rosé Pine Moon',
    'Rosé Pine with a lighter, bluer night sky behind it.',
    'dark',
  ),
  rosePine(
    ROSE_PINE_DAWN,
    'rose-pine-dawn',
    'Rosé Pine Dawn',
    'The light Rosé Pine: warm cream paper with muted iris and pine.',
    'light',
  ),
  catppuccin(
    MOCHA,
    'catppuccin-mocha',
    'Catppuccin Mocha',
    'Soothing pastels on the darkest Catppuccin, with a mauve accent.',
    'dark',
  ),
  catppuccin(
    MACCHIATO,
    'catppuccin-macchiato',
    'Catppuccin Macchiato',
    'Catppuccin pastels on a medium-dark, blue-grey base.',
    'dark',
  ),
  catppuccin(
    FRAPPE,
    'catppuccin-frappe',
    'Catppuccin Frappé',
    'The softest of the dark Catppuccins: muted slate with mauve.',
    'dark',
  ),
  catppuccin(
    LATTE,
    'catppuccin-latte',
    'Catppuccin Latte',
    'The light Catppuccin: creamy blue-greys with a mauve accent.',
    'light',
  ),
  {
    id: 'gruvbox-dark',
    name: 'Gruvbox Dark',
    description: 'Retro groove: warm dark browns, cream text and an orange accent.',
    family: 'Gruvbox',
    kind: 'dark',
    palette: GRUVBOX_DARK,
    rail: GRUVBOX_DARK.dark0Hard,
    sidebar: GRUVBOX_DARK.dark0,
    chat: GRUVBOX_DARK.dark0Soft,
    elevated: GRUVBOX_DARK.dark1,
    floating: GRUVBOX_DARK.dark1,
    input: GRUVBOX_DARK.dark1,
    text: GRUVBOX_DARK.light1,
    strong: GRUVBOX_DARK.light0,
    muted: GRUVBOX_DARK.light3,
    faint: GRUVBOX_DARK.light4,
    link: GRUVBOX_DARK.blue,
    accent: GRUVBOX_DARK.orange,
    danger: GRUVBOX_DARK.red,
    success: GRUVBOX_DARK.green,
    warning: GRUVBOX_DARK.yellow,
    info: GRUVBOX_DARK.aqua,
    spoiler: GRUVBOX_DARK.dark3,
    avatars: [
      GRUVBOX_DARK.red,
      GRUVBOX_DARK.neutralOrange,
      GRUVBOX_DARK.orange,
      GRUVBOX_DARK.yellow,
      GRUVBOX_DARK.neutralGreen,
      GRUVBOX_DARK.green,
      GRUVBOX_DARK.aqua,
      GRUVBOX_DARK.neutralBlue,
      GRUVBOX_DARK.blue,
      GRUVBOX_DARK.neutralPurple,
      GRUVBOX_DARK.purple,
      GRUVBOX_DARK.neutralRed,
    ],
  },
  {
    id: 'gruvbox-light',
    name: 'Gruvbox Light',
    description:
      'Retro groove by daylight: parchment yellows, dark brown text and a burnt-orange accent.',
    family: 'Gruvbox',
    kind: 'light',
    palette: GRUVBOX_LIGHT,
    rail: GRUVBOX_LIGHT.light1,
    sidebar: GRUVBOX_LIGHT.light0Soft,
    chat: GRUVBOX_LIGHT.light0,
    elevated: GRUVBOX_LIGHT.light0Hard,
    floating: GRUVBOX_LIGHT.light0Hard,
    input: GRUVBOX_LIGHT.light0Soft,
    text: GRUVBOX_LIGHT.dark1,
    strong: GRUVBOX_LIGHT.dark0,
    muted: GRUVBOX_LIGHT.dark3,
    faint: GRUVBOX_LIGHT.dark4,
    link: GRUVBOX_LIGHT.blue,
    accent: GRUVBOX_LIGHT.orange,
    danger: GRUVBOX_LIGHT.red,
    success: GRUVBOX_LIGHT.green,
    warning: GRUVBOX_LIGHT.yellow,
    info: GRUVBOX_LIGHT.aqua,
    spoiler: GRUVBOX_LIGHT.light3,
    avatars: [
      GRUVBOX_LIGHT.red,
      GRUVBOX_LIGHT.neutralOrange,
      GRUVBOX_LIGHT.orange,
      GRUVBOX_LIGHT.neutralYellow,
      GRUVBOX_LIGHT.neutralGreen,
      GRUVBOX_LIGHT.green,
      GRUVBOX_LIGHT.aqua,
      GRUVBOX_LIGHT.neutralBlue,
      GRUVBOX_LIGHT.blue,
      GRUVBOX_LIGHT.neutralPurple,
      GRUVBOX_LIGHT.purple,
      GRUVBOX_LIGHT.neutralRed,
    ],
  },
  {
    id: 'nord',
    name: 'Nord',
    description:
      'An arctic, north-bluish palette: Polar Night surfaces, Snow Storm text and a Frost accent.',
    family: 'Nord',
    kind: 'dark',
    palette: NORD,
    rail: lift(NORD.nord0, -0.06),
    sidebar: lift(NORD.nord0, -0.03),
    chat: NORD.nord0,
    elevated: NORD.nord1,
    floating: NORD.nord1,
    input: NORD.nord1,
    text: NORD.nord4,
    strong: NORD.nord6,
    muted: mix(NORD.nord4, NORD.nord0, 0.72),
    faint: mix(NORD.nord4, NORD.nord0, 0.55),
    link: NORD.nord7,
    accent: NORD.nord8,
    danger: NORD.nord11,
    success: NORD.nord14,
    warning: NORD.nord13,
    info: NORD.nord9,
    spoiler: NORD.nord3,
    avatars: [
      NORD.nord11,
      NORD.nord12,
      NORD.nord13,
      NORD.nord14,
      NORD.nord7,
      NORD.nord8,
      NORD.nord9,
      NORD.nord10,
      NORD.nord15,
    ],
  },
  {
    id: 'everforest-dark',
    name: 'Everforest Dark',
    description:
      'A green, comfortable forest palette: mossy dark greys, warm text and a green accent.',
    family: 'Everforest',
    kind: 'dark',
    palette: EVERFOREST_DARK,
    rail: EVERFOREST_DARK.bgDim,
    sidebar: mix(EVERFOREST_DARK.bgDim, EVERFOREST_DARK.bg0, 0.5),
    chat: EVERFOREST_DARK.bg0,
    elevated: EVERFOREST_DARK.bg1,
    floating: EVERFOREST_DARK.bg1,
    input: EVERFOREST_DARK.bg1,
    text: EVERFOREST_DARK.fg,
    muted: EVERFOREST_DARK.grey2,
    faint: EVERFOREST_DARK.grey1,
    link: EVERFOREST_DARK.blue,
    accent: EVERFOREST_DARK.green,
    danger: EVERFOREST_DARK.red,
    success: EVERFOREST_DARK.green,
    warning: EVERFOREST_DARK.yellow,
    info: EVERFOREST_DARK.aqua,
    spoiler: EVERFOREST_DARK.bg3,
    avatars: [
      EVERFOREST_DARK.red,
      EVERFOREST_DARK.orange,
      EVERFOREST_DARK.yellow,
      EVERFOREST_DARK.green,
      EVERFOREST_DARK.aqua,
      EVERFOREST_DARK.blue,
      EVERFOREST_DARK.purple,
    ],
  },
  {
    id: 'everforest-light',
    name: 'Everforest Light',
    description: 'The Everforest daylight: cream paper, grey-green ink and a green accent.',
    family: 'Everforest',
    kind: 'light',
    palette: EVERFOREST_LIGHT,
    rail: EVERFOREST_LIGHT.bg3,
    sidebar: EVERFOREST_LIGHT.bg1,
    chat: EVERFOREST_LIGHT.bg0,
    elevated: lift(EVERFOREST_LIGHT.bg0, 0.012),
    floating: lift(EVERFOREST_LIGHT.bg0, 0.012),
    input: EVERFOREST_LIGHT.bg2,
    text: EVERFOREST_LIGHT.fg,
    muted: EVERFOREST_LIGHT.grey2,
    faint: EVERFOREST_LIGHT.grey1,
    link: EVERFOREST_LIGHT.blue,
    accent: EVERFOREST_LIGHT.green,
    danger: EVERFOREST_LIGHT.red,
    success: EVERFOREST_LIGHT.green,
    warning: EVERFOREST_LIGHT.yellow,
    info: EVERFOREST_LIGHT.aqua,
    spoiler: EVERFOREST_LIGHT.bg5,
    avatars: [
      EVERFOREST_LIGHT.red,
      EVERFOREST_LIGHT.orange,
      EVERFOREST_LIGHT.yellow,
      EVERFOREST_LIGHT.green,
      EVERFOREST_LIGHT.aqua,
      EVERFOREST_LIGHT.blue,
      EVERFOREST_LIGHT.purple,
    ],
  },
  {
    id: 'tokyo-night',
    name: 'Tokyo Night',
    description:
      'A clean dark theme inspired by the lights of downtown Tokyo at night, with a blue accent.',
    family: 'Tokyo Night',
    kind: 'dark',
    palette: TOKYO_NIGHT,
    rail: TOKYO_NIGHT.bgDark1,
    sidebar: TOKYO_NIGHT.bgDark,
    chat: TOKYO_NIGHT.bg,
    elevated: TOKYO_NIGHT.bgHighlight,
    floating: TOKYO_NIGHT.bgHighlight,
    input: TOKYO_NIGHT.bgHighlight,
    text: TOKYO_NIGHT.fg,
    muted: TOKYO_NIGHT.fgDark,
    faint: TOKYO_NIGHT.dark5,
    link: TOKYO_NIGHT.cyan,
    accent: TOKYO_NIGHT.blue,
    danger: TOKYO_NIGHT.red,
    success: TOKYO_NIGHT.green,
    warning: TOKYO_NIGHT.yellow,
    info: TOKYO_NIGHT.teal,
    spoiler: TOKYO_NIGHT.fgGutter,
    avatars: [
      TOKYO_NIGHT.red,
      TOKYO_NIGHT.orange,
      TOKYO_NIGHT.yellow,
      TOKYO_NIGHT.green,
      TOKYO_NIGHT.teal,
      TOKYO_NIGHT.cyan,
      TOKYO_NIGHT.blue,
      TOKYO_NIGHT.magenta,
      TOKYO_NIGHT.purple,
    ],
  },
  {
    id: 'tokyo-night-storm',
    name: 'Tokyo Night Storm',
    description: 'Tokyo Night with a softer, stormier slate-blue background.',
    family: 'Tokyo Night',
    kind: 'dark',
    palette: TOKYO_STORM,
    rail: TOKYO_STORM.bgDark,
    sidebar: mix(TOKYO_STORM.bgDark, TOKYO_STORM.bg, 0.5),
    chat: TOKYO_STORM.bg,
    elevated: TOKYO_STORM.bgHighlight,
    floating: TOKYO_STORM.bgHighlight,
    input: TOKYO_STORM.bgHighlight,
    text: TOKYO_STORM.fg,
    muted: TOKYO_STORM.fgDark,
    faint: TOKYO_STORM.dark5,
    link: TOKYO_STORM.cyan,
    accent: TOKYO_STORM.blue,
    danger: TOKYO_STORM.red,
    success: TOKYO_STORM.green,
    warning: TOKYO_STORM.yellow,
    info: TOKYO_STORM.teal,
    spoiler: TOKYO_STORM.fgGutter,
    avatars: [
      TOKYO_STORM.red,
      TOKYO_STORM.orange,
      TOKYO_STORM.yellow,
      TOKYO_STORM.green,
      TOKYO_STORM.teal,
      TOKYO_STORM.cyan,
      TOKYO_STORM.blue,
      TOKYO_STORM.magenta,
      TOKYO_STORM.purple,
    ],
  },
  {
    id: 'tokyo-night-day',
    name: 'Tokyo Night Day',
    description: 'The light Tokyo Night: a cool grey-lavender day with blue ink and accent.',
    family: 'Tokyo Night',
    kind: 'light',
    palette: TOKYO_DAY,
    rail: TOKYO_DAY.tabFg,
    sidebar: mix(TOKYO_DAY.tabFg, TOKYO_DAY.background, 0.5),
    chat: TOKYO_DAY.background,
    elevated: lift(TOKYO_DAY.background, 0.03),
    floating: lift(TOKYO_DAY.background, 0.03),
    input: TOKYO_DAY.tabFg,
    text: TOKYO_DAY.foreground,
    muted: TOKYO_DAY.color7,
    faint: TOKYO_DAY.inactiveFg,
    link: TOKYO_DAY.url,
    accent: TOKYO_DAY.blue,
    danger: TOKYO_DAY.red2,
    success: TOKYO_DAY.green,
    warning: TOKYO_DAY.orange,
    info: TOKYO_DAY.cyan,
    spoiler: TOKYO_DAY.selection,
    avatars: [
      TOKYO_DAY.red2,
      TOKYO_DAY.orange,
      TOKYO_DAY.yellow,
      TOKYO_DAY.green,
      TOKYO_DAY.cyan,
      TOKYO_DAY.blue,
      TOKYO_DAY.magenta,
    ],
  },
  {
    id: 'dracula',
    name: 'Dracula',
    description: 'A dark theme with vivid colours: charcoal-purple surfaces and a purple accent.',
    family: 'Dracula',
    kind: 'dark',
    palette: DRACULA,
    rail: lift(DRACULA.background, -0.05),
    sidebar: lift(DRACULA.background, -0.025),
    chat: DRACULA.background,
    elevated: mix(DRACULA.background, DRACULA.selection, 0.5),
    floating: mix(DRACULA.background, DRACULA.selection, 0.5),
    input: mix(DRACULA.background, DRACULA.selection, 0.5),
    text: DRACULA.foreground,
    muted: mix(DRACULA.foreground, DRACULA.background, 0.72),
    faint: DRACULA.comment,
    link: DRACULA.cyan,
    accent: DRACULA.purple,
    danger: DRACULA.red,
    success: DRACULA.green,
    warning: DRACULA.orange,
    info: DRACULA.cyan,
    spoiler: DRACULA.selection,
    avatars: [
      DRACULA.red,
      DRACULA.orange,
      DRACULA.yellow,
      DRACULA.green,
      DRACULA.cyan,
      DRACULA.purple,
      DRACULA.pink,
    ],
  },
  {
    id: 'kanagawa-wave',
    name: 'Kanagawa Wave',
    description:
      'Inspired by The Great Wave off Kanagawa: ink-blue darks with a crystal-blue accent.',
    family: 'Kanagawa',
    kind: 'dark',
    palette: KANAGAWA_WAVE,
    rail: KANAGAWA_WAVE.sumiInk0,
    sidebar: KANAGAWA_WAVE.sumiInk2,
    chat: KANAGAWA_WAVE.sumiInk3,
    elevated: KANAGAWA_WAVE.sumiInk4,
    floating: KANAGAWA_WAVE.sumiInk4,
    input: KANAGAWA_WAVE.sumiInk4,
    text: KANAGAWA_WAVE.fujiWhite,
    muted: KANAGAWA_WAVE.oldWhite,
    faint: KANAGAWA_WAVE.springViolet1,
    link: KANAGAWA_WAVE.springBlue,
    accent: KANAGAWA_WAVE.crystalBlue,
    danger: KANAGAWA_WAVE.waveRed,
    success: KANAGAWA_WAVE.springGreen,
    warning: KANAGAWA_WAVE.roninYellow,
    info: KANAGAWA_WAVE.waveAqua2,
    spoiler: KANAGAWA_WAVE.sumiInk6,
    avatars: [
      KANAGAWA_WAVE.waveRed,
      KANAGAWA_WAVE.surimiOrange,
      KANAGAWA_WAVE.carpYellow,
      KANAGAWA_WAVE.springGreen,
      KANAGAWA_WAVE.waveAqua2,
      KANAGAWA_WAVE.springBlue,
      KANAGAWA_WAVE.crystalBlue,
      KANAGAWA_WAVE.springViolet2,
      KANAGAWA_WAVE.oniViolet,
      KANAGAWA_WAVE.sakuraPink,
      KANAGAWA_WAVE.autumnYellow,
      KANAGAWA_WAVE.peachRed,
    ],
  },
  {
    id: 'kanagawa-dragon',
    name: 'Kanagawa Dragon',
    description:
      'Kanagawa in near-black ink with muted dragon-scale colours and a soft blue accent.',
    family: 'Kanagawa',
    kind: 'dark',
    palette: KANAGAWA_DRAGON,
    rail: KANAGAWA_DRAGON.dragonBlack0,
    sidebar: KANAGAWA_DRAGON.dragonBlack1,
    chat: KANAGAWA_DRAGON.dragonBlack3,
    elevated: KANAGAWA_DRAGON.dragonBlack4,
    floating: KANAGAWA_DRAGON.dragonBlack4,
    input: KANAGAWA_DRAGON.dragonBlack4,
    text: KANAGAWA_DRAGON.dragonWhite,
    muted: KANAGAWA_DRAGON.dragonGray,
    faint: KANAGAWA_DRAGON.dragonGray3,
    link: KANAGAWA_DRAGON.dragonTeal,
    accent: KANAGAWA_DRAGON.dragonBlue2,
    danger: KANAGAWA_DRAGON.dragonRed,
    success: KANAGAWA_DRAGON.dragonGreen2,
    warning: KANAGAWA_DRAGON.dragonOrange,
    info: KANAGAWA_DRAGON.dragonAqua,
    spoiler: KANAGAWA_DRAGON.dragonBlack6,
    avatars: [
      KANAGAWA_DRAGON.dragonRed,
      KANAGAWA_DRAGON.dragonOrange,
      KANAGAWA_DRAGON.dragonYellow,
      KANAGAWA_DRAGON.dragonGreen2,
      KANAGAWA_DRAGON.dragonAqua,
      KANAGAWA_DRAGON.dragonBlue2,
      KANAGAWA_DRAGON.dragonTeal,
      KANAGAWA_DRAGON.dragonViolet,
      KANAGAWA_DRAGON.dragonPink,
    ],
  },
  {
    id: 'kanagawa-lotus',
    name: 'Kanagawa Lotus',
    description:
      'The light Kanagawa: pale lotus-yellow paper with ink text and a deep blue accent.',
    family: 'Kanagawa',
    kind: 'light',
    palette: KANAGAWA_LOTUS,
    rail: KANAGAWA_LOTUS.lotusWhite0,
    sidebar: KANAGAWA_LOTUS.lotusWhite2,
    chat: KANAGAWA_LOTUS.lotusWhite3,
    elevated: lift(KANAGAWA_LOTUS.lotusWhite3, 0.02),
    floating: lift(KANAGAWA_LOTUS.lotusWhite3, 0.02),
    input: KANAGAWA_LOTUS.lotusWhite2,
    text: KANAGAWA_LOTUS.lotusInk1,
    muted: KANAGAWA_LOTUS.lotusViolet2,
    faint: KANAGAWA_LOTUS.lotusGray3,
    link: KANAGAWA_LOTUS.lotusBlue5,
    accent: KANAGAWA_LOTUS.lotusBlue4,
    danger: KANAGAWA_LOTUS.lotusRed,
    success: KANAGAWA_LOTUS.lotusGreen,
    warning: KANAGAWA_LOTUS.lotusOrange,
    info: KANAGAWA_LOTUS.lotusTeal3,
    spoiler: KANAGAWA_LOTUS.lotusViolet1,
    avatars: [
      KANAGAWA_LOTUS.lotusRed,
      KANAGAWA_LOTUS.lotusOrange,
      KANAGAWA_LOTUS.lotusYellow2,
      KANAGAWA_LOTUS.lotusYellow,
      KANAGAWA_LOTUS.lotusGreen,
      KANAGAWA_LOTUS.lotusAqua,
      KANAGAWA_LOTUS.lotusAqua2,
      KANAGAWA_LOTUS.lotusTeal1,
      KANAGAWA_LOTUS.lotusBlue4,
      KANAGAWA_LOTUS.lotusBlue5,
      KANAGAWA_LOTUS.lotusViolet4,
      KANAGAWA_LOTUS.lotusPink,
    ],
  },
];

const BUILT = SPECS.map(build);

export const PALETTE_THEMES: readonly Theme[] = BUILT.map((b) => b.theme);

/** How each palette theme's tokens relate to its palette, by theme id (see the file header). */
export const PALETTE_META: Readonly<Record<string, PaletteMeta>> = Object.fromEntries(
  BUILT.map((b) => [b.theme.id, b.meta]),
);
