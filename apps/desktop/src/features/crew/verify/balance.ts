// How many verifiers a lineup has against the members who do the work (docs/crew-board.md
// 〈驗證員〉): one for every 2–4 of them.
import type { CrewMember, NewCrewMember } from '@/ipc/types';
import { isVerifier } from './fields';

export interface VerifierBalance {
  /** None yet, fewer than the work needs, or more than it does. */
  kind: 'add' | 'more' | 'fewer';
  /** Members who take tasks and verify none. */
  working: number;
  /** The fewest verifiers for them. */
  min: number;
}

const MOST_PER_VERIFIER = 4;
const FEWEST_PER_VERIFIER = 2;

/** What to say of the cards' verifiers; null when they fit, or the work is too small for one. */
export function verifierBalance(cards: readonly NewCrewMember[]): VerifierBalance | null {
  const taking = cards.filter((card) => !card.isLead);
  const verifiers = taking.filter((card) => isVerifier(card)).length;
  const working = taking.length - verifiers;
  if (working < FEWEST_PER_VERIFIER) return null;
  const min = Math.ceil(working / MOST_PER_VERIFIER);
  const max = Math.floor(working / FEWEST_PER_VERIFIER);
  if (verifiers === 0) return { kind: 'add', working, min };
  if (verifiers < min) return { kind: 'more', working, min };
  if (verifiers > max) return { kind: 'fewer', working, min };
  return null;
}

const fold = (name: string) => name.trim().toLowerCase();

/** Whether a proposed card verifies once applied: unsaid, a card it changes keeps its own. */
export function verifiesAfter(card: NewCrewMember, before: CrewMember | undefined): boolean {
  return card.isVerifier ?? isVerifier(before);
}

/** The project's cards as a lineup would leave them: its own, with the proposed ones over them. */
export function cardsAfter(
  members: readonly CrewMember[],
  proposed: readonly NewCrewMember[],
): NewCrewMember[] {
  const byName = new Map(members.map((member) => [fold(member.name), member]));
  const names = new Set(proposed.map((card) => fold(card.name)));
  return [
    ...members.filter((member) => !names.has(fold(member.name))),
    ...proposed.map((card) => ({
      ...card,
      isVerifier: verifiesAfter(card, byName.get(fold(card.name))),
    })),
  ];
}
