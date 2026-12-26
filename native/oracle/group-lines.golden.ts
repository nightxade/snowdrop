/** Records what `describeGroupChange` answers, for the Rust port of it. */
import { writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { expect, it } from 'vitest';
import type { Conversation } from '@/core/domain';
import { describeGroupChange } from '@/core/backend/groupLines';

const OUT = resolve(import.meta.dirname, '../crates/domain/tests/golden/group_lines.json');

/** A small generator with a fixed seed, so that a re-recording is the same. */
function generator(seed: number): (n: number) => number {
  let state = seed;
  return (n) => {
    state = (state * 48271) % 2147483647;
    return state % n;
  };
}

it('records the group change lines', () => {
  const roll = generator(7);
  const pick = <T>(items: readonly T[]): T => items[roll(items.length)] as T;
  const people = ['a', 'b', 'c', 'd'];
  const some = () => people.filter(() => roll(3) === 0);
  const maybe = () => (roll(4) === 0 ? undefined : some());
  const rule = () => pick(['every-member', 'only-admins'] as const);
  const group = () => ({
    id: 'group:g',
    kind: 'group' as const,
    title: pick(['Hikers', 'Climbers', 'A\u202eB']),
    description: pick([undefined, '', 'Sundays', 'Mondays']),
    avatarUrl: pick([undefined, '', 'data:1', 'data:2']),
    memberIds: some(),
    adminIds: some(),
    pendingMemberIds: maybe(),
    requestingMemberIds: maybe(),
    expireTimerSec: pick([0, 0, 30, 3600, 604800]),
    lastActivityAt: 0,
    permissions:
      roll(4) === 0 ? undefined : { addMember: rule(), editDetails: rule(), sendMessages: rule() },
    inviteLink: pick([undefined, 'https://signal.group/#1', 'https://signal.group/#2']),
  });
  function someOf(from: Record<string, unknown>): Record<string, unknown> {
    const key = pick([
      'title',
      'description',
      'avatarUrl',
      'memberIds',
      'adminIds',
      'pendingMemberIds',
      'requestingMemberIds',
      'expireTimerSec',
      'permissions',
      'inviteLink',
    ]);
    return { [key]: from[key] };
  }

  const cases = Array.from({ length: 1200 }, () => {
    const before = group();
    // Mostly small differences, so that single lines are seen alone too.
    const changed = group();
    const after = roll(3) === 0 ? changed : { ...before, ...someOf(changed), ...someOf(changed) };
    const actor = pick([null, 'Alice', 'You']);
    const mine = roll(3) === 0;
    const lines = describeGroupChange(
      before as unknown as Conversation,
      after as unknown as Conversation,
      actor,
      (id) => id.toUpperCase(),
      mine,
    );
    return { input: { before, after, actor, mine }, output: lines };
  });

  expect(cases.length).toBe(1200);
  writeFileSync(OUT, `[\n${cases.map((c) => JSON.stringify(c)).join(',\n')}\n]\n`);
});
