// A usage limit that is used up. The daemon tells of it twice: in the notice of the turn it ended,
// and in the desktop's frame while messages wait for it, which then go only when the person says so.
import type { ChatState } from '../chatModel';
import { limitsAreWindows, type SaidProvider } from '../provider';
import { millis, str } from '../viewer/decode';
import { isRecord } from '../wireValues';

export interface UsageLimit {
  /** Claude Code's name for the window, such as `five_hour`; null when nothing said which. */
  window: string | null;
  /** When there is room again, or was (epoch milliseconds); null when nothing said. */
  resetsAt: number | null;
}

/** The windows with a name of their own here; the rest read as just the limit. */
export type LimitSpan = 'fiveHour' | 'weekly' | 'weeklyOpus' | 'weeklySonnet' | 'other';

export function limitSpan(window: string | null): LimitSpan {
  switch (window) {
    case 'five_hour':
      return 'fiveHour';
    case 'seven_day':
      return 'weekly';
    case 'seven_day_opus':
      return 'weeklyOpus';
    case 'seven_day_sonnet':
      return 'weeklySonnet';
    default:
      return 'other';
  }
}

/** Whether it is a window of time that ran out: it starts afresh by itself, whenever that is. */
export function isWindow(limit: UsageLimit, said: SaidProvider): boolean {
  return limitsAreWindows(said) || limit.window !== null || limit.resetsAt !== null;
}

/** The limit as the daemon wrote it, in the frame or in a notice's parameters. */
export function readLimit(value: unknown): UsageLimit | null {
  if (!isRecord(value)) return null;
  return { window: str(value.window) || null, resetsAt: millis(value.resetsAt) };
}

/**
 * The limit that what waits is kept for; null when it waits for anything else. The conversation
 * tells of the turn a moment before the frame comes, so its last notice counts until then.
 */
export function limitKeeping(chat: ChatState | undefined): UsageLimit | null {
  if (!chat?.waiting.some((entry) => entry.state === 'failed')) return null;
  if (chat.usageLimit) return chat.usageLimit;
  const last = chat.items.findLast((item) => item.kind !== 'turn_summary');
  return last?.kind === 'notice' ? (last.limit ?? null) : null;
}
