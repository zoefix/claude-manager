import { useMemo } from 'react';
import { enginesOf, resolveEngine } from '@/features/engines/engineModel';
import { useCrewWorkers } from '@/ipc/crewQueries';
import { useInstances } from '@/ipc/queries';
import type { ClaudeEngine, CrewMember, CrewWorker, TeamMemberRef } from '@/ipc/types';
import { workerAs } from './model/engines';
import { accountOf, hasEngines, workerOf } from './model/workers';

type EngineOf = (worker: TeamMemberRef, choice: ClaudeEngine | undefined) => ClaudeEngine;

/** The engine an account's Claude works with: the card's choice, else the account's own. */
export function useEngineOf(): EngineOf {
  const { data: instances } = useInstances();
  return useMemo(() => {
    const views = new Map(instances?.map((view) => [view.instance.id, view]));
    return (worker, choice) => {
      const account = hasEngines(worker) ? accountOf(worker) : undefined;
      const view = account ? views.get(account) : undefined;
      if (!view) return choice ?? 'cli';
      return resolveEngine(enginesOf(view.status), choice, view.instance.engine);
    };
  }, [instances]);
}

/** Every account and agent as it is now, an account by the engine it works with itself. */
export function useWorkers(): {
  workers: CrewWorker[] | undefined;
  /** A card's worker, by the card's engine; `undefined` while not read, `null` once gone. */
  workerFor: (member: Pick<CrewMember, 'worker' | 'engine'>) => CrewWorker | null | undefined;
} {
  const { data } = useCrewWorkers();
  const engineOf = useEngineOf();
  return useMemo(
    () => ({
      workers: data?.map((worker) => workerAs(worker, engineOf(worker.worker, undefined))),
      workerFor: ({ worker: reference, engine }) => {
        const worker = workerOf(data, reference);
        return worker ? workerAs(worker, engineOf(reference, engine)) : worker;
      },
    }),
    [data, engineOf],
  );
}
