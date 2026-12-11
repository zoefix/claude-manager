// Steering many tasks, hand-ins, forks, asks, approvals, reviews, waits, jobs and worktrees
// (docs/crew.md); each answer goes into the cache at once, before its event.
import { useQueryClient } from '@tanstack/react-query';
import { applyCrewEvent } from './crewEvents';
import { useDaemonMutation } from './mutations';
import { queryKeys } from './queryKeys';
import type {
  CrewBatchOutcome,
  CrewClearedWorktrees,
  CrewGoal,
  CrewJob,
  CrewTask,
  CrewWatch,
  CrewWorktrees,
} from './types';

/** One action on several tasks; each outcome says whether it took. */
export function useCrewBatch() {
  const client = useQueryClient();
  return useDaemonMutation('crew.batch', {
    onSuccess(outcomes) {
      for (const { task } of outcomes as CrewBatchOutcome[]) {
        if (task) applyCrewEvent(client, { event: 'crew.task', data: task });
      }
    },
  });
}

type TaskStep = 'crew.forkTask' | 'crew.handIn' | 'crew.approve' | 'crew.sendBack';

/** Forks a task, takes a step of its hand-in, decides a command, or sends a review back. */
export function useCrewTaskStep<M extends TaskStep>(method: M) {
  const client = useQueryClient();
  return useDaemonMutation(method, {
    onSuccess: (task) => applyCrewEvent(client, { event: 'crew.task', data: task as CrewTask }),
  });
}

/** Answers or dismisses an item a goal holds for the person. */
export function useCrewAskStep<M extends 'crew.answerAsk' | 'crew.dismissAsk'>(method: M) {
  const client = useQueryClient();
  return useDaemonMutation(method, {
    onSuccess: (goal) => applyCrewEvent(client, { event: 'crew.goal', data: goal as CrewGoal }),
  });
}

export function useCancelCrewWatch() {
  const client = useQueryClient();
  return useDaemonMutation('crew.cancelWatch', {
    onSuccess: (watch) => applyCrewEvent(client, { event: 'crew.watch', data: watch as CrewWatch }),
  });
}

export function useStopCrewJob() {
  const client = useQueryClient();
  return useDaemonMutation('crew.stopJob', {
    onSuccess: (job) => applyCrewEvent(client, { event: 'crew.job', data: job as CrewJob }),
  });
}

export function useRemoveCrewWorktree() {
  const client = useQueryClient();
  return useDaemonMutation('crew.removeWorktree', {
    onSuccess(result) {
      const worktrees = result as CrewWorktrees;
      client.setQueryData(queryKeys.crewWorktrees(worktrees.project), worktrees);
    },
  });
}

/** Clears every closed task's worktree that may go; the list comes back with it. */
export function useClearClosedCrewWorktrees() {
  const client = useQueryClient();
  return useDaemonMutation('crew.clearClosedWorktrees', {
    onSuccess(result) {
      const { worktrees } = result as CrewClearedWorktrees;
      client.setQueryData(queryKeys.crewWorktrees(worktrees.project), worktrees);
    },
  });
}
