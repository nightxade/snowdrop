import { useCallback, useEffect, useMemo, useState, type ReactNode } from 'react';
import { useStore } from 'zustand';
import type { ConversationId, Message } from '@/core/domain';
import { ignored } from '@/core/lib';
import { recalledEmojiImage, rememberEmojiImage } from '@/core/stores/customEmoji';
import { useSnowdrop, useStores } from '@/ui/hooks';
import { useAttachmentUrl } from './useAttachmentUrl';

type Resolve = (name: string) => string | undefined;

/**
 * How a message's `:name:` tokens become inline images (MessageBody's
 * `resolveCustomEmoji`). Your own messages use the emoji they were sent with
 * (`sentEmoji`: references to images the repository keeps once each, so removing
 * or replacing an emoji in your collection leaves what you already sent as it was); one sent before
 * that was kept falls back to your collection. Received messages use only the emoji delivered with that
 * message (patches/signal-cli's custom-emoji extension, docs/agents/SIGNAL_CLI.md),
 * never your collection, which says nothing about what the sender meant.
 *
 * Delivered emoji download through the normal attachment path, one hidden
 * `EmojiSource` each (a hook can't run once per item of a list), so the
 * caller renders `emojiSources` somewhere in the message. Until an image is
 * ready its token stays plain text.
 */
export function useCustomEmojiResolver(
  message: Message,
  selfId: string | null,
  conversationId: ConversationId,
): { resolveCustomEmoji: Resolve | undefined; emojiSources: ReactNode } {
  const stores = useStores();
  const { repository } = useSnowdrop();
  const collection = useStore(stores.local, (s) => s.customEmoji);
  const own = message.authorId === selfId;
  const delivered = own ? undefined : message.customEmoji;
  const [urls, setUrls] = useState<Readonly<Record<string, string>>>({});
  // Own message: the images it was sent with, by content key, loaded from the repository (the ones
  // used lately are remembered, so a message just sent shows its emoji at once).
  const sent = own ? message.sentEmoji : undefined;
  const [loaded, setLoaded] = useState<Readonly<Record<string, string>>>({});
  useEffect(() => {
    let live = true;
    for (const { image } of sent ?? []) {
      if (recalledEmojiImage(image) !== undefined) continue;
      repository.readEmojiImage(image).then((dataUrl) => {
        if (!live || dataUrl === undefined) return;
        rememberEmojiImage(image, dataUrl);
        setLoaded((current) => ({ ...current, [image]: dataUrl }));
      }, ignored('the image is not stored; the token stays text'));
    }
    return () => {
      live = false;
    };
  }, [sent, repository]);

  const onResolved = useCallback((name: string, url: string | undefined) => {
    setUrls((current) => {
      // `name` is the sender's: only an own entry counts, never `constructor` or `__proto__`.
      if ((Object.hasOwn(current, name) ? current[name] : undefined) === url) return current;
      if (url !== undefined) return { ...current, [name]: url };
      const { [name]: _removed, ...rest } = current;
      return rest;
    });
  }, []);

  const resolveCustomEmoji = useMemo<Resolve | undefined>(() => {
    // A text emoticon's `:name:` was already expanded to its text when this
    // (our own) message was sent, so only an *image* emoji can still be
    // behind a surviving token — never a text emoji's name.
    if (own) {
      if (sent)
        return (name) => {
          const image = sent.find((e) => e.name === name)?.image;
          return image === undefined ? undefined : (recalledEmojiImage(image) ?? loaded[image]);
        };
      return (name) => {
        const emoji = collection.find((e) => e.name === name);
        return emoji?.kind === 'image' ? emoji.dataUrl : undefined;
      };
    }
    if (!delivered?.length) return undefined;
    return (name) => (Object.hasOwn(urls, name) ? urls[name] : undefined);
  }, [own, sent, loaded, collection, delivered, urls]);

  const emojiSources = delivered?.map((e) => (
    <EmojiSource
      key={e.name}
      conversationId={conversationId}
      message={message}
      name={e.name}
      attachment={e.attachment}
      onResolved={onResolved}
    />
  ));

  return { resolveCustomEmoji, emojiSources };
}

/** Downloads one delivered emoji and reports its URL (or `undefined` until ready). */
function EmojiSource({
  conversationId,
  message,
  name,
  attachment,
  onResolved,
}: {
  conversationId: ConversationId;
  message: Pick<Message, 'authorId' | 'sentAt'>;
  name: string;
  attachment: Message['attachments'][number];
  onResolved: (name: string, url: string | undefined) => void;
}) {
  const state = useAttachmentUrl(conversationId, message, attachment);
  const url = state.status === 'ready' ? state.url : undefined;
  useEffect(() => {
    onResolved(name, url);
  }, [name, url, onResolved]);
  return null;
}
