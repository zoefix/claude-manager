import { Clock, Flag, MessageSquarePlus } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { providerName } from '@/features/claudeChat/provider';
import type { TeamHandoverCause, TeamLeadChange } from '@/ipc/types';
import { providerOfWorker, workerKey } from '../model/workers';
import { useWhen } from '../useWhen';
import styles from './EventLine.module.css';
import { isAnewCause } from './goalWords';
import type { LeadEvent } from './leadRows';

const LIMITS: ReadonlySet<TeamHandoverCause> = new Set([
  'five_hour_limit',
  'weekly_limit',
  'usage_limit',
  'nearly_full',
]);

/** Which of `crew.lead.anew` tells of the new conversation, if one does. */
function anewWords({ cause, contextLost }: TeamLeadChange, isSameLead = false) {
  if (isAnewCause(cause)) return cause;
  if (!isSameLead || !contextLost) return undefined;
  // No cause: the current sign-in may not take the record up.
  return cause ? 'other' : 'sign_in';
}

/**
 * A line set into the conversation between its rows, hairlines either side: another account leads
 * from here on (「Work 5 小時額度用完，改由 Personal 擔任駕駛員」), or the same one does in a new
 * conversation.
 */
export function EventLine({
  event,
  isNew = false,
}: {
  event: LeadEvent;
  /** Set into the conversation just now: it comes in gently. */
  isNew?: boolean;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  const { change } = event;
  const time = when.clock(event.at);
  const cause = t(`crew.cause.${change.cause ?? 'other'}`);
  const isSameLead = change.from && workerKey(change.from.worker) === workerKey(change.to.worker);
  const anew = anewWords(change, isSameLead);
  let text: string;
  if (!change.from) text = t('crew.lead.took', { to: change.to.name, time });
  else if (anew && isSameLead) {
    const agent = providerName(providerOfWorker(change.to.worker));
    text = t(`crew.lead.anew.${anew}`, { to: change.to.name, cause, time, agent });
  } else {
    text = t(change.contextLost ? 'crew.lead.changedFresh' : 'crew.lead.changed', {
      from: change.from.name,
      cause,
      to: change.to.name,
      time,
    });
  }
  const Icon = anew ? MessageSquarePlus : change.cause && LIMITS.has(change.cause) ? Clock : Flag;
  return (
    <div
      className={styles.line}
      data-kind="lead"
      data-lead-event
      data-arrived={isNew || undefined}
      role="note"
    >
      <span className={styles.text}>
        <Icon className={styles.icon} size={14} strokeWidth={1.7} aria-hidden="true" />
        {text}
      </span>
    </div>
  );
}
