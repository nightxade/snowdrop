// @vitest-environment happy-dom
/** Stickers and link previews: the real components on states set here. */
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, test, vi } from 'vitest';
import type { StickerPackDetails } from '@/core/backend';
import type { BackendFeature, ConversationId, StickerContent } from '@/core/domain';
import { createStores } from '@/core/stores';
import { fitMedia } from '@/ui/features/chat/lib/attachments';
import {
  isWidePreviewImage,
  previewDomain,
  previewUrlInText,
} from '@/ui/features/chat/lib/linkPreviews';
import { StickerBubble } from '@/ui/features/chat/message/StickerBubble';
import { StickerPackDialog } from '@/ui/features/chat/message/StickerPackDialog';
import type { StickerUrlState } from '@/ui/features/chat/message/useStickerUrl';
import { SnowdropContextProvider, type AppServices } from '@/ui/hooks';
import { golden } from './golden';

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let shown: StickerUrlState = { status: 'loading' };
vi.mock('@/ui/features/chat/message/useStickerUrl', () => ({
  useStickerUrl: () => ({ ...shown, retry: () => undefined, download: () => undefined }),
}));
afterEach(cleanup);

const CHAT = 'group:g1' as ConversationId;
const text = (e: Element | null | undefined) => e?.textContent ?? null;

test('stickers', () => {
  const states = ['held', 'loading', 'ready', 'error', 'unavailable'] as const;
  const cases = states.flatMap((state) =>
    ['🐢', null].flatMap((emoji) => [true, false].map((opens) => ({ state, emoji, opens }))),
  );
  golden('view', 'stickers', cases, ({ state, emoji, opens }) => {
    shown = state === 'ready' ? { status: state, url: 'blob:x' } : { status: state };
    const sticker = { packId: 'p', stickerId: 1, ...(emoji ? { emoji } : {}) } as StickerContent;
    const view = render(
      <StickerBubble
        conversationId={CHAT}
        sticker={sticker}
        {...(opens ? { onOpen: () => undefined } : {})}
      />,
    );
    const root = view.container;
    const part = root.querySelector('[data-snowdrop="sticker"]');
    const button = root.querySelector('button');
    const seen = {
      says: [...(part?.querySelectorAll(':scope > span') ?? [])].map(text),
      label: part?.getAttribute('aria-label') ?? (part?.getAttribute('alt') || null),
      button: button?.getAttribute('aria-label') ?? null,
    };
    view.unmount();
    return seen;
  });
});

test('sticker packs', async () => {
  const packs = [
    { title: 'Turtles', author: 'Ana', stickers: 3, installed: false },
    { title: '', author: '', stickers: 1, installed: false },
    { title: 'Turtles', author: 'Ana', stickers: 2, installed: true },
  ];
  const installs = ['idle', 'busy', 'done', 'error'] as const;
  const cases = [
    { pack: null, fails: false, supported: true, install: 'idle' as const },
    { pack: null, fails: true, supported: true, install: 'idle' as const },
    ...packs.flatMap((pack) => [
      ...installs.map((install) => ({ pack, fails: false, supported: true, install })),
      { pack, fails: false, supported: false, install: 'idle' as const },
    ]),
  ];
  const answers = new Map<unknown, unknown>();
  for (const run of cases) {
    const { pack, fails, supported, install } = run;
    shown = { status: 'loading' };
    const features = new Set<BackendFeature>([
      'stickers',
      ...(supported ? (['stickerPackInstall'] as const) : []),
    ]);
    const never = new Promise<never>(() => undefined);
    const details: StickerPackDetails | null = pack && {
      packId: 'p',
      title: pack.title,
      author: pack.author,
      installed: pack.installed,
      cover: { stickerId: 0, emoji: '' },
      stickers: Array.from({ length: pack.stickers }, (_, stickerId) => ({ stickerId, emoji: '' })),
    };
    const backend = {
      capabilities: { features, subscribe: () => () => undefined },
      getStickerPack: () =>
        fails ? Promise.reject(new Error('no')) : details ? Promise.resolve(details) : never,
      installStickerPack: () =>
        install === 'busy'
          ? never
          : install === 'error'
            ? Promise.reject(new Error('no'))
            : Promise.resolve(),
    };
    const app = { stores: createStores(), backend } as unknown as AppServices;
    await act(async () => {
      render(
        <SnowdropContextProvider value={app}>
          <StickerPackDialog
            conversationId={CHAT}
            sticker={{ packId: 'p', stickerId: 1 }}
            onOpenChange={() => undefined}
          />
        </SnowdropContextProvider>,
      );
      await Promise.resolve();
    });
    const dialog = document.querySelector<HTMLElement>('[data-modal-dialog]');
    const button = dialog?.querySelector<HTMLElement>('footer button');
    if (install !== 'idle' && button) {
      await act(async () => {
        fireEvent.click(button);
        await Promise.resolve();
      });
    }
    const described = dialog?.getAttribute('aria-describedby');
    answers.set(run, {
      title: text(dialog?.querySelector('h2')),
      by: described ? text(document.getElementById(described)) : null,
      count: text(dialog?.querySelector('[class*="_count_"]')),
      status: text(dialog?.querySelector('footer p')),
      button: text(button),
      closed: button?.getAttribute('aria-disabled') === 'true',
    });
    cleanup();
  }
  golden('view', 'sticker-packs', cases, (run) => answers.get(run));
});

test('link previews', () => {
  const urls = [
    'https://example.com/route',
    'https://www.example.com/a?b=c#d',
    'http://WWW.Example.COM:8080/',
    'https://someone@elsewhere.example/',
    'https://bücher.example/',
    'https://раураl.example/',
    'https://2130706433/',
    'https://example.com\\@other.example/',
    'https://[::1]/x',
    'https://',
    'ftp://example.com/',
    'javascript:alert(1)',
    'https://exa%6Dple.com/',
    'https://www.www.example/',
  ];
  const sizes = [
    null,
    {},
    { width: 1200, height: 630 },
    { width: 160, height: 100 },
    { width: 159, height: 100 },
    { width: 300, height: 300 },
    { width: 30, height: 900 },
    { width: 0, height: 9 },
  ];
  const cases = [
    ...urls.map((url) => ({ url, body: `see ${url} now`, image: null })),
    { url: 'https://example.com/a', body: 'see https://example.com/ab', image: null },
    { url: 'https://example.com/a', body: 'see example.com/a', image: null },
    { url: 'https://example.com/a', body: '', image: null },
    ...sizes.map((image) => ({ url: 'https://a.example/', body: 'https://a.example/', image })),
  ];
  golden('view', 'previews', cases, ({ url, body, image }) => {
    if (!previewUrlInText({ url }, body)) return null;
    const wide = isWidePreviewImage(image ?? undefined);
    const box = image
      ? fitMedia(image, wide ? { width: 400, height: 220 } : { width: 80, height: 80 })
      : null;
    return { domain: previewDomain(url), wide, box: box && [box.width, box.height] };
  });
});
