// The 協作 page's address: `/team?project=<id>&tab=chat|lineup&goal=<id>&task=<id>&at=middle`,
// or `&thread=<id>` for a thread of the board. A task opens at the side unless `at=middle`; a thread
// always does, and never beside a task. Addresses from before the rewrite still land: a
// team kept its id as a project, a job as a task.

export const CREW_TABS = ['chat', 'lineup'] as const;
export type CrewTab = (typeof CREW_TABS)[number];

export interface CrewSearch {
  project?: string;
  tab: CrewTab;
  /** A goal, or `new` for one to start. */
  goal?: string;
  task?: string;
  /** Where the task shows: beside 駕駛員's conversation unless it was opened in the middle. */
  at?: 'middle';
  /** A thread of the goal's board, at the side. */
  thread?: string;
}

/** What may be given: the old page's names too, which older links still carry. */
export interface CrewSearchInput {
  project?: string;
  tab?: string;
  goal?: string;
  task?: string;
  at?: 'middle';
  thread?: string;
  team?: string;
  job?: string;
  who?: string;
  file?: string;
  section?: string;
  role?: string;
  terminal?: string;
  conversation?: string;
}

const ID = /^[a-z0-9]{1,16}$/;

const idOf = (value: unknown) => (typeof value === 'string' && ID.test(value) ? value : undefined);

/** The old tabs that are 陣容 now, unless they led to a task; every other one is 對話. */
const OLD_LINEUP: ReadonlySet<unknown> = new Set(['members', 'settings', 'collaborators']);

export function parseCrewSearch(
  search: Readonly<Partial<Record<keyof CrewSearchInput, unknown>>>,
): CrewSearch {
  const project = idOf(search.project) ?? idOf(search.team);
  const goal = idOf(search.goal) ?? idOf(search.terminal);
  const task = idOf(search.task) ?? idOf(search.job);
  const thread = task ? undefined : idOf(search.thread);
  const isLineup = search.tab === 'lineup' || (OLD_LINEUP.has(search.tab) && !task);
  return {
    tab: isLineup ? 'lineup' : 'chat',
    ...(project ? { project } : {}),
    ...(goal ? { goal } : {}),
    ...(task ? { task } : {}),
    ...(task && search.at === 'middle' ? { at: 'middle' as const } : {}),
    ...(thread && !isLineup ? { thread } : {}),
  };
}
