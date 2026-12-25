// Whose work can go on with another account by itself, and whom to: as the daemon goes about it
// (`crew/lead/next_account.rs`, `crew/schedule/next_account.rs`).
import {
  nextAccountSetting,
  type ProvidersOfAccount,
  providersOf,
} from '@/features/claudeChat/provider';
import type { CrewMember } from '@/ipc/types';
import { accountOf, providerOfWorker } from '../model/workers';
import { isVerifier } from '../verify/fields';

/** Whether the account has an agent whose work goes on with another's only once that is turned on. */
export function hasNextAccountSetting(account: ProvidersOfAccount): boolean {
  return providersOf(account).some((provider) => nextAccountSetting(provider) !== null);
}

/** A pilot's work goes to pilots alone, a verifier's to verifiers, a member's to members. */
function dutyOf(card: CrewMember): 'lead' | 'verifier' | 'member' {
  if (card.isLead) return 'lead';
  return isVerifier(card) ? 'verifier' : 'member';
}

function isNext(card: CrewMember, own: CrewMember): boolean {
  return (
    dutyOf(card) === dutyOf(own) &&
    providerOfWorker(card.worker) === providerOfWorker(own.worker) &&
    accountOf(card.worker) !== accountOf(own.worker)
  );
}

/** Whether any of the project's cards has another account's to go on with. */
export function hasNextAccount(cards: readonly CrewMember[]): boolean {
  const able = cards.filter(
    ({ isHeld, worker }) => !isHeld && nextAccountSetting(providerOfWorker(worker)) !== null,
  );
  return able.some((own) => able.some((card) => isNext(card, own)));
}
