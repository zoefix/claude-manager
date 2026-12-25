import { Plus } from 'lucide-react';
import { type ComponentType, useId } from 'react';
import { useTranslation } from 'react-i18next';
import { PROVIDERS, providerName, providersOf } from '@/features/claudeChat/provider';
import { AboutCodex } from '@/features/codexAccount/AboutCodex';
import { useCodexSupport } from '@/features/codexAccount/useCodexSupport';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import { useInstanceMutation } from '@/ipc/mutations';
import type { InstanceView, Provider } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import styles from './AddProviders.module.css';

/** What is worth knowing of one before it is added, beyond whose it is. */
const ABOUT: Partial<Record<Provider, ComponentType>> = { codex: AboutCodex };

/** Those the account does not have and the background service can run. */
function useMissingProviders({ instance }: InstanceView): readonly Provider[] {
  const runs: Record<Provider, boolean> = { claude: true, codex: useCodexSupport() };
  const there = providersOf(instance);
  return PROVIDERS.filter((provider) => runs[provider] && !there.includes(provider));
}

/** 「再裝一家」, one quiet line: the agents an account could have as well, and adding each. */
export function AddProviders({
  view,
  onAdded,
}: {
  view: InstanceView;
  onAdded: (provider: Provider) => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const titleId = useId();
  const missing = useMissingProviders(view);
  const add = useInstanceMutation('instance.addProvider', {
    onSuccess: (_, { provider }) => onAdded(provider),
  });
  const { id } = view.instance;
  const adding = add.isPending ? add.variables.provider : null;
  const [first, ...others] = missing;
  if (!first) return null;
  return (
    <section className={styles.add} aria-labelledby={titleId}>
      <span className={styles.slot} aria-hidden="true">
        <Plus />
      </span>
      <div className={styles.words}>
        <h2 id={titleId} className={styles.title}>
          {t('accountSettings.provider.add.title')}
        </h2>
        <p className={styles.names}>
          {others.length > 0
            ? format.list(missing.map(providerName))
            : t('accountSettings.provider.add.one', {
                name: providerName(first),
                about: t(`accountSettings.provider.about.${first}`),
              })}
          {missing.map((provider) => {
            const About = ABOUT[provider];
            return About && <About key={provider} />;
          })}
        </p>
      </div>
      <div className={styles.buttons}>
        {missing.map((provider) => (
          <Button
            key={provider}
            size="small"
            isPending={adding === provider}
            isDisabled={adding !== null && adding !== provider}
            onPress={() => add.mutate({ instance: id, provider })}
          >
            {t('accountSettings.provider.add.button', { name: providerName(provider) })}
          </Button>
        ))}
      </div>
      {add.error && (
        <div className={styles.error}>
          <ErrorNotice error={toApiError(add.error)} instanceId={id} />
        </div>
      )}
    </section>
  );
}
