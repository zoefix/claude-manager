// What 「Codex 額度用完時，自動換到下一個 Codex 帳號」 comes to in the preview (`?crewNextAccount`,
// docs/crew.md 〈額度用完自動換帳號〉): three accounts have Codex, the first sample goal went from one's
// to the next's, and a task that had not started from one member to the next.
import type { CrewMember, CrewTask, InstanceId, TeamRoleAvatar } from '../../types';
import { codexCase } from '../codex/cases';
import { MOCK_CODEX_MODELS } from '../codex/models';
import { ids } from '../fixtures';
import { hasFlag } from '../fromUrl';
import { nextAccountSample } from './chatSamples';
import { leadChatsOf } from './leadChats';
import { crewIds, FOLDER, goalIds } from './samples';
import type { CrewState } from './state';

const MINUTE = 60_000;
const SESSION = '0192f7a0-0010-7000-8000-00000000c0de';

export const nextAccountIds = {
  first: 'm1next',
  second: 'm2next',
  used: 'm3next',
  next: 'm4next',
  task: 'tnext1',
} as const;

export const nextAccountFromUrl = () => hasFlag('crewNextAccount');

/** `follow` has the crew's workers follow what the accounts have. */
export function showNextAccount(crew: CrewState, follow: () => void): void {
  const { runtime } = crew;
  const now = runtime.now();
  const at = (minutesAgo: number) => new Date(now - minutesAgo * MINUTE).toISOString();
  for (const id of [ids.work, ids.personal, ids.research]) {
    const entry = runtime.findInstance(id);
    entry.instance = { ...entry.instance, hasClaude: true, hasCodex: true };
    runtime.instanceChanged(entry);
    const codex = codexCase('signedIn', runtime.timestamp(), entry.instance.name) ?? undefined;
    runtime.setStatus(entry, { codex });
  }
  follow();

  const project = crew.project(crewIds.app);
  project.switchCodexAccounts = true;
  const add = (
    id: string,
    name: string,
    account: InstanceId,
    avatar: TeamRoleAvatar,
    isLead = false,
  ): CrewMember => {
    const model = MOCK_CODEX_MODELS[0]?.id;
    const card = { name, worker: { codex: account }, avatar, model, seats: 2, isLead };
    const member = crew.member(card, id);
    project.members.push(member);
    return member;
  };
  const lead: TeamRoleAvatar = { kind: 'icon', icon: 'lead', color: 'indigo' };
  const member: TeamRoleAvatar = { kind: 'icon', icon: 'architecture', color: 'indigo' };
  const before = add(nextAccountIds.first, 'Codex 駕駛員', ids.work, lead, true);
  const after = add(nextAccountIds.second, 'Codex 駕駛員二', ids.personal, lead, true);
  const used = add(nextAccountIds.used, '串接', ids.work, member);
  const next = add(nextAccountIds.next, '串接二', ids.research, member);
  crew.order(project);
  crew.changedProject(project);

  const goal = crew.goal(goalIds.signIn);
  const named = ({ worker, workerName }: CrewMember) => ({ worker, name: workerName });
  Object.assign(goal, {
    session: SESSION,
    chat: { instance: ids.personal, session: SESSION },
    lead: named(after),
    leadChanges: [
      {
        from: named(before),
        to: named(after),
        cause: 'nearly_full',
        contextLost: true,
        at: at(52),
      },
    ],
  });
  const task: CrewTask = {
    id: nextAccountIds.task,
    goal: goal.id,
    project: project.id,
    title: '登入錯誤提示',
    member: next.id,
    memberName: next.name,
    worker: next.worker,
    workerName: next.workerName,
    workspace: 'own',
    input: { isLive: true, canContinue: true },
    hasTranscript: false,
    state: 'working',
    next: 'member',
    model: next.model,
    branch: `cm/${nextAccountIds.task}`,
    worktree: `${FOLDER}/.claude/worktrees/cm-${nextAccountIds.task}`,
    activity: { kind: 'command', text: 'pnpm test src/auth', since: at(1) },
    createdAt: at(20),
    startedAt: at(12),
    since: at(12),
  };
  crew.tasks.push(task);
  leadChatsOf(runtime).put(SESSION, nextAccountSample(task, used, now), undefined, 'codex');
  crew.changed(task);
  crew.changedGoal(goal);
}
