// A task's subagents as lists show them (cm-proto `CrewAgents`, `CrewAgent`).
import type { CrewTask } from '@/ipc/types';

export type CrewAgents = NonNullable<CrewTask['agents']>;

export type CrewAgent = CrewAgents['items'][number];

export type CrewAgentState = CrewAgent['state'];

/** The task's subagents; none when it has had none. */
export function agentsOf(task: CrewTask): CrewAgents | undefined {
  const { agents } = task;
  return agents && agents.running + agents.done + agents.failed > 0 ? agents : undefined;
}

/** A timestamp as a time, so fractions of a second compare too. */
const timeOf = (at: string) => Date.parse(at) || 0;

/** Running ones first, as they started; then the ended ones, latest first. */
export function inShowOrder(items: readonly CrewAgent[]): CrewAgent[] {
  const running = items
    .filter((item) => item.state === 'running')
    .toSorted((a, b) => timeOf(a.started) - timeOf(b.started));
  const ended = items
    .filter((item) => item.state !== 'running')
    .toSorted((a, b) => timeOf(b.ended ?? b.started) - timeOf(a.ended ?? a.started));
  return [...running, ...ended];
}
