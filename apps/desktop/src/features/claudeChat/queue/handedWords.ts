import type { TFunction } from 'i18next';
import type { QueuedStage } from '@/gen/proto';
import type { QueuedPrompt } from '../chatModel';
import { isHandedOver } from './tellNow';

/** What each step on the way is called; one this version has no words for is on its way too. */
const STAGES: Partial<Record<QueuedStage, 'interrupting' | 'compacting'>> = {
  interrupting: 'interrupting',
  compacting: 'compacting',
};

/** Where a message the agent has is: read at its next step, unless something comes before that. */
export function handedWords({ stage }: QueuedPrompt, t: TFunction): string {
  return t(`codex.chat.queue.stage.${(stage && STAGES[stage]) ?? 'handed'}`);
}

/**
 * What comes before what waits goes in: the turn's end, the answer to a card here, a choice in the
 * terminal, or the program's start.
 */
export type GoesAfter = 'turn' | 'answer' | 'choice' | 'start';

const TITLES = {
  turn: 'chat.queue.title',
  answer: 'chat.queue.titleAsking',
  choice: 'chat.queue.titleChoosing',
  start: 'chat.queue.titleStarting',
} as const satisfies Record<GoesAfter, string>;

/** The list's own line: when what waits goes, or where all of it is by now. */
export function queueTitle(
  waiting: readonly QueuedPrompt[],
  after: GoesAfter,
  program: string,
  t: TFunction,
): string {
  const left = waiting.filter((entry) => !isHandedOver(entry));
  const [first] = waiting;
  if (left.length === 0 && first) {
    return t('codex.chat.queue.handedTitle', {
      count: waiting.length,
      stage: handedWords(first, t),
    });
  }
  return t(TITLES[after], { count: left.length, program });
}
