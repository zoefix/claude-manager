import { useQueryClient } from '@tanstack/react-query';
import { useEffect } from 'react';
import { codexStage, codexStatusOf } from '@/features/codexAccount/codexModel';
import { useDaemon } from '@/ipc/DaemonProvider';
import { useInstanceQuota } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { InstanceQuota, InstanceView } from '@/ipc/types';
import { usePageActive } from '@/lib/pageVisibility';
import { useNow } from '@/lib/useFormat';

/** As often as the daemon reads it by itself while Codex works. */
const ASK_AFTER_MS = 10 * 60_000;

/** Whether somebody can be asked for a newer reading: Claude tells of its own as it works. */
export function canAskQuota(view: InstanceView): boolean {
  const { signIn } = codexStatusOf(view);
  const isOnPlan = signIn.kind === 'signedIn' && !signIn.isKey;
  return view.status.state.kind === 'running' && codexStage(view) === 'signedIn' && isOnPlan;
}

const isOld = ({ codex }: InstanceQuota, now: number) =>
  !codex?.readAt || now - Date.parse(codex.readAt) >= ASK_AFTER_MS;

/**
 * Has the quota of `view`'s Codex read anew once it is old, while the window is in front. It takes
 * one account and never a list: each Codex that is asked keeps its service up for minutes, and
 * with it a good deal of this computer's memory.
 */
export function useFreshQuota(view: InstanceView | null): void {
  const client = useDaemon();
  const queries = useQueryClient();
  const isInFront = usePageActive();
  const looked = isInFront && view !== null && canAskQuota(view) ? view.instance.id : null;
  const { data } = useInstanceQuota(looked, true);
  const now = useNow(60_000, looked !== null);
  const due = data && isOld(data, now) ? looked : null;
  useEffect(() => {
    if (due === null) return;
    client.call('codex.refresh', { instance: due }).then(
      () => queries.invalidateQueries({ queryKey: queryKeys.quota(due) }),
      // What was read last stays, with its time.
      () => {},
    );
  }, [client, queries, due]);
}
