// The verifier's fields (docs/crew-board.md〈驗證員〉) as the app reads them: who verifies a task
// and how far that is, the verifier cards and the project's default.
import type {
  CrewMember,
  CrewProject,
  CrewTask,
  NewCrewMember,
  UpdateCrewProject,
} from '@/ipc/types';

/** Who verifies a task's work, and how far that is (`CrewVerification`). */
export type Verification = NonNullable<CrewTask['verification']>;

/** To come once done, under way, or not at all. */
export type VerifyState = Verification['state'];

/** Why nobody verifies a task. */
export type VerifySkip = NonNullable<Verification['skip']>;

/** Rounds of sending back before the verification goes to 駕駛員 (`MAX_CREW_REVIEW_ROUNDS`). */
export const MAX_VERIFY_ROUNDS = 3;

export function isVerifier(member: CrewMember | NewCrewMember | undefined): boolean {
  return member?.isVerifier === true;
}

/** The card a verifier or not, said either way: absent, the daemon keeps what the card had. */
export function withVerifier<T extends NewCrewMember | CrewMember>(card: T, is: boolean): T {
  return { ...card, isVerifier: is };
}

/** The project's 預設驗證員; none when its card is gone or verifies no more. */
export function defaultVerifier(project: CrewProject): CrewMember | undefined {
  const card = project.members.find((each) => each.id === project.defaultVerifier);
  return card && !card.isLead && isVerifier(card) ? card : undefined;
}

/** What `crew.updateProject` takes to set it; none is empty. */
export function verifierPatch(member: string | null): Omit<UpdateCrewProject, 'project'> {
  return { defaultVerifier: member ?? '' };
}
