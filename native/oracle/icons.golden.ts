import { readdirSync, readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { expect, it } from 'vitest';
import { write } from './golden';

/** The icons the native app draws, by the names lucide-react gives them. */
const NAMES = [
  'accessibility',
  'app-window',
  'archive',
  'archive-restore',
  'arrow-down',
  'arrow-left',
  'arrow-up',
  'at-sign',
  'audio-lines',
  'badge-check',
  'ban',
  'bell',
  'bell-off',
  'bell-ring',
  'braces',
  'chart-bar',
  'check',
  'check-check',
  'chevron-down',
  'chevron-left',
  'chevron-right',
  'chevrons-down-up',
  'chevrons-up-down',
  'circle-alert',
  'circle-check',
  'circle-slash',
  'circle-stop',
  'circle-x',
  'clipboard-copy',
  'clock',
  'cloud-download',
  'copy',
  'download',
  'ellipsis',
  'ellipsis-vertical',
  'external-link',
  'eye',
  'file-code',
  'file-text',
  'file-up',
  'film',
  'folder-input',
  'folder-minus',
  'folder-open',
  'folder-plus',
  'forward',
  'hard-drive',
  'hash',
  'id-card',
  'image',
  'image-down',
  'image-off',
  'image-plus',
  'images',
  'inbox',
  'info',
  'key-round',
  'keyboard',
  'link',
  'link-2',
  'list-plus',
  'loader-circle',
  'lock-keyhole',
  'log-out',
  'maximize',
  'megaphone',
  'menu',
  'message-square',
  'message-square-dot',
  'message-square-text',
  'mic',
  'minimize',
  'music',
  'paintbrush',
  'palette',
  'pause',
  'pen-line',
  'pencil',
  'phone',
  'pin',
  'pin-off',
  'play',
  'plug-zap',
  'plus',
  'puzzle',
  'qr-code',
  'refresh-cw',
  'reply',
  'rotate-ccw',
  'rotate-cw',
  'rows-3',
  'save',
  'search',
  'search-x',
  'send',
  'settings',
  'settings-2',
  'shield',
  'shield-alert',
  'shield-check',
  'shield-off',
  'sigma',
  'slash',
  'sliders-horizontal',
  'smartphone',
  'smile',
  'smile-plus',
  'sparkles',
  'square-pen',
  'square-terminal',
  'star',
  'sticker',
  'timer',
  'trash-2',
  'triangle-alert',
  'upload',
  'user-minus',
  'user-plus',
  'user-round',
  'users',
  'users-round',
  'video',
  'volume-2',
  'volume-x',
  'wifi-off',
  'x',
];

type Attributes = Record<string, string>;

const icons = resolve('node_modules/lucide-react/dist/esm/icons');

/** A shape as an SVG path that begins at an absolute point, so that the paths can be joined. */
function toPath(kind: string, a: Attributes): string {
  const n = (name: string) => Number(a[name] ?? 0);
  const arc = (rx: number, ry: number, dx: number, dy: number) => `a${rx} ${ry} 0 0 1 ${dx} ${dy}`;
  switch (kind) {
    case 'path':
      return (a['d'] ?? '').replace(
        /^m\s*(-?[\d.]+)[\s,]*(-?[\d.]+)\s*(?=([-\d.])?)/u,
        (_, x: string, y: string, more?: string) => `M${x} ${y}${more === undefined ? '' : 'l'}`,
      );
    case 'circle': {
      const r = n('r');
      return `M${n('cx') - r} ${n('cy')}${arc(r, r, 2 * r, 0)}${arc(r, r, -2 * r, 0)}z`;
    }
    case 'line':
      return `M${n('x1')} ${n('y1')}L${n('x2')} ${n('y2')}`;
    case 'rect': {
      const [w, h] = [n('width'), n('height')];
      const r = Number(a['rx'] ?? a['ry'] ?? 0);
      return [
        `M${n('x') + r} ${n('y')}h${w - 2 * r}${arc(r, r, r, r)}v${h - 2 * r}${arc(r, r, -r, r)}`,
        `h${2 * r - w}${arc(r, r, -r, -r)}v${2 * r - h}${arc(r, r, r, -r)}z`,
      ].join('');
    }
    case 'polyline':
      return `M${(a['points'] ?? '').trim()}`;
    default:
      throw new Error(`no path for <${kind}>`);
  }
}

it('writes the icons down', async () => {
  const there = new Set(readdirSync(icons));
  const lines = [
    '//! Written by `oracle/icons.golden.ts`. The shapes are Lucide icons (ISC licence).',
    '',
  ];
  for (const name of NAMES) {
    expect(there).toContain(`${name}.mjs`);
    let source = readFileSync(resolve(icons, `${name}.mjs`), 'utf8');
    const alias = /from '\.\/([\w-]+)\.mjs'/u.exec(source)?.[1];
    if (alias !== undefined) source = readFileSync(resolve(icons, `${alias}.mjs`), 'utf8');
    const data = /const __iconData = (\{[\s\S]*?\n\});/u.exec(source)?.[1];
    if (data === undefined) throw new Error(`${name} has no shapes`);
    const module = (await import(
      `data:text/javascript,export default ${encodeURIComponent(data)}`
    )) as { default: { node: [string, Attributes][] } };
    const path = module.default.node.map(([kind, a]) => toPath(kind, a)).join('');
    const constant = `pub(super) const ${name.replaceAll('-', '_').toUpperCase()}: &str =`;
    const value = `"${path}";`;
    // As rustfmt has it: a line that is too long either way is not broken.
    const breaks = constant.length + 1 + value.length > 100 && 4 + value.length <= 100;
    lines.push(breaks ? `${constant}\n    ${value}` : `${constant} ${value}`);
  }
  write(resolve('native/crates/ui/src/icon/lucide.rs'), `${lines.join('\n')}\n`);
});
