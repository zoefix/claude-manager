import type { CSSProperties } from 'react';
import { classNames } from '@/ui/classNames';
import styles from './QuotaTrack.module.css';
import type { QuotaBar } from './quotaBars';

/** Below this the fill would vanish into the track's rounded end; any use shows at least it. */
const LEAST_SHOWN = 3;

export interface QuotaTrackProps {
  bar: Pick<QuotaBar, 'percent' | 'tone' | 'isStale' | 'hasReset'>;
  /** May give the track greys of its own. */
  className?: string;
}

/**
 * One window's bar: the track, and the share used sliding in from the left. Amber when nearly
 * full, red at the limit, a faint grey whatever its tone when the reading is old, empty once the
 * window has reset. Decorative: the words beside it say the same.
 */
export function QuotaTrack({ bar, className }: QuotaTrackProps) {
  const used = bar.percent === null || bar.percent === 0 ? 0 : Math.max(LEAST_SHOWN, bar.percent);
  return (
    <span
      className={classNames(styles.track, className)}
      data-tone={bar.tone}
      data-stale={bar.isStale || undefined}
      data-reset={bar.hasReset || undefined}
      style={{ '--_used': `${used}%` } as CSSProperties}
      aria-hidden="true"
    >
      <span className={styles.fill} />
    </span>
  );
}
