import type { Provider } from '@/ipc/types';
import { ProviderIcon } from './ProviderIcon';
import styles from './ProviderTag.module.css';
import { providerName } from './provider';

/** Whose agent a conversation is with, beside its title; whom to name is `namedInList`'s to say. */
export function ProviderTag({
  provider,
  title,
}: {
  provider: Provider | null;
  /** Said on hover, where its name may give way to its mark. */
  title?: string;
}) {
  return (
    provider && (
      <span className={styles.tag} title={title}>
        <ProviderIcon provider={provider} isTinted />
        {providerName(provider)}
      </span>
    )
  );
}
