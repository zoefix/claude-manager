// What the mock's 協作 holds (docs/crew.md), on the sample data of `samples.ts`, and how it changes:
// enough of the rules to try every state and action in the preview and the tests.

import { accountOf, providerOfWorker, runsInTerminal } from '@/features/crew/model/workers';
import { apiError, DaemonError } from '../../errors';
import type { Methods } from '../../methods';
import type {
  CrewChatSeats,
  CrewDecision,
  CrewGoal,
  CrewJob,
  CrewLineup,
  CrewMember,
  CrewOldWorktrees,
  CrewProject,
  CrewReportCard,
  CrewTask,
  CrewTaskResult,
  CrewTaskState,
  CrewThread,
  CrewWatch,
  CrewWorker,
  NewCrewMember,
  PluginActor,
  TeamMemberRef,
  TeamsPauseState,
} from '../../types';
import type { MockRuntime } from '../runtime';
import { leadSamples, taskSample } from './chatSamples';
import { sampleDecisions } from './decisionSamples';
import { GoalDelays } from './goalDelays';
import { type HandoverKept, sampleHandovers } from './handover';
import { leadChatsOf } from './leadChats';
import { leadHostOf } from './leadTerminals';
import { sampleLineups } from './lineupSamples';
import { sampleJobs, sampleWatches } from './opsSamples';
import { inboxOf } from './opsViews';
import {
  goalIds,
  sampleGoals,
  sampleProjects,
  sampleTasks,
  sampleWorkers,
  workerKey,
} from './samples';
import { withAgents } from './subagentSamples';
import { agentTranscript } from './transcriptSamples';
import { MockTranscripts } from './transcripts';

const LETTERS = 'abcdefghijklmnopqrstuvwxyz0123456789';
const STEP_MS = 1500;
const MAX_NAME_CHARS = 32;

/**
 * `?crewTasks=600`, `?crewGoals=30`, `?crewMembers=30`: the preview with that many more of them, to
 * feel a large project.
 */
function manyFromUrl(name: 'crewTasks' | 'crewGoals' | 'crewMembers' | 'crewOld'): number {
  if (typeof window === 'undefined') return 0;
  const value = Number(new URLSearchParams(window.location.search).get(name));
  return Number.isInteger(value) && value > 0 ? Math.min(value, 2000) : 0;
}

/** `?leadMenu`: the preview opens with 「桌面版捲動卡頓」 held by a menu in its terminal. */
function leadMenuFromUrl(): boolean {
  if (typeof window === 'undefined') return false;
  return new URLSearchParams(window.location.search).has('leadMenu');
}

/** `?crewUnreadable`: the preview's daemon could not read what it keeps of 協作. */
function unreadableFromUrl(): boolean {
  if (typeof window === 'undefined') return false;
  return new URLSearchParams(window.location.search).has('crewUnreadable');
}

type CrewMethod = Extract<keyof Methods, `crew.${string}`>;
export type Handlers = {
  [M in CrewMethod]: (
    params: Methods[M]['params'],
  ) => Methods[M]['result'] | Promise<Methods[M]['result']>;
};

export function refused(...error: Parameters<typeof apiError>): DaemonError {
  return new DaemonError(apiError(...error));
}

export function missing(what: string): DaemonError {
  return refused('not_found', `no such ${what}`);
}

/** Handed in and not taken in yet, as the daemon tells it (`handin::is_pending`). */
function isPending(task: CrewTask): boolean {
  const { handIn } = task;
  if (task.state === 'closed' || !handIn) return false;
  if (handIn.state === 'merged') return task.settledAt !== undefined && task.settledAt <= handIn.at;
  return ['sending', 'queued', 'verifying'].includes(handIn.state);
}

/** What a task's work came to, once it is done, as the daemon tells it (`results::result_of`). */
export function resultOf(task: CrewTask): CrewTaskResult | undefined {
  if (task.state !== 'closed') {
    return task.state === 'done' || isPending(task) ? 'unlanded' : undefined;
  }
  if (task.closed?.how !== 'merged') return 'unmerged';
  const isTakenIn = task.handIn?.state === 'merged';
  return task.closed.landedAt !== undefined || isTakenIn ? 'landed' : 'unlanded';
}

/** Keeps the task's result as the daemon would say it. */
function noteResult(task: CrewTask): void {
  const result = resultOf(task);
  if (result) task.result = result;
  else delete task.result;
}

export class CrewState {
  projects: CrewProject[];
  goals: CrewGoal[];
  tasks: CrewTask[];
  workers: CrewWorker[];
  lineups: CrewLineup[] = [];
  /** What the person answered or dismissed of the goals' asks, newest first. */
  decisions: CrewDecision[];
  pause: TeamsPauseState = { paused: false, held: 0, waiting: 0 };
  /** For tests and the preview: every method answers that its data could not be read. */
  isUnreadable = unreadableFromUrl();
  /** Keys of the person's messages to leads: the same again is the same message. */
  readonly heard = new Set<string>();
  readonly handbooks = new Map<string, string>();
  readonly specs = new Map<string, string>();
  /** What tasks of before the rewrite left, by project. */
  readonly old = new Map<string, CrewOldWorktrees>();
  /** Why closed tasks' worktrees stay. */
  readonly kept = new Map<string, string>();
  watches: CrewWatch[];
  jobs: CrewJob[];
  /** Every goal's board (docs/crew-board.md); empty unless the preview shows it. */
  threads: CrewThread[] = [];
  /** Turns the board caused in each goal this hour, and until when it reaches 駕駛員 only. */
  readonly boardTurns = new Map<string, { turns: number; brakedUntil?: string }>();
  /** Members' conversations on this computer, every project's; null: the daemon says nothing. */
  chatSeats: CrewChatSeats | null = { inUse: 9, limit: 64, waiting: 0 };
  /** What each goal's handover page keeps beyond the rest: its leads' notes, a planned switch. */
  readonly handovers: Map<string, HandoverKept>;
  /** Structured reports, by task. */
  readonly cards = new Map<string, CrewReportCard>();
  /** Paths of the worktrees the person removed. */
  readonly removedWorktrees = new Set<string>();
  /** 駕駛員's hand-ins that wait for the person's yes, by task: since when. */
  readonly handInAsks = new Map<string, string>();
  readonly transcripts: MockTranscripts;
  readonly delays: GoalDelays;

  constructor(readonly runtime: MockRuntime) {
    const now = runtime.now();
    this.delays = new GoalDelays(runtime, (goal) => this.changedGoal(goal));
    this.projects = sampleProjects(now);
    this.goals = sampleGoals(now);
    this.tasks = withAgents(sampleTasks(now), now);
    this.workers = sampleWorkers(now);
    this.lineups = sampleLineups(now, this.workers);
    this.decisions = sampleDecisions(now);
    this.watches = sampleWatches(now);
    this.jobs = sampleJobs(now);
    this.handovers = sampleHandovers(now);
    this.transcripts = new MockTranscripts(
      runtime,
      (id) =>
        this.tasks.find((task) => task.id === id)?.input ?? { isLive: false, canContinue: false },
    );
    for (const task of this.tasks) {
      if (!task.hasTranscript || task.state === 'closed') continue;
      this.transcripts.seed(task.id, agentTranscript(task), now - 20 * 60_000, now - 60_000);
    }
    const chats = leadChatsOf(runtime);
    for (const [session, items] of leadSamples(now)) chats.put(session, items);
    for (const goal of this.goals) if (goal.session) goal.host = leadHostOf(goal.session);
    chats.onMenuChange((session) => this.noteMenu(session, chats.menuSinceOf(session)));
    const scroll = this.goals.find((goal) => goal.id === goalIds.scroll);
    if (leadMenuFromUrl() && scroll?.session) chats.holdInMenu(scroll.session);
    for (const task of this.tasks) this.seedChat(task, now);
    this.enlarge();
    const old = manyFromUrl('crewOld');
    for (const project of this.projects) if (old > 0) this.leaveOld(project.id, old);
    this.delays.fromUrl(this.goals, this.tasks);
    for (const task of this.tasks) noteResult(task);
    for (const goal of this.goals) this.count(goal);
    this.countWorkers();
  }

  enlarge(): void {
    const tasks = Math.ceil(manyFromUrl('crewTasks') / 3);
    this.addTasks(tasks, 't00004', (index) => `壓力測試：進行中 ${index + 1}`);
    this.addTasks(tasks, 't00006', (index) => `壓力測試：待收 ${index + 1}`);
    this.addTasks(tasks, 't00007', (index) => `壓力測試：等待 ${index + 1}`);
    const [project] = this.projects;
    const [goal] = this.goals;
    for (let index = 0; goal && index < manyFromUrl('crewGoals'); index += 1) {
      const title = `第 ${index + 1} 個目標，標題很長很長，長到一行放不下也要好看`;
      this.goals.push({ ...structuredClone(goal), id: this.id('o'), title });
    }
    const like = project?.members.at(-3);
    for (let index = 0; like && index < manyFromUrl('crewMembers'); index += 1) {
      const name = index === 0 ? '名字非常非常長的成員 with a very long name' : `成員 ${index + 1}`;
      project?.members.push({ ...structuredClone(like), id: this.id('m'), name });
    }
  }

  noteMenu(session: string, since: string | undefined): void {
    const goal = this.goals.find((each) => each.session === session);
    if (!goal) return;
    if (since) goal.menuSince = since;
    else delete goal.menuSince;
    this.changedGoal(goal);
  }

  allTasks(): readonly CrewTask[] {
    return this.tasks;
  }

  /** Whether a task of the worker runs now. */
  isAtWork(worker: TeamMemberRef): boolean {
    const key = workerKey(worker);
    return this.tasks.some((task) => task.state === 'working' && workerKey(task.worker) === key);
  }

  /** An account's task has a conversation, which runs while the task works or asks. */
  seedChat(task: CrewTask, now: number): void {
    const provider = providerOfWorker(task.worker);
    if (!task.session || !provider) return;
    const [items, status] = taskSample(task, now);
    leadChatsOf(this.runtime).put(task.session, items, status, provider);
    this.holdChat(task);
  }

  holdChat(task: CrewTask): void {
    const instance = accountOf(task.worker);
    if (!task.session || !instance) return;
    if (task.state === 'working' || task.state === 'asking') {
      task.chat = { instance, session: task.session };
      if (runsInTerminal(task.worker)) task.host = leadHostOf(task.session);
      else delete task.host;
    } else {
      delete task.chat;
      delete task.host;
    }
  }

  id(prefix: string): string {
    let id = prefix;
    while (id.length < 6) id += LETTERS[Math.floor(Math.random() * LETTERS.length)];
    return id;
  }

  project(id: string): CrewProject {
    const project = this.projects.find((each) => each.id === id);
    if (!project) throw missing('project');
    return project;
  }

  goal(id: string): CrewGoal {
    const goal = this.goals.find((each) => each.id === id);
    if (!goal) throw missing('goal');
    return goal;
  }

  task(id: string): CrewTask {
    const task = this.tasks.find((each) => each.id === id);
    if (!task) throw missing('task');
    return task;
  }

  changedProject(project: CrewProject): CrewProject {
    project.updatedAt = this.runtime.timestamp();
    this.runtime.emit({ event: 'crew.project', data: structuredClone(project) });
    return structuredClone(project);
  }

  count(goal: CrewGoal): void {
    const mine = this.tasks.filter((task) => task.goal === goal.id);
    const of = (test: (task: CrewTask) => boolean) => mine.filter(test).length;
    goal.counts = {
      needsYou:
        of((task) => task.next === 'you') +
        (goal.waiting?.reason === 'needs_authorization' ? 1 : 0) +
        this.threads.filter((thread) => thread.goal === goal.id && thread.isForYou).length,
      working: of((task) => task.state === 'working' && task.next !== 'you'),
      waiting: of((task) => task.state === 'waiting' && task.next !== 'you'),
      // Every other open task is the lead's to see through, as the daemon counts it.
      forLead: of(
        (task) => ['asking', 'stopped', 'done'].includes(task.state) && task.next !== 'you',
      ),
      closed: of((task) => task.state === 'closed'),
      landed: of((task) => resultOf(task) === 'landed'),
      unlanded: of((task) => resultOf(task) === 'unlanded'),
      unmerged: of((task) => resultOf(task) === 'unmerged'),
    };
  }

  /** The goal landed at `at`: the work of what was merged before is in the work branch. */
  landed(goal: CrewGoal, at: string): void {
    for (const task of this.tasks) {
      if (task.goal !== goal.id || task.state !== 'closed' || task.closed?.how !== 'merged') {
        continue;
      }
      if (task.closed.landedAt !== undefined || task.since > at) continue;
      task.closed.landedAt = at;
      noteResult(task);
      this.runtime.emit({ event: 'crew.task', data: structuredClone(task) });
    }
  }

  countWorkers(): void {
    for (const worker of this.workers) {
      const key = workerKey(worker.worker);
      worker.running = this.tasks
        .filter((task) => task.state === 'working' && workerKey(task.worker) === key)
        .map((task) => task.id);
      const isFree = worker.state === 'ready' || worker.state === 'working';
      if (isFree) worker.state = worker.running.length > 0 ? 'working' : 'ready';
    }
  }

  changedGoal(goal: CrewGoal): CrewGoal {
    this.count(goal);
    goal.updatedAt = this.runtime.timestamp();
    this.runtime.emit({ event: 'crew.goal', data: structuredClone(goal) });
    this.tellInbox(goal.project);
    return structuredClone(goal);
  }

  tellInbox(project: string): void {
    this.runtime.emit({ event: 'crew.inbox', data: inboxOf(this, project) });
  }

  changed(task: CrewTask, state?: CrewTaskState): CrewTask {
    if (state && state !== task.state) {
      task.state = state;
      task.since = this.runtime.timestamp();
    }
    if (task.state !== 'working') {
      delete task.activity;
      delete task.lastTool;
      delete task.lastOutputAt;
      delete task.buildQueue;
    }
    if (task.state !== 'waiting') delete task.wait;
    if (task.state !== 'asking') delete task.question;
    if (task.state !== 'stopped') delete task.stop;
    if (task.state !== 'closed') delete task.closed;
    noteResult(task);
    this.holdChat(task);
    this.runtime.emit({ event: 'crew.task', data: structuredClone(task) });
    const goal = this.goals.find((each) => each.id === task.goal);
    if (goal) this.changedGoal(goal);
    this.countWorkers();
    this.runtime.emit({ event: 'crew.workers', data: structuredClone(this.workers) });
    return structuredClone(task);
  }

  /** The member goes on, works a little, and reports. */
  goOn(task: CrewTask): CrewTask {
    task.next = 'member';
    task.startedAt ??= this.runtime.timestamp();
    task.hasTranscript = 'agent' in task.worker;
    task.activity = { kind: 'starting', since: this.runtime.timestamp() };
    const answer = this.changed(task, 'working');
    this.runtime.schedule(STEP_MS, () => {
      if (task.state !== 'working') return;
      task.activity = { kind: 'thinking', since: this.runtime.timestamp() };
      this.transcripts.append(task.id, [{ kind: 'text', text: '收到，照新的說明接著做。' }]);
      this.changed(task);
    });
    this.runtime.schedule(STEP_MS * 5, () => {
      if (task.state !== 'working') return;
      task.outcome = 'succeeded';
      task.summary = '照說明改好了，測試通過。';
      task.next = 'lead';
      task.settledAt = this.runtime.timestamp();
      delete task.unread;
      this.changed(task, 'done');
    });
    return answer;
  }

  stop(task: CrewTask, by: 'by_you' | 'by_lead'): CrewTask {
    task.next = 'lead';
    task.stop = { reason: by };
    return this.changed(task, 'stopped');
  }

  member(card: NewCrewMember, id: string, before?: CrewMember): CrewMember {
    const name = card.name.trim();
    if (name === '' || [...name].length > MAX_NAME_CHARS) {
      throw refused('invalid_request', 'a member needs a name of at most 32 characters', {
        reason: 'name',
      });
    }
    const worker = this.workers.find((each) => workerKey(each.worker) === workerKey(card.worker));
    if (!worker) throw missing('worker');
    const { avatar, seats, isVerifier, ...rest } = card;
    return {
      ...rest,
      id,
      name,
      avatar: avatar ?? before?.avatar ?? { kind: 'icon', icon: 'code', color: 'slate' },
      workerName: worker.name,
      seats: seats ?? before?.seats ?? 1,
      ...(before?.isHeld ? { isHeld: true } : {}),
      // Left out keeps what the card had, as the daemon does.
      ...((isVerifier ?? before?.isVerifier) ? { isVerifier: true } : {}),
    };
  }

  put(project: CrewProject, card: NewCrewMember): void {
    const same = project.members.findIndex(
      (each) => each.name.toLowerCase() === card.name.trim().toLowerCase(),
    );
    const before = project.members[same];
    const member = this.member(card, before?.id ?? this.id('m'), before);
    if (same >= 0) project.members[same] = member;
    else project.members.push(member);
    this.order(project);
  }

  order(project: CrewProject): void {
    project.members = [
      ...project.members.filter((member) => member.isLead),
      ...project.members.filter((member) => !member.isLead),
    ];
  }

  lineup(id: string): CrewLineup {
    const lineup = this.lineups.find((each) => each.id === id);
    if (!lineup) throw missing('lineup');
    if (lineup.state !== 'pending') {
      throw refused('conflict', 'the lineup was decided already', { reason: 'decided' });
    }
    return lineup;
  }

  decided(lineup: CrewLineup, state: 'applied' | 'dismissed'): CrewLineup {
    lineup.state = state;
    lineup.decidedAt = this.runtime.timestamp();
    lineup.decidedBy = 'user';
    this.runtime.emit({ event: 'crew.lineup', data: structuredClone(lineup) });
    return structuredClone(lineup);
  }

  /** All work paused or resumed: by the person, or by `plugin` for tests. */
  setPause(paused: boolean, plugin?: PluginActor): TeamsPauseState {
    for (const task of this.tasks) {
      if (paused && task.state === 'working') {
        task.next = 'itself';
        task.wait = { reason: 'paused' };
        this.changed(task, 'waiting');
      } else if (!paused && task.wait?.reason === 'paused') {
        this.goOn(task);
      }
    }
    const held = this.tasks.filter((task) => task.wait?.reason === 'paused').length;
    const waiting = paused
      ? this.tasks.filter((task) => task.state === 'waiting').length - held
      : 0;
    this.pause = paused
      ? { paused, since: this.runtime.timestamp(), ...(plugin ? { plugin } : {}), held, waiting }
      : { paused, held: 0, waiting: 0 };
    this.runtime.emit({ event: 'crew.pauseState', data: structuredClone(this.pause) });
    return structuredClone(this.pause);
  }

  /** For tests and the preview: the task as `patch` makes it, told as the daemon would. */
  changeTask(id: string, patch: Partial<CrewTask>): CrewTask {
    const task = this.task(id);
    const { state, ...rest } = patch;
    Object.assign(task, rest);
    return this.changed(task, state);
  }

  oldWorktrees(project: string): CrewOldWorktrees {
    const old = this.old.get(project) ?? { tasks: [], total: 0, isAgreed: false };
    this.old.set(project, old);
    return old;
  }

  /** For tests and the preview (`?crewOld=3`): `count` tasks of before the rewrite with folders. */
  leaveOld(project: string, count: number): void {
    const tasks = Array.from({ length: count }, (_, index) => ({
      task: `told${index}`,
      title: `舊任務 ${index + 1}`,
      folder: `cm-lucky-told${index}`,
      ...(index === 1 ? { kept: 'new files that look like secrets (.env)' } : {}),
    }));
    this.old.set(project, { tasks, total: count, isAgreed: false });
  }

  /** For tests: no project at all. */
  clear(): void {
    this.projects = [];
    this.goals = [];
    this.tasks = [];
  }

  /** For tests: the goal as `patch` makes it. */
  changeGoal(id: string, patch: Partial<CrewGoal>): CrewGoal {
    return this.changedGoal(Object.assign(this.goal(id), patch));
  }

  /** For tests: a worker as `patch` makes it. */
  changeWorker(key: string, patch: Partial<CrewWorker>): void {
    for (const worker of this.workers) {
      if (workerKey(worker.worker) === key) Object.assign(worker, patch);
    }
    this.runtime.emit({ event: 'crew.workers', data: structuredClone(this.workers) });
  }

  /** For tests and the preview: `count` more tasks like `like`, all in its state. */
  addTasks(count: number, like: string, title: (index: number) => string): void {
    const of = this.task(like);
    for (let index = 0; index < count; index += 1) {
      const task = structuredClone(of);
      task.id = this.id('t');
      task.title = title(index);
      this.tasks.push(task);
    }
    for (const goal of this.goals) this.count(goal);
  }

  /** For tests and the preview: a lineup 駕駛員 proposes. */
  propose(lineup: Omit<CrewLineup, 'id' | 'workers' | 'state' | 'createdAt'>): CrewLineup {
    const made: CrewLineup = {
      ...lineup,
      id: this.id('l'),
      workers: structuredClone(this.workers),
      state: 'pending',
      createdAt: this.runtime.timestamp(),
    };
    this.lineups.unshift(made);
    this.runtime.emit({ event: 'crew.lineup', data: structuredClone(made) });
    return structuredClone(made);
  }
}
