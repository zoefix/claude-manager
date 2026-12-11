// The mock's board (docs/crew-board.md): pages of a goal's threads, one thread, and what the
// person posts, settles and wakes. The refusal reasons are those the daemon uses.
import type {
  CrewBoard,
  CrewBoardBudget,
  CrewBoardFilter,
  CrewInboxItem,
  CrewPost,
  CrewPoster,
  CrewPostTo,
  CrewTask,
  CrewThread,
  PostCrewBoard,
} from '../../types';
import { boardFromUrl, boardTaskPatches, sampleThreads, threadIds } from './boardSamples';
import { goalIds } from './samples';
import { type CrewState, type Handlers, missing, refused } from './state';

const PAGE = 50;
const MAX_POST_CHARS = 2000;
const MAX_PATHS = 20;
const MAX_NAMED = 4;
const TURNS_PER_HOUR = 20;

const copy = <T>(value: T): T => structuredClone(value);

/** As the daemon refuses a post (`crew/directory/validate.rs`): the field, and why. */
const invalid = (field: string, reason: string, message: string) =>
  refused('invalid_request', message, { field, reason });

/** As the daemon refuses what the board's state does not allow (`crew/persist.rs`). */
const notNow = (message: string) => refused('invalid_request', message, { reason: 'not_now' });

/** Puts the sample board on 「登入改版」, and a goal whose hour's budget ran out. */
export function showBoard(crew: CrewState): void {
  const now = crew.runtime.now();
  crew.threads = sampleThreads(now);
  for (const [id, patch] of Object.entries(boardTaskPatches(now))) {
    const task = crew.tasks.find((each) => each.id === id);
    if (!task) continue;
    Object.assign(task, patch);
    if (task.state === 'waiting') delete task.activity;
  }
  crew.boardTurns.set(goalIds.signIn, { turns: 7 });
  crew.boardTurns.set(goalIds.scroll, {
    turns: TURNS_PER_HOUR,
    brakedUntil: new Date(now + 25 * 60_000).toISOString(),
  });
  for (const goal of crew.goals) crew.count(goal);
}

function budgetOf(crew: CrewState, goal: string, project: string): CrewBoardBudget {
  const kept = crew.boardTurns.get(goal) ?? { turns: 0 };
  const mode = crew.projects.find((each) => each.id === project)?.board ?? 'on';
  return {
    turns: kept.turns,
    limit: TURNS_PER_HOUR,
    mode,
    ...(kept.brakedUntil ? { brakedUntil: kept.brakedUntil } : {}),
  };
}

function isAbout(crew: CrewState, thread: CrewThread, member: string): boolean {
  const cards = (poster: CrewPoster) =>
    poster.member === member ||
    (poster.task !== undefined && crew.tasks.find((t) => t.id === poster.task)?.member === member);
  return thread.posts.some((post) => cards(post.by) || (post.to ?? []).some((to) => cards(to.who)));
}

function pageOf(
  crew: CrewState,
  goal: string,
  filter: CrewBoardFilter | undefined,
  after: string | undefined,
): CrewBoard {
  const of = crew.goal(goal);
  const threads = crew.threads
    .filter((thread) => thread.goal === goal)
    .filter((thread) => !filter?.kind || thread.kind === filter.kind)
    .filter((thread) => !filter?.member || isAbout(crew, thread, filter.member))
    .toSorted((a, b) => b.updatedAt.localeCompare(a.updatedAt) || b.id.localeCompare(a.id));
  const from = after ? threads.findIndex((thread) => thread.id === after) + 1 : 0;
  const page = threads.slice(from, from + PAGE);
  const decisions = crew.threads
    .filter((thread) => thread.goal === goal)
    .flatMap((thread) => thread.posts.filter((post) => post.kind === 'decision'))
    .toSorted((a, b) => b.at.localeCompare(a.at));
  const last = page.at(-1);
  return {
    project: of.project,
    goal,
    threads: copy(page),
    decisions: copy(decisions),
    budget: budgetOf(crew, goal, of.project),
    ...(last && from + PAGE < threads.length ? { next: last.id } : {}),
  };
}

function threadOf(crew: CrewState, id: string): CrewThread {
  const thread = crew.threads.find((each) => each.id === id);
  if (!thread) throw missing('thread');
  return thread;
}

/** The board changed: its threads go out whole, and the inbox and the goal's counts follow. */
function changed(crew: CrewState, thread: CrewThread): CrewThread {
  thread.updatedAt = crew.runtime.timestamp();
  crew.changedGoal(crew.goal(thread.goal));
  crew.runtime.emit({
    event: 'crew.board',
    data: {
      project: thread.project,
      goal: thread.goal,
      threads: [copy(thread)],
      budget: budgetOf(crew, thread.goal, thread.project),
    },
  });
  return copy(thread);
}

function taskPoster(task: CrewTask): CrewPoster {
  return {
    kind: 'task',
    task: task.id,
    ...(task.member ? { member: task.member } : {}),
    name: task.memberName,
  };
}

/** The tasks a post of the person names, each of the goal and not closed. */
function recipients(crew: CrewState, goal: string, params: PostCrewBoard): CrewPostTo[] {
  const named = params.to ?? [];
  if (params.kind === 'question' && named.length + (params.isToLead ? 1 : 0) !== 1) {
    throw invalid('to', 'too_many', 'a question goes to exactly one task, or to 駕駛員');
  }
  if (params.kind === 'warning' && named.length > MAX_NAMED) {
    throw invalid('to', 'too_many', `a warning names at most ${MAX_NAMED} tasks`);
  }
  const to: CrewPostTo[] = named.map((id) => {
    const task = crew.tasks.find((each) => each.id === id);
    if (!task || task.goal !== goal || task.state === 'closed') {
      throw invalid('to', 'unknown', 'name tasks of this goal that are not closed');
    }
    const isAway = task.state === 'done' || task.state === 'stopped';
    return { who: taskPoster(task), stage: isAway ? 'later' : 'delivered' };
  });
  if (params.isToAll) {
    for (const task of crew.tasks) {
      if (task.goal !== goal || task.state === 'closed' || named.includes(task.id)) continue;
      const isAway = task.state === 'done' || task.state === 'stopped';
      to.push({ who: taskPoster(task), stage: isAway ? 'later' : 'delivered' });
    }
  }
  if (params.isToLead) to.push({ who: { kind: 'lead' }, stage: 'delivered' });
  return to;
}

function checked(params: PostCrewBoard): string {
  const text = params.text.trim();
  if (!text) throw invalid('text', 'empty', 'say something');
  if ([...text].length > MAX_POST_CHARS) {
    throw invalid('text', 'too_long', `a post is at most ${MAX_POST_CHARS} characters`);
  }
  if (!['question', 'answer', 'warning', 'decision'].includes(params.kind)) {
    throw invalid(
      'kind',
      'not_yours',
      'the person posts a question, an answer, a warning or a decision',
    );
  }
  if (params.isToAll && params.kind !== 'warning' && params.kind !== 'decision') {
    throw invalid('to', 'all', 'only a warning or a decision goes to everyone');
  }
  if ((params.paths ?? []).length > MAX_PATHS) {
    throw invalid('paths', 'too_many', `a post names at most ${MAX_PATHS} paths`);
  }
  return text;
}

function post(crew: CrewState, params: PostCrewBoard): CrewThread {
  const goal = crew.goal(params.goal);
  const text = checked(params);
  if (params.kind === 'answer' && !params.thread) {
    throw invalid('thread', 'missing', 'an answer goes in a thread');
  }
  const thread: CrewThread = params.thread
    ? threadOf(crew, params.thread)
    : {
        id: crew.id('h'),
        project: goal.project,
        goal: goal.id,
        kind: params.kind,
        state: 'open',
        posts: [],
        at: crew.runtime.timestamp(),
        updatedAt: crew.runtime.timestamp(),
      };
  if (thread.goal !== goal.id) throw invalid('thread', 'unknown', 'that thread is of another goal');
  if (thread.state === 'closed') throw notNow('the thread is closed; open it again');
  // As the daemon: an answer needs a question in the thread that someone else asked.
  const asked = thread.posts.some((each) => each.kind === 'question' && each.by.kind !== 'you');
  if (params.kind === 'answer' && !asked) {
    throw invalid('thread', 'no_question', 'the thread has no question to answer');
  }
  const asker = thread.posts.find((each) => each.kind === 'question')?.by;
  const to =
    params.kind === 'answer' && asker && (params.to ?? []).length === 0
      ? [{ who: copy(asker), stage: 'delivered' as const }]
      : recipients(crew, goal.id, params);
  const made: CrewPost = {
    id: crew.id('p'),
    thread: thread.id,
    kind: params.kind,
    by: { kind: 'you' },
    ...(to.length > 0 ? { to } : {}),
    ...(params.isToAll ? { isToAll: true } : {}),
    ...(params.paths?.length ? { paths: [...params.paths] } : {}),
    text,
    at: crew.runtime.timestamp(),
  };
  thread.posts.push(made);
  if (params.kind === 'answer') thread.state = 'answered';
  if (params.kind === 'decision') thread.state = 'decided';
  if (params.kind === 'answer' || params.kind === 'decision') {
    delete thread.isForYou;
    delete thread.passedUp;
  }
  if (!params.thread) crew.threads.push(thread);
  return changed(crew, thread);
}

export function boardHandlers(crew: CrewState) {
  return {
    'crew.board': ({ goal, filter, after }) => pageOf(crew, goal, filter, after),
    'crew.thread': ({ thread }) => copy(threadOf(crew, thread)),
    'crew.boardPost': (params) => post(crew, params),
    'crew.boardSettle': ({ thread: id, to, text }) => {
      const thread = threadOf(crew, id);
      if (to === 'decided') {
        if (!text?.trim()) throw invalid('text', 'empty', 'say what is decided');
        return post(crew, { goal: thread.goal, thread: id, kind: 'decision', text });
      }
      if (text?.trim()) {
        thread.posts.push({
          id: crew.id('p'),
          thread: id,
          kind: 'answer',
          by: { kind: 'you' },
          text: text.trim(),
          at: crew.runtime.timestamp(),
        });
      }
      delete thread.isForYou;
      if (to === 'closed') thread.state = 'closed';
      if (to === 'open') {
        thread.state = 'open';
        delete thread.passedUp;
      }
      if (to === 'lead') {
        thread.state = 'with_lead';
        thread.passedUp = 'by_you';
      }
      return changed(crew, thread);
    },
    'crew.boardWake': ({ thread: id }) => {
      const thread = threadOf(crew, id);
      const task = thread.canWake ? crew.tasks.find((each) => each.id === thread.canWake) : null;
      if (!task || (task.state !== 'done' && task.state !== 'stopped')) {
        throw notNow('the task asked is not done or stopped');
      }
      delete thread.canWake;
      for (const each of thread.posts) {
        for (const to of each.to ?? []) {
          if (to.who.task === task.id && to.stage !== 'read') to.stage = 'delivered';
        }
      }
      if (thread.state === 'with_lead') {
        thread.state = 'open';
        delete thread.passedUp;
      }
      crew.goOn(task);
      return changed(crew, thread);
    },
  } satisfies Partial<Handlers>;
}

/** The threads that wait for the person, as the inbox lists them. */
export function boardInboxItems(crew: CrewState, project: string): CrewInboxItem[] {
  return crew.threads
    .filter((thread) => thread.project === project && thread.isForYou)
    .map((thread) => {
      const [first] = thread.posts;
      const title = crew.goals.find((goal) => goal.id === thread.goal)?.title;
      return {
        key: `thread:${thread.id}`,
        kind: 'thread',
        goal: thread.goal,
        id: thread.id,
        ...(first?.by.task ? { task: first.by.task } : {}),
        ...(title ? { title } : {}),
        ...(first ? { text: first.text } : {}),
        at: thread.updatedAt,
      } satisfies CrewInboxItem;
    });
}

export { boardFromUrl, threadIds };
