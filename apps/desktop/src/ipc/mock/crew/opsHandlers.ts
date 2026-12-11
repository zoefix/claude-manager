// The mock's answers on the inbox, a goal's flow, batches, forks, hand-ins, worktrees, waits,
// jobs, machines, handover pages, asks and reviews (docs/crew.md); approvals are
// `approvals.ts`'s. The refusal reasons are those the daemon uses.
import { toApiError } from '../../errors';
import type { CrewGoal, CrewKeptWorktree, CrewTask } from '../../types';
import { decisionsOf, recordDecision } from './decisions';
import { withDisks } from './disks';
import { handoverOf, keepAnswer } from './handover';
import { sampleDiff } from './opsSamples';
import { digestOf, flowOf, inboxOf, machinesOf, worktreesOf } from './opsViews';
import { type CrewState, type Handlers, missing, refused } from './state';
import { workHandlers } from './work';

const copy = <T>(value: T): T => structuredClone(value);

const notNow = (message: string) => refused('invalid_request', message, { reason: 'not_now' });

/** Tasks that waited for this hand-in go on to wait for a seat. */
function letGo(crew: CrewState, of: CrewTask): void {
  for (const task of crew.tasks) {
    if (task.wait?.reason !== 'hand_in' || !task.wait.tasks?.includes(of.id)) continue;
    task.wait = { reason: 'seat' };
    crew.changed(task);
  }
}

/** The ask settled, with the person's `answer`, or dismissed without one. */
function withoutAsk(crew: CrewState, id: string, ask: string, answer?: string): CrewGoal {
  const goal = crew.goal(id);
  const settled = goal.asks?.find((each) => each.id === ask);
  if (!settled) throw refused('conflict', 'it was answered already', { reason: 'answered' });
  recordDecision(crew, goal.id, settled, answer);
  const rest = goal.asks?.filter((each) => each !== settled) ?? [];
  if (rest.length > 0) goal.asks = rest;
  else delete goal.asks;
  keepAnswer(crew, settled, answer);
  return crew.changedGoal(goal);
}

export function opsHandlers(crew: CrewState) {
  const work = workHandlers(crew);
  return {
    'crew.inbox': ({ project }) => {
      crew.project(project);
      return inboxOf(crew, project);
    },
    'crew.digest': ({ project, day }) => digestOf(crew, project, day),
    'crew.flow': ({ goal }) => flowOf(crew, goal),
    'crew.batch': ({ tasks, action, text, how, member }) => {
      if (action === 'send' && !text?.trim()) {
        throw refused('invalid_request', 'say what to send', { reason: 'text' });
      }
      const step = (id: string): CrewTask => {
        const task = crew.task(id);
        switch (action) {
          case 'send':
            return work['crew.send']({ task: id, text: text ?? '' }).task;
          case 'close':
            if (how !== 'accepted' && how !== 'kept') throw notNow('close accepted or kept');
            return work['crew.closeTask']({ task: id, how });
          case 'move':
            return work['crew.moveTask']({ task: id, member: member ?? '' });
          case 'stop':
            return work['crew.stopTask']({ task: id });
          case 'first':
            if (!task.wait) throw notNow('it does not wait');
            task.wait = { ...task.wait, order: 1 };
            return crew.changed(task);
          case 'continue':
            if (task.state !== 'stopped') throw notNow('it is not stopped');
            return crew.goOn(task);
        }
      };
      return tasks.map((id) => {
        try {
          return { id, task: step(id) };
        } catch (error) {
          const { message, params } = toApiError(error);
          return { id, error: message, reason: params?.reason ?? 'not_now' };
        }
      });
    },
    'crew.forkTask': ({ task: id, direction, member }) => {
      const of = crew.task(id);
      if (!direction.trim()) {
        throw refused('invalid_request', 'say what to try', { reason: 'text' });
      }
      const card = member
        ? crew.project(of.project).members.find((each) => each.id === member)
        : undefined;
      if (member && !card) throw missing('member');
      const at = crew.runtime.timestamp();
      const fork: CrewTask = {
        id: crew.id('t'),
        goal: of.goal,
        project: of.project,
        title: of.title,
        member: card?.id ?? of.member,
        memberName: card?.name ?? of.memberName,
        worker: card?.worker ?? of.worker,
        workerName: card?.workerName ?? of.workerName,
        state: 'waiting',
        next: 'member',
        workspace: 'own',
        input: { ...of.input },
        forkedFrom: of.id,
        createdAt: at,
        since: at,
      };
      fork.branch = `cm/${fork.id}`;
      crew.tasks.unshift(fork);
      crew.specs.set(fork.id, `${crew.specs.get(id) ?? of.title}\n\n這次改試：${direction}`);
      return crew.goOn(fork);
    },
    'crew.taskDiff': ({ task, path }) => sampleDiff(crew.task(task), path),
    'crew.handIn': ({ task: id, step, reason, commit }) => {
      const task = crew.task(id);
      const { handIn } = task;
      // As the daemon: a merge not taken in here yet is still the person's to change.
      if (!handIn || handIn.state === 'withdrawn' || task.state === 'closed') {
        throw refused('invalid_request', 'it is not handed in', { reason: 'no_hand_in' });
      }
      const at = crew.runtime.timestamp();
      if (step === 'check') {
        // The queue says nothing new here: only when it looked changes.
        handIn.checkedAt = at;
        return crew.changed(task);
      }
      handIn.at = at;
      switch (step) {
        case 'withdraw':
          handIn.state = 'withdrawn';
          task.next = 'lead';
          return crew.changed(task);
        case 'mark_merged':
          handIn.state = 'merged';
          handIn.byHand = true;
          if (commit) handIn.mergedCommit = commit;
          task.next = 'nobody';
          task.closed = { how: 'merged', commit: commit ?? handIn.commit, by: 'user', at };
          letGo(crew, task);
          return crew.changed(task, 'closed');
        case 'mark_rejected':
          handIn.state = 'rejected';
          handIn.reason = reason;
          task.next = 'lead';
          return crew.changed(task);
        case 'dont_wait':
          handIn.isReleased = true;
          letGo(crew, task);
          return crew.changed(task);
      }
    },
    'crew.worktrees': ({ project }) => worktreesOf(crew, project),
    'crew.removeWorktree': ({ project, path, unmerged }) => {
      const item = worktreesOf(crew, project).items.find((each) => each.path === path);
      if (!item) throw missing('worktree');
      if (item.state === 'active' || item.state === 'hand_in') {
        throw refused('conflict', 'its task is under way', { reason: 'active' });
      }
      if (!item.isMerged && item.state !== 'spare' && !unmerged) {
        throw refused('conflict', 'its work is not merged', { reason: 'unmerged' });
      }
      crew.removedWorktrees.add(path);
      return worktreesOf(crew, project);
    },
    'crew.clearClosedWorktrees': ({ project }) => {
      const kept: CrewKeptWorktree[] = [];
      let removed = 0;
      for (const item of worktreesOf(crew, project).items) {
        if (item.state === 'merged') {
          crew.removedWorktrees.add(item.path);
          removed += 1;
        } else if (item.state === 'kept' && item.task) {
          const title = item.title ?? item.task;
          kept.push({ path: item.path, task: item.task, title, why: 'kept' });
        }
      }
      return { removed, kept, keptTotal: kept.length, worktrees: worktreesOf(crew, project) };
    },
    'crew.watches': ({ project }) => copy(crew.watches.filter((each) => each.project === project)),
    'crew.cancelWatch': ({ watch: id }) => {
      const watch = crew.watches.find((each) => each.id === id);
      if (!watch) throw missing('watch');
      if (watch.state !== 'pending') {
        throw refused('conflict', 'it ended already', { reason: 'ended' });
      }
      watch.state = 'cancelled';
      watch.endedAt = crew.runtime.timestamp();
      crew.runtime.emit({ event: 'crew.watch', data: copy(watch) });
      const task = watch.task ? crew.tasks.find((each) => each.id === watch.task) : undefined;
      if (task?.wait?.watch === id) crew.goOn(task);
      return copy(watch);
    },
    'crew.jobs': ({ project }) => copy(crew.jobs.filter((each) => each.project === project)),
    'crew.stopJob': ({ project, job: id }) => {
      const job = crew.jobs.find((each) => each.id === id && each.project === project);
      if (!job) throw missing('job');
      if (job.state === 'running') {
        job.state = 'exited';
        job.exitCode = 130;
        job.endedAt = crew.runtime.timestamp();
        crew.runtime.emit({ event: 'crew.job', data: copy(job) });
      }
      return copy(job);
    },
    'crew.machines': ({ project }) => withDisks(machinesOf(crew, project)),
    'crew.handover': ({ goal }) => handoverOf(crew, goal),
    'crew.answerAsk': ({ goal, ask, answer }) => {
      if (!answer.trim()) throw refused('invalid_request', 'say something', { reason: 'text' });
      return withoutAsk(crew, goal, ask, answer.trim());
    },
    'crew.dismissAsk': ({ goal, ask }) => withoutAsk(crew, goal, ask),
    'crew.decisions': (query) => decisionsOf(crew, query),
    'crew.sendBack': ({ task: id }) => {
      const review = crew.task(id);
      if (!review.review) {
        throw refused('invalid_request', 'it is not a review', { reason: 'not_a_review' });
      }
      const author = crew.task(review.review.of);
      review.review.isSentBack = true;
      crew.changed(review);
      return crew.goOn(author);
    },
  } satisfies Partial<Handlers>;
}
