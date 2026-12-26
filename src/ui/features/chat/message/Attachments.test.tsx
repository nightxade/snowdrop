/**
 * MediaTile used to flip a permanent local `broken` flag on an <img>'s
 * onError, with no way back: the Retry button only showed for the hook's
 * own `status === 'error'`, never for a `broken` tile — so a "ready" URL
 * the backend had since revoked (useAttachmentUrl.test.tsx covers why that
 * can happen) rendered as a dead, permanently stuck image. onError now
 * re-resolves through the hook (`state.retry()`) instead of a local flag,
 * so a genuine failure surfaces the hook's own error state and its Retry
 * button rather than a dead end.
 */
import { FeatureStore } from '@/core/backend/features';
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { axe } from 'vitest-axe';
import type { MessageRef } from '@/core/backend';
import type { Attachment, ConversationId, MessageId } from '@/core/domain';
import { createStores } from '@/core/stores';
import { SnowdropContextProvider, type AppServices } from '@/ui/hooks';
import { TooltipProvider } from '@/ui/primitives';
import { Attachments } from './Attachments';

afterEach(cleanup);

const conversationId = 'conv-1' as ConversationId;
const message: MessageRef = { authorId: 'author-1', sentAt: 1_000 };

function fakeApp(
  resolveAttachmentUrl: (conversationId: ConversationId, attachment: Attachment) => Promise<string>,
): AppServices {
  return {
    backend: {
      kind: 'signal-cli',
      resolveAttachmentUrl,
      retainAttachmentUrl: () => undefined,
      releaseAttachmentUrl: () => undefined,
      capabilities: new FeatureStore(['attachmentUrls']),
    },
    stores: createStores(),
  } as unknown as AppServices;
}

function renderTile(
  attachment: Attachment,
  resolveAttachmentUrl: (conversationId: ConversationId, attachment: Attachment) => Promise<string>,
) {
  return render(
    <SnowdropContextProvider value={fakeApp(resolveAttachmentUrl)}>
      <TooltipProvider>
        <Attachments
          conversationId={conversationId}
          message={message}
          attachments={[attachment]}
          pending={false}
        />
      </TooltipProvider>
    </SnowdropContextProvider>,
  );
}

describe('MediaTile: a dead "ready" URL re-resolves instead of sticking broken', () => {
  it('an <img> onError re-asks the backend, and shows Retry once that re-ask also fails', async () => {
    const image: Attachment = { id: 'att-img', contentType: 'image/png' };
    const resolveAttachmentUrl = vi
      .fn<(conversationId: ConversationId, attachment: Attachment) => Promise<string>>()
      .mockResolvedValueOnce('blob:dead')
      .mockRejectedValueOnce(new Error('Download failed'));
    renderTile(image, resolveAttachmentUrl);

    await screen.findByRole('button', { name: 'Open Image' });
    const img = document.querySelector('img');
    expect(img).toBeTruthy();

    // The URL that was "ready" turns out to be dead (e.g. revoked by the
    // backend resolver after this tile already rendered it).
    act(() => {
      fireEvent.error(img!);
    });

    // Re-resolved through the backend (not left as a permanently broken
    // image), and since that re-ask also fails, the error + Retry affordance
    // shows — matching a genuine `status: 'error'`, not a dead end.
    expect(await screen.findByText("Couldn't download")).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Retry' })).toBeTruthy();
    expect(resolveAttachmentUrl).toHaveBeenCalledTimes(2);

    // The affordance actually works: a further retry can still recover.
    resolveAttachmentUrl.mockResolvedValueOnce('blob:fresh');
    act(() => {
      fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    });
    await screen.findByRole('button', { name: 'Open Image' });
    expect(document.querySelector('img')).toHaveProperty('src', 'blob:fresh');
  });

  it('a file that never loads settles on Retry instead of re-resolving forever', async () => {
    const image: Attachment = { id: 'att-corrupt', contentType: 'image/png' };
    // The backend keeps handing back the same (cached) URL for a corrupt file.
    const resolveAttachmentUrl = vi
      .fn<(conversationId: ConversationId, attachment: Attachment) => Promise<string>>()
      .mockResolvedValue('blob:corrupt');
    renderTile(image, resolveAttachmentUrl);

    await screen.findByRole('button', { name: 'Open Image' });
    act(() => {
      fireEvent.error(document.querySelector('img')!);
    });
    // One automatic re-resolve...
    await screen.findByRole('button', { name: 'Open Image' });
    act(() => {
      fireEvent.error(document.querySelector('img')!);
    });
    // ...then it stops and offers a manual retry.
    expect(await screen.findByText("Couldn't display")).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Retry' })).toBeTruthy();
    expect(resolveAttachmentUrl).toHaveBeenCalledTimes(2);
  });

  it('a <video> onError also re-asks the backend rather than staying stuck', async () => {
    const video: Attachment = { id: 'att-vid', contentType: 'video/mp4' };
    const resolveAttachmentUrl = vi
      .fn<(conversationId: ConversationId, attachment: Attachment) => Promise<string>>()
      .mockResolvedValueOnce('blob:dead-video')
      .mockResolvedValueOnce('blob:fresh-video');
    renderTile(video, resolveAttachmentUrl);

    await screen.findByRole('button', { name: 'Open Video' });
    // The first failures only load the same file again (SteadyVideo): nothing is downloaded for them.
    for (let i = 0; i < 4; i++) {
      expect(resolveAttachmentUrl).toHaveBeenCalledTimes(1);
      act(() => {
        fireEvent.error(document.querySelector('video')!);
      });
    }

    await screen.findByRole('button', { name: 'Open Video' });
    expect(document.querySelector('video')).toHaveProperty('src', 'blob:fresh-video');
    expect(resolveAttachmentUrl).toHaveBeenCalledTimes(2);
  });
});

describe('attachment viewer', () => {
  it('re-resolves media errors in the open viewer and offers retry after failure', async () => {
    const resolve = vi
      .fn()
      .mockResolvedValueOnce('blob:thumbnail')
      .mockResolvedValueOnce('blob:viewer')
      .mockRejectedValueOnce(new Error('Unavailable'));
    renderTile({ id: 'photo', contentType: 'image/png', fileName: 'photo.png' }, resolve);
    fireEvent.click(await screen.findByRole('button', { name: 'Open photo.png' }));
    const dialog = await screen.findByRole('dialog');
    const image = await within(dialog).findByRole('img', { name: 'photo.png' });
    fireEvent.error(image);
    expect(await within(dialog).findByText("Couldn't download")).toBeTruthy();
    resolve.mockResolvedValueOnce('blob:recovered');
    fireEvent.click(within(dialog).getByRole('button', { name: 'Retry' }));
    expect(await within(dialog).findByRole('img', { name: 'photo.png' })).toHaveProperty(
      'src',
      'blob:recovered',
    );
  });

  it('a video that would not play is tried again when the viewer is opened again', async () => {
    renderTile({ id: 'clip', contentType: 'video/mp4', fileName: 'clip.mp4' }, () =>
      Promise.resolve('blob:clip'),
    );
    fireEvent.click(await screen.findByRole('button', { name: 'Open clip.mp4' }));
    const dialog = await screen.findByRole('dialog');
    await vi.waitFor(() => {
      expect(dialog.querySelector('video')).toBeTruthy();
    });
    // Every try at the file, then every try at a fresh copy of it.
    for (let i = 0; i < 8; i++) {
      await vi.waitFor(() => {
        fireEvent.error(dialog.querySelector('video')!);
      });
      await act(() => Promise.resolve());
    }
    await within(dialog).findByText("Couldn't display");
    fireEvent.keyDown(dialog, { key: 'Escape' });
    fireEvent.click(screen.getByRole('button', { name: 'Open clip.mp4' }));
    await vi.waitFor(() => {
      expect(screen.getByRole('dialog').querySelector('video')).toBeTruthy();
    });
  });

  it('opens media beyond the four-thumbnail limit through Next', async () => {
    const resolve = vi.fn((_id: ConversationId, a: Attachment) => Promise.resolve(`blob:${a.id}`));
    render(
      <SnowdropContextProvider value={fakeApp(resolve)}>
        <TooltipProvider>
          <Attachments
            conversationId={conversationId}
            message={message}
            pending={false}
            attachments={Array.from({ length: 5 }, (_, i) => ({
              id: `${i}`,
              fileName: `${i}.png`,
              contentType: 'image/png',
            }))}
          />
        </TooltipProvider>
      </SnowdropContextProvider>,
    );
    fireEvent.click(await screen.findByRole('button', { name: 'Open 3.png, and 1 more' }));
    const dialog = await screen.findByRole('dialog');
    fireEvent.click(within(dialog).getByRole('button', { name: 'Next' }));
    expect(await within(dialog).findByRole('img', { name: '4.png' })).toHaveProperty(
      'src',
      'blob:4',
    );
  });
});

describe('voice notes', () => {
  const voiceMessageId = 'm-voice' as MessageId;

  function renderVoice(attachment: Attachment, author = 'author-1') {
    const app = fakeApp(vi.fn().mockResolvedValue('blob:voice'));
    app.stores.session.setState({ self: { id: 'me', name: 'Me' } } as never);
    render(
      <SnowdropContextProvider value={app}>
        <TooltipProvider>
          <Attachments
            conversationId={conversationId}
            message={{ authorId: author, sentAt: 1_000 }}
            messageId={voiceMessageId}
            attachments={[attachment]}
            pending={false}
          />
        </TooltipProvider>
      </SnowdropContextProvider>,
    );
    return app;
  }

  it("shows a flagged attachment as a voice player, with the unplayed dot on others' notes", async () => {
    renderVoice({
      id: 'v1',
      contentType: 'audio/mpeg',
      fileName: 'voice-note.mp3',
      voiceNote: true,
    });
    expect(await screen.findByRole('group', { name: 'Voice message' })).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Play voice message' })).toBeTruthy();
    expect(screen.getByText('Not played yet')).toBeTruthy();
    expect(document.querySelector('audio')).toBeNull();
  });

  it('treats audio with no file name as a voice note (older Android clients)', async () => {
    renderVoice({ id: 'v2', contentType: 'audio/aac' });
    expect(await screen.findByRole('group', { name: 'Voice message' })).toBeTruthy();
  });

  it('forgets the dot once the note has been played here', async () => {
    const app = renderVoice({ id: 'v3', contentType: 'audio/aac', voiceNote: true });
    await screen.findByText('Not played yet');
    act(() => {
      app.stores.local.getState().markVoiceNotePlayed('author-1\u00001000');
    });
    expect(screen.queryByText('Not played yet')).toBeNull();
  });

  it('shows no dot on your own notes', async () => {
    renderVoice({ id: 'v4', contentType: 'audio/mpeg', fileName: 'v.mp3', voiceNote: true }, 'me');
    await screen.findByRole('group', { name: 'Voice message' });
    expect(screen.queryByText('Not played yet')).toBeNull();
  });

  it('brings the voice player back when Retry succeeds after a failed download', async () => {
    const resolve = vi
      .fn<(conversationId: ConversationId, attachment: Attachment) => Promise<string>>()
      .mockRejectedValueOnce(new Error('Download failed'))
      .mockResolvedValue('blob:voice');
    render(
      <SnowdropContextProvider value={fakeApp(resolve)}>
        <TooltipProvider>
          <Attachments
            conversationId={conversationId}
            message={{ authorId: 'author-1', sentAt: 1_000 }}
            messageId={voiceMessageId}
            attachments={[{ id: 'v9', contentType: 'audio/mpeg', voiceNote: true }]}
            pending={false}
          />
        </TooltipProvider>
      </SnowdropContextProvider>,
    );
    fireEvent.click(await screen.findByRole('button', { name: 'Retry' }));
    expect(await screen.findByRole('group', { name: 'Voice message' })).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Retry' })).toBeNull();
    // One resolve per attempt: the card no longer asks twice.
    expect(resolve).toHaveBeenCalledTimes(2);
  });

  it('keeps an ordinary named audio file as the plain audio card', async () => {
    renderVoice({ id: 'a1', contentType: 'audio/mpeg', fileName: 'song.mp3' });
    await vi.waitFor(() => {
      expect(document.querySelector('audio')).toBeTruthy();
    });
    expect(screen.queryByRole('group', { name: 'Voice message' })).toBeNull();
  });
});

describe('expired attachments in the message list: the phone is only asked on a click', () => {
  const gone = Object.assign(new Error('Attachment no longer available'), { kind: 'user' });

  function renderExpired(attachments: Attachment[]) {
    const requestAttachmentBackfill = vi.fn().mockResolvedValue(undefined);
    const app = {
      backend: {
        kind: 'signal-cli',
        resolveAttachmentUrl: vi.fn().mockRejectedValue(gone),
        retainAttachmentUrl: () => undefined,
        releaseAttachmentUrl: () => undefined,
        requestAttachmentBackfill,
        capabilities: new FeatureStore(['attachmentUrls', 'attachmentBackfill']),
      },
      stores: createStores(),
    } as unknown as AppServices;
    const view = render(
      <SnowdropContextProvider value={app}>
        <TooltipProvider>
          <Attachments
            conversationId={conversationId}
            message={message}
            attachments={attachments}
            pending={false}
          />
        </TooltipProvider>
      </SnowdropContextProvider>,
    );
    return { ...view, requestAttachmentBackfill };
  }

  it('a photo shows "Get from phone", asks nothing until clicked, then asks once and waits', async () => {
    const { requestAttachmentBackfill, container } = renderExpired([
      { id: 'old-img', contentType: 'image/png' },
    ]);
    const action = await screen.findByRole('button', { name: /Get from phone/u });
    expect(screen.getByText('Not on this device')).toBeTruthy();
    expect((await axe(container)).violations.map((v) => v.id)).toEqual([]);
    expect(requestAttachmentBackfill).not.toHaveBeenCalled();

    act(() => {
      fireEvent.click(action);
    });
    await screen.findByText('Getting it from your phone…');
    expect(requestAttachmentBackfill).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole('button', { name: /Get from phone/u })).toBeNull();
    expect((await axe(container)).violations.map((v) => v.id)).toEqual([]);
  });

  it('a file card offers the same action and also asks nothing on render', async () => {
    const { requestAttachmentBackfill, container } = renderExpired([
      { id: 'old-file', contentType: 'application/pdf', fileName: 'notes.pdf' },
    ]);
    const action = await screen.findByRole('button', { name: 'Get from phone' });
    expect(requestAttachmentBackfill).not.toHaveBeenCalled();
    expect((await axe(container)).violations.map((v) => v.id)).toEqual([]);
    act(() => {
      fireEvent.click(action);
    });
    await screen.findByText('Getting it from your phone…');
    expect(requestAttachmentBackfill).toHaveBeenCalledTimes(1);
  });
});
