import type { CrewMember, CrewProject, NewCrewMember } from '@/ipc/types';
import { hasEngines, isAccount } from '../../model/workers';
import { isVerifier, withVerifier } from '../../verify/fields';

/** What an edit changes of a card; `undefined` leaves a choice to the worker again. */
export type MemberPatch = {
  [K in keyof Omit<CrewMember, 'id' | 'isHeld'>]?: CrewMember[K] | undefined;
} & { isVerifier?: boolean };

/** Leads ahead of the others, each group in its own order. */
export function inOrder(members: readonly CrewMember[]): CrewMember[] {
  return [
    ...members.filter((member) => member.isLead),
    ...members.filter((member) => !member.isLead),
  ];
}

export function patched(member: CrewMember, patch: MemberPatch): CrewMember {
  const next = { ...member, ...patch } as CrewMember;
  // Only an account leads, and only its Claude has sign-ins to choose from.
  if (!isAccount(next.worker)) delete next.isLead;
  if (!hasEngines(next.worker)) delete next.engine;
  // A lead takes no tasks, so it verifies none.
  return next.isLead && isVerifier(next) ? withVerifier(next, false) : next;
}

export function withMember(
  project: CrewProject,
  id: string,
  change: (member: CrewMember) => CrewMember,
): CrewProject {
  return {
    ...project,
    members: inOrder(project.members.map((each) => (each.id === id ? change(each) : each))),
  };
}

export function withMoved(project: CrewProject, id: string, before: string | undefined) {
  const moved = project.members.find((each) => each.id === id);
  if (!moved || before === id) return project;
  const rest = project.members.filter((each) => each.id !== id);
  const at = before === undefined ? -1 : rest.findIndex((each) => each.id === before);
  return { ...project, members: inOrder(rest.toSpliced(at < 0 ? rest.length : at, 0, moved)) };
}

export function withoutMember(project: CrewProject, id: string): CrewProject {
  return { ...project, members: project.members.filter((each) => each.id !== id) };
}

/** A card as the daemon takes it: whole. A picture stays what it is (`crew.setMemberImage`). */
export function toNewMember(member: CrewMember): NewCrewMember {
  const { name, worker, avatar, isLead, model, effort, tier, engine, seats, note } = member;
  const { specTemplate, handbookSections } = member;
  const card: NewCrewMember = {
    name: name.trim(),
    worker,
    seats,
    ...(avatar.kind === 'image' ? {} : { avatar }),
    ...(isLead ? { isLead: true } : {}),
    ...(model ? { model } : {}),
    ...(effort ? { effort } : {}),
    ...(tier ? { tier } : {}),
    ...(engine ? { engine } : {}),
    ...(note?.trim() ? { note: note.trim() } : {}),
    // Left out, the card keeps its own; empty clears the sections and goes back to the usual parts.
    ...(specTemplate ? { specTemplate } : {}),
    ...(handbookSections ? { handbookSections } : {}),
  };
  // Absent, the daemon keeps what the card had: said only once the person changed it.
  return 'isVerifier' in member ? withVerifier(card, isVerifier(member)) : card;
}
