// Whose agent a new conversation in a folder is with when nobody says: whom the person chose there
// last, as long as the account has them, else the account's own.
import type { InstanceId, Provider } from '@/ipc/types';
import { defaultProvider, type ProvidersOfAccount, providersOf } from '../provider';
import { readFolderPrefs, rememberFolderPrefs, useFolderPrefs } from './folderPrefs';

type Account = ProvidersOfAccount & { id: InstanceId };

/** `cwd` is left out where the folder is yet to be made or chosen. */
export function providerToStart(account: Account, cwd: string | undefined): Provider {
  const chosen = cwd === undefined ? undefined : readFolderPrefs(account.id, cwd).provider;
  return providersOf(account).find((provider) => provider === chosen) ?? defaultProvider(account);
}

/** The same, for what names it before anything opens. */
export function useProviderToStart(account: Account, cwd: string | undefined): Provider {
  return useFolderPrefs(() => providerToStart(account, cwd));
}

/** The person chose `provider` for a conversation in `cwd`. */
export function rememberProvider(instance: InstanceId, cwd: string, provider: Provider): void {
  rememberFolderPrefs(instance, cwd, { provider });
}
