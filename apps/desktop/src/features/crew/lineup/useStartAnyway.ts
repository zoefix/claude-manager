// 「仍要開始」: a nearly full sign-in holds new starts until its window resets, or the person
// says to start anyway (`crew.endRest`).
import { useQueryClient } from '@tanstack/react-query';
import { useDaemonMutation } from '@/ipc/mutations';
import { queryKeys } from '@/ipc/queryKeys';
import type { EndTeamRest, TeamMemberRef } from '@/ipc/types';
import { useRefusal } from '../useRefusal';

/** Who `crew.endRest` is about. */
export function restTarget(worker: TeamMemberRef): EndTeamRest {
  if ('account' in worker) return { helper: worker.account };
  if ('codex' in worker) return { codex: worker.codex };
  return { agent: worker.agent };
}

function isAbout({ helper, codex, agent }: EndTeamRest, worker: TeamMemberRef): boolean {
  if ('account' in worker) return helper === worker.account;
  if ('codex' in worker) return codex === worker.codex;
  return agent !== undefined && agent === worker.agent;
}

export function useStartAnyway() {
  const queryClient = useQueryClient();
  const refuse = useRefusal();
  const end = useDaemonMutation('crew.endRest', {
    onSuccess: (workers) => {
      queryClient.setQueryData(queryKeys.crewWorkers, workers);
      // A day's page says which sign-ins hold new starts.
      void queryClient.invalidateQueries({ queryKey: ['crewDigest'] });
    },
    onError: refuse,
  });
  const pending = end.isPending ? end.variables : undefined;
  return {
    start: (worker: TeamMemberRef) => end.mutate(restTarget(worker)),
    isStarting: (worker: TeamMemberRef) => pending !== undefined && isAbout(pending, worker),
  };
}
