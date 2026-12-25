import type { TFunction } from 'i18next';
import { saidName } from '@/features/claudeChat/provider';
import type { SubSessionRefusal } from '@/gen/proto';
import type { DeskNotice } from '@/ipc/types';
import { type Card, endOf } from '../model/desk';
import { type Failed, hasWords } from '../model/entry';

// Where a card stands once more is to say than what it asks: the same words on its line, under
// it, and to a screen reader.

/** Refusals that are about the agent it was to be with. */
const OF_THE_AGENT = [
  'providerMissing',
  'notInstalled',
  'signedOut',
  'serverFailed',
  'noWorktree',
  'nearLimit',
] as const satisfies readonly SubSessionRefusal[];

/** Why a sub-session did not start, by its agent's name where the notice says whose it is. */
function startLine(
  refusal: SubSessionRefusal | undefined,
  { body }: DeskNotice,
  t: TFunction,
): string {
  const agent = body.kind === 'subSession' ? saidName(body.provider) : null;
  const ofIt = OF_THE_AGENT.find((each) => each === refusal);
  return agent && ofIt
    ? t(`notices.failed.startOf.${ofIt}`, { agent })
    : t(`notices.failed.start.${refusal ?? 'unsure'}`);
}

export function problemLine(
  { problem, reply, refusal }: Failed,
  notice: DeskNotice,
  t: TFunction,
): string {
  switch (problem) {
    case 'dirty':
    case 'branch_changed':
    case 'conflict':
    case 'git':
      return t(`notices.failed.landing.${problem}`);
    case 'start':
      return startLine(refusal, notice, t);
    case 'paused':
      return t(`notices.failed.paused.${reply.kind === 'handIn' ? 'handIn' : 'merge'}`);
    default:
      return t(`notices.failed.${problem}`);
  }
}

/** That it needs no answer any more, and that what was typed is still here. */
export function takenBackLine(card: Card, t: TFunction): string | null {
  const why = endOf(card);
  if (why === null) return null;
  const isAnswered = why === 'answered' || why === 'seen';
  if (!hasWords(card.entry)) {
    return isAnswered ? t('notices.failed.elsewhere') : t('notices.left.none');
  }
  if (isAnswered) return t('notices.left.answered');
  return why === 'putAway' ? t('notices.left.putAway') : t('notices.left.over');
}

/** Null while it is simply there. */
export function standingOf(card: Card, t: TFunction): string | null {
  const { phase } = card.entry;
  switch (phase.kind) {
    case 'counting':
      return t('notices.undo.soon');
    case 'sending':
    case 'starting':
      return t(`notices.state.${phase.kind}`);
    case 'sent':
      return t(`notices.state.${phase.outcome}`);
    case 'failed':
      return problemLine(phase, card.notice, t);
    case 'told':
      return toldWords(card.notice, t).join(t('notices.say.join'));
    default:
      return takenBackLine(card, t);
  }
}

/** That it waits in the app, and what the crew asks, under which page. */
export function toldWords({ opens }: DeskNotice, t: TFunction): readonly string[] {
  const where = t('notices.told.where');
  const isCrews = opens.kind === 'goal' || opens.kind === 'crew';
  return isCrews ? [where, t('notices.told.crew')] : [where];
}
