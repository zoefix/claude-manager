// A lineup as the person edits it on its card: who does each proposed card and how many at once,
// cards taken out or added, and what `crew.applyLineup` is sent.
import type { CrewLineup, CrewMember, NewCrewMember, TeamMemberRef } from '@/ipc/types';
import { hasEngines, workerKey } from '../model/workers';

export interface DraftCard {
  /** Stable while the card is edited. */
  key: string;
  member: NewCrewMember;
  reason: string;
  /** The project has a card of this name; applying changes it. */
  exists: boolean;
}

export interface LineupDraft {
  cards: readonly DraftCard[];
  isEdited: boolean;
}

const fold = (name: string) => name.trim().toLowerCase();

export function draftOf(lineup: Pick<CrewLineup, 'cards'>): LineupDraft {
  return {
    cards: lineup.cards.map((card, index) => ({
      key: `${index}:${fold(card.member.name)}`,
      member: card.member,
      reason: card.reason,
      exists: card.exists ?? false,
    })),
    isEdited: false,
  };
}

function change(
  draft: LineupDraft,
  key: string,
  edit: (member: NewCrewMember) => NewCrewMember,
): LineupDraft {
  return {
    cards: draft.cards.map((card) =>
      card.key === key ? { ...card, member: edit(card.member) } : card,
    ),
    isEdited: true,
  };
}

/**
 * Someone else does it: choices that were the other's own go when they are of another kind, and
 * whose sign-in to work with where there is none to choose.
 */
export function withWorker(
  draft: LineupDraft,
  key: string,
  worker: TeamMemberRef,
  keepsChoices: boolean,
): LineupDraft {
  return change(draft, key, ({ model, effort, tier, engine, ...rest }) => ({
    ...rest,
    worker,
    ...(engine && hasEngines(worker) ? { engine } : {}),
    ...(keepsChoices
      ? {
          ...(model ? { model } : {}),
          ...(effort ? { effort } : {}),
          ...(tier ? { tier } : {}),
        }
      : {}),
  }));
}

export function withSeats(draft: LineupDraft, key: string, seats: number): LineupDraft {
  return change(draft, key, (member) => ({ ...member, seats }));
}

export function without(draft: LineupDraft, key: string): LineupDraft {
  return { cards: draft.cards.filter((card) => card.key !== key), isEdited: true };
}

export function withCard(draft: LineupDraft, member: NewCrewMember): LineupDraft {
  const card = { key: `new:${fold(member.name)}`, member, reason: '', exists: false };
  return { cards: [...draft.cards, card], isEdited: true };
}

/** What `crew.applyLineup` is sent: nothing while the card shows the lineup as it came. */
export function membersOf(draft: LineupDraft): NewCrewMember[] | undefined {
  return draft.isEdited ? draft.cards.map((card) => card.member) : undefined;
}

/** The card a proposed one would change, in the project as it is now. */
export function existingOf(
  card: Pick<DraftCard, 'member' | 'exists'>,
  members: readonly CrewMember[],
): CrewMember | undefined {
  if (!card.exists) return undefined;
  return members.find((member) => fold(member.name) === fold(card.member.name));
}

/** What a card that exists would become: who, and how many at once, when they differ. */
export function changesOf(
  card: Pick<DraftCard, 'member'>,
  before: CrewMember,
): { worker: boolean; seats: boolean } {
  const { worker, seats } = card.member;
  return {
    worker: workerKey(worker) !== workerKey(before.worker),
    seats: seats !== undefined && seats !== before.seats,
  };
}
