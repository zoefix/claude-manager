import { useMutationState } from '@tanstack/react-query';
import { usePendingInstancePatch } from '@/features/accounts/settings/usePendingInstancePatch';
import { canSyncConversations } from '@/features/claudeChat/provider';
import { usePreferences } from '@/ipc/queries';
import type {
  ConversationSyncProblem,
  ConversationSyncStatus,
  InstanceState,
  InstanceView,
  PreferencesPatch,
} from '@/ipc/types';

/**
 * Where an account's conversations live (`docs/conversation-sync.md`): shared with the others
 * and this computer, waiting for its Linux, only in its own Linux because sync failed or was
 * turned off, or held back because sync is off for everyone.
 */
export type AccountSync =
  | { kind: 'paused' }
  | { kind: 'off' }
  | { kind: 'starting' }
  | { kind: 'stopped' }
  | {
      kind: 'syncing';
      /** Projects whose conversations it sees; `null` until counted. */
      projects: number | null;
      /** Only a move of its earlier conversations that did not finish; sync itself works. */
      problem: ConversationSyncProblem | null;
      detail: string | null;
    }
  | { kind: 'failed'; problem: ConversationSyncProblem | null; detail: string | null };

/**
 * The switches come first and move at once, the switch for everyone before the account's own;
 * then whether its Linux runs, as the account list knows it; then what the daemon last said.
 */
export function accountSync(
  isOnForAll: boolean,
  isOnForAccount: boolean,
  linux: InstanceState['kind'],
  status: ConversationSyncStatus | undefined,
): AccountSync {
  if (!isOnForAll) return { kind: 'paused' };
  if (!isOnForAccount) return { kind: 'off' };
  if (linux === 'starting') return { kind: 'starting' };
  if (linux !== 'running') return { kind: 'stopped' };
  if (status?.state === 'failed') {
    return { kind: 'failed', problem: status.problem, detail: status.error };
  }
  // Before the daemon has caught up with a switch just turned on, it may still say off.
  const isSyncing = status?.state === 'syncing';
  return {
    kind: 'syncing',
    projects: isSyncing ? status.projects : null,
    problem: isSyncing ? status.problem : null,
    detail: isSyncing ? status.error : null,
  };
}

/** The switch for every account, moved at once while the change is on its way. */
export function useSyncForAll(): boolean | undefined {
  const { data: preferences } = usePreferences();
  const pending = useMutationState({
    filters: { mutationKey: ['prefs.update'], status: 'pending' },
    select: (mutation) => (mutation.state.variables as PreferencesPatch).conversationSync,
  });
  const latest = pending.findLast((value) => typeof value === 'boolean');
  return latest ?? preferences?.conversationSync;
}

/** Each account's own switch, moved at once the same way. */
export function useSyncForAccount(): (view: InstanceView) => boolean {
  const pendingPatch = usePendingInstancePatch();
  return (view) =>
    pendingPatch(view.instance.id).syncHostSessions ?? view.instance.syncHostSessions;
}

/** Whether this account's conversations are the shared ones right now; unknown counts as no. */
export function useIsSyncing(view: InstanceView | undefined): boolean {
  const { data: preferences } = usePreferences();
  if (!view || !canSyncConversations(view.instance)) return false;
  return Boolean(preferences?.conversationSync && view.instance.syncHostSessions);
}
