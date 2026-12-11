// The tray's entries (docs/crew.md〈介面〉): what the project's inbox says waits for the person,
// and every task that waits for them with nothing there about it. All goals, the most urgent
// first, then the oldest.
import type { CrewInboxItem, CrewInboxKind, CrewTask, CrewUrgency } from '@/ipc/types';
import { workerKey } from './workers';

export type TrayEntry =
  /** `task` is the item's, as read now. */
  | { kind: 'item'; key: string; at: string; item: CrewInboxItem; task: CrewTask | undefined }
  | { kind: 'task'; key: string; at: string; task: CrewTask };

/** Items that are the task's own wait, which its row would only say again. */
const ABOUT_TASK: ReadonlySet<CrewInboxKind> = new Set(['question', 'approval', 'folder']);
/** Items that unblock every task waiting for their account or agent. */
const ABOUT_WORKER: ReadonlySet<CrewInboxKind> = new Set(['sign_in', 'authorize', 'org_settings']);
/** What 駕駛員 says is urgent goes first, what can wait last; the rest is normal. */
const URGENCY_RANK: Readonly<Record<CrewUrgency, number>> = { high: 0, normal: 1, low: 2 };

export function urgencyRank(urgency: CrewUrgency | undefined): number {
  return URGENCY_RANK[urgency ?? 'normal'];
}

function rankOf(entry: TrayEntry): number {
  return urgencyRank(entry.kind === 'item' ? entry.item.urgency : undefined);
}

/**
 * What one item is, so that another question of the same task is another card: its own typing
 * and its own answer. 駕駛員's lead chat keys the same ask the same way.
 */
export function draftKeyOf(item: Pick<CrewInboxItem, 'key' | 'kind' | 'id'>): string {
  if (item.id === undefined) return item.key;
  return `${item.kind === 'report' ? 'ask' : item.kind}:${item.id}`;
}

/** It still waits as the item says, as far as the tasks read tell. */
function isCurrent(item: CrewInboxItem, task: CrewTask | undefined, isRead: boolean): boolean {
  if (!item.task || !isRead) return true;
  if (item.kind === 'question' || item.kind === 'approval') return task?.question?.id === item.id;
  if (item.kind === 'folder') return task?.wait?.wider !== undefined;
  return true;
}

/**
 * The tasks that wait only for an account or agent the tray has a card of: one card stands for
 * all of them, and the rail lists them with the rest, where they stand.
 */
export function signInWaiters(
  items: readonly CrewInboxItem[],
  tasks: readonly CrewTask[],
): ReadonlySet<string> {
  const workers = new Set(
    items.flatMap((item) =>
      ABOUT_WORKER.has(item.kind) && item.worker ? [workerKey(item.worker.worker)] : [],
    ),
  );
  const waiting = tasks.filter(
    (task) =>
      task.state === 'waiting' &&
      task.next === 'you' &&
      task.wait?.reason === 'resting' &&
      !task.wait.wider &&
      workers.has(workerKey(task.worker)),
  );
  return new Set(waiting.map((task) => task.id));
}

/** The task the rail may pick by an entry: a task's own row, or a command waiting for an OK. */
export function pickableOf(entry: TrayEntry): CrewTask | undefined {
  if (entry.kind === 'task') return entry.task;
  return entry.item.kind === 'approval' ? entry.task : undefined;
}

export function trayOf(
  items: readonly CrewInboxItem[],
  tasks: readonly CrewTask[] | undefined,
): TrayEntry[] {
  const byId = new Map(tasks?.map((task) => [task.id, task]));
  const entries: TrayEntry[] = [];
  const covered = new Set(signInWaiters(items, tasks ?? []));
  for (const item of items) {
    const task = item.task === undefined ? undefined : byId.get(item.task);
    if (!isCurrent(item, task, tasks !== undefined)) continue;
    if (ABOUT_TASK.has(item.kind) && item.task) covered.add(item.task);
    entries.push({ kind: 'item', key: draftKeyOf(item), at: item.at, item, task });
  }
  for (const task of tasks ?? []) {
    if (task.next !== 'you' || task.state === 'closed' || covered.has(task.id)) continue;
    entries.push({ kind: 'task', key: `task:${task.id}`, at: task.since, task });
  }
  return entries.toSorted(
    (a, b) => rankOf(a) - rankOf(b) || a.at.localeCompare(b.at) || a.key.localeCompare(b.key),
  );
}
