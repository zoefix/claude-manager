// What the 協作 page changes; each answer goes into the cache at once, before its event.
import { type QueryClient, useQueryClient } from '@tanstack/react-query';
import { applyCrewEvent } from '@/ipc/crewEvents';
import { useDaemonMutation } from '@/ipc/mutations';
import type { CrewGoal, CrewMerge, CrewTask } from '@/ipc/types';

export function putTask(client: QueryClient, task: CrewTask): void {
  applyCrewEvent(client, { event: 'crew.task', data: task });
}

export function putGoal(client: QueryClient, goal: CrewGoal): void {
  applyCrewEvent(client, { event: 'crew.goal', data: goal });
}

type GoalMethod =
  | 'crew.openGoal'
  | 'crew.updateGoal'
  | 'crew.stopGoal'
  | 'crew.landGoal'
  | 'crew.decideRule';

export function useGoalChange<M extends GoalMethod>(method: M) {
  const client = useQueryClient();
  return useDaemonMutation(method, {
    onSuccess: (goal) => putGoal(client, goal as CrewGoal),
  });
}

type TaskMethod = 'crew.answer' | 'crew.stopTask' | 'crew.moveTask' | 'crew.closeTask';

/** Stops, moves, closes a task or answers its question. */
export function useTaskChange<M extends TaskMethod>(method: M) {
  const client = useQueryClient();
  return useDaemonMutation(method, {
    onSuccess: (task) => putTask(client, task as CrewTask),
  });
}

export function useMergeTasks(options: {
  onMerged: (merges: readonly CrewMerge[]) => void;
  onError: (error: Error) => void;
}) {
  const client = useQueryClient();
  return useDaemonMutation('crew.mergeTasks', {
    onSuccess(merges) {
      for (const merge of merges) putTask(client, merge.task);
      options.onMerged(merges);
    },
    onError: options.onError,
  });
}
