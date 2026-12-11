// What the right column takes of the board: which of 「任務｜討論」 shows (kept per project), the
// thread named by the address, and the numbers on the two tabs.
import { useEffect, useMemo, useRef } from 'react';
import { useCrewThread } from '@/ipc/crewBoardQueries';
import { useCrewInbox } from '@/ipc/crewOpsQueries';
import { useCrewOpenTasks } from '@/ipc/crewQueries';
import type { CrewGoal, CrewProject } from '@/ipc/types';
import { railOf } from '../model/rail';
import { useCrewNav } from '../useCrewNav';
import { forYouIn } from './boardModel';
import type { PanelTab } from './PanelTabs';
import { setPanelTab, usePanelTab } from './panelTab';

export function useBoardSide({
  project,
  goal,
  thread,
  scopedGoal,
  aside,
}: {
  project: CrewProject;
  goal: CrewGoal | undefined;
  /** The thread the address names. */
  thread: string | undefined;
  /** The goal whose tasks the list shows; null for every goal's. */
  scopedGoal: string | null;
  /** Tasks the list leaves out of its groups. */
  aside: ReadonlySet<string>;
}) {
  const go = useCrewNav();
  const tab = usePanelTab(project.id);
  const choose = (next: PanelTab) => setPanelTab(project.id, next);

  // A thread shown, from wherever it was opened, comes back to the board.
  const { data: shown, isError } = useCrewThread(thread ?? '', thread !== undefined);
  const isShown = thread !== undefined && shown?.id === thread;
  useEffect(() => {
    if (thread !== undefined) setPanelTab(project.id, 'board');
  }, [thread, project.id]);
  // A link to another goal's thread moves the page there; one gone for good goes back.
  const owner = isShown ? shown.project : undefined;
  const itsGoal = isShown ? shown.goal : undefined;
  useEffect(() => {
    if (owner && owner !== project.id) go({ project: owner, goal: itsGoal });
    else if (itsGoal && itsGoal !== goal?.id) go({ goal: itsGoal });
  }, [owner, itsGoal, goal?.id, project.id, go]);
  useEffect(() => {
    if (thread && isError && !isShown) go({ thread: undefined });
  }, [thread, isError, isShown, go]);
  const lastThread = useRef<string | null>(null);
  if (thread) lastThread.current = thread;

  const { data: tasks } = useCrewOpenTasks(project.id);
  const { data: inbox } = useCrewInbox(project.id);
  const taskCount = useMemo(() => {
    if (!tasks) return null;
    const rail = railOf(tasks, { goal: scopedGoal, member: null, aside });
    return rail.you.length + rail.groups.reduce((sum, group) => sum + group.tasks.length, 0);
  }, [tasks, scopedGoal, aside]);
  const forYou = forYouIn(inbox?.items ?? [], goal?.id ?? null);

  return {
    tab: goal ? tab : ('tasks' as const),
    choose,
    lastThread: lastThread.current,
    taskCount,
    forYou,
  };
}
