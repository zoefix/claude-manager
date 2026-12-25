import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { providerName } from '@/features/claudeChat/provider';
import type { InstanceView, Provider } from '@/ipc/types';
import { SettingsGroup } from '@/ui/SettingsGroup';
import styles from './ProviderCard.module.css';
import { ProviderFace } from './ProviderFace';
import { ProviderLight } from './ProviderLight';
import { useFreshSignIn, useProviderStanding } from './useProviderStanding';

/** An account's only agent: a card under its own head, with nothing to switch to. */
export function ProviderCard({
  view,
  provider,
  action,
  children,
}: {
  view: InstanceView;
  provider: Provider;
  /** At the end of the head. */
  action: ReactNode;
  /** Its settings, which begin with the head. */
  children: (head: ReactNode) => ReactNode;
}) {
  const { t } = useTranslation();
  useFreshSignIn(view, provider);
  const standing = useProviderStanding(view, provider);
  const name = providerName(provider);
  return (
    <section
      aria-label={t('accountSettings.provider.standing', { name, state: standing.state.text })}
    >
      <SettingsGroup>
        {children(
          <header className={styles.head}>
            <ProviderLight provider={provider} />
            <ProviderFace provider={provider} name={<h2>{name}</h2>} standing={standing} isLive />
            {action}
          </header>,
        )}
      </SettingsGroup>
    </section>
  );
}
