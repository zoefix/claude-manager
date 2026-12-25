// The accounts' Codex as members of 協作 in the preview and the tests: an account that has it is
// one more worker, kept as the daemon does it, whatever the account's Claude is at; and where it
// has both, each is called by whose it is, wherever the crew names it.
// `?codex=signedIn&crewCodex` gives the Codex a card with a task at work; with `crewCodex=asking`
// the task asks something in its conversation, with `crewCodex=resting` it waits for its usage.
import { providerName, providersOf } from '@/features/claudeChat/provider';
import { accountOf, isAccount, providerOfWorker } from '@/features/crew/model/workers';
import type {
  CodexStatus,
  CrewGoal,
  CrewTask,
  CrewWorker,
  DaemonEvent,
  Instance,
  InstanceId,
  Provider,
  TeamMemberName,
  TeamMemberRef,
} from '../../types';
import { MOCK_CODEX_MODELS } from '../codex/models';
import type { MockInstance } from '../fixtures';
import { codexSample } from './chatSamples';
import { leadChatsOf } from './leadChats';
import { codexWindows } from './quotaSamples';
import { crewIds, FOLDER, goalIds, workerKey } from './samples';
import type { CrewState } from './state';

const MINUTE = 60_000;
const SCENES = ['working', 'asking', 'resting'] as const;
export type CodexScene = (typeof SCENES)[number];

export const codexIds = { card: 'm9cdex', task: 'tcodex', question: 'qcodex' } as const;
const SESSION = '0192f7a0-0009-7000-8000-00000000c0de';

const FOLLOWED: ReadonlySet<DaemonEvent['event']> = new Set([
  'snapshot',
  'instance.changed',
  'instance.status',
  'instance.removed',
]);

function sceneFromUrl(): CodexScene | null {
  if (typeof window === 'undefined') return null;
  const said = new URLSearchParams(window.location.search).get('crewCodex');
  if (said === null) return null;
  return SCENES.find((each) => each === said) ?? 'working';
}

/** What the account's `provider` is called: where the account has others too, by whose it is. */
function workerName(instance: Instance, provider: Provider): string {
  const hasOther = providersOf(instance).some((each) => each !== provider);
  return hasOther ? `${instance.name} · ${providerName(provider)}` : instance.name;
}

/** Everybody the goal names: who leads it, whom it waits for, and those who led it. */
function namedIn({ lead, waiting, delay, leadChanges = [] }: CrewGoal): TeamMemberName[] {
  const led = leadChanges.flatMap(({ from, to }) => [from, to]);
  return [lead, waiting?.worker, delay?.worker, ...led].flatMap((who) => (who ? [who] : []));
}

/** What keeps it from working, as the daemon tells it (`crew/workers/codex.rs`). */
function troubleOf({ setup, signIn }: CodexStatus): Pick<CrewWorker, 'problem' | 'detail'> | null {
  if (setup.kind === 'failed') {
    const isMissing = setup.error.code === 'codex_not_installed';
    return { problem: isMissing ? 'program_missing' : 'cannot_start', detail: setup.error.message };
  }
  const isOut = ['signedOut', 'ended', 'leftBehind'].includes(signIn.kind);
  return isOut ? { problem: 'signed_out' } : null;
}

export class CrewCodex {
  /** How each account's Codex was last heard to stand: only news of it changes its worker. */
  private readonly heard = new Map<InstanceId, string>();
  /** What decides how the agents are called, as last heard, of each account that ever had Codex. */
  private readonly called = new Map<InstanceId, string>();
  private scene = sceneFromUrl();
  private isShown = false;

  constructor(private readonly crew: CrewState) {
    crew.runtime.subscribe(({ event }) => {
      if (FOLLOWED.has(event)) this.follow();
    });
  }

  /** Gives the first of them a card, and a task as `scene` has it, as soon as an account has it. */
  show(scene: CodexScene): void {
    this.scene = scene;
    this.follow();
  }

  /** The account's Codex said what it has used, `ago` milliseconds ago; its worker tells of it. */
  wasRead(instance: InstanceId, ago: number): void {
    const { workers, runtime } = this.crew;
    const key = workerKey({ codex: instance });
    const worker = workers.find((each) => workerKey(each.worker) === key);
    if (!worker?.windows) return;
    const observedAt = new Date(runtime.now() - ago).toISOString();
    worker.windows = worker.windows.map((window) => ({ ...window, observedAt }));
    runtime.emit({ event: 'crew.workers', data: structuredClone(workers) });
  }

  /** The workers as the accounts are now. */
  follow(): void {
    const { crew } = this;
    const before = JSON.stringify(crew.workers);
    const accounts = crew.runtime.sortedInstances();
    const having = accounts.filter(({ instance }) => instance.hasCodex);
    crew.workers = crew.workers.filter(
      ({ worker }) =>
        !('codex' in worker) || having.some(({ instance }) => instance.id === worker.codex),
    );
    for (const entry of having) this.note(entry);
    for (const { instance } of accounts) this.rename(instance);
    if (JSON.stringify(crew.workers) !== before) {
      crew.countWorkers();
      crew.runtime.emit({ event: 'crew.workers', data: structuredClone(crew.workers) });
      for (const project of crew.projects) crew.tellInbox(project.id);
    }
    if (this.scene && !this.isShown) this.addMember(this.scene);
  }

  /** Calls the account's agents what they are called now, in all that names them. */
  private rename(instance: Instance): void {
    // One that never had Codex stays as the samples have it.
    if (!instance.hasCodex && !this.called.has(instance.id)) return;
    const said = JSON.stringify([instance.name, providersOf(instance)]);
    if (this.called.get(instance.id) === said) return;
    this.called.set(instance.id, said);
    const { workers, projects, goals, tasks, runtime } = this.crew;
    const nameOf = (worker: TeamMemberRef) => {
      const provider = accountOf(worker) === instance.id ? providerOfWorker(worker) : null;
      return provider && workerName(instance, provider);
    };
    for (const each of workers) each.name = nameOf(each.worker) ?? each.name;
    for (const project of projects) {
      const cards = project.members.filter(({ worker }) => nameOf(worker));
      for (const card of cards) card.workerName = nameOf(card.worker) ?? card.workerName;
      if (cards.length > 0) runtime.emit({ event: 'crew.project', data: structuredClone(project) });
    }
    for (const goal of goals) {
      const named = namedIn(goal).filter(({ worker }) => nameOf(worker));
      for (const each of named) each.name = nameOf(each.worker) ?? each.name;
      if (named.length > 0) runtime.emit({ event: 'crew.goal', data: structuredClone(goal) });
    }
    for (const task of tasks) {
      const name = nameOf(task.worker);
      if (!name) continue;
      task.workerName = name;
      runtime.emit({ event: 'crew.task', data: structuredClone(task) });
    }
  }

  private note({ instance, status }: MockInstance): void {
    const { workers, runtime } = this.crew;
    const reference: TeamMemberRef = { codex: instance.id };
    const at = (key: string) => workers.findIndex((each) => workerKey(each.worker) === key);
    const claude = at(workerKey({ account: instance.id }));
    let worker = workers[at(workerKey(reference))];
    if (!worker) {
      this.heard.delete(instance.id);
      worker = {
        worker: reference,
        name: workerName(instance, 'codex'),
        kind: 'account',
        state: 'ready',
        windows: codexWindows(runtime.now()),
        running: [],
        isLive: true,
      };
      const agents = workers.findIndex((each) => !isAccount(each.worker));
      const end = agents < 0 ? workers.length : agents;
      workers.splice(claude < 0 ? end : claude + 1, 0, worker);
    }
    if (instance.hasClaude === false && claude >= 0) workers.splice(claude, 1);

    const said = JSON.stringify(status.codex ?? null);
    if (this.heard.get(instance.id) === said) return;
    this.heard.set(instance.id, said);
    delete worker.problem;
    delete worker.detail;
    const trouble = status.codex && troubleOf(status.codex);
    if (trouble) {
      delete worker.until;
      Object.assign(worker, trouble, { state: 'unavailable' });
    } else if (worker.state === 'unavailable') worker.state = 'ready';
  }

  private addMember(scene: CodexScene): void {
    const { crew } = this;
    const worker = crew.workers.find((each) => 'codex' in each.worker);
    if (!worker) return;
    this.isShown = true;
    const now = crew.runtime.now();
    const at = (minutesAgo: number) => new Date(now - minutesAgo * MINUTE).toISOString();
    if (scene === 'resting') {
      worker.windows = codexWindows(now, true);
      worker.state = 'resting';
      worker.until = worker.windows[0]?.resetsAt;
    }
    const project = crew.project(crewIds.app);
    const card = crew.member(
      {
        name: '串接',
        worker: worker.worker,
        avatar: { kind: 'icon', icon: 'architecture', color: 'indigo' },
        model: MOCK_CODEX_MODELS[0]?.id,
        effort: 'high',
        seats: 2,
      },
      codexIds.card,
    );
    project.members.push(card);
    const states: Record<CodexScene, Pick<CrewTask, 'state' | 'next'> & Partial<CrewTask>> = {
      working: {
        state: 'working',
        next: 'member',
        activity: { kind: 'command', text: 'pnpm test src/auth', since: at(1) },
      },
      asking: {
        state: 'asking',
        next: 'you',
        question: {
          id: codexIds.question,
          kind: 'question',
          text: '測試要先跑哪一邊？',
          to: 'you',
          at: at(4),
        },
      },
      resting: {
        state: 'waiting',
        next: 'itself',
        wait: { reason: 'resting', until: worker.until },
      },
    };
    const task: CrewTask = {
      id: codexIds.task,
      goal: goalIds.signIn,
      project: project.id,
      title: '登入回呼頁',
      member: card.id,
      memberName: card.name,
      worker: card.worker,
      workerName: card.workerName,
      workspace: 'own',
      input: { isLive: true, canContinue: true },
      hasTranscript: false,
      model: card.model,
      effort: card.effort,
      session: SESSION,
      branch: `cm/${codexIds.task}`,
      worktree: `${FOLDER}/.claude/worktrees/cm-${codexIds.task}`,
      summary: '回呼頁接好了，正在補測試。',
      changes: { files: 4, insertions: 132, deletions: 18 },
      createdAt: at(26),
      startedAt: at(25),
      since: at(23),
      ...states[scene],
    };
    crew.tasks.push(task);
    const chats = leadChatsOf(crew.runtime);
    const [items, status] = codexSample(task, now);
    chats.put(SESSION, items, status, 'codex');
    chats.onAnswered((session) => {
      if (session === SESSION && task.state === 'asking') crew.goOn(task);
    });
    crew.changedProject(project);
    crew.changed(task);
  }
}
