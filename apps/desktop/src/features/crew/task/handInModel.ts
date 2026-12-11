// What the person can do about a task's hand-in to the project's merge queue (docs/crew.md).
import type { CrewTask } from '@/ipc/types';
import { isHandInPending, takeInProblem } from '../model/handIn';

/** Taking it back still means something. */
export function canWithdraw(task: CrewTask): boolean {
  if (!isHandInPending(task)) return false;
  return task.handIn?.state !== 'merged' || takeInProblem(task) !== undefined;
}

/** No command tells how it went: the person or the lead says. */
export function canMarkRejected(task: CrewTask): boolean {
  return canWithdraw(task) && task.handIn?.byHand === true && task.handIn.state !== 'merged';
}

/** Also what the queue merged but is not here yet, by the commit it became. */
export function canMarkMerged(task: CrewTask): boolean {
  return canMarkRejected(task) || takeInProblem(task) !== undefined;
}

/**
 * The project's status command can be asked now rather than at its next look, or taking in what
 * the queue merged tried again.
 */
export function canCheck(task: CrewTask): boolean {
  const { handIn } = task;
  if (!handIn || !isHandInPending(task)) return false;
  if (handIn.state === 'merged') return takeInProblem(task) !== undefined;
  return handIn.state !== 'sending' && !handIn.byHand;
}

/** The tasks that wait for this one to be merged before they start. */
export function waitingOn(task: CrewTask, tasks: readonly CrewTask[]): CrewTask[] {
  return tasks.filter(
    (each) =>
      each.state === 'waiting' &&
      each.wait?.reason === 'hand_in' &&
      each.wait.tasks?.includes(task.id) === true,
  );
}
