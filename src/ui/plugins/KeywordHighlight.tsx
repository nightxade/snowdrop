import { BellRing } from 'lucide-react';
import { useEffect, useRef } from 'react';
import type { Message } from '@/core/domain';
import { keywordSpans } from '@/core/plugins';
import { Tooltip, VisuallyHidden } from '@/ui/primitives';
import styles from './plugins.module.css';

const HIGHLIGHT = 'snowdrop-keyword';

/**
 * The matched words get a dotted accent underline through the CSS Custom
 * Highlight API (no DOM changes, no row tint): our own look, not a mention.
 */
export const KEYWORD_HIGHLIGHT_CSS = `::highlight(${HIGHLIGHT}) { text-decoration: underline dotted var(--snowdrop-accent-text); text-decoration-thickness: 2px; text-underline-offset: 3px; }`;

interface HighlightRegistry {
  get(name: string): { add(range: Range): void; delete(range: Range): void } | undefined;
  set(name: string, highlight: unknown): void;
}

function registry(): { highlights: HighlightRegistry; create: () => unknown } | null {
  const css = (globalThis as { CSS?: { highlights?: HighlightRegistry } }).CSS;
  const Ctor = (globalThis as { Highlight?: new () => unknown }).Highlight;
  return css?.highlights && Ctor ? { highlights: css.highlights, create: () => new Ctor() } : null;
}

/** Ranges of every occurrence of `keyword` (as the alert matches it) in the text under `root`. */
function keywordRanges(root: Node, keyword: string): Range[] {
  const ranges: Range[] = [];
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    for (const [start, end] of keywordSpans(node.nodeValue ?? '', keyword)) {
      const range = document.createRange();
      range.setStart(node, start);
      range.setEnd(node, end);
      ranges.push(range);
    }
  }
  return ranges;
}

type Matcher = (message: Message) => string | null;

/** The underline in the body. In every message, unlike the chip, which only a group's first has. */
export function makeKeywordUnderline(matcher: Matcher) {
  return function KeywordUnderline({ message }: { message: Message }) {
    const hit = matcher(message);
    const ref = useRef<HTMLSpanElement>(null);
    useEffect(() => {
      const reg = registry();
      const row = ref.current?.closest('[data-snowdrop="message"]');
      const body = row?.querySelector('[data-snowdrop="message-body"]');
      if (!reg || !hit || !body) return;
      let highlight = reg.highlights.get(HIGHLIGHT);
      if (!highlight) {
        reg.highlights.set(HIGHLIGHT, reg.create());
        highlight = reg.highlights.get(HIGHLIGHT);
      }
      const ranges = keywordRanges(body, hit);
      for (const r of ranges) highlight?.add(r);
      return () => {
        for (const r of ranges) highlight?.delete(r);
      };
    }, [hit, message.body]);
    return hit && <span ref={ref} hidden />;
  };
}

/** The chip beside the author, naming the keyword. */
export function makeKeywordChip(matcher: Matcher) {
  return function KeywordChip({ message }: { message: Message }) {
    const hit = matcher(message);
    if (!hit) return null;
    return (
      <Tooltip label={`Matches your keyword “${hit}”`}>
        <span className={styles.keyword} data-keyword-hit="">
          <BellRing size={11} aria-hidden />
          <VisuallyHidden>Matches your keyword </VisuallyHidden>
          {hit}
        </span>
      </Tooltip>
    );
  };
}
