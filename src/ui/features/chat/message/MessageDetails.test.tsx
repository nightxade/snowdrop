import { cleanup, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { Snowdrop } from '@/app/createSnowdrop';
import { formatFullTimestamp, messageId, type Message } from '@/core/domain';
import { bootSnowdrop, renderWithSnowdrop } from '@/test/renderWithSnowdrop';
import { MessageDetails } from './MessageDetails';

const snowdrops: Snowdrop[] = [];
afterEach(async () => {
  cleanup();
  for (const s of snowdrops.splice(0)) await s.dispose();
});

async function setup() {
  const snowdrop = await bootSnowdrop();
  snowdrops.push(snowdrop);
  const conv = Object.values(snowdrop.stores.conversations.getState().byId).find(
    (c) => c.title === 'Orchard · Engineering',
  )!;
  const selfId = snowdrop.stores.session.getState().self!.id;
  const [alice, bob, carol] = conv.memberIds.filter((id) => id !== selfId);
  return { snowdrop, conv, selfId, alice: alice!, bob: bob!, carol: carol! };
}

function outgoingMessage(conversationId: string, selfId: string, sentAt: number): Message {
  return {
    id: messageId(selfId, sentAt),
    conversationId: conversationId as Message['conversationId'],
    authorId: selfId,
    sentAt,
    receivedAt: sentAt,
    body: 'status check',
    ranges: [],
    attachments: [],
    reactions: [],
    status: 'read',
    kind: 'normal',
  };
}

describe('<MessageDetails />', () => {
  it('groups recipients into Read by / Delivered to / Sent to / Not delivered, with names and times', async () => {
    const { snowdrop, conv, selfId, alice, bob, carol } = await setup();
    const sentAt = Date.now();
    const message: Message = {
      ...outgoingMessage(conv.id, selfId, sentAt),
      receipts: {
        [alice]: { status: 'read', at: sentAt + 1_000 },
        [bob]: { status: 'delivered', at: sentAt + 500 },
      },
      failedRecipients: [carol],
    };
    const aliceName = snowdrop.stores.contacts.getState().byId[alice]!.name;
    const bobName = snowdrop.stores.contacts.getState().byId[bob]!.name;
    const carolName = snowdrop.stores.contacts.getState().byId[carol]!.name;

    renderWithSnowdrop(
      snowdrop,
      <MessageDetails message={message} onOpenChange={() => undefined} />,
    );

    const dialog = screen.getByRole('dialog', { name: 'Message details' });
    expect(within(dialog).getByText('Read by')).toBeTruthy();
    expect(within(dialog).getByText(aliceName)).toBeTruthy();
    expect(within(dialog).getByText('Delivered to')).toBeTruthy();
    expect(within(dialog).getByText(bobName)).toBeTruthy();
    expect(within(dialog).getByText('Not delivered')).toBeTruthy();
    expect(within(dialog).getByText(carolName)).toBeTruthy();
  });

  it('shows read receipts as delivered while the phone has read receipts off', async () => {
    const { snowdrop, conv, selfId, alice } = await setup();
    snowdrop.stores.session.getState().setPhonePrivacy({
      status: 'ready',
      values: {
        readReceipts: false,
        typingIndicators: null,
        linkPreviews: null,
        unidentifiedDeliveryIndicators: null,
      },
    });
    const sentAt = Date.now();
    const message: Message = {
      ...outgoingMessage(conv.id, selfId, sentAt),
      receipts: { [alice]: { status: 'read', at: sentAt + 1_000 } },
    };
    renderWithSnowdrop(
      snowdrop,
      <MessageDetails message={message} onOpenChange={() => undefined} />,
    );
    const dialog = screen.getByRole('dialog', { name: 'Message details' });
    expect(within(dialog).queryByText('Read by')).toBeNull();
    expect(within(dialog).getByText('Delivered to')).toBeTruthy();
  });

  it('shows the one recipient for a DM, under "Sent to" when no receipt has arrived yet', async () => {
    const snowdrop = await bootSnowdrop();
    snowdrops.push(snowdrop);
    const conv = Object.values(snowdrop.stores.conversations.getState().byId).find(
      (c) => c.kind === 'direct',
    )!;
    const selfId = snowdrop.stores.session.getState().self!.id;
    const peer = conv.memberIds.find((id) => id !== selfId)!;
    const peerName = snowdrop.stores.contacts.getState().byId[peer]!.name;
    const sentAt = Date.now();
    const message = outgoingMessage(conv.id, selfId, sentAt);

    renderWithSnowdrop(
      snowdrop,
      <MessageDetails message={message} onOpenChange={() => undefined} />,
    );

    const dialog = screen.getByRole('dialog', { name: 'Message details' });
    expect(within(dialog).getByText('Sent to')).toBeTruthy();
    expect(within(dialog).getByText(peerName)).toBeTruthy();
    expect(within(dialog).queryByText('Read by')).toBeNull();
  });

  describe('the times, the sender and the files', () => {
    // 2:02 PM on a fixed day, in the runtime's own time zone.
    const sentAt = new Date(2026, 5, 10, 14, 2).getTime();
    const receivedAt = new Date(2026, 5, 10, 14, 5).getTime();

    function incoming(conversationId: string, authorId: string, partial: Partial<Message> = {}) {
      const message: Message = {
        ...outgoingMessage(conversationId, authorId, sentAt),
        receivedAt,
        body: 'a message to me',
        ...partial,
      };
      return message;
    }

    it('shows an incoming message Sent and Received in full, and who it is from', async () => {
      const { snowdrop, conv, alice } = await setup();
      snowdrop.stores.settings.getState().update('appearance', { clock24h: false });
      const aliceName = snowdrop.stores.contacts.getState().byId[alice]!.name;
      renderWithSnowdrop(
        snowdrop,
        <MessageDetails message={incoming(conv.id, alice)} onOpenChange={() => undefined} />,
      );
      const dialog = screen.getByRole('dialog', { name: 'Message details' });
      const fact = (label: string) =>
        within(dialog).getByText(label).nextElementSibling?.textContent;
      expect(fact('Sent')).toBe(formatFullTimestamp(sentAt, { clock24h: false }));
      expect(fact('Sent')).toContain('2:02 PM');
      expect(fact('Received')).toBe(formatFullTimestamp(receivedAt, { clock24h: false }));
      expect(fact('Received')).toContain('2:05 PM');
      expect(within(dialog).getByText('From')).toBeTruthy();
      expect(within(dialog).getByText(aliceName)).toBeTruthy();
      expect(within(dialog).queryByText('Read by')).toBeNull();
      expect(within(dialog).queryByText('Sent to')).toBeNull();
    });

    it('writes the times on the 24 hour clock when that is the setting', async () => {
      const { snowdrop, conv, alice } = await setup();
      snowdrop.stores.settings.getState().update('appearance', { clock24h: true });
      renderWithSnowdrop(
        snowdrop,
        <MessageDetails message={incoming(conv.id, alice)} onOpenChange={() => undefined} />,
      );
      const dialog = screen.getByRole('dialog', { name: 'Message details' });
      expect(within(dialog).getByText('Sent').nextElementSibling?.textContent).toContain('14:02');
      expect(within(dialog).getByText('Received').nextElementSibling?.textContent).toContain(
        '14:05',
      );
    });

    it('shows our own message Sent but not Received, and each recipient with the full date', async () => {
      const { snowdrop, conv, selfId, alice } = await setup();
      snowdrop.stores.settings.getState().update('appearance', { clock24h: true });
      const message: Message = {
        ...outgoingMessage(conv.id, selfId, sentAt),
        receipts: { [alice]: { status: 'read', at: receivedAt } },
      };
      renderWithSnowdrop(
        snowdrop,
        <MessageDetails message={message} onOpenChange={() => undefined} />,
      );
      const dialog = screen.getByRole('dialog', { name: 'Message details' });
      expect(within(dialog).getByText('Sent').nextElementSibling?.textContent).toBe(
        formatFullTimestamp(sentAt, { clock24h: true }),
      );
      expect(within(dialog).queryByText('Received')).toBeNull();
      expect(within(dialog).queryByText('From')).toBeNull();
      expect(
        within(dialog).getByText(formatFullTimestamp(receivedAt, { clock24h: true })),
      ).toBeTruthy();
    });

    it('lists each file with its name, size and type', async () => {
      const { snowdrop, conv, alice } = await setup();
      const message = incoming(conv.id, alice, {
        attachments: [
          { id: 'a1', contentType: 'image/png', fileName: 'cat.png', size: 2048 },
          { id: 'a2', contentType: 'application/pdf', size: 3 * 1024 * 1024 },
        ],
      });
      renderWithSnowdrop(
        snowdrop,
        <MessageDetails message={message} onOpenChange={() => undefined} />,
      );
      const dialog = screen.getByRole('dialog', { name: 'Message details' });
      const section = within(dialog).getByText('Files').closest('section')!;
      const files = within(section).getAllByRole('listitem');
      expect(files).toHaveLength(2);
      expect(files[0]!.textContent).toContain('cat.png');
      expect(files[0]!.textContent).toContain('2.0 KB');
      expect(files[0]!.textContent).toContain('image/png');
      expect(files[1]!.textContent).toContain('3.0 MB');
      expect(files[1]!.textContent).toContain('application/pdf');
    });

    it('shows no files section for a message with none, and says when it disappears', async () => {
      const { snowdrop, conv, alice } = await setup();
      const inTwoAndAHalfHours = Date.now() + 2.5 * 3_600_000 + 20_000;
      renderWithSnowdrop(
        snowdrop,
        <MessageDetails
          message={incoming(conv.id, alice, { expiresAt: inTwoAndAHalfHours })}
          onOpenChange={() => undefined}
        />,
      );
      const dialog = screen.getByRole('dialog', { name: 'Message details' });
      expect(within(dialog).queryByText('Files')).toBeNull();
      expect(within(dialog).getByText('Disappears in').nextElementSibling?.textContent).toBe(
        '2 hours 30 minutes',
      );
    });
  });
});
