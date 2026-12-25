import type { Provider } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import { ProviderIcon } from './ProviderIcon';
import tints from './ProviderIcon.module.css';
import styles from './ProviderTile.module.css';

/** An agent's mark on a square in a light tint of its color, at the head of what is about it. */
export function ProviderTile({ provider }: { provider: Provider }) {
  return (
    <span className={classNames(styles.tile, tints[provider])} aria-hidden="true">
      <ProviderIcon provider={provider} />
    </span>
  );
}
