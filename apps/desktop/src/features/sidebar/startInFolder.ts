// Starting a conversation in a folder of the list, from its row or its menu: whom it is with by
// itself, what offering it is called, and starting it.
import { useTranslation } from 'react-i18next';
import {
  providerToStart,
  rememberProvider,
  useProviderToStart,
} from '@/features/claudeChat/prefs/startProvider';
import { providerName, saidProvider } from '@/features/claudeChat/provider';
import { openTerminalTab } from '@/features/terminal/tabActions';
import { openBesideDesktop } from '@/features/workspace/besideDesktop';
import { useOfferedProviders } from '@/features/workspace/useOfferedProviders';
import type { InstanceView, Provider } from '@/ipc/types';

type Sides = Parameters<typeof openBesideDesktop>[0];

/** With `chosen`, whom the folder then keeps; else with whom the person chose there last. */
export function startInFolder(
  sides: Sides,
  { instance }: InstanceView,
  path: string,
  chosen?: Provider,
): void {
  const provider = chosen ?? providerToStart(instance, path);
  openBesideDesktop(sides, provider, () => {
    if (chosen) rememberProvider(instance.id, path, chosen);
    openTerminalTab(instance.slot, 'claude', path, { chat: true, ...saidProvider(provider) });
  });
}

/**
 * Whom a new conversation in the folder can be with, and what starting one is called: by the
 * agent's name where there are several.
 */
export function useStartsInFolder(view: InstanceView, path: string) {
  const { t } = useTranslation();
  const usual = useProviderToStart(view.instance, path);
  const providers = useOfferedProviders(view, usual);
  const nameOf = (provider: Provider) =>
    providers.length > 1
      ? t('sidebar.project.newWith', { name: providerName(provider) })
      : t('sidebar.project.new');
  return { providers, usual, nameOf };
}
