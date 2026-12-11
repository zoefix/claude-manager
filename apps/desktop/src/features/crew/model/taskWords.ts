// The one line a task's row and header say (docs/crew.md〈介面〉): what it does, waits for, asks or
// stopped on, in plain words, and whose move it is in its tone. Other tasks are named by their
// titles, never by their ids.
import type { TFunction } from 'i18next';
import type {
  CrewClosedHow,
  CrewMember,
  CrewStop,
  CrewTask,
  CrewWait,
  CrewWorker,
} from '@/ipc/types';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import { answerWait } from '../board/boardModel';
import { answerWords } from '../board/boardWords';
import { isForPerson } from './approval';
import { handInWords, takeInProblem } from './handIn';
import { conditionWords, holderWords, queueParts } from './waitDetails';
import { heldWords, problemWords, restWords, type StateWords, shortWords } from './words';

/** What the line takes from the rest of the project. */
export interface WordContext {
  titleOf: (task: string) => string | undefined;
  /** Who does a task of the project, by its card's name. */
  memberNameOf?: (task: string) => string | undefined;
  memberOf: (member: string | undefined) => CrewMember | undefined;
  /** The task's worker, by its card's engine. */
  workerOf: (task: Pick<CrewTask, 'worker' | 'member'>) => CrewWorker | null | undefined;
  clock: (at: string) => string;
  isPaused: boolean;
}

/** Between the parts of a line put together from several. */
const PART = ' · ';

/** One line of plain text: a question or a report may run over several. */
export function oneLine(text: string | undefined): string {
  return (text ?? '').replace(/\s+/g, ' ').trim();
}

function working(task: CrewTask, context: WordContext, t: TFunction): string {
  if (context.isPaused) return t('crew.line.working.pausing');
  const activity = task.activity;
  const text = oneLine(activity?.text);
  switch (activity?.kind) {
    case 'starting':
      return t('crew.line.working.starting');
    case 'thinking':
      return text || t('crew.line.working.thinking');
    case 'command':
      return text ? t('crew.line.working.command', { text }) : t('crew.line.working.commandBare');
    case 'tool':
      return text ? t('crew.line.working.tool', { text }) : t('crew.line.working.toolBare');
    case 'retrying':
      return t('crew.line.working.retrying');
    case undefined:
      return t('crew.line.working.plain');
  }
}

const firstTitle = (ids: readonly string[], context: WordContext) =>
  ids.map(context.titleOf).find((title) => title !== undefined);

function dependency(wait: CrewWait, isLeads: boolean, context: WordContext, t: TFunction): string {
  const ids = wait.tasks ?? [];
  const first = firstTitle(ids, context);
  if (first === undefined) return t('crew.line.wait.dependencyUnknown', { count: ids.length });
  if (isLeads) return t('crew.line.wait.dependencyStuck', { title: first });
  return ids.length > 1
    ? t('crew.line.wait.dependencyMany', { title: first, count: ids.length })
    : t('crew.line.wait.dependency', { title: first });
}

/** Why something waits, said the same for one task and for several that share a row. */
export function waitWords(
  task: Pick<CrewTask, 'wait' | 'member' | 'memberName' | 'worker' | 'workerName' | 'next'>,
  context: WordContext,
  t: TFunction,
): string {
  const wait = task.wait;
  switch (wait?.reason) {
    case 'dependency':
      return dependency(wait, task.next === 'lead', context, t);
    case 'seat':
      return context.memberOf(task.member)?.isHeld
        ? heldWords(t, task.memberName)
        : tightenPunctuation(t('crew.line.wait.seat', { member: spacedName(task.memberName) }));
    case 'resting': {
      const worker = context.workerOf(task);
      if (worker?.state === 'unavailable') {
        return problemWords(t, worker.problem, task.workerName);
      }
      return restWords(t, wait.until ?? worker?.until, context.clock, task.workerName);
    }
    case 'memory':
      return shortWords(t, wait.short, task.workerName);
    case 'capacity':
      return wait.capacity
        ? t('crew.line.wait.capacity', { name: wait.capacity })
        : t('crew.line.wait.capacityBare');
    case 'folder':
      return tightenPunctuation(t('crew.line.wait.folder', { name: spacedName(task.workerName) }));
    case 'paused':
      return t('crew.line.wait.paused');
    case 'quota': {
      const name = spacedName(task.workerName);
      return tightenPunctuation(
        wait.until === undefined
          ? t('crewRail.wait.quota', { name })
          : t('crewRail.wait.quotaUntil', { name, time: context.clock(wait.until) }),
      );
    }
    case 'chats':
      return t('crewRail.wait.chats');
    case 'condition': {
      const answer = answerWait(wait);
      return answer
        ? answerWords(answer, context.memberNameOf, t)
        : conditionWords(wait.condition, context.clock, t);
    }
    case 'hand_in': {
      const first = firstTitle(wait.tasks ?? [], context);
      return first === undefined
        ? t('crewRail.wait.handInUnknown')
        : t('crewRail.wait.handIn', { title: first });
    }
    case undefined:
      return t('crew.line.wait.plain');
  }
}

/** What was known of the stop says more than its kind. */
export function stopWords(stop: CrewStop | undefined, t: TFunction): string {
  if (!stop) return t('crew.line.stopped.plain');
  return stop.cause
    ? t(`crewRail.stop.cause.${stop.cause}`)
    : t(`crew.line.stopped.${stop.reason}`);
}

export function closedWords(how: CrewClosedHow | undefined, t: TFunction): string {
  return how ? t(`crew.line.closed.${how}`) : t('crew.line.closed.plain');
}

export interface RowWords extends StateWords {
  /** What a tooltip says: a working task's step word for word, or the rest of what is known. */
  detail?: string;
}

const tooltip = (line: StateWords, more: string | undefined): RowWords =>
  more ? { ...line, detail: `${line.text}\n${more}` } : line;

function workingRow(
  task: CrewTask,
  line: StateWords,
  context: WordContext,
  t: TFunction,
): RowWords {
  const kind = task.activity?.kind;
  if (context.isPaused || kind === 'starting' || kind === 'retrying') return line;
  const text = oneLine(task.summary) || t('crew.line.working.plain');
  return {
    text,
    tone: line.tone,
    ...(task.activity && line.text !== text ? { detail: line.text } : {}),
  };
}

/** A waiting row leads with its place in the queue and when it may start. */
function waitingRow(
  wait: CrewWait,
  line: StateWords,
  context: WordContext,
  t: TFunction,
): RowWords {
  const text = [...queueParts(wait, context.clock, t), line.text].join(PART);
  return tooltip({ text, tone: line.tone }, holderWords(wait, context.titleOf, t));
}

/**
 * A row's line, in plain words only: a working task says its latest note, or just that it is at
 * work; the command or file it is on, and what the program said as it stopped, go to `detail`. In
 * the tray, where everything waits for the person, a stop does not say so again.
 */
export function rowLine(
  task: CrewTask,
  context: WordContext,
  t: TFunction,
  isInTray = false,
): RowWords {
  const line = taskLine(task, context, t);
  switch (task.state) {
    case 'working':
      return workingRow(task, line, context, t);
    case 'waiting':
      return task.wait ? waitingRow(task.wait, line, context, t) : line;
    case 'stopped': {
      const shown = isInTray ? { text: stopWords(task.stop, t), tone: line.tone } : line;
      return tooltip(shown, oneLine(task.stop?.detail) || undefined);
    }
    case 'asking':
      return tooltip(line, task.question?.command);
    case 'done':
      return tooltip(line, oneLine(takeInProblem(task)) || undefined);
    default:
      return line;
  }
}

function asking(task: CrewTask, t: TFunction, isBrief: boolean): StateWords {
  const isYours = task.next === 'you';
  const question = task.question;
  // A command 駕駛員 passed on is the person's now, though it was asked of 駕駛員.
  const to = (question ? isForPerson(question) : isYours) ? 'you' : 'lead';
  const tone = isYours ? 'you' : 'quiet';
  // Claude Manager's own questions are worded here, not as its programs say them.
  if (!isBrief && question?.kind) {
    return { text: t(`crewRail.question.${to}.${question.kind}`), tone };
  }
  const text = isBrief ? '' : oneLine(question?.text);
  return {
    text: text
      ? t(`crew.line.asking.${to}`, { text })
      : t(to === 'you' ? 'crew.state.asking' : 'crew.line.asking.leadBare'),
    tone,
  };
}

function done(task: CrewTask, t: TFunction, isBrief: boolean): StateWords {
  const isYours = task.next === 'you';
  const handed = handInWords(task, t, isBrief);
  if (handed) return isYours ? { text: handed.text, tone: 'you' } : handed;
  const summary = isBrief ? '' : oneLine(task.summary);
  // The member's own word on where it stands says more than the outcome (not every
  // shortfall is a failure).
  const isFailed = task.standing ? task.standing === 'failed' : task.outcome === 'failed';
  if (isFailed) {
    return {
      text: summary
        ? t('crew.line.done.failed', { text: summary })
        : t('crew.line.done.failedBare'),
      tone: isYours ? 'you' : 'danger',
    };
  }
  return {
    text: summary || t(isYours ? 'crew.line.done.forYou' : 'crew.line.done.plain'),
    tone: isYours ? 'you' : 'ok',
  };
}

/** Its line; `isBrief` where the question or the report stands in full beside it. */
export function taskLine(
  task: CrewTask,
  context: WordContext,
  t: TFunction,
  isBrief = false,
): StateWords {
  const isYours = task.next === 'you';
  switch (task.state) {
    case 'working':
      return { text: working(task, context, t), tone: isYours ? 'you' : 'live' };
    case 'waiting':
      return { text: waitWords(task, context, t), tone: isYours ? 'you' : 'quiet' };
    case 'asking':
      return asking(task, t, isBrief);
    case 'stopped': {
      const text = stopWords(task.stop, t);
      if (isYours) return { text: t('crew.line.forYou', { text }), tone: 'you' };
      const reason = task.stop?.reason;
      const isPlain = reason === 'by_you' || reason === 'by_lead' || reason === 'update';
      return { text, tone: isPlain ? 'quiet' : 'danger' };
    }
    case 'done':
      return done(task, t, isBrief);
    case 'closed':
      return {
        text: closedWords(task.closed?.how, t),
        tone: 'quiet',
      };
  }
}
