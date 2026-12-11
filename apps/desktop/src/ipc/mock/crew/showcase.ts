// `?crewOps` and `showOps()`: tasks, goals, workers and settings in every state the sample data
// leaves out, so that they can be designed and tested (docs/crew.md). The samples stay as they
// are without it.
import type { CrewTask, CrewWatch } from '../../types';
import { scriptQuestion, showApprovals } from './approvalSamples';
import { sampleCard } from './opsSamples';
import { crewIds, FOLDER, goalIds } from './samples';
import type { CrewState } from './state';

const MINUTE = 60_000;

type Patch = Partial<CrewTask> & Pick<CrewTask, 'state' | 'next'>;

export function showcase(crew: CrewState): void {
  const now = crew.runtime.now();
  const at = (minutesAgo: number) => new Date(now - minutesAgo * MINUTE).toISOString();
  const later = (minutes: number) => new Date(now + minutes * MINUTE).toISOString();
  const project = crew.project(crewIds.app);

  project.handIn = { command: 'scripts/submit.sh', status: 'scripts/submit-status.sh' };
  project.spareWorktrees = 1;
  project.memberCommands = ['git push origin HEAD', 'pnpm install'];
  project.machineCommand = 'scripts/machines.sh --json';
  project.dashboardCommand = 'scripts/dashboard.sh';
  const backend = project.members.find((member) => member.id === crewIds.backend);
  if (backend) {
    backend.specTemplate = ['背景', '要做什麼', '不要動', '完成標準'];
    backend.handbookSections = ['建置', '測試'];
  }

  const add = (id: string, title: string, memberId: string, age: number, patch: Patch) => {
    const who = project.members.find((member) => member.id === memberId);
    if (!who) return;
    const isStarted = patch.state !== 'waiting';
    crew.tasks.push({
      id,
      goal: goalIds.signIn,
      project: project.id,
      title,
      member: who.id,
      memberName: who.name,
      worker: who.worker,
      workerName: who.workerName,
      workspace: 'own',
      input: { isLive: true, canContinue: true },
      createdAt: at(age),
      since: at(Math.max(1, age - 3)),
      ...(isStarted
        ? {
            startedAt: at(age - 1),
            branch: `cm/${id}`,
            worktree: `${FOLDER}/.claude/worktrees/cm-${id}`,
          }
        : {}),
      ...patch,
    });
  };
  const change = (id: string, patch: Partial<CrewTask>) => Object.assign(crew.task(id), patch);
  const done = {
    state: 'done',
    next: 'lead',
    outcome: 'succeeded',
    settledAt: at(8),
    changes: { files: 3, insertions: 96, deletions: 14 },
  } as const;

  // Scope, overlaps, liveness and the build queue on the tasks under way.
  change('t00002', {
    scope: ['apps/desktop/src/features/auth/'],
    overlaps: ['t00003'],
    outsideScope: ['apps/desktop/src/ui/Button.tsx'],
    lastTool: { text: 'Edit SignIn.module.css', at: at(1) },
    lastOutputAt: at(0),
  });
  change('t00003', {
    scope: ['src/auth/', 'apps/desktop/src/features/auth/'],
    overlaps: ['t00002'],
    buildQueue: 2,
    lastTool: { text: 'cargo test -p auth', at: at(2) },
    lastOutputAt: at(2),
  });
  change('t00004', {
    isRestricted: true,
    lastTool: { text: '讀取 oauth.rs', at: at(14) },
    lastOutputAt: at(14),
  });
  change('t00005', {
    stop: { reason: 'error', cause: 'context_full', detail: '對話太長，無法再繼續' },
  });
  change('t00006', { standing: 'unverified' });
  crew.cards.set(
    't00006',
    sampleCard(now, {
      standing: 'unverified',
      conclusion: '連續失敗 5 次會鎖 15 分鐘；本機測試通過，還沒在預覽站台驗證。',
      evidence: ['src/auth/limit.rs', 'cargo test -p auth：12 項通過'],
      nextStep: '在預覽站台試一次鎖定與解鎖。',
      forLead: '併之前請安排一次預覽站台驗證。',
      forBoss: '鎖定 15 分鐘是否符合客服規定？',
      files: [`${FOLDER}/.claude/worktrees/cm-t00006/docs/lockout.md`],
    }),
  );

  // Hand-ins: queued, rejected, marked by hand.
  add('th0001', '忘記密碼信件範本', crewIds.frontend, 50, {
    ...done,
    next: 'itself',
    standing: 'done',
    handIn: {
      state: 'queued',
      id: 'MQ-142',
      position: 2,
      commit: '9f1c2ab',
      at: at(6),
      checkedAt: at(1),
    },
  });
  add('th0002', '登入紀錄寫入稽核表', crewIds.backend, 70, {
    ...done,
    handIn: {
      state: 'rejected',
      id: 'MQ-139',
      reason: '整合測試失敗：audit_log_keeps_the_ip',
      commit: '51d0e3c',
      at: at(5),
    },
  });
  add('th0003', '帳號鎖定通知', crewIds.backend, 80, {
    ...done,
    next: 'you',
    handIn: { state: 'queued', byHand: true, commit: '7ac0d19', at: at(30) },
  });

  // Waits: on a hand-in, a condition, quota, chats, and a place in the queue.
  add('th0004', '登入頁無障礙檢查', crewIds.test, 12, {
    state: 'waiting',
    next: 'itself',
    dependsOn: ['th0001'],
    wait: { reason: 'hand_in', tasks: ['th0001'] },
  });
  const condition = { kind: 'file', path: `${FOLDER}/design/sign-in@2x.png` } as const;
  add('th0005', '等設計稿匯出後切圖', crewIds.frontend, 11, {
    state: 'waiting',
    next: 'itself',
    startedAt: at(10),
    branch: 'cm/th0005',
    worktree: `${FOLDER}/.claude/worktrees/cm-th0005`,
    wait: { reason: 'condition', condition, watch: 'w00001', until: later(23 * 60) },
  });
  add('th0006', '補登入的端對端情境', crewIds.frontend, 10, {
    state: 'waiting',
    next: 'itself',
    wait: { reason: 'quota', until: later(115) },
  });
  add('th0007', '整理登入相關文件', crewIds.design, 9, {
    state: 'waiting',
    next: 'itself',
    wait: { reason: 'chats', position: 1, queue: 1 },
  });
  crew.chatSeats = { inUse: 64, limit: 64, waiting: 1 };
  add('th0008', '登入 API 速率限制', crewIds.backend, 8, {
    state: 'waiting',
    next: 'itself',
    wait: {
      reason: 'seat',
      position: 2,
      queue: 3,
      holders: ['t00003', 't00004'],
      eta: later(35),
      order: 1,
    },
  });

  // A command to approve.
  add('th0009', '部署登入頁預覽', crewIds.frontend, 7, {
    state: 'asking',
    next: 'you',
    question: {
      id: 'q2',
      kind: 'command',
      command: 'pnpm run deploy:preview -- --site sign-in',
      text: '想把登入頁部署到預覽站台給你看。',
      to: 'you',
      at: at(3),
    },
  });

  // A command whose script changed since it was approved in the goal.
  add('th0014', '登入頁檢查腳本', crewIds.frontend, 5, {
    state: 'asking',
    next: 'you',
    question: scriptQuestion(at(2)),
  });

  // Variants, a review with comments, and a fork.
  for (const [id, index, summary] of [
    ['th0010', 1, '方向一：單欄表單，變更最少。'],
    ['th0011', 2, '方向二：分步驟填寫，錯誤提示更清楚。'],
  ] as const) {
    add(id, '改版登入頁版面', crewIds.frontend, 45, {
      ...done,
      summary,
      variant: { group: 'vsignin', index, of: 2 },
    });
  }
  add('th0012', '審查：登入失敗次數限制', crewIds.design, 25, {
    ...done,
    workspace: 'goal',
    summary: '兩處要改：鎖定時間與解鎖後的計數。',
    standing: 'done',
    changes: undefined,
    review: { of: 't00006', round: 1, verdict: 'fix_then_merge' },
  });
  crew.cards.set(
    'th0012',
    sampleCard(now, {
      standing: 'done',
      conclusion: '兩處要改：鎖定時間與解鎖後的計數。',
      verdict: 'fix_then_merge',
      comments: [
        {
          file: 'src/auth/limit.rs',
          line: 6,
          text: '鎖定時間用了系統時鐘，改時間就能繞過。',
          test: 'lockout_survives_a_clock_change',
        },
        { file: 'src/auth/session.rs', line: 52, text: '解鎖後沒有清掉失敗次數。' },
      ],
    }),
  );
  add('th0013', '登入狀態與權杖更新', crewIds.backend, 6, {
    state: 'working',
    next: 'member',
    forkedFrom: 't00003',
    activity: { kind: 'thinking', since: at(0) },
    lastOutputAt: at(0),
  });

  const watch: CrewWatch = {
    id: 'w00001',
    project: project.id,
    goal: goalIds.signIn,
    task: 'th0005',
    condition,
    note: '等設計稿',
    deadline: later(23 * 60),
    state: 'pending',
    at: at(10),
  };
  crew.watches.unshift(watch);

  const signIn = crew.goal(goalIds.signIn);
  signIn.asks = [
    {
      id: 'k00001',
      goal: signIn.id,
      kind: 'question',
      text: '忘記密碼的信要不要附上登入裝置的資訊？',
      options: ['附上', '不附'],
      recommended: '附上',
      at: at(14),
      urgency: 'high',
      due: later(25),
    },
    {
      id: 'k00002',
      goal: signIn.id,
      task: 't00006',
      kind: 'report',
      text: '鎖定 15 分鐘是否符合客服規定？',
      at: at(2),
    },
  ];
  crew.goal(goalIds.scroll).cardSince = at(9);
  // A goal the lead of the release check opened, which the person was told of.
  const signing = crew.goal(goalIds.signing);
  signing.asks = [
    { id: 'k00003', goal: signing.id, kind: 'new_goal', text: '0.1.47 發布前檢查', at: at(5) },
  ];

  const frontend = project.members.find((member) => member.id === crewIds.frontend);
  for (const worker of crew.workers) {
    if (!frontend || worker.name !== frontend.workerName) continue;
    worker.holdsNewStarts = true;
    for (const window of worker.windows ?? []) {
      if (window.window === 'five_hour') window.usedPercent = 96;
    }
  }

  // Antigravity works on while its Claude/GPT models rest: only the card running them waits.
  for (const worker of crew.workers) {
    if (!('agent' in worker.worker) || worker.worker.agent !== 'a6ag') continue;
    const limit = worker.windows?.find(
      (reading) => reading.name === 'Claude/GPT' && reading.isLimited,
    );
    worker.state = 'ready';
    delete worker.until;
    worker.familyRests = [
      {
        family: 'Claude/GPT',
        ...(limit?.resetsAt ? { until: limit.resetsAt } : {}),
        cards: [crewIds.test],
        others: ['Gemini'],
      },
    ];
  }

  showApprovals(crew, at);

  crew.changedProject(project);
  for (const task of crew.tasks) {
    if (task.id.startsWith('th') || /^t0000[2-6]$/.test(task.id)) crew.changed(task);
  }
  for (const goal of [signIn, crew.goal(goalIds.scroll), signing]) crew.changedGoal(goal);
}
