// What the mock's 協作 computes from its state: the inbox, a day's page, a goal's flow,
// worktrees, machines.
import { isForPerson } from '@/features/crew/model/approval';
import { enginesOf, resolveEngine } from '@/features/engines/engineModel';
import type {
  ClaudeEngine,
  CrewBranchHealth,
  CrewDay,
  CrewDigest,
  CrewDigestEntry,
  CrewFlow,
  CrewFlowStage,
  CrewFlowStep,
  CrewInbox,
  CrewInboxItem,
  CrewInboxKind,
  CrewMachines,
  CrewMember,
  CrewProblem,
  CrewTask,
  CrewUrgency,
  CrewWaitReason,
  CrewWorker,
  CrewWorktreeEntry,
  CrewWorktreeState,
  CrewWorktrees,
} from '../../types';
import { ids } from '../fixtures';
import { workerKey } from './samples';
import type { CrewState } from './state';

const MINUTE = 60_000;
const DAY = 24 * 60 * MINUTE;
const MB = 1024 * 1024;

export function inboxOf(crew: CrewState, project: string): CrewInbox {
  const view = crew.projects.find((each) => each.id === project);
  const items: CrewInboxItem[] = [];
  for (const task of crew.tasks) {
    if (task.project !== project) continue;
    const of = { goal: task.goal, task: task.id, title: task.title };
    const { question } = task;
    if (task.state === 'asking' && question && isForPerson(question)) {
      const kind = question.kind === 'command' ? 'approval' : 'question';
      items.push({
        ...of,
        key: `${kind}:${task.id}`,
        kind,
        worker: { worker: task.worker, name: task.workerName },
        text: question.text,
        ...(question.command ? { detail: question.command } : {}),
        ...(question.options ? { options: [...question.options] } : {}),
        ...(question.summary ? { summary: question.summary } : {}),
        ...(question.passedOn ? { passedOn: structuredClone(question.passedOn) } : {}),
        ...(question.script ? { script: structuredClone(question.script) } : {}),
        id: question.id,
        at: question.passedOn?.at ?? question.at,
      });
    }
    const asked = crew.handInAsks.get(task.id);
    const isSettled = task.state === 'done' || task.state === 'stopped';
    if (asked && isSettled && view?.askBeforeLanding && view.handIn && !task.handIn) {
      items.push({
        ...of,
        key: `hand_in:${task.id}`,
        kind: 'hand_in',
        worker: { worker: task.worker, name: task.workerName },
        detail: view.handIn.command,
        at: asked,
      });
    }
    if (task.wait?.wider) {
      items.push({
        ...of,
        key: `folder:${task.id}`,
        kind: 'folder',
        folder: { ...task.wait.wider },
        at: task.since,
      });
    }
  }
  for (const goal of crew.goals) {
    if (goal.project !== project || goal.isArchived) continue;
    const of = { goal: goal.id, title: goal.title };
    for (const ask of goal.asks ?? []) {
      // A goal another 駕駛員 opened: its notice names that goal's title.
      const isNewGoal = ask.kind === 'new_goal';
      items.push({
        ...of,
        key: isNewGoal ? `new_goal:${ask.id}` : `ask:${ask.id}`,
        kind: isNewGoal ? 'new_goal' : ask.kind === 'report' ? 'report' : 'ask',
        ...(ask.task ? { task: ask.task } : {}),
        text: ask.text,
        ...(ask.options ? { options: [...ask.options] } : {}),
        ...(ask.recommended ? { recommended: ask.recommended } : {}),
        ...(ask.urgency ? { urgency: ask.urgency } : {}),
        ...(ask.due ? { due: ask.due } : {}),
        id: ask.id,
        at: ask.at,
      });
    }
    if (goal.menuSince) {
      items.push({ ...of, key: `menu:${goal.id}`, kind: 'lead_menu', at: goal.menuSince });
    }
    if (goal.cardSince) {
      items.push({ ...of, key: `card:${goal.id}`, kind: 'chat_card', at: goal.cardSince });
    }
    for (const rule of goal.rules ?? []) {
      if (rule.state !== 'proposed') continue;
      items.push({
        ...of,
        key: `rule:${goal.id}:${rule.id}`,
        kind: 'rule',
        id: rule.id,
        rule: structuredClone(rule),
        text: rule.reason ?? rule.value,
        detail: `${rule.kind}:${rule.value}`,
        at: rule.proposedAt,
      });
    }
    // A project with a hand-in command lands no goal.
    const asks = view?.askBeforeLanding && !view.handIn;
    if (asks && goal.landing?.state === 'open' && goal.landing.ahead > 0) {
      items.push({ ...of, key: `merge:${goal.id}`, kind: 'merge', at: goal.updatedAt });
    }
  }
  for (const lineup of crew.lineups) {
    if (lineup.project !== project || lineup.state !== 'pending') continue;
    items.push({
      key: `lineup:${lineup.id}`,
      kind: 'lineup',
      goal: lineup.goal,
      id: lineup.id,
      text: lineup.intro,
      at: lineup.createdAt,
    });
  }
  items.push(...signInItems(crew, view?.members ?? []));
  const rank = (item: CrewInboxItem) => URGENCY_RANK[item.urgency ?? 'normal'];
  return {
    project,
    items: items.toSorted((a, b) => rank(a) - rank(b) || a.at.localeCompare(b.at)),
  };
}

const URGENCY_RANK: Record<CrewUrgency, number> = { high: 0, normal: 1, low: 2 };

/** The tray's card for each of a sign-in's troubles it has one for. */
const TROUBLE_KINDS: Partial<Record<CrewProblem, CrewInboxKind>> = {
  signed_out: 'sign_in',
  needs_authorization: 'authorize',
  org_settings: 'org_settings',
};

/** What only the person ends of the sign-ins the cards work with, each account or agent once. */
function signInItems(crew: CrewState, members: readonly CrewMember[]): CrewInboxItem[] {
  const items = new Map<string, CrewInboxItem>();
  const at = new Date(crew.runtime.now() - 60 * MINUTE).toISOString();
  for (const member of members) {
    const key = workerKey(member.worker);
    const worker = crew.workers.find((each) => workerKey(each.worker) === key);
    if (!worker) continue;
    const { problem } = signInOf(crew, worker, member.engine);
    const kind = problem && TROUBLE_KINDS[problem];
    if (!kind) continue;
    items.set(key, {
      key: `${kind}:${key}`,
      kind,
      worker: { worker: worker.worker, name: worker.name },
      at,
    });
  }
  return [...items.values()];
}

/** How the sign-in a card works with stands: 桌面版's own where that is another. */
function signInOf(
  crew: CrewState,
  worker: CrewWorker,
  choice: ClaudeEngine | undefined,
): Pick<CrewWorker, 'problem'> {
  if (!('account' in worker.worker) || !worker.desktop) return worker;
  const { instance, status } = crew.runtime.findInstance(worker.worker.account);
  const engine = resolveEngine(enginesOf(status), choice, instance.engine);
  return engine === 'desktop' ? worker.desktop : worker;
}

function entry(task: CrewTask, at: string, more: Partial<CrewDigestEntry> = {}): CrewDigestEntry {
  return {
    task: task.id,
    goal: task.goal,
    title: task.title,
    ...(task.ref ? { ref: task.ref } : {}),
    memberName: task.memberName,
    at,
    ...more,
  };
}

export function digestOf(crew: CrewState, project: string, day: CrewDay): CrewDigest {
  const view = crew.project(project);
  const midnight = new Date(crew.runtime.now());
  midnight.setHours(0, 0, 0, 0);
  const start = new Date(midnight);
  if (day === 'yesterday') start.setDate(start.getDate() - 1);
  const from = start.toISOString();
  const to = day === 'today' ? crew.runtime.timestamp() : midnight.toISOString();
  const within = (at: string) => at >= from && at <= to;
  const tasks = crew.tasks.filter((task) => task.project === project);
  const now = (state: CrewTask['state']) =>
    day === 'today'
      ? tasks.filter((task) => task.state === state).map((task) => entry(task, task.since))
      : [];
  return {
    project,
    day,
    from,
    to,
    merged: tasks.flatMap((task) =>
      task.closed?.how === 'merged' && within(task.closed.at)
        ? [entry(task, task.closed.at, { how: 'merged' })]
        : [],
    ),
    returned: tasks.flatMap((task) => {
      if (task.handIn?.state === 'rejected' && within(task.handIn.at)) {
        return [entry(task, task.handIn.at, { reason: task.handIn.reason })];
      }
      return task.closed?.how === 'discarded' && within(task.closed.at)
        ? [entry(task, task.closed.at, { how: 'discarded' })]
        : [];
    }),
    working: now('working'),
    waiting: now('waiting'),
    boss: inboxOf(crew, project).items,
    quota: crew.workers
      .filter((worker) =>
        view.members.some((member) => workerKey(member.worker) === workerKey(worker.worker)),
      )
      .map((worker) => ({
        worker: worker.worker,
        name: worker.name,
        windows: structuredClone(worker.windows ?? []),
        ...(worker.holdsNewStarts ? { holdsNewStarts: true } : {}),
      })),
  };
}

/** Waits that only hold a task back from starting: not on other work, a condition or a pause. */
const SHORT_WAITS: ReadonlySet<CrewWaitReason> = new Set([
  'seat',
  'resting',
  'memory',
  'capacity',
  'quota',
  'chats',
]);

/** Handed in and not taken in yet, as the daemon tells it (`handin::is_pending`). */
function isHandedIn(task: CrewTask): boolean {
  const { handIn } = task;
  if (task.state === 'closed' || !handIn) return false;
  if (handIn.state === 'merged') return task.settledAt !== undefined && task.settledAt <= handIn.at;
  return handIn.state === 'sending' || handIn.state === 'queued' || handIn.state === 'verifying';
}

/** Where an open task waits on its way into the work branch, and since when (`flow::stage_of`). */
function stageOf(task: CrewTask): [CrewFlowStep, string] | null {
  if (task.state === 'closed') return null;
  if (task.next === 'you') return ['you', task.question?.at ?? task.since];
  if (isHandedIn(task)) return ['queue', task.handIn?.at ?? task.since];
  if (task.next === 'lead') return ['lead', task.since];
  const isShort = task.wait !== undefined && SHORT_WAITS.has(task.wait.reason);
  return task.state === 'waiting' && isShort ? ['start', task.since] : null;
}

/** The stages where something waits, the most stuck first: by how long all of it waits. */
function ranked(waits: ReadonlyMap<CrewFlowStep, string[]>, now: number): CrewFlowStage[] {
  const total = (times: readonly string[]) =>
    times.reduce((sum, at) => sum + now - Date.parse(at), 0);
  return [...waits]
    .toSorted(([, one], [, other]) => total(other) - total(one) || other.length - one.length)
    .map(([step, times]) => ({
      step,
      count: times.length,
      oldest: times.reduce((first, at) => (at < first ? at : first)),
    }));
}

/**
 * What the project's status command last said of the work branch: as it last checked a hand-in,
 * red while one was turned away in the past day.
 */
function branchOf(crew: CrewState, project: string): CrewBranchHealth | undefined {
  if (!crew.project(project).handIn?.status) return undefined;
  const handIns = crew.tasks.flatMap((task) =>
    task.project === project && task.handIn ? [task.handIn] : [],
  );
  const at = handIns.reduce(
    (last, { checkedAt }) => (checkedAt && checkedAt > last ? checkedAt : last),
    '',
  );
  if (at === '') return undefined;
  const dayAgo = new Date(crew.runtime.now() - DAY).toISOString();
  const isRed = handIns.some((handIn) => handIn.state === 'rejected' && handIn.at >= dayAgo);
  return { state: isRed ? 'red' : 'green', at };
}

/** `crew.flow`, as `crew/results/flow.rs` tells it from the same state. */
export function flowOf(crew: CrewState, goal: string): CrewFlow {
  const { project } = crew.goal(goal);
  const now = crew.runtime.now();
  const midnight = new Date(now);
  midnight.setHours(0, 0, 0, 0);
  const today = midnight.toISOString();
  midnight.setDate(midnight.getDate() - 1);
  const yesterday = midnight.toISOString();
  const waits = new Map<CrewFlowStep, string[]>();
  const wait = (step: CrewFlowStep, since: string) => {
    waits.set(step, [...(waits.get(step) ?? []), since]);
  };
  const queue: number[] = [];
  let landedToday = 0;
  let landedYesterday = 0;
  for (const task of crew.tasks) {
    if (task.goal !== goal) continue;
    const { closed } = task;
    if (task.state === 'closed') {
      if (closed?.how !== 'merged') continue;
      if (closed.landedAt === undefined) {
        queue.push(Date.parse(task.settledAt ?? task.since));
        wait('land', task.since);
      } else if (closed.landedAt >= today) landedToday += 1;
      else if (closed.landedAt >= yesterday) landedYesterday += 1;
      continue;
    }
    if (task.state === 'done' || isHandedIn(task)) {
      queue.push(Date.parse(task.settledAt ?? task.since));
    }
    const stage = stageOf(task);
    if (stage) wait(...stage);
  }
  for (const item of inboxOf(crew, project).items) {
    if (item.goal === goal && item.task === undefined) wait('you', item.at);
  }
  const since = queue.length > 0 ? queue.reduce((sum, at) => sum + at, 0) / queue.length : null;
  const branch = branchOf(crew, project);
  return {
    goal,
    landedToday,
    landedYesterday,
    queue: queue.length,
    ...(since === null ? {} : { queueSince: new Date(Math.round(since)).toISOString() }),
    ...(branch ? { branch } : {}),
    stages: ranked(waits, now),
  };
}

function worktreeState(task: CrewTask): CrewWorktreeState | null {
  if (task.state === 'closed') {
    if (task.closed?.keepsWorktree) return 'kept';
    return task.closed?.how === 'merged' ? 'merged' : null;
  }
  if (task.handIn && task.handIn.state !== 'withdrawn') return 'hand_in';
  return task.state === 'done' ? 'done' : 'active';
}

export function worktreesOf(crew: CrewState, project: string): CrewWorktrees {
  const view = crew.project(project);
  const items: CrewWorktreeEntry[] = [];
  let merged = 0;
  for (const [index, task] of crew.tasks.entries()) {
    const state = task.project === project && task.worktree ? worktreeState(task) : null;
    if (!state || !task.worktree) continue;
    // Merged worktrees are cleared as they close; the preview shows a few that stayed.
    if (state === 'merged' && ++merged > 2) continue;
    items.push({
      path: task.worktree,
      ...(task.branch ? { branch: task.branch } : {}),
      task: task.id,
      goal: task.goal,
      title: task.title,
      state,
      isMerged: state === 'merged',
      bytes: (180 + ((index * 97) % 900)) * MB,
      changedAt: task.since,
    });
  }
  const folder = `${view.folders[0] ?? ''}/.claude/worktrees`;
  const changedAt = new Date(crew.runtime.now() - 3 * 24 * 60 * MINUTE).toISOString();
  if (view.spareWorktrees) {
    items.push({
      path: `${folder}/cm-spare-1`,
      state: 'spare',
      isMerged: false,
      bytes: 310 * MB,
      changedAt,
    });
  }
  if (items.length > 0) {
    items.push({
      path: `${folder}/cm-old-search`,
      branch: 'cm/old-search',
      state: 'unknown',
      isMerged: false,
      bytes: 1240 * MB,
      changedAt,
    });
  }
  return {
    project,
    items: items.filter((item) => !crew.removedWorktrees.has(item.path)),
    isMeasuring: false,
  };
}

export function machinesOf(crew: CrewState, project: string): CrewMachines {
  const view = crew.project(project);
  const since = (minutes: number) => new Date(crew.runtime.now() - minutes * MINUTE).toISOString();
  return {
    project,
    buildSlots: {
      slots: 2,
      running: [
        {
          name: 'Personal',
          account: ids.personal,
          task: 't00003',
          label: 'cargo test -p auth',
          since: since(2),
        },
        { name: 'Research', account: ids.research, label: 'pnpm build', since: since(6) },
      ],
      queued: [{ name: 'Work', account: ids.work, label: 'cargo clippy', since: since(1) }],
    },
    machines: view.machineCommand
      ? [
          {
            name: 'linux-box',
            slots: 4,
            running: [{ label: 'integration tests', task: 't00003', since: since(9) }],
            queued: [],
          },
          { name: 'mac-mini', slots: 1, running: [], queued: [{ label: 'notarize' }] },
        ]
      : [],
    ...(view.machineCommand ? { checkedAt: since(0) } : {}),
    hasCommand: view.machineCommand !== undefined,
    ...(crew.chatSeats ? { chats: { ...crew.chatSeats } } : {}),
  };
}
