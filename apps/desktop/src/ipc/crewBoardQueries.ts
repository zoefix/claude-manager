// A goal's board (docs/crew-board.md): threads by page and filter, one thread, and what the
// person does on it. `crewEvents.ts` keeps them current; each answer goes into the cache at once.
import {
  keepPreviousData,
  useInfiniteQuery,
  useQuery,
  useQueryClient,
} from '@tanstack/react-query';
import { applyThreads } from './crewEvents';
import { useDaemon } from './DaemonProvider';
import { useDaemonMutation } from './mutations';
import { queryKeys } from './queryKeys';
import type { CrewBoardFilter, CrewThread } from './types';

/** A goal's threads, the latest active first, a page at a time, with its pinned decisions. */
export function useCrewBoard(goal: string, filter: CrewBoardFilter = {}, isWanted = true) {
  const client = useDaemon();
  const kind = filter.kind ?? '';
  const member = filter.member ?? '';
  return useInfiniteQuery({
    queryKey: queryKeys.crewBoard(goal, kind, member),
    queryFn: ({ pageParam }) =>
      client.call('crew.board', {
        goal,
        ...(kind || member
          ? {
              filter: {
                ...(filter.kind ? { kind: filter.kind } : {}),
                ...(member ? { member } : {}),
              },
            }
          : {}),
        ...(pageParam ? { after: pageParam } : {}),
      }),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (page) => page.next,
    enabled: isWanted && goal !== '',
    // The threads shown stay while another filter is read.
    placeholderData: keepPreviousData,
  });
}

export function useCrewThread(thread: string, isWanted = true) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.crewThread(thread),
    queryFn: () => client.call('crew.thread', { thread }),
    enabled: isWanted && thread !== '',
  });
}

type ThreadStep = 'crew.boardPost' | 'crew.boardSettle' | 'crew.boardWake';

/** Posts, settles a thread, or wakes the task asked in it. */
export function useCrewThreadStep<M extends ThreadStep>(method: M) {
  const client = useQueryClient();
  return useDaemonMutation(method, {
    onSuccess(answer) {
      const thread = answer as CrewThread;
      client.setQueryData(queryKeys.crewThread(thread.id), thread);
      applyThreads(client, thread.goal, [thread]);
    },
  });
}
