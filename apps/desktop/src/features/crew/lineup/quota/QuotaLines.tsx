import { Meter } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import {
  meterSentence,
  noteShort,
  runOutLong,
  sourceWords,
  valueWords,
  windowLabel,
} from '@/features/quota/barWords';
import { barsOf, type QuotaBar, runsOutSoon } from '@/features/quota/quotaBars';
import type { CrewWorker, HostAgent } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { useFormat, useNow } from '@/lib/useFormat';
import { InfoTip } from '../../ui/InfoTip';
import { agentReadingOf, readsBrowserCookies } from './agentReading';
import styles from './QuotaLines.module.css';
import { QuotaTrack } from './QuotaTrack';

function Line({ bar, now }: { bar: QuotaBar; now: number }) {
  const { t } = useTranslation();
  const format = useFormat();
  const relative = (at: number) => format.relative(at, now);
  const runOut = runOutLong(t, bar, now);
  return (
    <Meter
      className={styles.line}
      data-tone={bar.tone}
      data-stale={bar.isStale || undefined}
      value={bar.percent ?? 0}
      aria-label={windowLabel(t, bar)}
      valueLabel={meterSentence(t, bar, now, format.locale, relative)}
    >
      <span className={styles.label} aria-hidden="true">
        {windowLabel(t, bar)}
      </span>
      <QuotaTrack bar={bar} />
      <span className={styles.value} aria-hidden="true">
        {valueWords(t, bar)}
      </span>
      <span className={styles.reset} aria-hidden="true">
        {noteShort(t, bar, now, format.locale, relative)}
      </span>
      {runOut && (
        <span
          className={styles.runOut}
          data-soon={runsOutSoon(bar, now) || undefined}
          aria-hidden="true"
        >
          {runOut}
        </span>
      )}
    </Meter>
  );
}

/**
 * Every usage window of a worker, a line each; a stale one all grey, saying when it was read
 * where its reset would be, and under one that runs out before it resets at this rate, about
 * when. Where the numbers came from is behind the ⓘ, and for an agent read through its vendor,
 * whose sign-in asked (Qoder's may make macOS ask for the keychain).
 */
export function QuotaLines({
  worker,
  agent,
}: {
  worker: CrewWorker | null | undefined;
  agent?: HostAgent;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const now = useNow(15_000);
  const bars = barsOf(worker, now);
  const isVendor = agentReadingOf(agent) === 'vendor';
  if (bars.length === 0 && !isVendor) return null;
  const sources = [...new Set(bars.flatMap((bar) => (bar.source ? [bar.source] : [])))];
  const tip = [
    ...(sources.length > 0 ? [format.list(sources.map((source) => sourceWords(t, source)))] : []),
    ...(bars.length > 0
      ? [
          t('quota.read', {
            time: format.relative(Math.min(...bars.map((bar) => bar.observedAt)), now),
          }),
        ]
      : []),
    ...(bars.some((bar) => bar.isStale) ? [t('crewLineup.quota.staleNote')] : []),
    ...(isVendor ? [t('crewLineup.quota.vendor', { name: worker?.name ?? '' })] : []),
    ...(readsBrowserCookies(agent) && !isWindows() ? [t('crewLineup.quota.qoder')] : []),
  ];
  return (
    <div className={styles.quota}>
      {bars.length === 0 && <span className={styles.none}>{t('crewLineup.quota.none')}</span>}
      {bars.map((bar) => (
        <Line key={bar.key} bar={bar} now={now} />
      ))}
      <InfoTip label={t('crewLineup.quota.about')} className={styles.about}>
        {tip.map((part) => (
          <span key={part}>{part}</span>
        ))}
      </InfoTip>
    </div>
  );
}
