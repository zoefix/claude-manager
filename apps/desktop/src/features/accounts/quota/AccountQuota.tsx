import { CircleAlert } from 'lucide-react';
import { Meter } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { namedInList, providerName } from '@/features/claudeChat/provider';
import { meterSentence, resetShort, valueWords, windowLabel } from '@/features/quota/barWords';
import { QuotaTrack } from '@/features/quota/QuotaTrack';
import type { QuotaBar } from '@/features/quota/quotaBars';
import { useInstanceQuota } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import { usePageSeen } from '@/lib/pageVisibility';
import { useFormat, useNow } from '@/lib/useFormat';
import { classNames } from '@/ui/classNames';
import styles from './AccountQuota.module.css';
import { type QuotaGroup, quotaGroups } from './quotaGroups';

function Window({ bar, now }: { bar: QuotaBar; now: number }) {
  const { t } = useTranslation();
  const format = useFormat();
  const relative = (at: number) => format.relative(at, now);
  return (
    <Meter
      className={styles.window}
      data-tone={bar.tone}
      data-stale={bar.isStale || undefined}
      value={bar.percent ?? 0}
      aria-label={windowLabel(t, bar)}
      valueLabel={meterSentence(t, bar, now, format.locale, relative)}
    >
      <span aria-hidden="true">{windowLabel(t, bar)}</span>
      <QuotaTrack bar={bar} />
      <span className={styles.value} aria-hidden="true">
        {valueWords(t, bar)}
      </span>
      <span className={styles.reset} aria-hidden="true">
        {resetShort(t, bar, now, format.locale)}
      </span>
    </Meter>
  );
}

function Group({
  group: { provider, bars, limit, readAt },
  isNamed,
  isLinuxOff,
  now,
}: {
  group: QuotaGroup;
  isNamed: boolean;
  isLinuxOff: boolean;
  now: number;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  // It may have changed since where nobody can look, or nobody has for long.
  const isLastKnown = isLinuxOff || bars.some((bar) => bar.isStale);
  return (
    // biome-ignore lint/a11y/useSemanticElements: a fieldset holds form controls; this is text.
    <div
      role="group"
      className={styles.group}
      aria-label={t('quota.of', { provider: providerName(provider) })}
    >
      {isNamed && (
        <span className={styles.name} aria-hidden="true">
          {providerName(provider)}
        </span>
      )}
      <div className={styles.windows}>
        {limit && (
          <p className={styles.limit}>
            <CircleAlert aria-hidden="true" />
            {t(`quota.limit.${limit}`)}
          </p>
        )}
        {bars.map((bar) => (
          <Window key={bar.key} bar={bar} now={now} />
        ))}
      </div>
      {isLastKnown && readAt !== null && (
        <span className={styles.read}>
          {t('quota.read', { time: format.relative(readAt, now) })}
        </span>
      )}
    </div>
  );
}

/**
 * How much of its quotas an account has used and when each starts afresh, a line for each of its
 * agents: as last read, with the time where that may be old. Nothing for one with no quota, such
 * as a sign-in by key.
 */
export function AccountQuota({ view, className }: { view: InstanceView; className?: string }) {
  const { instance, status } = view;
  const isSeen = usePageSeen();
  const { data } = useInstanceQuota(instance.id, isSeen);
  const now = useNow(15_000, isSeen);
  const groups = quotaGroups(instance, data, now);
  if (groups.length === 0) return null;
  return (
    <div className={classNames(styles.quota, className)}>
      {groups.map((group) => (
        <Group
          key={group.provider}
          group={group}
          isNamed={namedInList(instance, group.provider) !== null}
          isLinuxOff={status.state.kind !== 'running'}
          now={now}
        />
      ))}
    </div>
  );
}
