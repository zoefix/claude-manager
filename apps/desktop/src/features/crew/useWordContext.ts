import { useMemo } from 'react';
import { useCrewOpenTasks, useCrewPause } from '@/ipc/crewQueries';
import type { CrewProject, CrewTask } from '@/ipc/types';
import type { WordContext } from './model/taskWords';
import { useWhen } from './useWhen';
import { useWorkers } from './useWorkers';

const NO_TASKS: readonly CrewTask[] = [];

/** What a task's line takes from the rest of its project. */
export function useWordContext(project: CrewProject): WordContext {
  const { data: tasks = NO_TASKS } = useCrewOpenTasks(project.id);
  const { workerFor } = useWorkers();
  const { data: pause } = useCrewPause();
  const { clock } = useWhen();
  const isPaused = pause?.paused === true;
  const context = useMemo(() => {
    const titles = new Map(tasks.map((task) => [task.id, task.title]));
    const names = new Map(tasks.map((task) => [task.id, task.memberName]));
    return {
      titleOf: (task: string) => titles.get(task),
      memberNameOf: (task: string) => names.get(task),
      memberOf: (member: string | undefined) => project.members.find((each) => each.id === member),
      workerOf: ({ worker, member }: Pick<CrewTask, 'worker' | 'member'>) => {
        const engine = project.members.find((each) => each.id === member)?.engine;
        return workerFor({ worker, ...(engine ? { engine } : {}) });
      },
      isPaused,
    };
  }, [tasks, project.members, workerFor, isPaused]);
  return { ...context, clock };
}
