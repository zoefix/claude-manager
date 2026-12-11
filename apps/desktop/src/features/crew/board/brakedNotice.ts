// The board's hourly budget ran out in a goal (docs/crew-board.md〈防吵與預算〉): it reaches 駕駛員
// only until `brakedUntil`, and the person is told once. Which brake was told is kept per goal in
// this window's storage, so a reload within the hour says nothing again.
import type { TFunction } from 'i18next';
import type { CrewBoardBudget } from '@/ipc/types';
import { nestQuotes, wrapperIn } from '@/lib/quotes';
import type { ToastMessage } from '@/ui/Toast';
import { clockText } from '../model/when';

const KEY = 'cm:crew-braked';
const MAX_GOALS = 50;

function read(): Record<string, string> {
  try {
    const parsed: unknown = JSON.parse(localStorage.getItem(KEY) ?? '{}');
    if (typeof parsed !== 'object' || parsed === null) return {};
    return Object.fromEntries(
      Object.entries(parsed).filter(
        (entry): entry is [string, string] => typeof entry[1] === 'string',
      ),
    );
  } catch {
    return {};
  }
}

/**
 * Whether the goal's brake until `until` is news, and if so, keeps that it was told. A brake that
 * is over is forgotten, so the list stays small.
 */
export function isNewBrake(goal: string, until: string, now: number): boolean {
  const told = read();
  if (told[goal] === until) return false;
  const kept = Object.entries({ ...told, [goal]: until }).filter(
    ([, at]) => !(Date.parse(at) < now),
  );
  try {
    localStorage.setItem(KEY, JSON.stringify(Object.fromEntries(kept.slice(-MAX_GOALS))));
  } catch {
    // A full or blocked storage only means it may be said once more.
  }
  return true;
}

/**
 * Once for each brake: 「「登入改版」的討論板先改成只給駕駛員」, how many turns the hour took and when
 * it reaches every member again, and the way to the goal's board. Null when it is not news.
 */
export function brakedToast(
  { goal, title, budget }: { goal: string; title: string | undefined; budget: CrewBoardBudget },
  t: TFunction,
  now: number,
  locale: string,
  onView: () => void,
): ToastMessage | null {
  const until = budget.brakedUntil;
  if (!until || Date.parse(until) <= now || !isNewBrake(goal, until, now)) return null;
  const wrapper = wrapperIn(t('crewRail.quoted', { title: '' }));
  const named = title?.trim();
  return {
    title: named
      ? t('crew.board.braked.title', { goal: nestQuotes(named, wrapper) })
      : t('crew.board.braked.titleBare'),
    description: t('crew.board.braked.body', {
      limit: budget.limit,
      time: clockText(until, now, locale),
    }),
    tone: 'warn',
    action: { label: t('crew.board.braked.view'), onAction: onView },
  };
}
