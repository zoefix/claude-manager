import type { TFunction } from 'i18next';
import type { SignOut } from '@/features/accounts/settings/providers/SignOutDialog';
import type { ClaudeEngine, InstanceView } from '@/ipc/types';
import { enginesOf } from './engineModel';
import { engineWho } from './engineText';

/** Leaving one of the two sign-ins Claude's conversations work with; the other one stays. */
export function engineSignOut(t: TFunction, view: InstanceView, engine: ClaudeEngine): SignOut {
  const { id: instance } = view.instance;
  const email = engineWho(t, enginesOf(view.status)[engine]) ?? '';
  const isCli = engine === 'cli';
  return {
    label: t(isCli ? 'engine.action.signOutCli' : 'engine.action.revoke'),
    title: t(isCli ? 'engine.revoke.titleCli' : 'engine.revoke.titleDesktop', { email }),
    body: t(isCli ? 'engine.revoke.bodyCli' : 'engine.revoke.bodyDesktop'),
    send: (client) => client.call('engine.signOut', { instance, engine }),
  };
}
