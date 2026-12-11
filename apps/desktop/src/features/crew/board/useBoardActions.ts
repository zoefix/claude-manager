// What the person does on the board: post, settle a thread, wake a done task to answer, one at a
// time. Each says how it went; the answer goes into the cache as it comes (`crewBoardQueries`).
import { useQueryClient } from '@tanstack/react-query';
import { useRef, useState } from 'react';
import { useCrewThreadStep } from '@/ipc/crewBoardQueries';
import { queryKeys } from '@/ipc/queryKeys';
import type { CrewThread, PostCrewBoard, SettleCrewThread } from '@/ipc/types';
import { announce } from '@/ui/LiveRegion';
import { useBoardRefusal } from './useBoardRefusal';

export type BoardAction = 'post' | SettleCrewThread['to'] | 'wake';

export function useBoardActions() {
  const queryClient = useQueryClient();
  const refuse = useBoardRefusal();
  const posting = useCrewThreadStep('crew.boardPost');
  const settling = useCrewThreadStep('crew.boardSettle');
  const waking = useCrewThreadStep('crew.boardWake');
  const [running, setRunning] = useState<BoardAction | null>(null);
  const busy = useRef(false);

  async function run(
    action: BoardAction,
    call: () => Promise<unknown>,
    said: string,
  ): Promise<CrewThread | null> {
    if (busy.current) return null;
    busy.current = true;
    setRunning(action);
    try {
      const thread = (await call()) as CrewThread;
      // What waits for the person may have changed with it.
      void queryClient.invalidateQueries({ queryKey: queryKeys.crewInbox(thread.project) });
      if (said) announce(said);
      return thread;
    } catch (error) {
      refuse(error);
      return null;
    } finally {
      busy.current = false;
      setRunning(null);
    }
  }

  return {
    running,
    post: (params: PostCrewBoard, said = '') =>
      run('post', () => posting.mutateAsync(params), said),
    settle: (params: SettleCrewThread, said = '') =>
      run(params.to, () => settling.mutateAsync(params), said),
    wake: (thread: string, said = '') => run('wake', () => waking.mutateAsync({ thread }), said),
  };
}
