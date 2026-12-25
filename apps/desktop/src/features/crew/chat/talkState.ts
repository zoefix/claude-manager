// Where a goal and the conversation with its 駕駛員 stand, as the chip beside its title says it.
import type { CrewGoal } from '@/ipc/types';
import { groupOf } from './goalGroups';
import type { ChatReadiness } from './queueModel';

export type TalkState = 'running' | 'starting' | 'waiting' | 'idle' | 'done';

export function talkState(
  goal: CrewGoal,
  isHandedIn: boolean,
  readiness: ChatReadiness,
): TalkState {
  if (goal.state === 'waiting' || goal.menuSince !== undefined) return 'waiting';
  if (groupOf(goal, isHandedIn) === 'done') return 'done';
  if (goal.state === 'idle') return 'idle';
  return goal.state === 'starting' || readiness === 'starting' ? 'starting' : 'running';
}
