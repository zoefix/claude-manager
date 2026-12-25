// 協作 as the preview shows it (docs/crew.md): 「Claude Manager 開發」 with its member cards,
// goals whose conversations are the lead chats of `leadChats.ts`, and tasks in every
// state a person meets.
import { workerKey } from '@/features/crew/model/workers';
import type {
  CrewGoal,
  CrewMember,
  CrewProject,
  CrewTask,
  CrewWorker,
  InstanceId,
  TeamMemberName,
  TeamRoleAvatar,
} from '../../types';
import { HOME, ids } from '../fixtures';
import { sampleWindows } from './quotaSamples';

const MINUTE = 60_000;
export const FOLDER = `${HOME}/Developer/claude-manager`;

/** The lead conversations of the sample goals. */
export const LEAD_SESSION = '0192f7a0-0008-7000-8000-0000000a000';

/** An account's conversation on the sample task of that number. */
export function taskSession(number: number): string {
  return `0192f7a0-0007-7000-8000-${String(number).padStart(12, '0')}`;
}

export const goalIds = {
  signIn: 'o1role',
  scroll: 'o2scrl',
  signing: 'o3sign',
  release: 'o4rels',
} as const;

const NAMES: Readonly<Record<string, string>> = {
  [ids.work]: 'Work',
  [ids.personal]: 'Personal',
  [ids.clientA]: 'Client A',
  [ids.research]: 'Research',
  a1cx: 'Codex',
  a2cl: 'Claude Code（本機）',
  a5gm: 'Gemini',
  a6ag: 'Antigravity',
};

export function account(id: InstanceId): TeamMemberName {
  return { worker: { account: id }, name: NAMES[id] ?? id };
}

export function agent(id: string): TeamMemberName {
  return { worker: { agent: id }, name: NAMES[id] ?? id };
}

export const crewIds = {
  app: 'g1cmdv',
  site: 'gsite1',
  lead: 'm1lead',
  lead2: 'm2lead',
  backend: 'm3back',
  frontend: 'm4frnt',
  design: 'm5desn',
  test: 'm6test',
  research: 'm7rsch',
  docs: 'm8docs',
} as const;

const icon = (
  name: Extract<TeamRoleAvatar, { kind: 'icon' }>['icon'],
  color: Extract<TeamRoleAvatar, { kind: 'icon' }>['color'],
): TeamRoleAvatar => ({ kind: 'icon', icon: name, color });

export { workerKey };

function card(
  id: string,
  name: string,
  avatar: TeamRoleAvatar,
  who: TeamMemberName,
  seats: number,
  patch: Partial<CrewMember> = {},
): CrewMember {
  return { id, name, avatar, worker: who.worker, workerName: who.name, seats, ...patch };
}

export function sampleProjects(now: number): CrewProject[] {
  const at = new Date(now - 30 * 24 * 60 * MINUTE).toISOString();
  return [
    {
      id: crewIds.app,
      name: 'Claude Manager 開發',
      folders: [FOLDER],
      members: [
        card(crewIds.lead, '駕駛員', icon('lead', 'amber'), account(ids.personal), 2, {
          isLead: true,
          effort: 'xhigh',
        }),
        card(crewIds.lead2, '備援駕駛員', icon('lead', 'orange'), account(ids.research), 1, {
          isLead: true,
        }),
        card(crewIds.backend, '後端', icon('code', 'blue'), agent('a1cx'), 4, {
          effort: 'high',
          tier: 'priority',
          note: 'Rust 與資料庫；不要給它看畫面的工作',
        }),
        card(crewIds.frontend, '前端', icon('design', 'pink'), account(ids.personal), 2),
        card(crewIds.design, '介面設計', icon('design', 'violet'), account(ids.work), 1, {
          model: 'opus',
          effort: 'max',
        }),
        card(crewIds.test, '測試', icon('test', 'green'), agent('a6ag'), 3),
        card(crewIds.research, '調研', icon('research', 'teal'), agent('a5gm'), 2),
        card(crewIds.docs, '文件', icon('product', 'slate'), agent('a2cl'), 1, { isHeld: true }),
      ],
      capacities: [{ name: '建置', limit: 3 }],
      askBeforeLanding: false,
      createdAt: at,
      updatedAt: at,
    },
    {
      id: crewIds.site,
      folders: [`${HOME}/Developer/company-site`],
      members: [
        card('m9lead', '駕駛員', icon('lead', 'amber'), account(ids.work), 1, { isLead: true }),
      ],
      capacities: [],
      askBeforeLanding: true,
      createdAt: at,
      updatedAt: at,
    },
  ];
}

export function sampleGoals(now: number): CrewGoal[] {
  const at = (minutesAgo: number) => new Date(now - minutesAgo * MINUTE).toISOString();
  const personal = account(ids.personal);
  const goal = (
    id: string,
    title: string,
    session: string,
    minutesAgo: number,
    patch: Partial<CrewGoal>,
  ): CrewGoal => ({
    id,
    project: crewIds.app,
    title,
    folder: FOLDER,
    session,
    lead: personal,
    state: 'idle',
    branch: `cm/goal/${id}`,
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
    createdAt: at(minutesAgo),
    updatedAt: at(minutesAgo / 24),
    ...patch,
  });
  const chat = (session: string) => ({ instance: ids.personal, session });
  const session = (last: string) => `${LEAD_SESSION}${last}`;
  return [
    goal(goalIds.signIn, '登入頁改版並補測試', session('1'), 115, {
      state: 'running',
      chat: chat(session('1')),
      leadChanges: [
        { from: account(ids.work), to: personal, cause: 'five_hour_limit', at: at(52) },
      ],
      landing: { state: 'open', into: 'main', ahead: 6 },
    }),
    goal(goalIds.scroll, '桌面版捲動卡頓', session('2'), 300, {
      state: 'running',
      chat: chat(session('2')),
      landing: {
        state: 'blocked',
        into: 'main',
        ahead: 3,
        problem: 'dirty',
        files: ['apps/desktop/src/ui/List.tsx'],
      },
    }),
    goal(goalIds.signing, 'Windows 安裝程式簽章', session('3'), 26 * 60, {
      updatedAt: at(22 * 60),
      landing: {
        state: 'landed',
        into: 'main',
        ahead: 0,
        commit: 'a1c9e07',
        at: at(4 * 60),
        by: 'lead',
      },
    }),
    goal(goalIds.release, '0.1.47 發布前檢查', session('4'), 30 * 60, {
      lead: account(ids.research),
    }),
  ];
}

const WORKERS: ReadonlyArray<[TeamMemberName, Partial<CrewWorker>]> = [
  [account(ids.personal), { state: 'working' }],
  [account(ids.work), { state: 'resting' }],
  [account(ids.research), {}],
  [account(ids.clientA), { state: 'unavailable', problem: 'signed_out', detail: '登入已失效' }],
  [agent('a1cx'), { kind: 'codex', state: 'working' }],
  [agent('a2cl'), { kind: 'claude_code' }],
  [agent('a5gm'), { kind: 'gemini', isLive: false }],
  [agent('a6ag'), { kind: 'antigravity', state: 'resting', isLive: false }],
];

export function sampleWorkers(now: number): CrewWorker[] {
  return WORKERS.map(([who, patch]) => ({
    worker: who.worker,
    name: who.name,
    kind: 'account',
    state: 'ready',
    windows: sampleWindows(workerKey(who.worker), now) ?? [],
    running: [],
    isLive: true,
    ...patch,
    ...(patch.state === 'resting' ? { until: new Date(now + 100 * MINUTE).toISOString() } : {}),
  }));
}

/**
 * What a task works with as the daemon says it: its card's choice, then once started what its
 * program said (Claude Code's own model name, the model Codex opened its thread with).
 */
function settingsOf(who: CrewMember | undefined, isStarted: boolean): Partial<CrewTask> {
  const chosen: Partial<CrewTask> = {
    ...(who?.model ? { model: who.model } : {}),
    ...(who?.effort ? { effort: who.effort } : {}),
    ...(who?.tier ? { tier: who.tier } : {}),
  };
  if (!isStarted || !who) return chosen;
  if ('account' in who.worker) {
    return { ...chosen, model: 'claude-opus-5-6', effort: who.effort ?? 'high' };
  }
  const isCodex = workerKey(who.worker) === 'agent:a1cx';
  return isCodex ? { ...chosen, model: 'gpt-5.5-codex' } : chosen;
}

export function sampleTasks(now: number): CrewTask[] {
  const at = (minutesAgo: number) => new Date(now - minutesAgo * MINUTE).toISOString();
  const later = (minutes: number) => new Date(now + minutes * MINUTE).toISOString();
  const members = new Map(sampleProjects(now)[0]?.members.map((each) => [each.id, each]));
  let number = 0;
  const task = (
    title: string,
    member: string,
    minutesAgo: number,
    patch: Partial<CrewTask> & Pick<CrewTask, 'state' | 'next'>,
  ): CrewTask => {
    number += 1;
    const who = members.get(member);
    const id = `t${String(number).padStart(5, '0')}`;
    const isAgent = who !== undefined && 'agent' in who.worker;
    const isStarted = patch.state !== 'waiting' || patch.startedAt !== undefined;
    return {
      id,
      goal: goalIds.signIn,
      project: crewIds.app,
      title,
      member,
      memberName: who?.name ?? member,
      worker: who?.worker ?? { agent: 'a1cx' },
      workerName: who?.workerName ?? member,
      workspace: 'own',
      input: { isLive: true, canContinue: true },
      hasTranscript: isAgent && isStarted,
      ...settingsOf(who, isStarted),
      createdAt: at(minutesAgo),
      since: at(Math.max(1, minutesAgo - 3)),
      ...(isStarted
        ? {
            startedAt: at(minutesAgo - 1),
            branch: `cm/${id}`,
            worktree: `${FOLDER}/.claude/worktrees/cm-${id}`,
            ...(isAgent ? {} : { session: taskSession(number) }),
          }
        : {}),
      ...patch,
    };
  };
  return [
    task('忘記密碼流程', crewIds.frontend, 40, {
      state: 'asking',
      next: 'you',
      question: {
        id: 'q1',
        text: '重設連結要寄信還是用簡訊？兩種都做的話要多半天。',
        options: ['寄信', '簡訊', '兩種都做'],
        to: 'you',
        at: at(4),
      },
      changes: { files: 3, insertions: 84, deletions: 12 },
    }),
    task('登入頁表單樣式', crewIds.frontend, 22, {
      state: 'working',
      next: 'member',
      activity: { kind: 'tool', text: 'Edit .../features/auth/SignIn.module.css', since: at(1) },
      summary: '表單與錯誤訊息做好了，正在調深色。',
      changes: { files: 7, insertions: 240, deletions: 61 },
    }),
    task('登入狀態與權杖更新', crewIds.backend, 19, {
      state: 'working',
      next: 'member',
      ref: '#482',
      activity: { kind: 'command', text: 'cargo test -p auth', since: at(2) },
      uses: ['建置'],
      changes: { files: 5, insertions: 310, deletions: 40 },
    }),
    task('第三方登入', crewIds.backend, 18, {
      state: 'working',
      next: 'member',
      activity: { kind: 'thinking', since: at(0) },
    }),
    task('錯誤訊息文案', crewIds.docs, 30, {
      state: 'stopped',
      next: 'lead',
      stop: { reason: 'refused', detail: '服務商拒絕了這個要求：內容被標記' },
    }),
    task('登入失敗次數限制', crewIds.backend, 55, {
      state: 'done',
      next: 'lead',
      outcome: 'succeeded',
      summary: '連續失敗 5 次鎖 15 分鐘，含測試 12 項，全部通過。',
      settledAt: at(2),
      changes: { files: 4, insertions: 190, deletions: 8 },
      unread: 1,
    }),
    task('登入流程測試', crewIds.test, 17, {
      state: 'waiting',
      next: 'itself',
      wait: { reason: 'dependency', tasks: ['t00002', 't00003'] },
      dependsOn: ['t00002', 't00003'],
    }),
    ...['鍵盤操作測試', '螢幕報讀測試', '慢速網路測試'].map((title) =>
      task(title, crewIds.test, 16, {
        state: 'waiting',
        next: 'itself',
        wait: { reason: 'resting', until: later(100) },
      }),
    ),
    task('整理舊登入程式', crewIds.backend, 15, {
      state: 'waiting',
      next: 'itself',
      wait: { reason: 'capacity', capacity: '建置' },
      uses: ['建置'],
    }),
    task('登入頁英文說明', crewIds.docs, 14, {
      state: 'waiting',
      next: 'itself',
      wait: { reason: 'seat' },
    }),
    ...Array.from({ length: 23 }, (_, index) =>
      task(`登入改版：第 ${23 - index} 項`, crewIds.backend, 120 + index * 7, {
        state: 'closed',
        next: 'nobody',
        outcome: 'succeeded',
        summary: '完成並通過測試。',
        settledAt: at(110 + index * 7),
        closed: {
          how: index % 7 === 5 ? 'discarded' : 'merged',
          commit: 'c0ffee1',
          by: 'lead',
          at: at(108 + index * 7),
          // The older ones went into the work branch as the goal landed before.
          ...(index >= 10 && index % 7 !== 5 ? { landedAt: at(176) } : {}),
        },
        changes: { files: 3, insertions: 60, deletions: 9 },
      }),
    ),
  ];
}
