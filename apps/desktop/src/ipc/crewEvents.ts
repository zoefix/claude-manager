// 協作's events in the query cache (docs/crew.md). Each carries a whole entity, so a repeated
// one changes nothing. A list not read yet is read afresh, and a read in flight is dropped
// rather than let it land over what an event just said.
import type { InfiniteData, QueryClient, QueryKey } from '@tanstack/react-query';
import { removeBy, upsertBy } from './events';
import { queryKeys } from './queryKeys';
import type {
  CrewBoard,
  CrewBoardBudget,
  CrewGoal,
  CrewJob,
  CrewLineup,
  CrewProject,
  CrewTask,
  CrewTaskDetail,
  CrewTaskPage,
  CrewThread,
  CrewWatch,
  DaemonEvent,
} from './types';

export type CrewEventName =
  | 'crew.project'
  | 'crew.projectRemoved'
  | 'crew.handbook'
  | 'crew.workers'
  | 'crew.goal'
  | 'crew.task'
  | 'crew.lineup'
  | 'crew.pauseState'
  | 'crew.watch'
  | 'crew.job'
  | 'crew.inbox'
  | 'crew.board';

export type CrewDaemonEvent = Extract<DaemonEvent, { event: CrewEventName }>;

/** Every crew cache, each read again after a reconnect: an event may have been missed. */
const CREW_ROOTS: readonly QueryKey[] = [
  queryKeys.crewProjects,
  queryKeys.crewWorkers,
  ['crewGoals'],
  ['crewOpenTasks'],
  ['crewClosedTasks'],
  ['crewClosedTitles'],
  ['crewResultTasks'],
  ['crewTask'],
  ['crewOldWorktrees'],
  ['crewHandbook'],
  ['crewLineups'],
  queryKeys.crewPause,
  ['crewInbox'],
  ['crewDigest'],
  ['crewFlow'],
  ['crewWatches'],
  ['crewJobs'],
  ['crewMachines'],
  ['crewDashboard'],
  ['crewWorktrees'],
  ['crewTaskDiff'],
  ['crewBoard'],
  ['crewThread'],
];

export function invalidateCrew(client: QueryClient): void {
  for (const queryKey of CREW_ROOTS) void client.invalidateQueries({ queryKey });
}

function changeList<T>(client: QueryClient, key: QueryKey, change: (list: T[]) => T[]): void {
  if (client.getQueryData(key) === undefined) {
    void client.invalidateQueries({ queryKey: key });
    return;
  }
  void client.cancelQueries({ queryKey: key }, { revert: false });
  client.setQueryData<T[]>(key, (list) => (list ? change(list) : list));
}

function replace(client: QueryClient, key: QueryKey, data: unknown): void {
  void client.cancelQueries({ queryKey: key }, { revert: false });
  client.setQueryData(key, data);
}

const byId = (item: { id: string }) => item.id;

/** Newest first, whatever order its events came in. */
function inOrder(tasks: CrewTask[]): CrewTask[] {
  return tasks.toSorted(
    (a, b) => b.createdAt.localeCompare(a.createdAt) || b.id.localeCompare(a.id),
  );
}

/** A task left or joined the closed ones, or changed while closed. */
function changeClosed(client: QueryClient, task: CrewTask): void {
  for (const [key, data] of client.getQueriesData<InfiniteData<CrewTaskPage>>({
    queryKey: ['crewClosedTasks', task.project],
  })) {
    if (!data) continue;
    const isShown = data.pages.some((page) => page.tasks.some((each) => each.id === task.id));
    if (isShown && task.state === 'closed') {
      client.setQueryData<InfiniteData<CrewTaskPage>>(key, {
        ...data,
        pages: data.pages.map((page) => ({
          ...page,
          tasks: page.tasks.map((each) => (each.id === task.id ? task : each)),
        })),
      });
      continue;
    }
    if (isShown || task.state === 'closed') void client.invalidateQueries({ queryKey: key });
  }
}

function applyTask(client: QueryClient, task: CrewTask): void {
  const isOpen = task.state !== 'closed';
  changeList<CrewTask>(client, queryKeys.crewOpenTasks(task.project), (list) =>
    isOpen
      ? list.some((each) => each.id === task.id)
        ? upsertBy(list, task, byId)
        : inOrder([...list, task])
      : (removeBy(list, task.id, byId) ?? list),
  );
  changeClosed(client, task);
  // One of before the rewrite, whose folder may have gone.
  if (!isOpen && task.id.length < 6) {
    void client.invalidateQueries({ queryKey: queryKeys.crewOldWorktrees(task.project) });
  }
  const key = queryKeys.crewTask(task.id);
  const detail = client.getQueryData<CrewTaskDetail>(key);
  if (!detail) return;
  client.setQueryData<CrewTaskDetail>(key, { ...detail, task });
  const isSame =
    detail.task.state === task.state &&
    detail.task.summary === task.summary &&
    detail.task.changes?.files === task.changes?.files &&
    detail.task.member === task.member &&
    detail.task.standing === task.standing;
  if (!isSame) void client.invalidateQueries({ queryKey: key });
  if (detail.task.changes?.files !== task.changes?.files || detail.task.state !== task.state) {
    void client.invalidateQueries({ queryKey: ['crewTaskDiff', task.id] });
  }
}

/** A watch joins its project's list or changes in it; a task's detail reads its waits again. */
function applyWatch(client: QueryClient, watch: CrewWatch): void {
  changeList<CrewWatch>(client, queryKeys.crewWatches(watch.project), (list) =>
    list.some((each) => each.id === watch.id) ? upsertBy(list, watch, byId) : [watch, ...list],
  );
  if (watch.task) void client.invalidateQueries({ queryKey: queryKeys.crewTask(watch.task) });
}

/** What a goal's tasks came to, or where they wait, changed: its flow and the lists of results
 * are read again. */
function countsChanged(client: QueryClient, goal: CrewGoal): void {
  const known = client
    .getQueryData<CrewGoal[]>(queryKeys.crewGoals(goal.project))
    ?.find((each) => each.id === goal.id);
  const before = known?.counts;
  const after = goal.counts;
  const isSame =
    before !== undefined &&
    (Object.keys(after) as (keyof typeof after)[]).every((name) => before[name] === after[name]);
  if (isSame) return;
  void client.invalidateQueries({ queryKey: queryKeys.crewFlow(goal.project, goal.id) });
  void client.invalidateQueries({ queryKey: ['crewResultTasks', goal.project] });
  // Closed tasks that reached the work branch as the goal landed say so only when read again.
  if (before?.landed !== after.landed) {
    void client.invalidateQueries({ queryKey: ['crewClosedTasks', goal.project] });
  }
}

/** Threads of a goal changed: each shown page takes them in place, with the hour's budget when
 * known. A thread no page holds yet, or a new decision, has the goal's pages read again. */
export function applyThreads(
  client: QueryClient,
  goal: string,
  threads: readonly CrewThread[],
  budget?: CrewBoardBudget,
): void {
  for (const thread of threads) {
    if (client.getQueryData(queryKeys.crewThread(thread.id)) !== undefined) {
      replace(client, queryKeys.crewThread(thread.id), thread);
    }
  }
  const decides = threads.some((thread) => thread.posts.some((post) => post.kind === 'decision'));
  const changed = new Map(threads.map((thread) => [thread.id, thread]));
  for (const [key, data] of client.getQueriesData<InfiniteData<CrewBoard>>({
    queryKey: ['crewBoard', goal],
  })) {
    if (!data) continue;
    const shown = new Set(data.pages.flatMap((page) => page.threads.map(byId)));
    // A read under way may be the one an earlier change asked for: cancelling it would lose
    // that change, so it is read again once more instead.
    const isReading = client.getQueryState(key)?.fetchStatus === 'fetching';
    if (isReading || decides || threads.some((thread) => !shown.has(thread.id))) {
      void client.invalidateQueries({ queryKey: key });
      continue;
    }
    client.setQueryData<InfiniteData<CrewBoard>>(key, {
      ...data,
      pages: data.pages.map((page) => ({
        ...page,
        budget: budget ?? page.budget,
        threads: page.threads.map((thread) => changed.get(thread.id) ?? thread),
      })),
    });
  }
}

function forgetProject(client: QueryClient, project: string): void {
  for (const key of [
    queryKeys.crewGoals(project),
    queryKeys.crewOpenTasks(project),
    ['crewClosedTasks', project],
    ['crewResultTasks', project],
    queryKeys.crewOldWorktrees(project),
    queryKeys.crewHandbook(project),
    queryKeys.crewLineups(project),
    queryKeys.crewInbox(project),
    ['crewDigest', project],
    ['crewFlow', project],
    queryKeys.crewWatches(project),
    queryKeys.crewJobs(project),
    queryKeys.crewMachines(project),
    queryKeys.crewDashboard(project),
    queryKeys.crewWorktrees(project),
  ]) {
    client.removeQueries({ queryKey: key });
  }
}

export function applyCrewEvent(client: QueryClient, event: CrewDaemonEvent): void {
  switch (event.event) {
    case 'crew.project':
      changeList<CrewProject>(client, queryKeys.crewProjects, (list) =>
        upsertBy(list, event.data, byId),
      );
      return;
    case 'crew.projectRemoved':
      changeList<CrewProject>(
        client,
        queryKeys.crewProjects,
        (list) => removeBy(list, event.data.id, byId) ?? list,
      );
      forgetProject(client, event.data.id);
      return;
    case 'crew.handbook':
      replace(client, queryKeys.crewHandbook(event.data.project), event.data);
      return;
    case 'crew.workers':
      replace(client, queryKeys.crewWorkers, event.data);
      return;
    case 'crew.goal':
      countsChanged(client, event.data);
      changeList<CrewGoal>(client, queryKeys.crewGoals(event.data.project), (list) =>
        upsertBy(list, event.data, byId),
      );
      return;
    case 'crew.task':
      applyTask(client, event.data);
      return;
    case 'crew.lineup':
      changeList<CrewLineup>(client, queryKeys.crewLineups(event.data.project), (list) =>
        upsertBy(list, event.data, byId),
      );
      return;
    case 'crew.pauseState':
      replace(client, queryKeys.crewPause, event.data);
      return;
    case 'crew.watch':
      applyWatch(client, event.data);
      return;
    case 'crew.job':
      changeList<CrewJob>(client, queryKeys.crewJobs(event.data.project), (list) =>
        list.some((each) => each.id === event.data.id)
          ? upsertBy(list, event.data, byId)
          : [event.data, ...list],
      );
      return;
    case 'crew.inbox':
      replace(client, queryKeys.crewInbox(event.data.project), event.data);
      void client.invalidateQueries({ queryKey: ['crewFlow', event.data.project] });
      return;
    case 'crew.board':
      applyThreads(client, event.data.goal, event.data.threads, event.data.budget);
      return;
  }
}
