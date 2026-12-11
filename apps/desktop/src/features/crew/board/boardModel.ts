// What the board's tab and a thread show (docs/crew-board.md〈介面〉): the filters, who a thread is
// between, how it stands for the person, and what a path names.
import type {
  CrewCondition,
  CrewInboxItem,
  CrewPost,
  CrewPoster,
  CrewPostKind,
  CrewThread,
  CrewWait,
} from '@/ipc/types';

/** 全部、問、警示、決定. */
export type KindFilter = 'all' | 'question' | 'warning' | 'decision';

export const KIND_FILTERS: readonly KindFilter[] = ['all', 'question', 'warning', 'decision'];

export interface BoardFilter {
  kind: KindFilter;
  /** A member card: only threads it wrote in or was asked in. */
  member: string | null;
}

export const NO_FILTER: BoardFilter = { kind: 'all', member: null };

export function isFiltered(filter: BoardFilter): boolean {
  return filter.kind !== 'all' || filter.member !== null;
}

/** As `crew.board` takes it. */
export function queryFilter(filter: BoardFilter): { kind?: CrewPostKind; member?: string } {
  return {
    ...(filter.kind === 'all' ? {} : { kind: filter.kind }),
    ...(filter.member ? { member: filter.member } : {}),
  };
}

/** How a thread stands as its row says it; none for a warning or note that waits on no one. */
export type ShownState = 'you' | 'open' | 'answered' | 'with_lead' | 'decided' | 'closed';

export function shownState(thread: CrewThread): ShownState | null {
  const settled = thread.state === 'decided' || thread.state === 'closed';
  if (thread.isForYou && !settled) return 'you';
  if (thread.state === 'open') return thread.kind === 'question' ? 'open' : null;
  return thread.state;
}

/** What opened it. */
export function openerOf(thread: CrewThread): CrewPost | undefined {
  return thread.posts[0];
}

/**
 * The question an answer in the thread would answer: the latest one someone other than the
 * person asked. The daemon takes an answer from the person only where there is one.
 */
export function questionOf(thread: CrewThread): CrewPost | undefined {
  return thread.posts.findLast((post) => post.kind === 'question' && post.by.kind !== 'you');
}

/** The latest word after the opening one, when there is any. */
export function latestReply(thread: CrewThread): CrewPost | undefined {
  return thread.posts.length > 1 ? thread.posts.at(-1) : undefined;
}

/** Whom a post went to, each once: the tasks first, then 駕駛員 and the person. */
export function recipientsOf(post: CrewPost): CrewPoster[] {
  const seen = new Set<string>();
  return (post.to ?? []).flatMap(({ who }) => {
    const key = posterKey(who);
    if (seen.has(key)) return [];
    seen.add(key);
    return [who];
  });
}

export function posterKey(poster: CrewPoster): string {
  return poster.kind === 'task' ? `task:${poster.task ?? poster.name ?? ''}` : poster.kind;
}

/** The task a post is about, whose files its paths are: its writer's, else the one it tells of. */
export function subjectOf(post: CrewPost): string | undefined {
  if (post.by.kind === 'task' && post.by.task) return post.by.task;
  if (post.fact?.task) return post.fact.task;
  return (post.to ?? []).find(({ who }) => who.kind === 'task' && who.task)?.who.task;
}

/** Every path a thread's posts name, each once, the first post's first. */
export function pathsOf(thread: CrewThread): string[] {
  return [...new Set(thread.posts.flatMap((post) => post.paths ?? []))];
}

/** The latest active first; threads that moved as much keep the order they came in. */
export function byLatest(threads: readonly CrewThread[]): CrewThread[] {
  return threads.toSorted((a, b) => b.updatedAt.localeCompare(a.updatedAt));
}

/** Whether 駕駛員 wrote in it or was asked in it. */
export function involvesLead(thread: CrewThread): boolean {
  return thread.posts.some(
    (post) => post.by.kind === 'lead' || (post.to ?? []).some(({ who }) => who.kind === 'lead'),
  );
}

/** Whether the person may still act on it: answer, decide, pass on or put it away. */
export function isSettled(thread: CrewThread): boolean {
  return thread.state === 'decided' || thread.state === 'closed';
}

/** The decision a thread came to: the latest decision posted in it. */
export function decisionOf(thread: CrewThread): CrewPost | undefined {
  return thread.posts.findLast((post) => post.kind === 'decision');
}

/** The threads passed to the person in one goal, as the inbox counts them: the tab's number. */
export function forYouIn(items: readonly CrewInboxItem[], goal: string | null): number {
  if (goal === null) return 0;
  return items.filter((item) => item.kind === 'thread' && item.goal === goal).length;
}

/** `path:line` apart; a path alone has no line. */
export function splitLine(named: string): { path: string; line?: number } {
  const match = /^(.*?):(\d+)(?::\d+)?$/.exec(named);
  if (!match?.[1]) return { path: named };
  return { path: match[1], line: Number(match[2]) };
}

export type AnswerCondition = Extract<CrewCondition, { kind: 'answer' }>;

/** The answer a waiting task waits for (`wait{answer}`), when it waits for one. */
export function answerWait(wait: CrewWait | undefined): AnswerCondition | null {
  const condition = wait?.condition;
  return condition?.kind === 'answer' ? condition : null;
}
