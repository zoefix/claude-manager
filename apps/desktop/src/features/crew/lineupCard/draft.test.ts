import { describe, expect, it } from 'vitest';
import type { CrewLineup, CrewMember } from '@/ipc/types';
import {
  changesOf,
  draftOf,
  existingOf,
  membersOf,
  withCard,
  without,
  withSeats,
  withWorker,
} from './draft';

const lineup: Pick<CrewLineup, 'cards'> = {
  cards: [
    { member: { name: '前端', worker: { account: 'p' }, seats: 2, model: 'opus' }, reason: '畫面' },
    { member: { name: 'QA', worker: { agent: 'a1' } }, reason: '測試', exists: true },
  ],
};
const qa = {
  id: 'm1',
  name: 'qa',
  avatar: { kind: 'text', text: 'Q', color: 'green' },
  worker: { agent: 'a2' },
  workerName: 'Gemini',
  seats: 3,
} satisfies CrewMember;

describe('a lineup’s draft', () => {
  it('sends nothing while it is as proposed', () => {
    expect(membersOf(draftOf(lineup))).toBeUndefined();
  });

  it('sends every card as edited, whole', () => {
    const draft = draftOf(lineup);
    const [first, second] = draft.cards.map((card) => card.key);
    let edited = withSeats(draft, first ?? '', 4);
    edited = withWorker(edited, first ?? '', { agent: 'a9' }, false);
    edited = without(edited, second ?? '');
    edited = withCard(edited, { name: '文件', worker: { account: 'p' } });
    expect(membersOf(edited)).toEqual([
      { name: '前端', worker: { agent: 'a9' }, seats: 4 },
      { name: '文件', worker: { account: 'p' } },
    ]);
  });

  it('keeps the model when the same kind does it', () => {
    const draft = draftOf(lineup);
    const moved = withWorker(draft, draft.cards[0]?.key ?? '', { account: 'w' }, true);
    expect(moved.cards[0]?.member).toMatchObject({ worker: { account: 'w' }, model: 'opus' });
  });

  it('keeps no choice of sign-in for one that has none', () => {
    const [card] = lineup.cards;
    if (!card) throw new Error('no card');
    const draft = draftOf({ cards: [{ ...card, member: { ...card.member, engine: 'desktop' } }] });
    const key = draft.cards[0]?.key ?? '';
    const toCodex = withWorker(draft, key, { codex: 'p' }, false);
    expect(toCodex.cards[0]?.member).toEqual({ name: '前端', worker: { codex: 'p' }, seats: 2 });
    const toClaude = withWorker(draft, key, { account: 'w' }, true);
    expect(toClaude.cards[0]?.member).toMatchObject({ engine: 'desktop', model: 'opus' });
  });

  it('finds the card a proposed one would change, and what changes', () => {
    const [first, second] = draftOf(lineup).cards;
    if (!first || !second) throw new Error('no cards');
    expect(existingOf(first, [qa])).toBeUndefined();
    expect(existingOf(second, [qa])).toBe(qa);
    expect(changesOf(second, qa)).toEqual({ worker: true, seats: false });
  });
});
