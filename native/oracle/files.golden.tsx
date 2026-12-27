// @vitest-environment happy-dom
/** What a message's files say in every state they can be in: the real component on states set here. */
import { cleanup, render } from '@testing-library/react';
import { cloneElement, type ReactElement } from 'react';
import { afterEach, test, vi } from 'vitest';
import type { Attachment, ConversationId } from '@/core/domain';
import { classifyAttachmentFailure, fitMedia } from '@/ui/features/chat/lib/attachments';
import { Attachments } from '@/ui/features/chat/message/Attachments';
import type { AttachmentUrlState } from '@/ui/features/chat/message/useAttachmentUrl';
import { golden } from './golden';

let shown: AttachmentUrlState & { fromPhone?: () => void };
vi.mock('@/ui/features/chat/message/useAttachmentUrl', () => ({
  useAttachmentUrl: () => ({ ...shown, retry: () => undefined, download: () => undefined }),
}));
vi.mock('@/ui/primitives', async (load) => ({
  ...(await load<object>()),
  Tooltip: ({ children }: { children: ReactElement }) => cloneElement(children),
}));
afterEach(cleanup);

const FAILURES = [
  'missing-on-disk',
  'expired',
  'download-failed',
  'timeout',
  'too-large',
  'media-decode',
  'rpc-error:-5',
  'backfill-failed',
  'backfill-timeout',
  'backfill-send-failed',
] as const;
const PLAIN = ['held', 'loading', 'backfilling', 'ready', 'unavailable'] as const;

const FILES: Partial<Attachment>[] = [
  { contentType: 'image/jpeg', fileName: 'beach.jpg', size: 3400 },
  { contentType: 'image/png' },
  { contentType: 'video/mp4', size: 5_000_000 },
  { contentType: 'video/webm', fileName: 'cat.webm' },
  { contentType: 'application/pdf', fileName: 'plan.pdf', size: 120_000 },
  { contentType: 'application/zip' },
  { contentType: 'text/html', fileName: 'page.html', size: 12 },
];

const part = (root: ParentNode, name: string) => root.querySelector(`[class*="_${name}_"]`);

function shownFile(root: ParentNode) {
  const tile = part(root, 'tile');
  const box = tile ?? part(root, 'card');
  const status = tile
    ? (part(root, 'tileHeld') ?? part(root, 'tileError') ?? part(root, 'tileStatus'))
    : part(root, 'cardMeta');
  return {
    label: tile?.getAttribute('aria-label') ?? part(root, 'cardName')?.textContent,
    says: (tile ? status?.querySelector(':scope > span') : status)?.textContent ?? '',
    detail: status?.getAttribute('title') ?? null,
    buttons: [...(box?.querySelectorAll('button, a') ?? [])].map(
      (button) => button.getAttribute('aria-label') ?? button.textContent.trim(),
    ),
  };
}

const cases = FILES.flatMap((file) =>
  [false, true].flatMap((pending) => [
    ...PLAIN.map((state) => ({ file, pending, state, phone: false })),
    ...FAILURES.map((state) => ({
      file,
      pending,
      state,
      phone: state === 'missing-on-disk' || state === 'expired',
    })),
    { file, pending, state: 'expired' as const, phone: false },
  ]),
);

test('files', () => {
  golden('view', 'files', cases, ({ file, pending, state, phone }) => {
    const plain = PLAIN.find((name) => name === state);
    if (plain === 'ready') shown = { status: 'ready', url: 'blob:x' };
    else if (plain) shown = { status: plain };
    else shown = { status: 'error', kind: state as (typeof FAILURES)[number] };
    if (phone) shown.fromPhone = () => undefined;
    const view = render(
      <Attachments
        conversationId={'group:g1' as ConversationId}
        message={{ authorId: 'ana', sentAt: 1 }}
        attachments={[{ id: 'a', ...file } as Attachment]}
        pending={pending}
      />,
    );
    const seen = shownFile(view.container);
    view.unmount();
    return seen;
  });
});

test('sizes', () => {
  const sides = [undefined, 0, 1, 20, 47, 300, 401, 1200, 4032, 100_000];
  const sizes = sides.flatMap((width) => sides.map((height) => ({ width, height })));
  golden('view', 'file-sizes', sizes, (size) => {
    const { width, height } = fitMedia(size as Attachment);
    return [width, height];
  });
});

test('failures', () => {
  const errors = [
    { kind: 'timeout', message: '' },
    { kind: 'too-large', message: '' },
    { kind: 'user', code: -1, message: 'Attachment is No Longer Available on the server' },
    { kind: 'io', code: -3, message: 'could not find attachment with ID: x' },
    { kind: 'user', code: -1, message: 'something else' },
    { kind: 'io', code: -3, message: '' },
    { kind: 'rate-limited', code: -5, message: 'no longer available' },
    { kind: 'internal', code: -32603, message: '' },
    { kind: 'unreachable', message: 'no longer available' },
  ];
  golden('view', 'file-failures', errors, classifyAttachmentFailure);
});
