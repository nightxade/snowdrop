/**
 * An own message can still carry a local `blob:` URL that the page that made it is gone from (an
 * old row stored one): when the media fails to load from it, the file is asked for the normal way.
 */
import { FeatureStore } from '@/core/backend/features';
import { act, cleanup, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { MessageRef } from '@/core/backend';
import type { Attachment, ConversationId } from '@/core/domain';
import { createStores } from '@/core/stores';
import { SnowdropContextProvider, type AppServices } from '@/ui/hooks';
import { useAttachmentUrl } from './useAttachmentUrl';

afterEach(cleanup);

const conversationId = 'conv-1' as ConversationId;
const message: MessageRef = { authorId: 'author-1', sentAt: 1_000 };

function Probe({ attachment }: { attachment: Attachment }) {
  const state = useAttachmentUrl(conversationId, message, attachment);
  const label =
    state.status === 'ready'
      ? `ready:${state.url}`
      : state.status === 'error'
        ? `error:${state.kind}`
        : state.status;
  return (
    <div>
      <div data-testid="state">{label}</div>
      <button type="button" onClick={state.onMediaError}>
        media error
      </button>
    </div>
  );
}

function renderWith(
  attachment: Attachment,
  resolve: () => Promise<string>,
  readSentMedia: () => Promise<Blob | undefined> = () => Promise.resolve(undefined),
) {
  const app = {
    backend: {
      kind: 'signal-cli',
      capabilities: new FeatureStore(['attachmentUrls']),
      retainAttachmentUrl: () => undefined,
      releaseAttachmentUrl: () => undefined,
      resolveAttachmentUrl: resolve,
    },
    stores: createStores(),
    repository: { readSentMedia },
  } as unknown as AppServices;
  return render(
    <SnowdropContextProvider value={app}>
      <Probe attachment={attachment} />
    </SnowdropContextProvider>,
  );
}

describe('a stale blob: URL on an attachment', () => {
  it('is shown first, then replaced by what the backend resolves once it fails to load', async () => {
    const resolve = vi.fn<() => Promise<string>>().mockResolvedValue('blob:fresh');
    renderWith({ id: 'local:1:0', contentType: 'audio/mpeg', url: 'blob:dead' }, resolve);
    expect(screen.getByTestId('state').textContent).toBe('ready:blob:dead');
    expect(resolve).not.toHaveBeenCalled();
    act(() => {
      screen.getByText('media error').click();
    });
    await screen.findByText('ready:blob:fresh');
    expect(resolve).toHaveBeenCalledTimes(1);
  });

  it('ends in an error with Retry when the backend has nothing either, never looping', async () => {
    const resolve = vi.fn<() => Promise<string>>().mockRejectedValue(new Error('gone'));
    renderWith({ id: 'local:1:0', contentType: 'audio/mpeg', url: 'blob:dead' }, resolve);
    act(() => {
      screen.getByText('media error').click();
    });
    await screen.findByText(/^error:/);
    expect(resolve).toHaveBeenCalledTimes(1);
  });

  it('leaves a data: URL that fails to load as a media error, as before', () => {
    const resolve = vi.fn<() => Promise<string>>();
    renderWith({ id: 'a', contentType: 'image/png', url: 'data:image/png;base64,AA==' }, resolve);
    act(() => {
      screen.getByText('media error').click();
    });
    expect(screen.getByTestId('state').textContent).toBe('error:media-decode');
    expect(resolve).not.toHaveBeenCalled();
  });
});

describe('a sent file that the transport cannot give back', () => {
  it('opens from the copy kept on this device, after a restart, without asking the backend', async () => {
    const resolve = vi.fn<() => Promise<string>>().mockRejectedValue(new Error('unknown id'));
    const read = vi.fn<() => Promise<Blob | undefined>>().mockResolvedValue(new Blob(['voice']));
    const create = vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:kept');
    const revoke = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined);
    const view = renderWith(
      { id: 'local:1:0', contentType: 'audio/mpeg', original: true },
      resolve,
      read,
    );
    await screen.findByText('ready:blob:kept');
    expect(read).toHaveBeenCalledWith('local:1:0', 'audio/mpeg');
    expect(create).toHaveBeenCalledTimes(1);
    expect(resolve).not.toHaveBeenCalled();
    view.unmount();
    expect(revoke).toHaveBeenCalledWith('blob:kept');
  });

  it('asks the backend when the kept copy is gone', async () => {
    const resolve = vi.fn<() => Promise<string>>().mockResolvedValue('blob:from-backend');
    renderWith({ id: 'a', contentType: 'image/heic', original: true }, resolve);
    await screen.findByText('ready:blob:from-backend');
  });
});
