// Where a turn begins, for going back to the end of the one before it and for forking from there.
import type { ChatItem } from '../chatModel';

/** What the person began a turn with: a message, or their yes to a plan, which is no message. */
export type TurnOpening = 'message' | 'plan';

export interface TurnStart {
  /** The row it begins with. */
  id: string;
  opening: TurnOpening;
  /** Its place in the record; missing while it has none. */
  ref: string | undefined;
  /** What the person said: nothing with a yes to a plan. */
  text: string;
}

/** The turn that begins with this row, if one does. */
export function turnStartAt(item: ChatItem | undefined): TurnStart | null {
  if (item?.kind === 'user') {
    return { id: item.id, opening: 'message', ref: item.ref, text: item.text };
  }
  if (item?.kind !== 'notice' || item.code !== 'codex_plan_go_ahead') return null;
  const ref = item.params?.ref;
  // One without was put into a turn that ran already: it began none.
  return ref ? { id: item.id, opening: 'plan', ref, text: '' } : null;
}

/** Where the turn after this row begins; null when nothing was begun since. */
export function nextTurnAfter(items: readonly ChatItem[], itemId: string): TurnStart | null {
  const from = items.findLastIndex((item) => item.id === itemId);
  if (from < 0) return null;
  for (let index = from + 1; index < items.length; index += 1) {
    const start = turnStartAt(items[index]);
    if (start) return start;
  }
  return null;
}
