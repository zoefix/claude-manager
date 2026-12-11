import { type QueryClient, useQueryClient } from '@tanstack/react-query';
import type { TFunction } from 'i18next';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import type { DaemonClient } from '@/ipc/client';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import type { CrewBatch, CrewBatchOutcome, CrewClosedHow, CrewMember, CrewTask } from '@/ipc/types';
import { nestQuotes, wrapperIn } from '@/lib/quotes';
import { showToast } from '@/ui/Toast';
import { putTask } from '../crewMutations';
import type { BatchAction } from '../model/batch';
import { knownReason, refusalReason } from '../useRefusal';

export type BatchRequest =
  | { action: 'send'; text: string }
  /** `isHandIn`: the project hands finished work to its own queue instead of merging here. */
  | { action: 'merge'; isHandIn?: boolean }
  | { action: 'goOn' }
  | { action: 'first' }
  | { action: 'move'; member: CrewMember }
  /** Never discards: that stays one task at a time. */
  | { action: 'close'; how: Extract<CrewClosedHow, 'accepted' | 'kept'> };

type Steered = Exclude<BatchRequest, { action: 'merge' }>;

/** The daemon's most tasks per call (`MAX_CREW_BATCH`). */
const PAGE = 200;

interface Failure {
  task: CrewTask;
  reason: string;
}

interface Outcome {
  done: string[];
  /** Of `done`, those handed in to the project's merge queue. */
  handedIn: number;
  failed: Failure[];
}

/** Why a call went for none of its tasks: the page's words for the refusal, else the error's. */
export function reasonOf(error: unknown, t: TFunction): string {
  const apiError = toApiError(error);
  const reason = refusalReason(apiError);
  return reason ? t(`crew.refused.${reason}`) : describeError(apiError, currentLanguage()).title;
}

/** Why one task of a batch did not go: the page's words for the refusal, else the daemon's. */
export function failureOf({ reason, error = '' }: CrewBatchOutcome, t: TFunction): string {
  const known = knownReason(reason);
  return known ? t(`crew.refused.${known}`) : error;
}

function paramsOf(request: Steered, tasks: string[]): CrewBatch {
  switch (request.action) {
    case 'send':
      return { tasks, action: 'send', text: request.text };
    case 'goOn':
      return { tasks, action: 'continue' };
    case 'first':
      return { tasks, action: 'first' };
    case 'move':
      return { tasks, action: 'move', member: request.member.id };
    case 'close':
      return { tasks, action: 'close', how: request.how };
  }
}

async function merge(
  client: DaemonClient,
  queryClient: QueryClient,
  tasks: readonly CrewTask[],
  t: TFunction,
): Promise<Outcome> {
  const outcome: Outcome = { done: [], handedIn: 0, failed: [] };
  try {
    const merges = await client.call('crew.mergeTasks', { tasks: tasks.map((task) => task.id) });
    for (const { task, result } of merges) {
      putTask(queryClient, task);
      if (result === 'merged' || result === 'nothing' || result === 'handed_in') {
        outcome.done.push(task.id);
        if (result === 'handed_in') outcome.handedIn += 1;
      } else {
        const reason = t(result === 'conflict' ? 'crew.merge.conflict' : 'crew.merge.refused');
        outcome.failed.push({ task, reason });
      }
    }
  } catch (error) {
    const reason = reasonOf(error, t);
    outcome.failed = tasks.map((task) => ({ task, reason }));
  }
  return outcome;
}

/** The daemon does the rest, each task on its own, and says why one did not go. */
async function steer(
  client: DaemonClient,
  queryClient: QueryClient,
  request: Steered,
  tasks: readonly CrewTask[],
  t: TFunction,
): Promise<Outcome> {
  const outcome: Outcome = { done: [], handedIn: 0, failed: [] };
  const known = new Map(tasks.map((task) => [task.id, task]));
  for (let at = 0; at < tasks.length; at += PAGE) {
    const page = tasks.slice(at, at + PAGE);
    try {
      const ids = page.map((task) => task.id);
      for (const result of await client.call('crew.batch', paramsOf(request, ids))) {
        if (result.task) putTask(queryClient, result.task);
        const task = known.get(result.id);
        if (result.error === undefined) outcome.done.push(result.id);
        else if (task) outcome.failed.push({ task, reason: failureOf(result, t) });
      }
    } catch (error) {
      const reason = reasonOf(error, t);
      outcome.failed.push(...page.map((task) => ({ task, reason })));
    }
  }
  return outcome;
}

function titleOf(request: BatchRequest, { done, handedIn }: Outcome, t: TFunction): string {
  if (done.length === 0) {
    const isHandIn = request.action === 'merge' && request.isHandIn;
    return t(`crewRail.batch.failed.${isHandIn ? 'handIn' : request.action}`);
  }
  if (handedIn > 0) {
    const merged = done.length - handedIn;
    return merged === 0
      ? t('crewRail.batch.done.handIn', { count: handedIn })
      : t('crewRail.batch.done.mergeAndHandIn', { merged, count: handedIn });
  }
  const member = request.action === 'move' ? request.member.name : '';
  return t(`crewRail.batch.done.${request.action}`, { count: done.length, member });
}

/** Says how it went in one toast. */
function report(request: BatchRequest, outcome: Outcome, t: TFunction): void {
  const title = titleOf(request, outcome, t);
  const [first] = outcome.failed;
  if (!first) {
    showToast({ title, tone: 'success' });
    return;
  }
  const wrapper = wrapperIn(t('crewRail.batch.problem', { count: 1, title: '', reason: '' }));
  showToast({
    title,
    description: t('crewRail.batch.problem', {
      count: outcome.failed.length,
      title: nestQuotes(first.task.title, wrapper),
      reason: first.reason,
    }),
    tone: 'warn',
  });
}

/**
 * Does one thing to several tasks and says how it went. `onDone` takes the tasks it went
 * through for, which a selection then lets go of.
 */
export function useBatch(onDone?: (done: readonly string[]) => void) {
  const { t } = useTranslation();
  const client = useDaemon();
  const queryClient = useQueryClient();
  const [running, setRunning] = useState<BatchAction | null>(null);
  const run = async (request: BatchRequest, tasks: readonly CrewTask[]) => {
    if (tasks.length === 0) return;
    setRunning(request.action);
    const outcome =
      request.action === 'merge'
        ? await merge(client, queryClient, tasks, t)
        : await steer(client, queryClient, request, tasks, t);
    setRunning(null);
    report(request, outcome, t);
    onDone?.(outcome.done);
  };
  return {
    running,
    run: (request: BatchRequest, tasks: readonly CrewTask[]) => void run(request, tasks),
  };
}
