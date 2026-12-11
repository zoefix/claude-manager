// Several commands decided the same way at once (`crew.approveMany`): each goes or not on its own,
// and one toast says how it went, with why the first that did not go did not.
import { type QueryClient, useQueryClient } from '@tanstack/react-query';
import type { TFunction } from 'i18next';
import { useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useDaemon } from '@/ipc/DaemonProvider';
import { queryKeys } from '@/ipc/queryKeys';
import type { CrewInbox, CrewInboxItem, CrewTask } from '@/ipc/types';
import { nestQuotes, wrapperIn } from '@/lib/quotes';
import { showToast } from '@/ui/Toast';
import { putTask } from '../crewMutations';
import { draftKeyOf } from '../model/inbox';
import { forgetReply } from './inbox/useReplies';
import { failureOf, reasonOf } from './useBatch';

/** The daemon's most commands per call (`MAX_CREW_APPROVALS`). */
const PAGE = 50;

export type Verdict = 'approve' | 'deny';

interface Failure {
  task: CrewTask;
  reason: string;
}

/** Their cards leave the tray at once, with what was typed on them. */
function removeCards(client: QueryClient, project: string, done: ReadonlySet<string>): void {
  const key = queryKeys.crewInbox(project);
  const inbox = client.getQueryData<CrewInbox>(key);
  if (!inbox) return;
  const gone = (item: CrewInboxItem) =>
    item.kind === 'approval' && item.task !== undefined && done.has(item.task);
  for (const item of inbox.items.filter(gone)) forgetReply(draftKeyOf(item));
  client.setQueryData<CrewInbox>(key, {
    ...inbox,
    items: inbox.items.filter((item) => !gone(item)),
  });
}

function report(verdict: Verdict, done: number, failed: readonly Failure[], t: TFunction): void {
  const title =
    done === 0
      ? t(`crewRail.approvals.failed.${verdict}`)
      : t(`crewRail.approvals.done.${verdict}`, { count: done });
  const [first] = failed;
  if (!first) {
    showToast({ title, tone: verdict === 'approve' ? 'success' : 'neutral' });
    return;
  }
  const wrapper = wrapperIn(t('crewRail.batch.problem', { count: 1, title: '', reason: '' }));
  showToast({
    title,
    description: t('crewRail.batch.problem', {
      count: failed.length,
      title: nestQuotes(first.task.title, wrapper),
      reason: first.reason,
    }),
    tone: 'warn',
  });
}

/**
 * Approves or turns down the open command of each task, as the person decided it for all of them.
 * `onDone` takes the tasks it went through for, which a selection then lets go of.
 */
export function useApproveMany(project: string, onDone?: (done: readonly string[]) => void) {
  const { t } = useTranslation();
  const client = useDaemon();
  const queryClient = useQueryClient();
  const [running, setRunning] = useState<Verdict | null>(null);
  const busy = useRef(false);

  const run = async (verdict: Verdict, tasks: readonly CrewTask[]) => {
    const asked = tasks.flatMap((task) =>
      task.question ? [{ task, question: task.question.id }] : [],
    );
    if (asked.length === 0 || busy.current) return;
    busy.current = true;
    setRunning(verdict);
    const done = new Set<string>();
    const failed: Failure[] = [];
    for (let at = 0; at < asked.length; at += PAGE) {
      const page = asked.slice(at, at + PAGE);
      try {
        const outcomes = await client.call('crew.approveMany', {
          items: page.map(({ task, question }) => ({ task: task.id, question })),
          approve: verdict === 'approve',
        });
        for (const outcome of outcomes) {
          if (outcome.task) putTask(queryClient, outcome.task);
          const task = page.find((one) => one.task.id === outcome.id)?.task;
          if (outcome.error === undefined) done.add(outcome.id);
          else if (task) failed.push({ task, reason: failureOf(outcome, t) });
        }
      } catch (error) {
        const reason = reasonOf(error, t);
        failed.push(...page.map(({ task }) => ({ task, reason })));
      }
    }
    removeCards(queryClient, project, done);
    if (failed.length > 0) {
      // Decided elsewhere meanwhile: read what still waits.
      void queryClient.invalidateQueries({ queryKey: queryKeys.crewInbox(project) });
    }
    busy.current = false;
    setRunning(null);
    report(verdict, done.size, failed, t);
    onDone?.([...done]);
  };

  return {
    running,
    run: (verdict: Verdict, tasks: readonly CrewTask[]) => void run(verdict, tasks),
  };
}
