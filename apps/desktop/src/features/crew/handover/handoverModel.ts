// What a goal's handover page shows (docs/crew.md〈駕駛員對話〉): its open tasks by how they stand,
// as the rail groups them, and whether there is anything to hand over at all.
import type { CrewHandover, CrewTask, TeamHandoverCause } from '@/ipc/types';
import { groupOf, isTrouble, type RailGroupId, STATUS_GROUPS } from '../model/rail';

/** How a group's dot reads: the person's move, at work, done, in trouble, 駕駛員's move, just there. */
export type GroupTone = 'you' | 'live' | 'ok' | 'danger' | 'lead' | 'quiet';

export interface TaskGroup {
  id: RailGroupId;
  tone: GroupTone;
  tasks: CrewTask[];
}

const ORDER: readonly RailGroupId[] = ['you', ...STATUS_GROUPS];

const TONE: Readonly<Record<Exclude<RailGroupId, 'stopped'>, GroupTone>> = {
  you: 'you',
  working: 'live',
  verify: 'ok',
  asking: 'lead',
  waiting: 'quiet',
};

/** Its open tasks by how they stand, in the rail's order; each group keeps the page's order. */
export function tasksByGroup(tasks: readonly CrewTask[]): TaskGroup[] {
  const by = new Map<RailGroupId, CrewTask[]>();
  for (const task of tasks) {
    const id = groupOf(task);
    if (id !== null) by.set(id, [...(by.get(id) ?? []), task]);
  }
  return ORDER.flatMap((id) => {
    const shown = by.get(id);
    if (!shown) return [];
    const tone = id === 'stopped' ? (shown.some(isTrouble) ? 'danger' : 'quiet') : TONE[id];
    return [{ id, tone, tasks: shown }];
  });
}

/** No switch planned, no note, and nothing open or settled today. */
export function isQuiet(page: CrewHandover): boolean {
  const { notes, tasks, asks, watches, waits = [], jobs, answered, merged } = page;
  const lists = [notes, tasks, asks, watches, waits, jobs, answered, merged];
  return !page.planned && lists.every((list) => list.length === 0);
}

/** Why a switch is planned ahead: the lead's usage, or the record of its conversation. */
export function plannedWhy(cause: TeamHandoverCause): 'nearly_full' | 'record_too_large' {
  return cause === 'nearly_full' ? 'nearly_full' : 'record_too_large';
}
