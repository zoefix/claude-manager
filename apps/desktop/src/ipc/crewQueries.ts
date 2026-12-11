// Reading 協作 (docs/crew.md); `crewEvents.ts` keeps these current.
import { useInfiniteQuery, useQuery } from '@tanstack/react-query';
import { useDaemon } from './DaemonProvider';
import { toApiError } from './errors';
import { queryKeys } from './queryKeys';
import type { CrewTask, CrewTaskResult } from './types';

/** The daemon's largest page (`MAX_CREW_TASK_PAGE`). */
const OPEN_PAGE = 500;
const CLOSED_PAGE = 50;
const MAX_TITLE_PAGES = 10;

/** The daemon could not read what it keeps of 協作; it tries again as it starts next. */
export function isCrewUnreadable(error: unknown): boolean {
  return toApiError(error).params?.reason === 'crew_unreadable';
}

/** Every project, in the order they were made. */
export function useCrewProjects() {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.crewProjects,
    queryFn: () => client.call('crew.projects', null),
    // Asked again it answers the same until it starts again.
    retry: (failures, error) => failures < 1 && !isCrewUnreadable(error),
  });
}

/** Every account and agent as it is now. */
export function useCrewWorkers() {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.crewWorkers,
    queryFn: () => client.call('crew.workers', null),
  });
}

/** A project's goals, newest first, archived ones too. */
export function useCrewGoals(project: string) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.crewGoals(project),
    queryFn: () => client.call('crew.goals', { project }),
    enabled: project !== '',
  });
}

/** Every task of a project that is not closed, newest first. */
export function useCrewOpenTasks(project: string) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.crewOpenTasks(project),
    queryFn: async () => {
      const tasks: CrewTask[] = [];
      for (let after: string | undefined; ; ) {
        const page = await client.call('crew.tasks', {
          project,
          limit: OPEN_PAGE,
          ...(after ? { after } : {}),
        });
        tasks.push(...page.tasks);
        if (!page.next) return tasks;
        after = page.next;
      }
    },
    enabled: project !== '',
  });
}

/** The closed tasks of a goal (or the whole project), newest first, a page at a time. */
export function useCrewClosedTasks(
  scope: { project: string; goal?: string | undefined; text?: string | undefined },
  isWanted = true,
) {
  const client = useDaemon();
  return useInfiniteQuery({
    queryKey: queryKeys.crewClosedTasks(scope.project, scope.goal ?? null, scope.text ?? ''),
    queryFn: ({ pageParam }) =>
      client.call('crew.tasks', {
        ...(scope.goal ? { goal: scope.goal } : { project: scope.project }),
        ...(scope.text ? { text: scope.text } : {}),
        closed: true,
        limit: CLOSED_PAGE,
        ...(pageParam ? { after: pageParam } : {}),
      }),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (page) => page.next,
    enabled: isWanted && scope.project !== '',
  });
}

/**
 * The tasks of a goal (or the whole project) whose work came to `result`, open or closed, newest
 * first, a page at a time.
 */
export function useCrewResultTasks(
  scope: { project: string; goal?: string | undefined; result: CrewTaskResult | null },
  isWanted = true,
) {
  const client = useDaemon();
  const { result } = scope;
  return useInfiniteQuery({
    queryKey: queryKeys.crewResultTasks(scope.project, scope.goal ?? null, result ?? '', ''),
    queryFn: ({ pageParam }) =>
      client.call('crew.tasks', {
        ...(scope.goal ? { goal: scope.goal } : { project: scope.project }),
        ...(result ? { result } : {}),
        limit: CLOSED_PAGE,
        ...(pageParam ? { after: pageParam } : {}),
      }),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (page) => page.next,
    enabled: isWanted && scope.project !== '' && result !== null,
  });
}

/** What a project's closed tasks are called, by id: 駕駛員's conversation names them for good. */
export function useCrewClosedTitles(project: string, isWanted: boolean) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.crewClosedTitles(project),
    queryFn: async () => {
      const titles = new Map<string, string>();
      for (let after: string | undefined, page = 0; page < MAX_TITLE_PAGES; page += 1) {
        const tasks = await client.call('crew.tasks', {
          project,
          closed: true,
          limit: OPEN_PAGE,
          ...(after ? { after } : {}),
        });
        for (const task of tasks.tasks) titles.set(task.id, task.title);
        if (!tasks.next) break;
        after = tasks.next;
      }
      return titles;
    },
    enabled: isWanted && project !== '',
  });
}

/** One task with its spec, report, files and history. */
export function useCrewTask(task: string | null) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.crewTask(task ?? ''),
    queryFn: () => client.call('crew.taskDetail', { task: task ?? '' }),
    enabled: task !== null,
  });
}

/** Work folders tasks of before the rewrite left; the person says when they are cleaned up. */
export function useCrewOldWorktrees(project: string) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.crewOldWorktrees(project),
    queryFn: () => client.call('crew.oldWorktrees', { project }),
    enabled: project !== '',
  });
}

export function useCrewHandbook(project: string, isWanted = true) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.crewHandbook(project),
    queryFn: () => client.call('crew.handbook', { project }),
    enabled: isWanted && project !== '',
  });
}

/** The local branches a goal of `folder` (the project's first when null) may start from. */
export function useCrewBranches(project: string, folder: string | null, isWanted = true) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.crewBranches(project, folder),
    queryFn: () => client.call('crew.branches', { project, ...(folder ? { folder } : {}) }),
    enabled: isWanted && project !== '',
    // Branches come and go outside Claude Manager.
    staleTime: 0,
  });
}

/** Lineups 駕駛員 proposed: pending ones and those decided in the last 7 days, newest first. */
export function useCrewLineups(project: string) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.crewLineups(project),
    queryFn: () => client.call('crew.lineups', { project }),
    enabled: project !== '',
  });
}

/** Whether all 協作 work is paused. */
export function useCrewPause() {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.crewPause,
    queryFn: () => client.call('crew.pauseState', null),
  });
}
