// What the person does on a card of the tray or on one of 駕駛員's questions: it says how it went,
// and the card goes at once rather than when the next inbox comes.
import { type QueryClient, useQueryClient } from '@tanstack/react-query';
import { useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { applyThreads } from '@/ipc/crewEvents';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { queryKeys } from '@/ipc/queryKeys';
import type { CrewInbox, CrewThread } from '@/ipc/types';
import { announce } from '@/ui/LiveRegion';
import { showToast } from '@/ui/Toast';
import { useBoardRefusal } from '../../board/useBoardRefusal';
import { clearSaid } from '../../chat/outbox';
import { putGoal, putTask } from '../../crewMutations';
import { draftKeyOf } from '../../model/inbox';
import { useRefusal } from '../../useRefusal';
import { forgetReply, setSending } from './useReplies';

/** What a decision on a command is announced as. */
const SAID = {
  approved: 'crewRail.tray.said.approved',
  always: 'crewRail.tray.said.approvedAlways',
  denied: 'crewRail.tray.said.denied',
} as const;

function removeCard(client: QueryClient, project: string, card: string): void {
  client.setQueryData<CrewInbox>(queryKeys.crewInbox(project), (inbox) =>
    inbox ? { ...inbox, items: inbox.items.filter((item) => draftKeyOf(item) !== card) } : inbox,
  );
}

/** One card's actions, one at a time; `running` names the one under way. */
export function useAnswers(project: string, card: string) {
  const { t } = useTranslation();
  const client = useDaemon();
  const queryClient = useQueryClient();
  const refuse = useRefusal();
  const refuseOnBoard = useBoardRefusal();
  const [running, setRunning] = useState<string | null>(null);
  const busy = useRef(false);

  /**
   * `call` may say how it went instead of `said`; with neither, nothing is said. A refusal is
   * said by `refused`, the board's own for what is done on the board.
   */
  async function run(
    action: string,
    said: string,
    call: () => Promise<unknown>,
    refused: (error: unknown) => void = refuse,
  ): Promise<void> {
    if (busy.current) return;
    busy.current = true;
    setRunning(action);
    // The card may go as the daemon's events come, before the answer does.
    setSending(card, true);
    try {
      const told = await call();
      removeCard(queryClient, project, card);
      forgetReply(card);
      const words = typeof told === 'string' ? told : said;
      if (words !== '') announce(words);
    } catch (error) {
      if (toApiError(error).params?.reason === 'not_a_command') {
        showToast({ title: t('crewRail.tray.notCommand'), tone: 'warn' });
      } else refused(error);
      // Dealt with elsewhere in the meantime: read what still waits.
      void queryClient.invalidateQueries({ queryKey: queryKeys.crewInbox(project) });
    } finally {
      busy.current = false;
      setSending(card, false);
      setRunning(null);
    }
  }

  /** A thread as answered: in its own cache and on the board's pages. */
  function putThread(thread: CrewThread): void {
    queryClient.setQueryData(queryKeys.crewThread(thread.id), thread);
    applyThreads(queryClient, thread.goal, [thread]);
  }

  /** A goal archived from its card, back among the others: after the card is gone too. */
  async function unarchive(goal: string): Promise<void> {
    try {
      putGoal(queryClient, await client.call('crew.updateGoal', { goal, isArchived: false }));
      announce(t('crewRail.tray.said.unarchived'));
    } catch (error) {
      refuse(error);
    }
  }

  return {
    running,
    /** A member's question. */
    answer: (task: string, question: string, answer: string, action = answer) =>
      run(action, t('crewRail.tray.said.answered'), async () => {
        putTask(queryClient, await client.call('crew.answer', { task, question, answer }));
      }),
    /**
     * A member's command waiting for approval; `always` approves the same command whenever the
     * task asks it again, and goes only with a yes.
     */
    decide: (
      task: string,
      question: string,
      approve: boolean,
      { note, always = false }: { note?: string | undefined; always?: boolean } = {},
    ) => {
      const stands = approve && always;
      return run(
        approve ? 'approve' : 'deny',
        t(SAID[approve ? (stands ? 'always' : 'approved') : 'denied']),
        async () => {
          const params = {
            task,
            question,
            approve,
            ...(note ? { note } : {}),
            ...(stands ? { always: true } : {}),
          };
          putTask(queryClient, await client.call('crew.approve', params));
        },
      );
    },
    /** One of 駕駛員's questions, or a reply to what it told the person. */
    answerAsk: (goal: string, ask: string, answer: string, action = answer) =>
      run(action, t('crewRail.tray.said.answered'), async () => {
        putGoal(queryClient, await client.call('crew.answerAsk', { goal, ask, answer }));
      }),
    dismissAsk: (goal: string, ask: string) =>
      run('dismiss', t('crewRail.tray.said.dismissed'), async () => {
        putGoal(queryClient, await client.call('crew.dismissAsk', { goal, ask }));
      }),
    /** A goal a 駕駛員 opened, which the person went to: its notice is done with, said by the view. */
    openedGoal: (goal: string, ask: string) =>
      run('open', '', async () => {
        putGoal(queryClient, await client.call('crew.dismissAsk', { goal, ask }));
      }),
    /** A goal a 駕駛員 opened, given the person's name for it, which settles its notice too. */
    renameGoal: (goal: string, title: string) =>
      run('rename', t('crewRail.tray.said.renamed'), async () => {
        putGoal(queryClient, await client.call('crew.updateGoal', { goal, title }));
      }),
    /**
     * A goal a 駕駛員 opened, put away with its notice and what the person told it. The toast says
     * so, and its 復原 brings the goal back; the notice stays settled.
     */
    archiveGoal: (goal: string, title: string) =>
      run('archive', '', async () => {
        putGoal(queryClient, await client.call('crew.updateGoal', { goal, isArchived: true }));
        clearSaid(goal);
        showToast({
          title: t('crewRail.tray.said.archived'),
          description: title,
          action: { label: t('crewRail.tray.undo'), onAction: () => void unarchive(goal) },
        });
      }),
    /** 駕駛員's hand-in, which the project asks the person about: their merge hands it in. */
    handIn: (task: string) =>
      run('handIn', t('crewRail.tray.said.handedIn'), async () => {
        const [merge] = await client.call('crew.mergeTasks', { tasks: [task] });
        if (!merge) return;
        putTask(queryClient, merge.task);
        if (merge.result === 'handed_in') return;
        const words = t(merge.result === 'conflict' ? 'crew.merge.conflict' : 'crew.merge.refused');
        if (merge.result === 'refused' || merge.result === 'conflict') {
          showToast({ title: words, description: merge.task.title, tone: 'warn' });
          void queryClient.invalidateQueries({ queryKey: queryKeys.crewInbox(project) });
          return words;
        }
        return t('crew.merge.accepted', { title: merge.task.title });
      }),
    /** A thread of the board passed to the person: their reply goes to whoever asked. */
    replyThread: (goal: string, thread: string, text: string) =>
      run(
        'text',
        t('crew.board.said.posted'),
        async () => {
          const params = { goal, thread, kind: 'answer' as const, text };
          putThread(await client.call('crew.boardPost', params));
        },
        refuseOnBoard,
      ),
    /** 「我來決定」: the words are the goal's decision, pinned. */
    decideThread: (thread: string, text: string) =>
      run(
        'decide',
        t('crew.board.said.decided'),
        async () => {
          const params = { thread, to: 'decided' as const, text };
          putThread(await client.call('crew.boardSettle', params));
        },
        refuseOnBoard,
      ),
    /** 「交給駕駛員」. */
    passThread: (thread: string) =>
      run(
        'lead',
        t('crew.board.said.passedUp'),
        async () => {
          const params = { thread, to: 'lead' as const };
          putThread(await client.call('crew.boardSettle', params));
        },
        refuseOnBoard,
      ),
    /** The goal's work into the person's branch, which they agreed to be asked about. */
    land: (goal: string) =>
      run('land', t('crewRail.tray.said.landing'), async () => {
        const landed = await client.call('crew.landGoal', { goal });
        putGoal(queryClient, landed);
        if (landed.landing?.state === 'blocked') {
          const problem = landed.landing.problem ?? 'git';
          showToast({ title: t(`crew.goals.landing.${problem}`), tone: 'warn' });
        }
      }),
  };
}

export type Answers = ReturnType<typeof useAnswers>;
