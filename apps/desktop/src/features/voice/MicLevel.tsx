import { useRef } from 'react';
import { usePageSeen } from '@/lib/pageVisibility';
import { useMediaQuery } from '@/lib/useMediaQuery';
import styles from './MicLevel.module.css';

/** How tall each bar stands against the others: the middle ones carry the voice. */
const WEIGHTS = [0.6, 1, 0.82, 0.5] as const;
/** Where they rest under reduced motion, where only their strength changes. */
const STILL = [0.42, 0.78, 0.62, 0.34] as const;
const FLOOR = 0.16;

/** Each bar's height, 0–1, for a level: alive with the voice, never flat while it is heard. */
export function micBars(level: number, elapsedMs: number): number[] {
  const loud = Math.min(1, Math.max(0, level)) ** 0.75;
  return WEIGHTS.map((weight, index) => {
    const sway = 0.78 + 0.22 * Math.sin(elapsedMs / 95 + index * 1.9);
    return FLOOR + (1 - FLOOR) * Math.min(1, loud * weight * sway * 1.15);
  });
}

/** The microphone's level as four bars in the button, following the voice. */
export function MicLevel({ level, elapsedMs }: { level: number; elapsedMs: number }) {
  const isCalm = useMediaQuery('(prefers-reduced-motion: reduce)');
  const isSeen = usePageSeen();
  // Nobody looks: the bars wait where they were rather than redraw the window.
  const held = useRef({ level, elapsedMs });
  if (isSeen) held.current = { level, elapsedMs };
  const shown = held.current;
  const heights = isCalm ? STILL : micBars(shown.level, shown.elapsedMs);
  return (
    <span
      className={styles.level}
      data-calm={isCalm || undefined}
      style={isCalm ? { opacity: 0.45 + 0.55 * Math.min(1, shown.level) } : undefined}
      aria-hidden="true"
    >
      {heights.map((height, index) => (
        <span
          // biome-ignore lint/suspicious/noArrayIndexKey: four bars in fixed places.
          key={index}
          className={styles.bar}
          style={{ transform: `scaleY(${height.toFixed(3)})` }}
        />
      ))}
    </span>
  );
}
