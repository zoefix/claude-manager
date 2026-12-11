// The board in words (docs/crew-board.md〈介面〉): who wrote, to whom, of what kind, how a thread
// stands and what the system's notes tell of. Names go in as written, tasks by their titles.
import type { TFunction } from 'i18next';
import type { CrewBoardBudget, CrewPassUp, CrewPost, CrewPoster } from '@/ipc/types';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import { type AnswerCondition, recipientsOf, type ShownState } from './boardModel';

/** Recipients past this many are counted. */
const NAMED = 2;

/** Who a poster is: its card's name, 駕駛員, 你, or the system. */
export function posterName(poster: CrewPoster, t: TFunction): string {
  switch (poster.kind) {
    case 'task':
      return poster.name?.trim() || t('crew.board.who.member');
    case 'lead':
      return t('crew.lead.name');
    case 'you':
      return t('crew.board.who.you');
    case 'system':
      return t('crew.board.who.system');
  }
}

/** Whom a post went to, the first few by name: 「前端、測試」, 「前端 等 3 位」, 「全體」. */
export function recipientWords(post: CrewPost, t: TFunction): string {
  if (post.isToAll) return t('crew.board.who.all');
  // Two tasks of one card are one name.
  const names = [...new Set(recipientsOf(post).map((who) => posterName(who, t)))];
  if (names.length <= NAMED) return names.join(t('crew.board.who.join'));
  return tightenPunctuation(
    t('crew.board.who.many', {
      names: names.slice(0, NAMED).join(t('crew.board.who.join')),
      count: names.length,
    }),
  );
}

/** 「後端 → 前端」 for a screen reader: 「後端 給 前端」. */
export function fromToWords(post: CrewPost, t: TFunction): string {
  const from = posterName(post.by, t);
  const to = recipientWords(post, t);
  if (!to) return from;
  // Claude Manager's own notes are said by whom they reach.
  if (post.by.kind === 'system') return tightenPunctuation(t('crew.board.who.toOnly', { to }));
  return tightenPunctuation(t('crew.board.who.fromTo', { from: spacedName(from), to }));
}

/** 「等「後端」回覆」: the answer a task waits for, from a member (by card) or from 駕駛員. */
export function answerWords(
  answer: AnswerCondition,
  nameOf: ((task: string) => string | undefined) | undefined,
  t: TFunction,
): string {
  const name = answer.from ? nameOf?.(answer.from) : t('crew.lead.name');
  if (!name) return t('crew.board.waitAnswerBare');
  return tightenPunctuation(t('crew.board.waitAnswer', { name: spacedName(name) }));
}

export function stateWords(state: ShownState, t: TFunction): string {
  return t(`crew.board.state.${state}`);
}

export function passUpWords(reason: CrewPassUp, t: TFunction): string {
  return t(`crew.board.passedUp.${reason}`);
}

/** The budget's line, and the mode beside it when the board does not reach the members. */
export function budgetWords(
  budget: CrewBoardBudget,
  clock: (at: string) => string,
  t: TFunction,
): { line: string; mode: string | null } {
  const line = t('crew.board.budget.line', { count: budget.turns });
  if (budget.mode === 'off') return { line, mode: t('crew.board.mode.offShort') };
  if (budget.brakedUntil) {
    return { line, mode: t('crew.board.budget.braked', { time: clock(budget.brakedUntil) }) };
  }
  if (budget.mode === 'lead_only') return { line, mode: t('crew.board.mode.lead_only') };
  return { line, mode: null };
}
