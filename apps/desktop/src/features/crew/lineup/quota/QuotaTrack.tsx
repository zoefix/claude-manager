import { type QuotaTrackProps, QuotaTrack as Track } from '@/features/quota/QuotaTrack';
import { classNames } from '@/ui/classNames';
import styles from './QuotaTrack.module.css';

/** One window's bar, in the greys of 協作's own cards. */
export function QuotaTrack({ bar, className }: QuotaTrackProps) {
  return <Track bar={bar} className={classNames(styles.track, className)} />;
}
