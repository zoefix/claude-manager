// What a task offers the person to do, and how a message reaches it.
import type {
  ChatRef,
  CrewDelivery,
  CrewQuestion,
  CrewQuestionKind,
  CrewSent,
  CrewStopCause,
  CrewTask,
  TeamMemberRef,
} from '@/ipc/types';
import { isHandInPending } from '../model/handIn';
import { accountOf, runsInTerminal } from '../model/workers';

export interface TaskOffers {
  canStop: boolean;
  canGoOn: boolean;
  canMerge: boolean;
  canClose: boolean;
  canMove: boolean;
  /** Another try from where its branch stands. */
  canFork: boolean;
}

export function offersOf(task: CrewTask): TaskOffers {
  const { state, closed } = task;
  const isOver = state === 'stopped' || state === 'done';
  // A hand-in on its way keeps the task as it is until it is withdrawn.
  const isFree = !isHandInPending(task);
  return {
    canStop: state === 'working' || state === 'asking' || state === 'waiting',
    canGoOn: state === 'stopped',
    canMerge: state === 'done' && isFree,
    canClose: (isOver || state === 'waiting') && isFree,
    canMove: state !== 'closed' && isFree,
    // A review is not forked: another one is asked for.
    canFork:
      hasWorkToMerge(task) &&
      task.review === undefined &&
      (state !== 'closed' || closed?.how === 'kept' || closed?.keepsWorktree === true),
  };
}

/** Stops that going on would only run into again: handing it to someone else is the way. */
const MOVE_FIRST: ReadonlySet<CrewStopCause> = new Set([
  'context_full',
  'org_settings',
  'open_elsewhere',
]);

export function movesFirst(cause: CrewStopCause | undefined): boolean {
  return cause !== undefined && MOVE_FIRST.has(cause);
}

/**
 * The program's own prompt (a permission, a plan, its terminal, a question), or null: such a one
 * is answered where it shows, never in words of ours. `worker` with no terminal has only its
 * conversation to show it in.
 */
export function programPrompt(
  question: CrewQuestion | undefined,
  worker?: TeamMemberRef,
): Exclude<CrewQuestionKind, 'command'> | null {
  const kind = question?.kind;
  if (kind === undefined || kind === 'command') return null;
  return kind === 'terminal' && worker && !runsInTerminal(worker) ? 'question' : kind;
}

/** It changed something of its own to take in, rather than only looked. */
export function hasWorkToMerge(task: CrewTask): boolean {
  return task.workspace === 'own' && task.branch !== undefined;
}

/** When a message sent now would be read, as the daemon's receipt will say. */
export function expectedDelivery(task: CrewTask): CrewDelivery {
  switch (task.state) {
    case 'working':
      return task.input.isLive ? 'next_step' : 'turn_end';
    case 'waiting':
      return 'with_start';
    default:
      return 'resumes';
  }
}

/** A receipt in the composer: what happened to the message just sent. */
export interface Receipt {
  id: string;
  when: CrewDelivery;
  isFailed: boolean;
}

export function receiptOf(sent: CrewSent): Receipt {
  return { id: sent.id, when: sent.when, isFailed: sent.state === 'failed' };
}

/** Where an account's conversation on the task is read: live, else its record. */
export function chatOf(task: CrewTask): ChatRef | undefined {
  if (task.chat) return task.chat;
  const instance = accountOf(task.worker);
  return instance && task.session ? { instance, session: task.session } : undefined;
}
