/**
 * The lines shown for phone-history items Snowdrop has no richer view of. Each kind must say
 * something (an archive item that reads as nothing would leave a silent gap in the chat).
 */
import { describe, expect, it } from 'vitest';
import { additionalContent } from './content';

const update = (updateMessage: object) => additionalContent({ updateMessage })?.body;
const groupChange = (...updates: object[]) => update({ groupChange: { updates } });

describe('phone-history update lines', () => {
  it.each([
    [{ individualCall: { type: 'VIDEO_CALL', state: 'MISSED' } }, 'Missed video call.'],
    [{ individualCall: { state: 'NOT_ACCEPTED' } }, 'Unanswered voice call.'],
    [{ individualCall: { state: 'ACCEPTED', direction: 'OUTGOING' } }, 'Outgoing voice call.'],
    [{ individualCall: { state: 'ACCEPTED', direction: 'INCOMING' } }, 'Incoming voice call.'],
    [{ groupCall: { state: 'MISSED_NOTIFICATION' } }, 'Missed group call.'],
    [{ groupCall: { state: 'JOINED' } }, 'Group call.'],
    [
      { profileChange: { previousName: 'Ada', newName: 'A\u202Eda L' } },
      'Ada changed their profile name to Ada L.',
    ],
    [{ profileChange: {} }, 'Profile name changed.'],
    [{ threadMerge: {} }, 'Conversation history merged after a phone number change.'],
    [{ sessionSwitchover: {} }, 'Secure conversation switched to a new session.'],
    [{ learnedProfileChange: {} }, 'Profile information updated.'],
  ])('%j', (given, line) => {
    expect(update(given)).toBe(line);
  });

  it.each([
    [{ groupNameUpdate: { newGroupName: 'Climbers' } }, 'Group name changed to Climbers.'],
    [{ groupNameUpdate: {} }, 'Group name removed.'],
    [{ groupCreationUpdate: {} }, 'Group created.'],
    [{ groupAvatarUpdate: {} }, 'Group photo changed.'],
    [{ groupAvatarUpdate: { wasRemoved: true } }, 'Group photo removed.'],
    [
      { groupDescriptionUpdate: { newDescription: 'Tuesdays' } },
      'Group description changed: Tuesdays',
    ],
    [{ groupDescriptionUpdate: {} }, 'Group description removed.'],
    [{ somethingNewer: {} }, 'Group settings or membership changed.'],
  ])('group change %j', (given, line) => {
    expect(groupChange(given)).toBe(line);
  });

  it('says one line per change, the timer among them, and something for none', () => {
    const lines = groupChange(
      { groupCreationUpdate: {} },
      { groupExpirationTimerUpdate: { expiresInMs: '60000' } },
    );
    expect(lines?.split('\n')).toHaveLength(2);
    expect(lines).toMatch(/disappear/iu);
    expect(groupChange()).toBe('Group updated.');
  });

  it('says nothing for an update it does not know', () => {
    expect(additionalContent({ updateMessage: { somethingNewer: {} } })).toBeNull();
  });
});

describe('phone-history items with no richer view', () => {
  it('names payments and gift badges', () => {
    expect(additionalContent({ paymentNotification: {} })?.body).toMatch(/^Sent a payment/u);
    expect(additionalContent({ giftBadge: {} })?.body).toMatch(/^Sent a gift badge/u);
  });

  it('lists a shared contact’s details under the name', () => {
    const body = additionalContent({
      contactMessage: {
        contact: {
          name: { givenName: 'Ada', familyName: 'L' },
          organization: 'Engines',
          number: [{ value: '+15550100' }],
          email: [{ value: 'ada@example.com' }],
          address: [{ street: '1 Loop', city: 'Town' }],
        },
      },
    })?.body;
    expect(body).toBe('Shared a contact: Ada L\nEngines\n+15550100\nada@example.com\n1 Loop, Town');
  });

  it('keeps a note for a sticker whose pack cannot be identified', () => {
    expect(additionalContent({ stickerMessage: { sticker: { emoji: '🐸' } } })?.body).toBe('🐸');
    expect(additionalContent({ stickerMessage: {} })?.body).toBe('Sent a sticker.');
  });

  it('shows a reaction to a story, and nothing for an empty reply', () => {
    expect(additionalContent({ directStoryReplyMessage: { emoji: '🔥' } })?.body).toBe(
      'Story reaction: 🔥',
    );
    expect(additionalContent({ directStoryReplyMessage: {} })).toBeNull();
  });
});

describe('text from the phone', () => {
  it('has bidi controls removed from a contact card and a poll that is not shown as one', () => {
    const card = { contactMessage: { contact: { name: { givenName: 'A\u202Eda' } } } };
    expect(additionalContent(card)?.body).toBe('Shared a contact: Ada');
    const poll = { poll: { question: 'Q', options: [{ option: 'o\u202Ene' }] } };
    expect(additionalContent(poll)?.body).toContain('• one');
  });

  it('says nothing for a story reply with an empty reaction', () => {
    expect(additionalContent({ directStoryReplyMessage: { emoji: '' } })).toBeNull();
  });
});
