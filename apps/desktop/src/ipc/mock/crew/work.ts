// The mock's answers on goals and tasks.
import { takesCommands } from '@/features/claudeChat/provider';
import { isAgentCommand } from '@/features/claudeChat/slash/agentCommand';
import { MAX_GOAL_TITLE_CHARS } from '@/features/crew/lineup/model/limits';
import { accountOf, providerOfWorker } from '@/features/crew/model/workers';
import type { CrewGoal, CrewSent, CrewTask, TeamMemberRef } from '../../types';
import { leadChatsOf } from './leadChats';
import { type CrewState, type Handlers, missing, refused, resultOf } from './state';

const LEFT_BEHIND =
  'it had changes that were not committed: they are committed on cm/sign-in-t00002, which stays';

const copy = <T>(value: T): T => structuredClone(value);

/** What `crew.tasks` searches of a task. */
function searched(crew: CrewState, task: CrewTask): string {
  const { id, ref, title, summary, scope } = task;
  return [id, ref, title, summary, crew.specs.get(id), ...(scope ?? [])].join(' ');
}

/** A goal's title as the daemon takes it: one line, trimmed, of at most 80 characters. */
function goalTitle(text: string): string {
  const title = text.trim();
  if (title === '') throw refused('invalid_request', 'title is empty', { reason: 'empty' });
  if (Array.from(title).length > MAX_GOAL_TITLE_CHARS) {
    throw refused('invalid_request', 'title is too long', { reason: 'too_long' });
  }
  // biome-ignore lint/suspicious/noControlCharactersInRegex: these are what is looked for.
  if (/[\u0000-\u001f\u007f-\u009f]/.test(title)) {
    throw refused('invalid_request', 'title has control characters', { reason: 'control' });
  }
  return title;
}

/** The mock repository's local branches; the folder is on the first. */
const BRANCHES = ['main', 'release/2.4', 'feature/sign-in'];

/** A goal's chosen base as the daemon takes it: empty is none, else one of the branches. */
function chosenBase(base: string): string | undefined {
  const name = base.trim();
  if (name === '') return undefined;
  if (!BRANCHES.includes(name)) {
    throw refused('invalid_request', `no local branch ${name}`, {
      field: 'base',
      reason: 'not_found',
    });
  }
  return name;
}

/** Named, put away or spoken to by the person, a goal a 駕駛員 opened needs no notice any more. */
function seenNewGoal(goal: CrewGoal): void {
  const rest = goal.asks?.filter((ask) => ask.kind !== 'new_goal') ?? [];
  if (rest.length > 0) goal.asks = rest;
  else delete goal.asks;
}

/**
 * What a conversation of `lead`'s would never take is refused before anything waits for it.
 * `isFirst`: a goal begins with it, whose agent hears its own app's commands there as words.
 */
function checkWords(text: string, lead: TeamMemberRef | undefined, isFirst = false) {
  // biome-ignore lint/suspicious/noControlCharactersInRegex: these are what is looked for.
  if (/[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f-\u009f]/.test(text)) {
    throw refused('invalid_request', 'control characters', { field: 'text', reason: 'control' });
  }
  const provider = lead && providerOfWorker(lead);
  if (isAgentCommand(provider, text) && (takesCommands(provider) || !isFirst)) {
    throw refused('invalid_request', 'not a command', { reason: 'command' });
  }
}

export function workHandlers(crew: CrewState) {
  return {
    'crew.goals': ({ project }) => copy(crew.goals.filter((goal) => goal.project === project)),
    'crew.branches': () => ({ current: BRANCHES[0], branches: [...BRANCHES] }),
    'crew.startGoal': ({ project: id, text, images, folder, base }) => {
      const project = crew.project(id);
      const lead = project.members.find((member) => member.isLead);
      checkWords(text, lead?.worker, true);
      const workBranch = base === undefined ? undefined : chosenBase(base);
      const at = crew.runtime.timestamp();
      const instance = lead && accountOf(lead.worker);
      const session = `0192f7a0-0008-7000-8000-${String(crew.goals.length).padStart(12, '0')}`;
      const goal: CrewGoal = {
        id: crew.id('o'),
        project: id,
        title: text.split('\n')[0]?.slice(0, 120) ?? '',
        folder: folder ?? project.folders[0] ?? '',
        ...(workBranch ? { workBranch } : {}),
        state: lead ? 'running' : 'waiting',
        ...(lead && instance
          ? {
              lead: { worker: lead.worker, name: lead.workerName },
              session,
              chat: { instance, session },
            }
          : {
              waiting: { reason: 'no_lead' },
              waitingMessages: [
                { key: 'first', text, ...(images ? { images: images.length } : {}), at },
              ],
            }),
        counts: {
          needsYou: 0,
          working: 0,
          waiting: 0,
          forLead: 0,
          closed: 0,
          landed: 0,
          unlanded: 0,
          unmerged: 0,
        },
        createdAt: at,
        updatedAt: at,
      };
      crew.goals.unshift(goal);
      const provider = (lead && providerOfWorker(lead.worker)) ?? undefined;
      if (goal.chat) leadChatsOf(crew.runtime).start(session, text, images, provider);
      return crew.changedGoal(goal);
    },
    'crew.openGoal': ({ goal: id, anew }) => {
      const goal = crew.goal(id);
      if (anew) {
        crew.delays.takeOver(goal);
        return crew.changedGoal(goal);
      }
      if (crew.delays.isStopped(goal)) crew.delays.resume(goal);
      else if (goal.state === 'idle') crew.delays.takeUp(goal);
      else return copy(goal);
      return crew.changedGoal(goal);
    },
    'crew.sendGoal': ({ goal: id, key, text, images }) => {
      const goal = crew.goal(id);
      if (goal.isArchived) {
        throw refused('invalid_request', 'the goal is archived', { reason: 'archived' });
      }
      checkWords(text, (goal.lead ?? goal.waiting?.worker)?.worker);
      if (!crew.heard.has(key)) {
        crew.heard.add(key);
        if (goal.state === 'idle') crew.delays.takeUp(goal);
        if (goal.chat) leadChatsOf(crew.runtime).hear(goal.chat.session, text, images, key);
        else crew.delays.keep(goal, key, text, images);
        if (crew.delays.isStopped(goal)) crew.delays.resume(goal);
      }
      seenNewGoal(goal);
      return crew.changedGoal(goal);
    },
    'crew.updateGoal': ({ goal: id, title, isArchived, base }) => {
      const goal = crew.goal(id);
      if (base !== undefined) {
        if (goal.branch) {
          throw refused('invalid_request', 'its branch is already made', {
            field: 'base',
            reason: 'already_made',
          });
        }
        const workBranch = chosenBase(base);
        if (workBranch) goal.workBranch = workBranch;
        else delete goal.workBranch;
      }
      if (title !== undefined) goal.title = goalTitle(title);
      if (isArchived === true) {
        goal.isArchived = true;
        goal.state = 'idle';
        delete goal.chat;
      } else if (isArchived === false) delete goal.isArchived;
      seenNewGoal(goal);
      return crew.changedGoal(goal);
    },
    'crew.stopGoal': ({ goal: id }) => {
      for (const task of crew.tasks) {
        if (task.goal !== id) continue;
        if (task.state === 'working' || task.state === 'waiting') crew.stop(task, 'by_you');
      }
      const goal = crew.goal(id);
      if (goal.session) leadChatsOf(crew.runtime).interrupt(goal.session);
      return crew.changedGoal(goal);
    },
    'crew.landGoal': ({ goal: id }) => {
      const goal = crew.goal(id);
      const at = crew.runtime.timestamp();
      goal.landing = {
        state: 'landed',
        into: goal.landing?.into ?? 'main',
        ahead: 0,
        commit: 'b7d31f2',
        at,
        by: 'user',
      };
      crew.landed(goal, at);
      return crew.changedGoal(goal);
    },
    'crew.dismissLanding': ({ goal: id }) => {
      const goal = crew.goal(id);
      const { landing } = goal;
      if (landing?.state !== 'blocked' || !landing.problem || landing.problem === 'ask_first') {
        throw refused('invalid_request', 'nothing blocks its landing', { reason: 'not_now' });
      }
      landing.dismissed = { problem: landing.problem, at: crew.runtime.timestamp() };
      return crew.changedGoal(goal);
    },
    'crew.tasks': ({ project, goal, text, closed, result, after, limit }) => {
      const found = crew.tasks
        .filter(
          (task) =>
            (goal ? task.goal === goal : !project || task.project === project) &&
            // A result is of open tasks and closed ones alike.
            (result
              ? resultOf(task) === result
              : (task.state === 'closed') === (closed ?? false)) &&
            (!text || searched(crew, task).includes(text)),
        )
        .toSorted((a, b) => b.createdAt.localeCompare(a.createdAt) || b.id.localeCompare(a.id));
      const from = after ? found.findIndex((task) => task.id === after) + 1 : 0;
      const size = limit ?? 200;
      const tasks = found.slice(from, from + size);
      const last = tasks.at(-1);
      return {
        tasks: copy(tasks),
        total: found.length,
        ...(from + size < found.length && last ? { next: last.id } : {}),
      };
    },
    'crew.taskDetail': ({ task: id }) => {
      const task = crew.task(id);
      const { tier } =
        crew.projects
          .flatMap((project) => project.members)
          .find((member) => member.id === task.member) ?? {};
      const watches = crew.watches.filter((watch) => watch.task === id);
      return {
        task: copy(task),
        ...(tier ? { tier } : {}),
        spec: crew.specs.get(id) ?? `${task.title}。做完跑測試並回報。`,
        ...(task.outcome
          ? { report: `${task.summary ?? ''}\n\n- 改了 4 個檔案\n- 測試 12 項通過` }
          : {}),
        ...(crew.kept.has(id) ? { kept: crew.kept.get(id) } : {}),
        ...(crew.cards.has(id) ? { reportCard: copy(crew.cards.get(id)) } : {}),
        ...(watches.length > 0 ? { watches: copy(watches) } : {}),
        files: task.changes
          ? [
              { path: 'src/auth/session.rs', added: 120, removed: 8 },
              { path: 'src/auth/limit.rs', added: 70, removed: 0 },
            ]
          : [],
        history: [
          { at: task.createdAt, by: 'lead', what: 'created' },
          ...(task.startedAt ? [{ at: task.startedAt, what: 'started' as const }] : []),
        ],
      };
    },
    'crew.oldWorktrees': ({ project }) => copy(crew.oldWorktrees(project)),
    'crew.cleanOldWorktrees': ({ project }) => {
      const old = crew.oldWorktrees(project);
      old.isAgreed = true;
      for (const task of old.tasks) delete task.kept;
      return copy(old);
    },
    'crew.transcript': (query) => {
      crew.task(query.job);
      return crew.transcripts.page(query);
    },
    'crew.addImage': ({ job, data }) => {
      const image = { mediaType: 'image/png', width: 640, height: 400 };
      if (crew.tasks.some((task) => task.id === job)) return { id: crew.id('i'), image };
      const { id } = leadChatsOf(crew.runtime).images.add({ instance: job, data });
      return { id, image };
    },
    'crew.send': ({ task: id, text, interrupt }): CrewSent => {
      const task = crew.task(id);
      const message = crew.id('m');
      crew.transcripts.append(id, [
        { kind: 'message', from: 'user', text, images: [], id: message },
        { kind: 'delivery', id: message, state: 'delivered' },
      ]);
      if (task.session && task.state !== 'waiting') {
        leadChatsOf(crew.runtime).tell(task.session, text);
      }
      if (task.state === 'working') {
        const isLive = task.input.isLive;
        if (!isLive && !interrupt) task.unread = (task.unread ?? 0) + 1;
        return {
          id: message,
          when: interrupt ? 'interrupts' : isLive ? 'next_step' : 'turn_end',
          state: isLive || interrupt ? 'delivered' : 'queued',
          task: crew.changed(task),
        };
      }
      if (task.state === 'waiting') {
        task.unread = (task.unread ?? 0) + 1;
        return { id: message, when: 'with_start', state: 'queued', task: crew.changed(task) };
      }
      return { id: message, when: 'resumes', state: 'delivered', task: crew.goOn(task) };
    },
    'crew.answer': ({ task: id, question }) => {
      const task = crew.task(id);
      if (task.question?.id !== question) {
        throw refused('conflict', 'the question was answered already', { reason: 'answered' });
      }
      return crew.goOn(task);
    },
    'crew.stopTask': ({ task: id }) => crew.stop(crew.task(id), 'by_you'),
    'crew.moveTask': ({ task: id, member }) => {
      const task = crew.task(id);
      const card = crew.project(task.project).members.find((each) => each.id === member);
      if (!card) throw missing('member');
      const before = providerOfWorker(task.worker);
      const provider = providerOfWorker(card.worker);
      task.member = card.id;
      task.memberName = card.name;
      task.worker = card.worker;
      task.workerName = card.workerName;
      // The new member starts from its own card.
      task.model = card.model;
      task.effort = card.effort;
      task.tier = card.tier;
      if (before && provider && provider !== before) {
        // Neither takes up the other's conversation.
        task.session = crypto.randomUUID();
        crew.seedChat(task, crew.runtime.now());
      }
      return crew.goOn(task);
    },
    'crew.mergeTasks': ({ tasks }) =>
      tasks.map((id) => {
        const task = crew.task(id);
        if (task.title.includes('權杖')) {
          return { task: copy(task), result: 'conflict', files: ['src/auth/session.rs'] };
        }
        const { handIn } = crew.project(task.project);
        crew.handInAsks.delete(id);
        if (handIn && task.changes) {
          task.next = 'itself';
          task.handIn = {
            state: 'queued',
            position: 1,
            commit: 'e5f6a7b',
            ...(handIn.status ? {} : { byHand: true }),
            at: crew.runtime.timestamp(),
          };
          return { task: crew.changed(task), result: 'handed_in' as const };
        }
        task.next = 'nobody';
        task.closed = {
          how: task.changes ? 'merged' : 'accepted',
          ...(task.changes ? { commit: 'd4e5f60' } : {}),
          by: 'user',
          at: crew.runtime.timestamp(),
        };
        return {
          task: crew.changed(task, 'closed'),
          result: task.changes ? ('merged' as const) : ('nothing' as const),
          ...(task.title.includes('表單樣式') ? { reason: LEFT_BEHIND } : {}),
        };
      }),
    'crew.closeTask': ({ task: id, how, keepWorktree }) => {
      const task = crew.task(id);
      if (task.handIn && ['sending', 'queued', 'verifying'].includes(task.handIn.state)) {
        throw refused('invalid_request', 'withdraw the hand-in first', { reason: 'handed_in' });
      }
      task.next = 'nobody';
      task.closed = {
        how,
        by: 'user',
        at: crew.runtime.timestamp(),
        ...(keepWorktree ? { keepsWorktree: true } : {}),
      };
      return crew.changed(task, 'closed');
    },
  } satisfies Partial<Handlers>;
}
