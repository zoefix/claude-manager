import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { getUiPreferences, rememberSettingsProvider } from '@/app/uiPreferences';
import { providersOf } from '@/features/claudeChat/provider';
import { useAuthorizations } from '@/features/engines/authorizations';
import type { InstanceView, Provider } from '@/ipc/types';
import { useAskedForProvider } from '../../accountSettingsNavigation';
import { providerStanding } from './providerStanding';

/**
 * Whose settings are shown of an account with several agents: the one somebody came for, else the
 * one the person chose last, else the first there is something to see to with. That is decided
 * when the settings open: nothing that happens meanwhile takes a card away from under the person.
 */
export function useShownProvider(view: InstanceView): {
  shown: Provider;
  /** The person's own choice, which is kept for the next time. */
  choose: (provider: Provider) => void;
} {
  const { t } = useTranslation();
  const authorizations = useAuthorizations();
  const { id } = view.instance;
  const providers = providersOf(view.instance);
  const asked = useAskedForProvider();
  const [heard, setHeard] = useState(asked);
  const [chosen, setChosen] = useState(() => {
    const last = getUiPreferences().settingsProvider[id];
    return (
      asked?.provider ??
      providers.find((provider) => provider === last) ??
      providers.find(
        (provider) => !providerStanding(t, { view, authorizations }, provider).isSettled,
      )
    );
  });
  if (asked !== heard) {
    setHeard(asked);
    if (asked) setChosen(asked.provider);
  }
  return {
    shown: providers.find((provider) => provider === chosen) ?? providers[0] ?? 'claude',
    choose: (provider) => {
      setChosen(provider);
      rememberSettingsProvider(id, provider);
    },
  };
}
