import tints from '@/features/claudeChat/ProviderIcon.module.css';
import type { Provider } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import styles from './ProviderLight.module.css';

/**
 * An agent's color falling on the top of what is its own, from the edge down. It fills its
 * positioned parent, behind everything there.
 */
export function ProviderLight({ provider, isOn = true }: { provider: Provider; isOn?: boolean }) {
  return (
    <span
      className={classNames(styles.light, tints[provider])}
      data-off={!isOn || undefined}
      aria-hidden="true"
    />
  );
}
