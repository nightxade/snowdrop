import { test } from 'vitest';
import type { LocalConversationState } from '@/core/domain';
import { contact, conversation, maybe, message } from './fixtures';
import { golden, Random } from './golden';

/** Each answer is the input: what is written must be read and written back unchanged. */
test('types', () => {
  const random = new Random(10);
  const same = <T>(value: T): T => value;
  golden(
    'domain',
    'contact',
    Array.from({ length: 400 }, () => contact(random)),
    same,
  );
  golden(
    'domain',
    'conversation',
    Array.from({ length: 300 }, () => conversation(random)),
    same,
  );
  golden(
    'domain',
    'message',
    Array.from({ length: 300 }, () => message(random)),
    same,
  );
  const local = (): LocalConversationState => {
    const s: LocalConversationState = {
      pinned: random.chance(0.5),
      muted: random.pick([true, false, { until: 0 }, { until: 1_790_000_000_000 }]),
      archived: random.chance(0.5),
    };
    maybe(random, s, 'markedUnread', () => true);
    maybe(random, s, 'draft', () => random.pick(['', 'typed']));
    maybe(random, s, 'draftMentions', () => [{ id: 'ana', label: 'Ana' }]);
    return s;
  };
  golden('domain', 'local_state', Array.from({ length: 200 }, local), same);
  golden(
    'domain',
    'conversation_view',
    Array.from({ length: 200 }, () => ({ ...conversation(random), ...local() })),
    same,
  );
  golden('domain', 'connection_status', ['connecting', 'online', 'offline', 'error'], same);
  golden('domain', 'group_link_mode', ['off', 'on', 'approval'], same);
});
