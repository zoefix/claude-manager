import type { ShownState } from './boardModel';
import styles from './StatePill.module.css';

/** How a thread stands, as a quiet capsule; the person's move in the resting ink. */
export function StatePill({ state, label }: { state: ShownState; label: string }) {
  return (
    <span className={styles.pill} data-state={state}>
      {label}
    </span>
  );
}
