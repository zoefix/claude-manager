import { useMediaQuery } from '@/lib/useMediaQuery';
import { WAVE_BARS } from './capsuleModel';
import styles from './Waveform.module.css';

const FLOOR = 0.12;
/** Under reduced motion nothing travels: one still shape whose strength follows the voice. */
const STILL = Array.from({ length: WAVE_BARS }, (_, index) => {
  const middle = (WAVE_BARS - 1) / 2;
  const distance = Math.abs(index - middle) / middle;
  return 0.22 + 0.5 * (1 - distance ** 2) * (0.75 + 0.25 * Math.cos(index * 1.3));
});

/** A level's bar height, 0–1: quiet speech still shows, a shout does not fill the pill flat. */
export function barHeight(level: number): number {
  return FLOOR + (1 - FLOOR) * Math.min(1, Math.max(0, level) ** 0.8 * 1.05);
}

/** The recent levels as bars moving right to left, the newest at the end. */
export function Waveform({ levels }: { levels: readonly number[] }) {
  const isCalm = useMediaQuery('(prefers-reduced-motion: reduce)');
  const latest = levels.at(-1) ?? 0;
  const heights = isCalm
    ? STILL
    : Array.from({ length: WAVE_BARS }, (_, index) => {
        const level = levels[levels.length - WAVE_BARS + index];
        return level === undefined ? FLOOR : barHeight(level);
      });
  return (
    <span
      className={styles.wave}
      data-calm={isCalm || undefined}
      style={isCalm ? { opacity: 0.4 + 0.6 * Math.min(1, latest) } : undefined}
      aria-hidden="true"
    >
      {heights.map((height, index) => (
        <span
          // biome-ignore lint/suspicious/noArrayIndexKey: bars stay in their places; levels move through them.
          key={index}
          className={styles.bar}
          style={{ transform: `scaleY(${height.toFixed(3)})` }}
        />
      ))}
    </span>
  );
}
