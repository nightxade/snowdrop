import { readdirSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { describe, expect, it } from 'vitest';

/**
 * One rule for reduced motion: the app's Settings choice wins over the OS both
 * ways. A stylesheet that answers the OS preference must therefore leave out
 * the case where the app says "off", and must also stop for the app's "on".
 */
function cssFiles(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return cssFiles(path);
    return entry.name.endsWith('.css') ? [path] : [];
  });
}

const SRC = join(import.meta.dirname, '..', '..');
const sheets: Record<string, string> = Object.fromEntries(
  cssFiles(SRC).map((path) => [relative(SRC, path), readFileSync(path, 'utf8')]),
);

const GUARD = ":root:not([data-reduced-motion='off'])";
const QUERY = '@media (prefers-reduced-motion: reduce)';

/** The text of each `@media (prefers-reduced-motion: reduce) { ... }` block. */
function reducedBlocks(css: string): string[] {
  const blocks: string[] = [];
  let from = css.indexOf(QUERY);
  while (from !== -1) {
    const open = css.indexOf('{', from);
    let depth = 1;
    let i = open + 1;
    while (depth > 0 && i < css.length) {
      if (css[i] === '{') depth++;
      else if (css[i] === '}') depth--;
      i++;
    }
    blocks.push(css.slice(open + 1, i - 1));
    from = css.indexOf(QUERY, i);
  }
  return blocks;
}

/** Every rule's selector list inside a block's text (declarations skipped). */
function selectors(block: string): string[] {
  return [...block.matchAll(/(?:^|\})\s*([^{}]+)\{/gu)].flatMap((m) =>
    (m[1] ?? '')
      .split(/,(?![^(]*\))/u)
      .map((s) => s.trim())
      .filter(Boolean),
  );
}

describe('reduced motion stylesheets', () => {
  const entries = Object.entries(sheets);

  it('finds the stylesheets', () => {
    expect(entries.length).toBeGreaterThan(20);
  });

  it('never use the bare OS media query: every selector carries the guard', () => {
    const bare: string[] = [];
    for (const [path, css] of entries) {
      for (const block of reducedBlocks(css)) {
        for (const selector of selectors(block)) {
          if (!selector.includes(GUARD)) bare.push(`${path}: ${selector}`);
        }
      }
    }
    expect(bare).toEqual([]);
  });

  it("stop for the app's own On as well", () => {
    const missing = entries
      .filter(([path, css]) => reducedBlocks(css).length > 0 && !path.endsWith('tokens.css'))
      .filter(([, css]) => !css.includes("[data-reduced-motion='on']"))
      .map(([path]) => path);
    expect(missing).toEqual([]);
  });

  it('also zero transitions, in the OS block and the app block of the global sheet', () => {
    const css = sheets['ui/styles/global.css'] ?? '';
    const [os] = reducedBlocks(css);
    const app = css.slice(css.indexOf(":root[data-reduced-motion='on'] *"));
    for (const text of [os ?? '', app]) {
      expect(text).toMatch(/transition-duration:\s*0s !important/u);
      expect(text).toMatch(/transition-delay:\s*0s !important/u);
    }
  });
});
