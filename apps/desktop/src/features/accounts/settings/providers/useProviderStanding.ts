import { useEffect } from 'react';
import { useTranslation } from 'react-i18next';
import { awaitsCodexSignIn, codexStage } from '@/features/codexAccount/codexModel';
import { useAuthorizations } from '@/features/engines/authorizations';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { InstanceView, Provider } from '@/ipc/types';
import { type ProviderStanding, providerStanding } from './providerStanding';

/** What has the background service look again at who is signed in, and when there is an answer. */
const READS: Record<
  Provider,
  { method: 'engine.refresh' | 'codex.refresh'; canTell: (view: InstanceView) => boolean }
> = {
  claude: { method: 'engine.refresh', canTell: () => true },
  codex: {
    method: 'codex.refresh',
    canTell: (view) => awaitsCodexSignIn(view) || codexStage(view) === 'signedIn',
  },
};

/**
 * Has the background service look at who is signed in to one agent of a running account, once for
 * the place on screen that says so: somebody may have signed in or out in a terminal inside Linux.
 */
export function useFreshSignIn(view: InstanceView, provider: Provider): void {
  const client = useDaemon();
  const { id } = view.instance;
  const { method, canTell } = READS[provider];
  const isReadable = view.status.state.kind === 'running' && canTell(view);
  useEffect(() => {
    if (isReadable) void client.call(method, { instance: id }).catch(() => {});
  }, [client, id, method, isReadable]);
}

/** How one agent of the account stands, as it changes. */
export function useProviderStanding(view: InstanceView, provider: Provider): ProviderStanding {
  const { t } = useTranslation();
  const authorizations = useAuthorizations();
  return providerStanding(t, { view, authorizations }, provider);
}
