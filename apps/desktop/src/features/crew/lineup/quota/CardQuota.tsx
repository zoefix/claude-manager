import { Fragment } from 'react';
import { useTranslation } from 'react-i18next';
import {
  noteShort,
  runOutShort,
  spanWords,
  valueWords,
  windowLabel,
} from '@/features/quota/barWords';
import { type CardWindows, type QuotaBar, runsOutSoon } from '@/features/quota/quotaBars';
import { useFormat } from '@/lib/useFormat';
import styles from './CardQuota.module.css';
import { QuotaTrack } from './QuotaTrack';

/** When the window runs out at this rate, before it resets; amber within the hour. */
function RunOut({ bar, now }: { bar: QuotaBar; now: number }) {
  const { t } = useTranslation();
  const words = runOutShort(t, bar, now);
  if (!words) return null;
  return (
    <span className={styles.runOut} data-soon={runsOutSoon(bar, now) || undefined} data-fits="">
      {words}
    </span>
  );
}

function Column({ bar, now, isBare }: { bar: QuotaBar; now: number; isBare: boolean }) {
  const { t } = useTranslation();
  const format = useFormat();
  return (
    <span className={styles.window} data-tone={bar.tone} data-stale={bar.isStale || undefined}>
      <span className={styles.head}>
        <span className={styles.label} data-fits="">
          {isBare ? spanWords(t, bar.span) : windowLabel(t, bar)}
        </span>
        <span className={styles.value}>{valueWords(t, bar)}</span>
      </span>
      <QuotaTrack bar={bar} className={styles.gauge} />
      <span className={styles.reset} data-fits="">
        {noteShort(t, bar, now, format.locale, (at) => format.relative(at, now))}
      </span>
      <RunOut bar={bar} now={now} />
    </span>
  );
}

/**
 * A card's usage: its short and long windows side by side with when each resets, and any other
 * window nearly full below them; under a window that runs out before it resets at this rate,
 * about when. A stale reading is all grey and says when it was read where its reset would be.
 * Decorative: the card's name says it.
 */
export function CardQuota({ windows, now }: { windows: CardWindows; now: number }) {
  const { t } = useTranslation();
  if (windows.main.length === 0) return null;
  const [first, second] = windows.main;
  // Both of one model group: named once over the two, so neither label is cut short.
  const group = first && second && first.name === second.name ? first.name : null;
  return (
    <span className={styles.quota} aria-hidden="true">
      {group && (
        <span
          className={styles.group}
          data-fits=""
          data-stale={windows.main.every((bar) => bar.isStale) || undefined}
        >
          {group}
        </span>
      )}
      <span className={styles.columns}>
        {windows.main.map((bar) => (
          <Column key={bar.key} bar={bar} now={now} isBare={group !== null} />
        ))}
      </span>
      {windows.extra.map((bar) => (
        <Fragment key={bar.key}>
          <span className={styles.line} data-tone={bar.tone} data-stale={bar.isStale || undefined}>
            <span className={styles.label} data-fits="">
              {windowLabel(t, bar)}
            </span>
            <QuotaTrack bar={bar} />
            <span className={styles.value}>{valueWords(t, bar)}</span>
          </span>
          <RunOut bar={bar} now={now} />
        </Fragment>
      ))}
    </span>
  );
}
