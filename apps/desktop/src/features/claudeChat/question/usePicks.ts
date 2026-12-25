// What is picked and written on a question's card so far. It is a part of the card's draft, which
// outlives a look at another tab; what is given for a secret is the card's alone, and goes with it.
import { useState } from 'react';
import { readCardDraft, useCardDraft } from '../cardDraft/cardDraftStore';
import type { Picked, Question } from '../QuestionCard';

type Change = (picked: Picked) => Picked;

export const NOTHING: Picked = { labels: [], isOther: false, other: '' };

/** Each question's, in their order, and what changes that of one. */
export function usePicks(
  tabId: string,
  cardId: string,
  questions: readonly Question[],
): [picks: readonly Picked[], update: (index: number, change: Change) => void] {
  const [kept = [], keep] = useCardDraft(tabId, cardId, 'picks');
  const [secrets, setSecrets] = useState<Readonly<Record<number, Picked>>>({});

  const update = (index: number, change: Change) => {
    if (questions[index]?.isSecret) {
      setSecrets((current) => ({ ...current, [index]: change(current[index] ?? NOTHING) }));
      return;
    }
    const current = readCardDraft(tabId, cardId).picks ?? [];
    keep(
      questions.map((_, at) => {
        const picked = current[at] ?? NOTHING;
        return at === index ? change(picked) : picked;
      }),
    );
  };
  const picks = questions.map(({ isSecret }, at) => (isSecret ? secrets[at] : kept[at]) ?? NOTHING);
  return [picks, update];
}
