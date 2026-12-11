import { useEffect } from 'react';
import { useCrewOpenTasks, useCrewTask } from '@/ipc/crewQueries';
import type { CrewProject } from '@/ipc/types';
import { markSeen } from '../attention/seenStore';
import { noteRecent } from '../recentTasks';
import { useCrewNav } from '../useCrewNav';

/** The task the address names, wherever it is known, and what the page does on meeting it. */
export function useOpenTask(project: CrewProject, id: string | undefined, hasGoal: boolean) {
  const go = useCrewNav();
  const { data: open } = useCrewOpenTasks(project.id);
  const { data: detail, isError } = useCrewTask(id ?? null);
  const task = open?.find((each) => each.id === id) ?? detail?.task;
  const shown = id && task?.id === id ? task : undefined;
  // A link to another project's task moves the page there; one that names no goal opens its own.
  const owner = shown?.project;
  const goal = shown?.goal;
  useEffect(() => {
    if (owner && owner !== project.id) go({ project: owner, goal });
    else if (goal && !hasGoal) go({ goal });
  }, [owner, goal, hasGoal, project.id, go]);
  // Gone for good: the list again.
  useEffect(() => {
    if (id && isError && !shown) go({ task: undefined });
  }, [id, isError, shown, go]);
  useEffect(() => {
    if (shown) {
      markSeen(shown);
      noteRecent(shown.project, shown.id);
    }
  }, [shown]);
  return shown;
}
