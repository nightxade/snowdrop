import {
  cloneElement,
  Fragment,
  memo,
  useState,
  type KeyboardEvent,
  type ReactElement,
  type ReactNode,
} from 'react';
import { MENTION_PLACEHOLDER, rangesToSegments, type BodyRange, type Segment } from '@/core/domain';
import { CUSTOM_EMOJI_TOKEN } from '@/core/stores/customEmoji';
import { splitGraphemes } from '@/ui/lib/graphemes';
import { findLinks, type FoundLink } from '../lib/links';
import styles from './MessageBody.module.css';

export interface MessageBodyProps {
  body: string;
  ranges: readonly BodyRange[];
  selfId: string | null;
  nameFor: (id: string) => string;
  /** Wraps a mention pill (a button) — e.g. as a profile popout trigger. */
  renderMention?: (id: string, pill: ReactElement) => ReactNode;
  className?: string | undefined;
  /** For aria-describedby on the row. */
  id?: string;
  /**
   * Static rendering for previews inside other controls (search results):
   * no links, buttons or reveal toggles, which can't nest in a button.
   */
  preview?: boolean;
  /** Inline content after the text, e.g. the "(edited)" tag. */
  trailing?: ReactNode;
  /**
   * Resolves a `:name:` token to a custom emoji image, if one should render
   * inline here. Own messages resolve from the viewer's own collection;
   * received messages resolve from that specific message's own delivered
   * emoji, when the sender's signal-cli could deliver them (see
   * docs/agents/SIGNAL_CLI.md) — never the viewer's own collection, which has
   * nothing to do with what the sender used. Omitting this prop, or the
   * resolver returning undefined (not found, or still loading), renders
   * `:name:` as plain text.
   */
  resolveCustomEmoji?: (name: string) => string | undefined;
  /**
   * Wraps a resolved custom emoji's image — e.g. as the trigger of the
   * "Add to my emoji" popover for an emoji someone else delivered.
   */
  renderCustomEmoji?: (name: string, image: ReactElement) => ReactNode;
  /**
   * False leaves web addresses as plain text, not links: someone the user
   * hasn't accepted yet (a message request) can't be followed with a click
   * (Signal Desktop does the same). Default true.
   */
  linksEnabled?: boolean;
}

/**
 * Whether this piece of text runs straight into its neighbours (a custom
 * emoji, a mention, a bold run…) with no space between, at its start and end.
 */
interface Glued {
  before: boolean;
  after: boolean;
}
const NOT_GLUED: Glued = { before: false, after: false };

/**
 * A bare domain is only a link when it is whole: one that runs into a custom
 * emoji or a formatting change at either end (`pay:emoji:pal.com`,
 * `pay**pal.com**`) is part of a longer word, so none of it links. A full
 * `http(s)://` address carries its own start and stays a link.
 */
function isWholeLink(link: FoundLink, text: string, glued: Glued): boolean {
  if (/^https?:\/\//iu.test(link.text)) return true;
  return !(glued.before && link.start === 0) && !(glued.after && link.end === text.length);
}

/** Plain text with http(s) links, and bare domains, made clickable (opened in a new tab, no referrer). */
function Linkified({
  text,
  enabled = true,
  glued = NOT_GLUED,
}: {
  text: string;
  enabled?: boolean;
  glued?: Glued;
}) {
  if (!enabled) return text;
  const links = findLinks(text).filter((link) => isWholeLink(link, text, glued));
  if (links.length === 0) return text;
  const parts: ReactNode[] = [];
  let last = 0;
  for (const link of links) {
    if (link.start > last) parts.push(text.slice(last, link.start));
    parts.push(
      <a
        key={link.start}
        className={styles.link}
        href={link.href}
        target="_blank"
        rel="noopener noreferrer nofollow"
      >
        {link.text}
      </a>,
    );
    last = link.end;
  }
  if (last < text.length) parts.push(text.slice(last));
  return parts;
}

/** `Linkified`, with any resolvable `:name:` custom emoji swapped for its image. */
function EmojiAndLinks({
  text,
  resolve,
  wrap,
  links,
  glued,
}: {
  text: string;
  resolve: (name: string) => string | undefined;
  wrap?: ((name: string, image: ReactElement) => ReactNode) | undefined;
  links: boolean;
  glued: Glued;
}) {
  const parts: ReactNode[] = [];
  let last = 0;
  for (const match of text.matchAll(CUSTOM_EMOJI_TOKEN)) {
    const name = match[1];
    const dataUrl = name && resolve(name);
    if (!dataUrl) continue;
    const at = match.index;
    if (at > last)
      parts.push(
        <Linkified
          key={at}
          text={text.slice(last, at)}
          enabled={links}
          glued={{ before: last > 0 || glued.before, after: true }}
        />,
      );
    const image = <img className={styles.customEmoji} src={dataUrl} alt={match[0]} />;
    parts.push(
      wrap && name ? (
        <Fragment key={`${at}e`}>{wrap(name, image)}</Fragment>
      ) : (
        cloneElement(image, { key: `${at}e` })
      ),
    );
    last = at + match[0].length;
  }
  if (last === 0) return <Linkified text={text} enabled={links} glued={glued} />;
  if (last < text.length)
    parts.push(
      <Linkified
        key={last}
        text={text.slice(last)}
        enabled={links}
        glued={{ before: true, after: glued.after }}
      />,
    );
  return parts;
}

/** Click (or Enter/Space) to reveal; stays revealed. */
function Spoiler({ children }: { children: ReactNode }) {
  const [revealed, setRevealed] = useState(false);
  if (revealed)
    return (
      <span className={styles.spoiler} data-revealed="">
        {children}
      </span>
    );
  const reveal = () => {
    setRevealed(true);
  };
  return (
    <span
      className={styles.spoiler}
      role="button"
      tabIndex={0}
      aria-label="Spoiler, activate to reveal"
      onClick={(e) => {
        e.stopPropagation();
        reveal();
      }}
      onKeyDown={(e: KeyboardEvent) => {
        if (e.key === 'Enter' || e.key === ' ') {
          e.preventDefault();
          e.stopPropagation();
          reveal();
        }
      }}
    >
      {/* inert: hidden content can't be focused or clicked (a link under the bar would follow). */}
      <span aria-hidden inert className={styles.spoilerText}>
        {children}
      </span>
    </span>
  );
}

function plainText(segments: readonly Segment[]): string {
  return segments
    .map((s) =>
      s.type === 'text' ? s.text : s.type === 'mention' ? s.text : plainText(s.children),
    )
    .join('');
}

/** Whether a segment's rendered text starts (or ends) with something other than whitespace. */
function edgeIsText(s: Segment, end: 'start' | 'end'): boolean {
  const text = s.type === 'mention' ? '@' : s.type === 'text' ? s.text : plainText(s.children);
  const ch = end === 'start' ? text.at(0) : text.at(-1);
  return ch !== undefined && !/\s/u.test(ch);
}

/** Drops newlines from the start (or end) of the first (last) text in `segments`. */
function trimNewlines(segments: readonly Segment[], edge: 'start' | 'end'): Segment[] {
  const out = [...segments];
  while (out.length > 0) {
    const at = edge === 'start' ? 0 : out.length - 1;
    const s = out[at] as Segment;
    if (s.type === 'mention') break;
    if (s.type === 'text') {
      const text = edge === 'start' ? s.text.replace(/^\n+/u, '') : s.text.replace(/\n+$/u, '');
      if (text === s.text) break;
      if (text === '') {
        out.splice(at, 1);
        continue;
      }
      out[at] = { type: 'text', text };
      break;
    }
    const children = trimNewlines(s.children, edge);
    if (children.length === 0) {
      out.splice(at, 1);
      continue;
    }
    out[at] = { ...s, children };
    break;
  }
  return out;
}

/**
 * `code` renders inside a monospace run: text is literal (no links or emoji), a mention reads as
 * its name, and nested styles (a spoiler above all) still apply.
 */
function render(
  segments: readonly Segment[],
  props: MessageBodyProps,
  path: string,
  outer: Glued = NOT_GLUED,
  code = false,
): ReactNode[] {
  return segments.map((s, i) => {
    const key = `${path}.${i}`;
    const prev = segments[i - 1];
    const next = segments[i + 1];
    const glued: Glued = {
      before: prev ? edgeIsText(prev, 'end') : outer.before,
      after: next ? edgeIsText(next, 'start') : outer.after,
    };
    if (s.type === 'text') {
      // Stray placeholders (a mention without its range) carry no meaning.
      const text = s.text.replaceAll(MENTION_PLACEHOLDER, '');
      if (props.preview || code) return text;
      return props.resolveCustomEmoji ? (
        <EmojiAndLinks
          key={key}
          text={text}
          resolve={props.resolveCustomEmoji}
          wrap={props.renderCustomEmoji}
          links={props.linksEnabled !== false}
          glued={glued}
        />
      ) : (
        <Linkified key={key} text={text} enabled={props.linksEnabled !== false} glued={glued} />
      );
    }
    if (s.type === 'mention') {
      if (code) return `@${props.nameFor(s.mentionId)}`;
      if (props.preview)
        return (
          <span
            key={key}
            className={styles.mention}
            data-self={s.mentionId === props.selfId ? '' : undefined}
          >
            @{props.nameFor(s.mentionId)}
          </span>
        );
      const pill = (
        <button
          type="button"
          className={styles.mention}
          data-self={s.mentionId === props.selfId ? '' : undefined}
        >
          @{props.nameFor(s.mentionId)}
        </button>
      );
      return (
        <span key={key}>{props.renderMention ? props.renderMention(s.mentionId, pill) : pill}</span>
      );
    }
    switch (s.style) {
      case 'bold':
        return <strong key={key}>{render(s.children, props, key, glued, code)}</strong>;
      case 'italic':
        return <em key={key}>{render(s.children, props, key, glued, code)}</em>;
      case 'strikethrough':
        return <s key={key}>{render(s.children, props, key, glued, code)}</s>;
      case 'spoiler':
        if (props.preview)
          return (
            <span key={key} className={styles.spoiler}>
              {/* inert: hidden content can't be focused or clicked (a link under the bar would follow). */}
              <span aria-hidden inert className={styles.spoilerText}>
                {render(s.children, props, key, glued, code)}
              </span>
            </span>
          );
        return <Spoiler key={key}>{render(s.children, props, key, glued, code)}</Spoiler>;
      case 'monospace': {
        if (code)
          return <Fragment key={key}>{render(s.children, props, key, glued, true)}</Fragment>;
        if (plainText(s.children).includes('\n')) {
          const lines = trimNewlines(trimNewlines(s.children, 'start'), 'end');
          return (
            <pre key={key} className={styles.block}>
              <code>{render(lines, props, key, glued, true)}</code>
            </pre>
          );
        }
        return (
          <code key={key} className={styles.code}>
            {render(s.children, props, key, glued, true)}
          </code>
        );
      }
    }
  });
}

/**
 * One emoji grapheme: a pictograph shown as an emoji with its modifiers and
 * ZWJ parts, a flag (two regional indicators), or a keycap. Bare digits, `#`
 * and `*` are emoji components in Unicode but plain text on their own, so "2"
 * is never jumbo. Neither are the pictographs that render as text unless
 * followed by U+FE0F (©, ™, ↔, ▶, a bare ❤): without the emoji presentation
 * selector (or a skin tone) they are ordinary characters.
 *
 * No lookbehind: JavaScriptCore (WebKitGTK) does not match one on a property
 * escape after a surrogate pair.
 */
const JUMBO_GRAPHEME =
  /^(?:(?:(?=\p{Extended_Pictographic})\p{Emoji_Presentation}|\p{Extended_Pictographic}(?:\ufe0f|(?=\p{Emoji_Modifier})))(?:\p{Emoji_Component}|\p{Extended_Pictographic})*|\p{Regional_Indicator}{2}|[0-9#*]\ufe0f?\u20e3)$/u;
/** A standin pictographic char so a resolved `:name:` token counts as one jumbo-eligible unit. */
const JUMBO_PLACEHOLDER = '🟡';

/**
 * Up to 10 emoji and nothing else are shown large, as in most chat apps.
 * `resolveCustomEmoji` lets the same rule count the viewer's own resolvable
 * `:name:` tokens as emoji too; an unresolved token is just text, so it never
 * triggers jumbo (consistent with never guessing another sender's emoji).
 */
export function isJumbo(
  body: string,
  ranges: readonly BodyRange[],
  resolveCustomEmoji?: (name: string) => string | undefined,
): boolean {
  if (ranges.length > 0 || body.trim() === '') return false;
  const trimmed = body.trim();
  const withPlaceholders = resolveCustomEmoji
    ? trimmed.replaceAll(CUSTOM_EMOJI_TOKEN, (token, name: string) =>
        resolveCustomEmoji(name) ? JUMBO_PLACEHOLDER : token,
      )
    : trimmed;
  const graphemes = splitGraphemes(withPlaceholders).filter((g) => g.trim() !== '');
  return graphemes.length <= 10 && graphemes.every((g) => JUMBO_GRAPHEME.test(g));
}

/**
 * Most addresses a message may have and still show them as links. Signal sets no limit, but
 * WebKit takes seconds to lay out ten thousand links without a space between them, again on every
 * reflow; past this the message is shown as plain text.
 */
const MAX_LINKS = 1000;
/** The shortest address (`a.co`): a shorter body than this many of them needs no count. */
const tooManyLinks = (body: string): boolean =>
  body.length > MAX_LINKS * 4 && findLinks(body).length > MAX_LINKS;

/**
 * Likewise for custom emoji pictures: a few thousand in one message take seconds to draw (64 KiB
 * of them ran past ten). Past this, their `:names:` are shown as typed.
 */
const MAX_EMOJI_IMAGES = 1000;
const tooManyImages = (body: string, resolve: (name: string) => string | undefined): boolean => {
  if (body.length <= MAX_EMOJI_IMAGES * 3) return false; // the shortest is `:a:`
  let images = 0;
  for (const match of body.matchAll(CUSTOM_EMOJI_TOKEN))
    if (resolve(match[1] as string) && ++images > MAX_EMOJI_IMAGES) return true;
  return false;
};

/** The props with whatever this body has too much of turned off. */
function withinLimits(props: MessageBodyProps): MessageBodyProps {
  const { body, resolveCustomEmoji } = props;
  const plainLinks = tooManyLinks(body);
  const plainEmoji = resolveCustomEmoji !== undefined && tooManyImages(body, resolveCustomEmoji);
  if (!plainLinks && !plainEmoji) return props;
  const { resolveCustomEmoji: resolve, ...rest } = props;
  return {
    ...rest,
    ...(plainEmoji || !resolve ? {} : { resolveCustomEmoji: resolve }),
    ...(plainLinks ? { linksEnabled: false } : {}),
  };
}

/** Renders a Signal body with its native formatting, mentions and spoilers. */
export const MessageBody = memo(function MessageBody(props: MessageBodyProps) {
  const { body, ranges, className } = props;
  const segments = rangesToSegments(body, ranges);
  return (
    <div
      {...(props.id !== undefined ? { id: props.id } : {})}
      className={[styles.body, className].filter(Boolean).join(' ')}
      data-snowdrop="message-body"
      data-jumbo={isJumbo(body, ranges, props.resolveCustomEmoji) ? '' : undefined}
      dir="auto"
    >
      {render(segments, withinLimits(props), 'b')}
      {props.trailing}
    </div>
  );
});
