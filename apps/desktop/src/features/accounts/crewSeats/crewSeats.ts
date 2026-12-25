// Where an account serves in 協作 (docs/crew.md): the account's own pages show only this, never
// the tasks, so it says in how many projects and under which names.
import { accountOf } from '@/features/crew/model/workers';
import type { CrewProject, InstanceId } from '@/ipc/types';

export interface CrewSeats {
  /** The projects with a card it works for, in the projects' order. */
  projects: readonly CrewProject[];
  /** Its cards' names, each once, project by project. */
  names: readonly string[];
}

export const NO_SEATS: CrewSeats = { projects: [], names: [] };

export function crewSeatsOf(
  projects: readonly CrewProject[] | undefined,
  account: InstanceId,
): CrewSeats {
  const found: CrewProject[] = [];
  const names = new Set<string>();
  for (const project of projects ?? []) {
    const cards = project.members.filter((member) => accountOf(member.worker) === account);
    if (cards.length === 0) continue;
    found.push(project);
    for (const card of cards) names.add(card.name);
  }
  return found.length === 0 ? NO_SEATS : { projects: found, names: [...names] };
}
