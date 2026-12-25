import { useEffect, useRef } from 'react';
import { readsQuotaWhenAsked } from '@/features/claudeChat/provider';
import { canAskQuota } from '@/features/quota/useFreshQuota';
import { useDaemon } from '@/ipc/DaemonProvider';
import { useInstances } from '@/ipc/queries';
import type { CrewWorker, InstanceId } from '@/ipc/types';
import { usePageActive } from '@/lib/pageVisibility';
import { useNow } from '@/lib/useFormat';
import { accountOf, providerOfWorker } from './model/workers';

/** As often as the daemon reads it by itself while somebody works. */
const OLD_AFTER_MS = 10 * 60_000;

function isOld({ windows = [] }: CrewWorker, now: number): boolean {
  const readAt = windows.map(({ observedAt }) => Date.parse(observedAt));
  return now - Math.max(0, ...readAt) >= OLD_AFTER_MS;
}

/**
 * Has what `workers` have used read anew where that is old, while they are listed to choose from:
 * of some it is only read when somebody asks, which keeps their programs up for minutes. The
 * daemon tells of a new reading with the workers.
 */
export function useFreshWorkers(workers: readonly CrewWorker[] | undefined, isListed = true): void {
  const client = useDaemon();
  const { data: views } = useInstances();
  const isInFront = usePageActive();
  const isLooked = isListed && isInFront;
  const now = useNow(60_000, isLooked);
  const askedAt = useRef(new Map<InstanceId, number>());
  const old = (isLooked ? (workers ?? []) : []).flatMap((worker) => {
    if (!readsQuotaWhenAsked(providerOfWorker(worker.worker)) || !isOld(worker, now)) return [];
    const account = accountOf(worker.worker);
    const view = views?.find(({ instance }) => instance.id === account);
    return view && canAskQuota(view) ? [view.instance.id] : [];
  });
  const due = old.join(' ');
  useEffect(() => {
    for (const instance of due.split(' ').filter(Boolean)) {
      // One that did not answer is not asked on and on.
      if (now - (askedAt.current.get(instance) ?? 0) < OLD_AFTER_MS) continue;
      askedAt.current.set(instance, now);
      // What was read last stays, with its time.
      client.call('codex.refresh', { instance }).catch(() => {});
    }
  }, [client, due, now]);
}
