import { act, cleanup, fireEvent, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { axe } from 'vitest-axe';
import type { Snowdrop } from '@/app/createSnowdrop';
import { NavCommand } from '@/core/commands';
import { messageId, type ConversationId } from '@/core/domain';
import { messagesSelectors } from '@/core/stores';
import { textSurfaceFor } from '@/ui/hooks';
import { bootSnowdrop, renderWithSnowdrop } from '@/test/renderWithSnowdrop';
import { ChatController, ChatControllerProvider } from '../ChatController';
import { rig, type Rig } from '../voice/fakeRecorder';
import { Composer } from './Composer';

// The real microphone, audio graph and encoder never run here: one fake rig stands in for all three.
const fake = vi.hoisted(() => ({ current: null as Rig | null }));
vi.mock('../voice/webAudioCapture', () => ({
  openMicrophone: () => fake.current?.deps.openStream(),
  createWebAudioCapture: () => fake.current?.deps.createCapture(),
}));
vi.mock('../voice/mp3Encoder', () => ({
  createMp3Encoder: (rate: number) => fake.current?.deps.createEncoder(rate),
}));

const snowdrops: Snowdrop[] = [];
beforeEach(() => {
  fake.current = rig();
});
afterEach(async () => {
  cleanup();
  for (const h of snowdrops.splice(0)) await h.dispose();
});

async function setup() {
  const snowdrop = await bootSnowdrop();
  snowdrops.push(snowdrop);
  const conv = Object.values(snowdrop.stores.conversations.getState().byId).find(
    (c) => c.title === 'Orchard · Engineering',
  )!;
  await act(async () => {
    snowdrop.stores.ui.getState().selectConversation(conv.id);
    await snowdrop.history.open(conv.id);
  });
  const chat = new ChatController();
  const view = renderWithSnowdrop(
    snowdrop,
    <ChatControllerProvider value={chat}>
      <Composer conversationId={conv.id} />
    </ChatControllerProvider>,
  );
  return { snowdrop, conv, chat, view };
}

const openMore = () => {
  fireEvent.pointerDown(screen.getByRole('button', { name: 'More options' }), {
    button: 0,
    ctrlKey: false,
  });
};
const voiceItem = () => screen.findByRole('menuitem', { name: /^Voice message/u });
/** Picks "Voice message" from the "More options" menu (what the old mic button did). */
async function record() {
  openMore();
  const item = await voiceItem();
  await act(async () => {
    fireEvent.click(item);
    await Promise.resolve();
  });
}
const stopped = () => fake.current!.tracks.every((t) => t.stop.mock.calls.length > 0);

async function startRecording() {
  await record();
  await vi.waitFor(() => {
    expect(screen.getByRole('button', { name: 'Send voice message' })).toHaveProperty(
      'disabled',
      false,
    );
  });
}

function lastOwn(snowdrop: Snowdrop, id: ConversationId) {
  const selfId = snowdrop.stores.session.getState().self!.id;
  return messagesSelectors
    .list(id)(snowdrop.stores.messages.getState())
    .findLast((m) => m.authorId === selfId);
}

describe('<Composer /> voice notes', () => {
  it('offers the microphone only while there is nothing to send', async () => {
    await setup();
    // There is no mic button of its own any more: voice lives in "More options".
    expect(screen.queryByRole('button', { name: /voice/iu })).toBeNull();
    openMore();
    expect(await voiceItem()).toBeTruthy();
    fireEvent.keyDown(document.activeElement ?? document.body, { key: 'Escape' });
    await vi.waitFor(() => {
      expect(screen.queryByRole('menu')).toBeNull();
    });

    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'hi' } });
    openMore();
    await screen.findAllByRole('menuitem');
    expect(screen.queryByRole('menuitem', { name: /^Voice message/u })).toBeNull();
  });

  it('shows the shortcut on the menu item', async () => {
    const { snowdrop } = await setup();
    // The chat commands (and so the default key) are registered by the chat screen, not this composer.
    act(() => {
      snowdrop.stores.settings.setState({ keybinds: { 'core.recordVoiceNote': 'Mod+Shift+Y' } });
    });
    openMore();
    const item = await voiceItem();
    expect(item.textContent).toMatch(/^Voice message.*Y/u);
  });

  it('records, shows the timer and the one-hour note, and sends a flagged MP3', async () => {
    const { snowdrop, conv } = await setup();
    await startRecording();
    expect(screen.getByRole('group', { name: 'Voice message recorder' })).toBeTruthy();
    expect(screen.getByRole('timer').textContent).toBe('0:00');
    expect(screen.getByText(/limited to one hour/u)).toBeTruthy();
    expect(screen.queryByRole('textbox')).toBeNull();
    expect(document.activeElement?.getAttribute('aria-label')).toBe('Voice message recorder');
    act(() => {
      fake.current!.capture.deliver(new Float32Array(48_000).fill(0.3));
    });
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Send voice message' }));
      await Promise.resolve();
    });
    await vi.waitFor(() => {
      expect(lastOwn(snowdrop, conv.id)?.attachments[0]?.voiceNote).toBe(true);
    });
    const attachment = lastOwn(snowdrop, conv.id)!.attachments[0]!;
    expect(attachment).toMatchObject({ contentType: 'audio/mpeg', fileName: 'voice-note.mp3' });
    expect(stopped()).toBe(true);
    expect(screen.getByRole('textbox')).toBeTruthy();
  });

  it('Cancel, and Escape before a second has passed, discard the recording and turn the microphone off', async () => {
    const { snowdrop, conv } = await setup();
    await startRecording();
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(stopped()).toBe(true);
    expect(screen.getByRole('textbox')).toBeTruthy();

    fake.current = rig();
    await startRecording();
    act(() => {
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', cancelable: true }));
    });
    await screen.findByRole('textbox');
    expect(stopped()).toBe(true);
    expect(lastOwn(snowdrop, conv.id)?.attachments ?? []).toHaveLength(0);
    // Escape, like Cancel, leaves the keyboard in the composer.
    await vi.waitFor(() => {
      expect(document.activeElement).toBe(screen.getByRole('textbox'));
    });
  });

  it('Escape stops the recording and keeps it; another one leaves it there for the messages', async () => {
    const { snowdrop } = await setup();
    const focusLatest = vi.fn();
    snowdrop.commands.register({
      id: NavCommand.FocusLatestMessage,
      title: 'Focus the latest message',
      run: focusLatest,
    });
    await startRecording();
    const escape = () => {
      fireEvent.keyDown(document.activeElement ?? document.body, { key: 'Escape' });
    };
    act(() => {
      fake.current!.capture.deliver(new Float32Array(48_000).fill(0.3));
      escape();
    });
    await screen.findByRole('button', { name: 'Play voice message' });
    expect(stopped()).toBe(true);
    const draft = screen.getByRole('group', { name: 'Voice message to send' });
    expect(document.activeElement).toBe(draft);
    escape();
    await vi.waitFor(() => {
      expect(focusLatest).toHaveBeenCalledOnce();
    });
    expect(screen.getByRole('button', { name: 'Send voice message' })).toBeTruthy();
  });

  it('switching away from the window keeps the recording as a draft to listen to, send or drop', async () => {
    const { snowdrop, conv } = await setup();
    await startRecording();
    act(() => {
      fake.current!.capture.deliver(new Float32Array(48_000).fill(0.3));
      window.dispatchEvent(new Event('blur'));
    });
    await screen.findByRole('button', { name: 'Play voice message' });
    expect(stopped()).toBe(true);
    expect(screen.queryByRole('textbox')).toBeNull();

    // Drop it.
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(screen.getByRole('textbox')).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Play voice message' })).toBeNull();

    // Again, and send it.
    fake.current = rig();
    await startRecording();
    act(() => {
      fake.current!.capture.deliver(new Float32Array(48_000).fill(0.3));
      window.dispatchEvent(new Event('blur'));
    });
    await screen.findByRole('button', { name: 'Play voice message' });
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Send voice message' }));
      await Promise.resolve();
    });
    await vi.waitFor(() => {
      expect(lastOwn(snowdrop, conv.id)?.attachments[0]?.voiceNote).toBe(true);
    });
  });

  it('keeps a recording whose reply can no longer be sent, and says why', async () => {
    const { snowdrop, conv } = await setup();
    await startRecording();
    act(() => {
      fake.current!.capture.deliver(new Float32Array(48_000).fill(0.3));
      // Nothing is known of this message any more.
      snowdrop.stores.ui.getState().setReplyTo(conv.id, messageId('someone', 1));
    });
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Send voice message' }));
      await Promise.resolve();
    });
    expect(await screen.findByRole('button', { name: 'Play voice message' })).toBeTruthy();
    expect(screen.getByRole('alert').textContent).toContain('Your reply was cancelled.');
    expect(lastOwn(snowdrop, conv.id)?.attachments[0]?.voiceNote).not.toBe(true);
  });

  it('keeps key layers (Vim mode) attached to the text field across a recording', async () => {
    await setup();
    const before = screen.getByRole('textbox');
    expect(textSurfaceFor(before)).not.toBeNull();
    await startRecording();
    // The field is gone while recording; cancelling mounts a new one, which must be registered too.
    expect(textSurfaceFor(before)).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    const after = screen.getByRole('textbox');
    expect(after).not.toBe(before);
    expect(textSurfaceFor(after)).not.toBeNull();
  });

  it('says why when the microphone is refused, and when there is none', async () => {
    await setup();
    fake.current!.deps.openStream = () => Promise.reject(new DOMException('no', 'NotAllowedError'));
    await record();
    expect((await screen.findByRole('alert')).textContent).toMatch(/can't use the microphone/u);
    expect(screen.getByRole('textbox')).toBeTruthy();

    fake.current!.deps.openStream = () => Promise.reject(new DOMException('none', 'NotFoundError'));
    await record();
    await vi.waitFor(() => {
      expect(screen.getByRole('alert').textContent).toMatch(/No microphone found/u);
    });
  });

  it('turns the microphone off when the conversation changes (the composer goes away)', async () => {
    const { view } = await setup();
    await startRecording();
    view.unmount();
    expect(stopped()).toBe(true);
    expect(fake.current!.capture.closed).toBe(1);
  });

  it('starts from the command only when the composer is empty, and keeps a voice message alone', async () => {
    const { chat } = await setup();
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'typing' } });
    act(() => {
      chat.startVoiceNote();
    });
    expect(screen.queryByRole('group', { name: 'Voice message recorder' })).toBeNull();

    fireEvent.change(screen.getByRole('textbox'), { target: { value: '' } });
    await act(async () => {
      chat.startVoiceNote();
      await Promise.resolve();
    });
    await screen.findByRole('group', { name: 'Voice message recorder' });
    // A file dropped meanwhile is refused.
    act(() => {
      chat.addFiles([new File(['x'], 'x.txt', { type: 'text/plain' })]);
    });
    expect((await screen.findByRole('alert')).textContent).toBe(
      'A voice message must have only one attachment.',
    );
  });

  it('refuses a file next to a voice draft, and the command next to a file', async () => {
    const { chat } = await setup();
    act(() => {
      chat.addFiles([new File(['x'], 'x.txt', { type: 'text/plain' })]);
    });
    openMore();
    await screen.findAllByRole('menuitem');
    expect(screen.queryByRole('menuitem', { name: /^Voice message/u })).toBeNull();
    fireEvent.keyDown(document.activeElement ?? document.body, { key: 'Escape' });
    act(() => {
      chat.startVoiceNote();
    });
    expect(screen.getByRole('alert').textContent).toBe(
      'A voice message must have only one attachment.',
    );
  });

  it('has no axe violations while recording or with a draft', async () => {
    const { view } = await setup();
    await startRecording();
    const rules = { region: { enabled: false } };
    expect((await axe(view.container, { rules })).violations.map((v) => v.id)).toEqual([]);
    act(() => {
      fake.current!.capture.deliver(new Float32Array(48_000).fill(0.3));
      window.dispatchEvent(new Event('blur'));
    });
    await screen.findByRole('button', { name: 'Play voice message' });
    expect((await axe(view.container, { rules })).violations.map((v) => v.id)).toEqual([]);
  });
});
