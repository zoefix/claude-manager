// What the sample tasks' subagents are doing (cm-proto `CrewAgents`): none, one at work, three at
// work among many ended, and more than a task's list holds. Titles are what the member gave its
// Task calls, in its own words.
import type { CrewTask } from '../../types';

const MINUTE = 60_000;

type State = 'running' | 'done' | 'failed';

interface Sample {
  title: string;
  kind?: string;
  model?: string;
  state: State;
  /** Minutes ago. */
  started: number;
  /** Minutes it took, for ended ones. */
  took?: number;
  steps: number;
  now?: string;
  isBackground?: boolean;
}

/** At most this many go in a task's list (`MAX_CREW_AGENT_ITEMS`). */
const MAX_ITEMS = 12;

const BY_TASK: Readonly<Record<string, readonly Sample[]>> = {
  // 忘記密碼流程: asks the person now; what it sent out has ended.
  t00001: [
    {
      title: '找出寄信服務的設定位置',
      kind: 'Explore',
      state: 'done',
      started: 34,
      took: 2,
      steps: 9,
    },
    {
      title: '比較簡訊服務商的費用',
      kind: 'general-purpose',
      state: 'done',
      started: 31,
      took: 6,
      steps: 17,
    },
    {
      title: '檢查重設連結的過期時間',
      kind: 'Explore',
      state: 'done',
      started: 28,
      took: 1,
      steps: 5,
    },
  ],
  // 登入頁表單樣式: one at work.
  t00002: [
    {
      title: 'Audit form labels for screen readers',
      kind: 'Explore',
      state: 'done',
      started: 18,
      took: 3,
      steps: 12,
    },
    { title: '找出深色模式的色票', kind: 'Explore', state: 'done', started: 12, took: 2, steps: 7 },
    {
      title: '檢查錯誤訊息在四種語言下的長度',
      kind: 'general-purpose',
      model: 'haiku',
      state: 'running',
      started: 3,
      steps: 14,
      now: 'Read apps/desktop/src/i18n/locales/ja/auth.json',
    },
  ],
  // 登入狀態與權杖更新: three at work among many ended, one failed, more than the list holds.
  t00003: [
    {
      title: 'Map every caller of refresh()',
      kind: 'Explore',
      state: 'done',
      started: 19,
      took: 3,
      steps: 21,
    },
    {
      title: '找出 expires_in 的所有用法',
      kind: 'Explore',
      state: 'done',
      started: 18,
      took: 2,
      steps: 11,
    },
    {
      title: 'Read the session store',
      kind: 'Explore',
      state: 'done',
      started: 17,
      took: 1,
      steps: 6,
    },
    {
      title: 'Draft the token rotation plan',
      kind: 'Plan',
      state: 'done',
      started: 16,
      took: 4,
      steps: 9,
    },
    {
      title: '整理權杖相關的測試',
      kind: 'general-purpose',
      state: 'done',
      started: 14,
      took: 5,
      steps: 26,
    },
    {
      title: 'Check keychain access on Windows',
      kind: 'general-purpose',
      state: 'failed',
      started: 13,
      took: 2,
      steps: 8,
    },
    {
      title: 'Review the migration for old tokens',
      kind: 'code-reviewer',
      state: 'done',
      started: 11,
      took: 3,
      steps: 15,
    },
    {
      title: '比對 403 與 401 的處理',
      kind: 'Explore',
      state: 'done',
      started: 10,
      took: 1,
      steps: 7,
    },
    {
      title: 'Search docs for refresh semantics',
      kind: 'Explore',
      state: 'done',
      started: 9,
      took: 2,
      steps: 10,
    },
    {
      title: 'Run the auth test suite',
      kind: 'general-purpose',
      state: 'running',
      started: 6,
      steps: 31,
      now: 'Bash cargo test -p auth -- --nocapture',
      isBackground: true,
    },
    {
      title: '找出 session.ts 裡沒處理的錯誤',
      kind: 'Explore',
      model: 'haiku',
      state: 'running',
      started: 4,
      steps: 12,
      now: 'Grep "catch" apps/desktop/src/features/auth',
    },
    {
      title:
        'Check the refresh race when two tabs wake at once, including the case where the network drops halfway',
      kind: 'general-purpose',
      model: 'opus',
      state: 'running',
      started: 2,
      steps: 5,
      now: 'Read src/auth/refresh.rs',
    },
    {
      title: 'Look up rate limits',
      kind: 'Explore',
      state: 'done',
      started: 15,
      took: 1,
      steps: 4,
    },
  ],
  // 登入失敗次數限制: done; all of its subagents ended, one of them failed.
  t00006: [
    {
      title: '找出登入失敗的計數位置',
      kind: 'Explore',
      state: 'done',
      started: 52,
      took: 2,
      steps: 8,
    },
    {
      title: 'Write the lockout tests',
      kind: 'general-purpose',
      state: 'done',
      started: 47,
      took: 9,
      steps: 34,
    },
    {
      title: 'Check clock skew handling',
      kind: 'general-purpose',
      state: 'failed',
      started: 40,
      took: 4,
      steps: 13,
    },
    {
      title: '檢查解鎖後是否清除計數',
      kind: 'code-reviewer',
      state: 'done',
      started: 30,
      took: 3,
      steps: 11,
    },
    {
      title: 'Run the full auth suite',
      kind: 'general-purpose',
      state: 'done',
      started: 24,
      took: 6,
      steps: 19,
    },
  ],
};

function agentsOf(samples: readonly Sample[], now: number) {
  const at = (minutesAgo: number) => new Date(now - minutesAgo * MINUTE).toISOString();
  const count = (state: State) => samples.filter((sample) => sample.state === state).length;
  const running = samples.filter((sample) => sample.state === 'running');
  const ended = samples
    .filter((sample) => sample.state !== 'running')
    .toSorted((a, b) => a.started - (a.took ?? 0) - (b.started - (b.took ?? 0)))
    .slice(0, Math.max(MAX_ITEMS - running.length, 0));
  const items = [...ended, ...running]
    .toSorted((a, b) => b.started - a.started)
    .map(({ started, took, ...sample }, index) => ({
      id: `toolu_${String(index + 1).padStart(2, '0')}${started}`,
      ...sample,
      started: at(started),
      ...(took === undefined ? {} : { ended: at(started - took) }),
    }));
  return { running: count('running'), done: count('done'), failed: count('failed'), items };
}

/** The sample tasks with their subagents. */
export function withAgents(tasks: CrewTask[], now: number): CrewTask[] {
  return tasks.map((task) => {
    const samples = BY_TASK[task.id];
    if (samples) task.agents = agentsOf(samples, now);
    return task;
  });
}
