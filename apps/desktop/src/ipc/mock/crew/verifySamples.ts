// `?crewVerify` (with `?crewBoard`): the verifier of 「登入改版」 in every state a task's
// verification goes through (docs/crew-board.md〈驗證員〉), a post read from a member's text and a
// `start` that names who verifies. The daemon's `start` answer is not known here yet: the sample's
// is a task's `verification` per task.
import type { CrewPost, CrewTask } from '../../types';
import { threadIds } from './boardSamples';
import { sampleCard } from './opsSamples';
import { crewIds } from './samples';
import type { CrewState } from './state';

const MINUTE = 60_000;

/** `?crewVerify`: the preview opens with the verifier's samples. */
export function verifyFromUrl(): boolean {
  if (typeof window === 'undefined') return false;
  return new URLSearchParams(window.location.search).has('crewVerify');
}

const VERIFIER = { member: crewIds.test, memberName: '測試', chosen: 'default' } as const;

/** The task that verifies 「登入失敗次數限制」, and the one that sent 「登入頁表單樣式」 back. */
const REVIEW = 'tvrfy1';
const SENT_BACK = 'tvrfy2';

export function showVerify(crew: CrewState): void {
  const now = crew.runtime.now();
  const at = (minutesAgo: number) => new Date(now - minutesAgo * MINUTE).toISOString();
  const project = crew.projects.find((each) => each.id === crewIds.app);
  if (!project) return;
  for (const member of project.members) {
    if (member.id === crewIds.test) member.isVerifier = true;
  }
  project.defaultVerifier = crewIds.test;

  const patches: Record<string, Partial<CrewTask>> = {
    t00001: { verification: { ...VERIFIER, state: 'pending' } },
    t00002: {
      verification: { ...VERIFIER, state: 'sent_back', round: 1, review: SENT_BACK },
    },
    t00003: { verification: { ...VERIFIER, state: 'pending', chosen: 'named' } },
    t00005: { verification: { state: 'skipped', skip: 'declined' } },
    t00006: {
      verification: {
        ...VERIFIER,
        state: 'verifying',
        round: 1,
        review: REVIEW,
        isSameFamily: true,
      },
    },
    t00011: {
      state: 'done',
      next: 'lead',
      outcome: 'succeeded',
      summary: '舊的登入程式拿掉了，呼叫的地方都改用新的 session。',
      settledAt: at(6),
      verification: { ...VERIFIER, state: 'waiting' },
    },
    t00012: {
      state: 'done',
      next: 'lead',
      outcome: 'succeeded',
      summary: '英文說明寫好了。',
      settledAt: at(9),
      verification: { ...VERIFIER, state: 'with_lead', round: 3 },
    },
  };
  for (const [id, patch] of Object.entries(patches)) {
    const task = crew.tasks.find((each) => each.id === id);
    if (!task) continue;
    Object.assign(task, patch);
    if (task.state === 'done') {
      delete task.wait;
      delete task.activity;
    }
  }

  const model = crew.tasks.find((each) => each.id === 't00007');
  const reviews: Partial<CrewTask>[] = [
    {
      id: REVIEW,
      title: '驗證「登入失敗次數限制」',
      state: 'working',
      next: 'member',
      activity: { kind: 'command', text: 'cargo test -p auth -- limits', since: at(1) },
      review: { of: 't00006', round: 1 },
      since: at(3),
    },
    {
      id: SENT_BACK,
      title: '驗證「登入頁表單樣式」',
      state: 'done',
      next: 'nobody',
      outcome: 'succeeded',
      summary: '兩個問題：錯誤訊息沒有 aria-live，深色模式對比不足。',
      review: { of: 't00002', round: 1, verdict: 'fix_then_merge', isSentBack: true },
      since: at(7),
      settledAt: at(7),
    },
  ];
  for (const patch of reviews) {
    if (!model || crew.tasks.some((each) => each.id === patch.id)) continue;
    const review: CrewTask = {
      ...structuredClone(model),
      createdAt: at(12),
      startedAt: at(12),
      branch: `cm/${patch.id}`,
      ...patch,
    } as CrewTask;
    delete review.wait;
    delete review.dependsOn;
    review.verification = { state: 'skipped', skip: 'review' };
    crew.tasks.push(review);
  }

  // The verifier's comments: one with the command it ran, one it has no evidence for.
  crew.cards.set(
    SENT_BACK,
    sampleCard(now, {
      standing: 'done',
      conclusion: '兩個問題：錯誤訊息沒有 aria-live，深色模式對比不足。',
      verdict: 'fix_then_merge',
      comments: [
        {
          file: 'apps/desktop/src/features/auth/SignIn.tsx',
          line: 42,
          text: '錯誤訊息沒有 aria-live，螢幕報讀器不會唸出來。',
          evidence:
            '$ pnpm vitest run src/features/auth/SignIn.test.tsx\n× announces a failed sign-in\n  Unable to find role="alert"',
        },
        {
          file: 'apps/desktop/src/features/auth/SignIn.module.css',
          text: '深色模式的提示字對比可能不足。',
          isUnproven: true,
        },
      ],
    }),
  );

  const warning = crew.threads.find((each) => each.id === threadIds.warning);
  if (warning && !warning.posts.some((post) => post.id === 'p00090')) {
    const post: CrewPost = {
      id: 'p00090',
      thread: warning.id,
      kind: 'warning',
      by: { kind: 'task', task: 't00005', member: crewIds.docs, name: '文件' },
      to: [
        {
          who: { kind: 'task', task: 't00002', member: crewIds.frontend, name: '前端' },
          stage: 'delivered',
        },
      ],
      text: '錯誤訊息改成「帳號暫時鎖住，15 分鐘後再試」，前端顯示時別再自己加句點。',
      at: at(1),
      isFromText: true,
    };
    warning.posts.push(post);
    warning.updatedAt = post.at;
  }
  for (const goal of crew.goals) crew.count(goal);
}

/** 駕駛員's `start` that named who verifies, for its conversation (`chatSamples.ts`). */
export function verifyStartCall() {
  return {
    input: {
      tasks: [
        { title: '整理舊登入程式', member: '後端', spec: '整理舊登入程式', verify: '測試' },
        { title: '登入頁英文說明', member: '文件', spec: '登入頁英文說明', verify: false },
      ],
    },
    output: {
      tasks: [
        {
          id: 't00011',
          title: '整理舊登入程式',
          member: '後端',
          verification: { state: 'pending', memberName: '測試', chosen: 'named' },
        },
        {
          id: 't00012',
          title: '登入頁英文說明',
          member: '文件',
          verification: { state: 'skipped', skip: 'declined' },
        },
      ],
    },
  };
}
