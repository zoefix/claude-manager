import { Monitor } from 'lucide-react';
import type { CSSProperties, ReactNode } from 'react';
import { Meter } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useHostUsage } from '@/ipc/queries';
import { usePageSeen } from '@/lib/pageVisibility';
import { useFormat } from '@/lib/useFormat';
import { placeWord } from '../../model/words';
import { InfoTip } from '../../ui/InfoTip';
import styles from './HostCard.module.css';
import { freshnessOf, hostShares } from './hostModel';

const DASH = '—';

function Track({ percent, reserve = 0 }: { percent: number; reserve?: number }) {
  return (
    <span
      className={styles.track}
      style={{ '--_used': `${percent}%`, '--_reserve': `${reserve}%` } as CSSProperties}
      aria-hidden="true"
    >
      {reserve > 0 && <span className={styles.reserve} />}
      <span className={styles.fill} />
    </span>
  );
}

function Count({
  label,
  value,
  isWarn = false,
}: {
  label: string;
  value: ReactNode;
  isWarn?: boolean;
}) {
  return (
    <div className={styles.count} data-warn={isWarn || undefined}>
      <dt className={styles.label}>{label}</dt>
      <dd className={styles.number}>{value}</dd>
    </div>
  );
}

/**
 * This computer, along the top of 陣容: its memory with the part kept for the person marked, how
 * busy its processors are, the agents running here and the tasks waiting for memory. Asked every
 * 2 seconds while it is on screen and its window can be seen; never otherwise.
 */
export function HostCard() {
  const { t } = useTranslation();
  const format = useFormat();
  const isSeen = usePageSeen();
  const { data, isError, dataUpdatedAt } = useHostUsage(isSeen);
  const place = placeWord(t);
  const freshness = freshnessOf({
    hasData: data !== undefined,
    isError,
    updatedAt: dataUpdatedAt,
    now: Date.now(),
  });
  const shares = data ? hostShares(data) : null;
  const size = (bytes: number) => {
    const { value, unit } = format.meterSize(bytes);
    return `${value} ${unit}`;
  };
  const available = data ? size(data.memoryAvailable) : DASH;
  const total = data ? size(data.memoryTotal) : DASH;
  const reserve = data ? size(data.memoryReserve) : DASH;
  const waiting = data?.tasksWaitingForMemory ?? 0;
  const cpu = shares?.cpuPercent ?? null;
  return (
    <section
      className={styles.host}
      aria-label={place}
      data-freshness={freshness}
      data-low={shares?.isLow || undefined}
    >
      <div className={styles.who}>
        <Monitor className={styles.icon} aria-hidden="true" />
        <span className={styles.place}>{place}</span>
        {freshness === 'unreadable' && (
          <span className={styles.status}>{t('crewLineup.host.unreadable')}</span>
        )}
      </div>

      <Meter
        className={styles.memory}
        value={shares?.usedPercent ?? 0}
        aria-label={t('crewLineup.host.memory')}
        valueLabel={t('crewLineup.host.memoryMeter', { available, total, reserve })}
      >
        <span className={styles.label} aria-hidden="true">
          {t('crewLineup.host.memory')}
        </span>
        <Track percent={shares?.usedPercent ?? 0} reserve={shares?.reservePercent ?? 0} />
        <span className={styles.figure} aria-hidden="true">
          {t('crewLineup.host.available', { size: available })}
        </span>
      </Meter>

      <Meter
        className={styles.cpu}
        value={cpu ?? 0}
        aria-label={t('crewLineup.host.cpu')}
        valueLabel={
          cpu === null
            ? t('crewLineup.host.cpuUnknown')
            : t('crewLineup.host.cpuMeter', { percent: cpu })
        }
      >
        <span className={styles.label} aria-hidden="true">
          {t('crewLineup.host.cpu')}
        </span>
        <Track percent={cpu ?? 0} />
        <span className={styles.figure} data-short="" aria-hidden="true">
          {cpu === null ? DASH : t('crewLineup.quota.percent', { percent: cpu })}
        </span>
      </Meter>

      <dl className={styles.counts}>
        <Count label={t('crewLineup.host.agents')} value={data?.agentsRunning ?? DASH} />
        <Count
          label={t('crewLineup.host.waiting')}
          value={data ? waiting : DASH}
          isWarn={waiting > 0}
        />
      </dl>

      <InfoTip label={t('crewLineup.host.about', { place })}>
        <span>{t('crewLineup.host.total', { total, reserve })}</span>
        <span>{t('crewLineup.host.why')}</span>
      </InfoTip>
    </section>
  );
}
