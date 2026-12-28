import { Image as ImageIcon, Sticker as StickerIcon } from 'lucide-react';
import type { CSSProperties } from 'react';
import { useStore } from 'zustand';
import { bodyToPlainText, type ConversationId, type Quote } from '@/core/domain';
import { contactsSelectors, UNKNOWN_CONTACT_NAME } from '@/core/stores';
import { useStores } from '@/ui/hooks';
import { describeAttachment } from '../lib/attachments';
import { ChatAvatar, useShowAvatars } from './ChatAvatar';
import styles from './QuoteHeader.module.css';

export interface QuoteHeaderProps {
  quote: Quote;
  nameFor: (id: string) => string;
  onJump: () => void;
  /** The conversation the reply is in (a stranger's photo stays hidden until it's accepted). */
  conversationId?: ConversationId;
  /** Set when the quoted message was deleted for everyone: said instead of its text (author kept). */
  deleted?: string;
}

/** "↱ (avatar) Name  snippet" above a reply; click jumps to and flashes the original. */
export function QuoteHeader({ quote, nameFor, onJump, conversationId, deleted }: QuoteHeaderProps) {
  const stores = useStores();
  const showAvatars = useShowAvatars();
  const author = useStore(stores.contacts, contactsSelectors.contact(quote.authorId));
  const name = author?.name ?? UNKNOWN_CONTACT_NAME;
  const text =
    deleted ??
    bodyToPlainText(quote.text, quote.ranges ?? [], nameFor, { hideSpoilers: true })
      .replace(/\s+/gu, ' ')
      .trim();
  const firstAttachment = deleted === undefined ? quote.attachments?.[0] : undefined;
  return (
    <div className={styles.quote} data-snowdrop="message-quote">
      {/* It leads from the reply's picture in the gutter: with no pictures it would point at nothing. */}
      {showAvatars && <span className={styles.connector} data-quote-connector="" aria-hidden />}
      <button
        type="button"
        className={styles.button}
        onClick={(e) => {
          e.stopPropagation();
          onJump();
        }}
        aria-label={`Reply to ${name}: ${clip(text || (quote.sticker && deleted === undefined ? 'sticker' : 'attachment'), 80)} (jump to message)`}
      >
        <ChatAvatar
          size={16}
          contactId={quote.authorId}
          conversationId={conversationId}
          // Too small for legible initials: a plain colour dot.
          fallback=""
          color={author?.color ?? 'var(--snowdrop-avatar-1)'}
        />
        <span
          className={styles.name}
          data-quote-name=""
          style={
            { '--name-color': author?.color ?? 'var(--snowdrop-text-strong)' } as CSSProperties
          }
        >
          {name}
        </span>
        {text ? (
          <span className={styles.text} data-italic={deleted === undefined ? undefined : ''}>
            {text}
          </span>
        ) : (
          <span className={styles.text} data-italic="">
            {quote.sticker && deleted === undefined ? (
              <>
                {quote.sticker.emoji ? (
                  <span aria-hidden>{quote.sticker.emoji}</span>
                ) : (
                  <StickerIcon size={14} aria-hidden />
                )}{' '}
                Sticker
              </>
            ) : firstAttachment ? (
              <>
                <ImageIcon size={14} aria-hidden /> {describeAttachment(firstAttachment)}
              </>
            ) : (
              'Click to see the original message'
            )}
          </span>
        )}
      </button>
    </div>
  );
}

/** Keeps the accessible name short; a quote's full text is on screen in the original. */
function clip(text: string, max: number): string {
  return text.length > max ? `${text.slice(0, max - 1).trimEnd()}…` : text;
}
