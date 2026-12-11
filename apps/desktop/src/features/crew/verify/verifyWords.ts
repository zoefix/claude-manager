// How a task's verification reads (docs/crew-board.md〈驗證員〉): on its row once it reported
// done, under who does it in its details, and on 駕駛員's `start` card.
import type { TFunction } from 'i18next';
import { MAX_VERIFY_ROUNDS, type Verification, type VerifySkip, type VerifyState } from './fields';

export type VerifyTone = 'plain' | 'ok' | 'warn';

export interface VerifyWords {
  /** On its row, with the verifier's name. */
  text: string;
  /** After who verifies it, in its details. */
  short: string;
  /** For its tooltip: what that means now. */
  detail: string;
  tone: VerifyTone;
}

/** The states a row marks: those after the task reported done. */
const SHOWN: Partial<
  Record<
    VerifyState,
    { key: 'waiting' | 'verifying' | 'passed' | 'sentBack' | 'pilot'; tone: VerifyTone }
  >
> = {
  waiting: { key: 'waiting', tone: 'plain' },
  verifying: { key: 'verifying', tone: 'plain' },
  passed: { key: 'passed', tone: 'ok' },
  sent_back: { key: 'sentBack', tone: 'warn' },
  with_lead: { key: 'pilot', tone: 'warn' },
};

/** The verifier's name as it was chosen, or a plain word for it. */
function nameOf(verification: Verification, t: TFunction): string {
  return verification.memberName || t('crew.verify.someone');
}

/** How far its verification went once it reported done; null before, and for none. */
export function verifyStateWords(verification: Verification, t: TFunction): VerifyWords | null {
  const shown = SHOWN[verification.state];
  if (!shown) return null;
  const values = {
    name: nameOf(verification, t),
    round: Math.min(Math.max(verification.round ?? 1, 1), MAX_VERIFY_ROUNDS),
    max: MAX_VERIFY_ROUNDS,
  };
  const detail = t(`crew.verify.detail.${shown.key}`, values);
  return {
    text: t(`crew.verify.state.${shown.key}`, values),
    short: t(`crew.verify.short.${shown.key}`, values),
    detail: verification.isSameFamily ? `${detail}\n${t('crew.verify.sameFamily')}` : detail,
    tone: shown.tone,
  };
}

/**
 * Who verifies it: 「由「審查」驗證」, before it is done 「做完後由「審查」驗證」, with the
 * project's default said so; null for none.
 */
export function verifierWords(verification: Verification, t: TFunction): string | null {
  if (verification.state === 'skipped') return null;
  const isDefault = verification.chosen === 'default';
  const name = nameOf(verification, t);
  if (verification.state === 'pending') {
    return t(isDefault ? 'crew.verify.afterDefault' : 'crew.verify.after', { name });
  }
  return t(isDefault ? 'crew.verify.byDefault' : 'crew.verify.by', { name });
}

/** Why nobody verifies it; a plain 「不驗證」 where that is not said. */
export function skipWords(skip: VerifySkip | undefined, t: TFunction): string {
  return skip
    ? t('crew.verify.noneLine', { reason: t(`crew.verify.none.${skip}`) })
    : t('crew.verify.none.label');
}
