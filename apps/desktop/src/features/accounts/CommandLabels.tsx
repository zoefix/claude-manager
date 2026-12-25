import type { InstanceView } from '@/ipc/types';
import { commandsOf } from './accountCommands';
import styles from './CommandLabels.module.css';

/**
 * What opens an account in the terminal, beside its name. Several leave their room to the name
 * together, where the line around them is marked `data-short`.
 */
export function CommandLabels({ view }: { view: InstanceView }) {
  const labels = commandsOf(view).map(({ provider, command }) => (
    <span key={provider} className={styles.command}>
      {command}
    </span>
  ));
  return labels.length > 1 ? <span className={styles.several}>{labels}</span> : labels;
}
